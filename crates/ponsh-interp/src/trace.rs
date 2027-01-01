//! What `set -x` writes: each command, after the value of `PS4`, before it runs.

use std::borrow::Cow;

use ponsh_pattern::Charset;
use ponsh_syntax::ast::{Arg, AssignValue, Assignment, Command, CommandKind, SimpleCommand};

use crate::builtins;
use crate::escape;
use crate::exec::{Assign, Rhs};
use crate::interactive::Marks;
use crate::shell::{Chunk, Shell};
use crate::util::{Bytes, char_len, is_name};

impl Shell {
    /// Runs `run`, which runs commands within another one, as a command substitution and
    /// `eval` do. `set -x` shows how deep they are by the first character of `PS4`.
    pub(crate) fn nested<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        self.trace_depth += 1;
        let result = run(self);
        self.trace_depth -= 1;
        result
    }

    /// Writes the line `text`.
    #[cold]
    pub(crate) fn trace(&mut self, text: &[u8]) {
        let mut line = self.trace_prefix();
        line.extend_from_slice(text);
        line.push(b'\n');
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &line);
    }

    /// The value of `PS4` with what it expands to, its first character once more for each
    /// level that the command is nested.
    fn trace_prefix(&mut self) -> Bytes {
        let Some(raw) = self.lookup("PS4").map(Cow::into_owned) else {
            return Bytes::new();
        };
        let prefix = if raw.iter().any(|byte| b"$`\\".contains(byte)) {
            // The commands in it are not shown, and leave no trace in what comes after.
            let substitution = self.substitution_status;
            self.options.xtrace = false;
            let expanded = self.expand_prompt_bytes(&raw, Marks::Dropped);
            self.options.xtrace = true;
            self.substitution_status = substitution;
            expanded
        } else {
            raw
        };
        let first = match prefix.as_slice() {
            [] => 0,
            prefix => char_len(prefix, self.vars.charset()),
        };
        let mut line = prefix[..first].repeat(self.trace_depth as usize);
        line.extend_from_slice(&prefix);
        line
    }

    fn trace_words(&mut self, words: &[Bytes]) {
        let charset = self.vars.charset();
        let words: Vec<Bytes> = words
            .iter()
            .map(|word| escape::quote_traced(word, charset))
            .collect();
        self.trace(&words.join(&b' '));
    }

    /// Shows a simple command by its words `args`, those that are assignments with their
    /// values from `declared`, as the builtins that declare variables take them.
    #[cold]
    pub(crate) fn trace_simple(
        &mut self,
        chunk: &Chunk,
        simple: &SimpleCommand,
        args: &[Bytes],
        declared: &[(usize, Assign)],
    ) {
        if declared.is_empty() {
            self.trace_words(args);
        } else {
            let assignments = simple.args.iter().filter_map(|arg| match arg {
                Arg::Assignment(assignment) => Some(assignment),
                Arg::Word(_) => None,
            });
            let mut words = args.to_vec();
            for ((index, assign), assignment) in declared.iter().zip(assignments) {
                words[*index] = match &assign.value {
                    Rhs::Scalar(value) => [target(chunk, assignment), value].concat(),
                    // An array has a line of its own, and only its name is a word.
                    Rhs::Array(items) => {
                        self.trace(&array_text(assign, items));
                        assign.name.as_bytes().to_vec()
                    }
                };
            }
            self.trace_words(&words);
            return self.trace_exported(&words);
        }
        self.trace_exported(args);
    }

    /// Shows the assignments among the words `args` once more, if they are those of `export`
    /// or `readonly`.
    fn trace_exported(&mut self, args: &[Bytes]) {
        let Some(before) = builtins::words_before_declaration(self, args) else {
            return;
        };
        if !matches!(args[before].as_slice(), b"export" | b"readonly") {
            return;
        }
        for word in &args[before + 1..] {
            let Some(equals) = word.iter().position(|&byte| byte == b'=') else {
                continue;
            };
            let (target, value) = word.split_at(equals + 1);
            let name = &target[..equals];
            if is_name(name.strip_suffix(b"+").unwrap_or(name)) {
                self.trace(&[target, &traced_value(value, self.vars.charset())].concat());
            }
        }
    }

    /// Shows `assignment`, a command by itself or a part of one, with its value; an array as it
    /// is written.
    #[cold]
    pub(crate) fn trace_assignment(
        &mut self,
        chunk: &Chunk,
        assignment: &Assignment,
        value: Option<&Rhs>,
    ) {
        let target = target(chunk, assignment);
        match (&assignment.value, value) {
            (AssignValue::Array(elements), _) => {
                let elements = elements.iter().map(|element| {
                    let start = match &element.key {
                        Some(key) => key.span.start - 1,
                        None => element.value.span.start,
                    };
                    &chunk.source[start as usize..element.value.span.end as usize]
                });
                let elements: Vec<&[u8]> = elements.collect();
                self.trace(&[target, b"(", &elements.join(&b' '), b")"].concat());
            }
            (AssignValue::Scalar(_), Some(Rhs::Scalar(value))) => {
                self.trace(&[target, &traced_value(value, self.vars.charset())].concat());
            }
            (AssignValue::Scalar(_), _) => {}
        }
    }

    /// Shows the assignment to `name` in front of a command. As in bash that is the value the
    /// variable has now.
    #[cold]
    pub(crate) fn trace_temporary(&mut self, chunk: &Chunk, assignment: &Assignment, name: &str) {
        let value = self.vars.get(name).and_then(|var| var.scalar());
        let value = traced_value(value.unwrap_or_default(), self.vars.charset());
        let written = chunk.word(assignment.name).as_bytes();
        self.trace(&[written, b"=", &value].concat());
    }

    /// Shows the head of `command`, if that is a `for`, a `select` or a `case`.
    pub(crate) fn trace_head(&mut self, chunk: &Chunk, command: &Command) {
        let blank: &[u8] = match command.kind {
            CommandKind::For(_) | CommandKind::Select(_) => b"",
            CommandKind::Case(_) => b" ",
            _ => return,
        };
        let head = crate::shown::head(command, &chunk.heredocs, &chunk.source);
        self.trace(head.strip_suffix(blank).unwrap_or(&head));
    }

    /// Shows the expression `text` of a `(( ))` or a `for (( ))`.
    #[cold]
    pub(crate) fn trace_arith(&mut self, text: &[u8]) {
        self.trace(&[b"(( ", text, b" ))"].concat());
    }

    /// Shows `words`, a test of `[[ ]]`, after `sign`.
    #[cold]
    pub(crate) fn trace_test(&mut self, sign: &[u8], words: &[&[u8]]) {
        let words = words.iter().map(|word| match word {
            [] => b"''",
            word => *word,
        });
        let words: Vec<&[u8]> = words.collect();
        self.trace(&[b"[[ ", sign, &words.join(&b' '), b" ]]"].concat());
    }
}

/// What `assignment` has before its value: `name=`, `name+=` or `name[subscript]=`.
fn target<'a>(chunk: &'a Chunk, assignment: &Assignment) -> &'a [u8] {
    let written = assignment.span.bytes(&chunk.source);
    let named = match &assignment.subscript {
        Some(subscript) => (subscript.span.end - assignment.span.start) as usize,
        None => 0,
    };
    let equals = written[named..].iter().position(|&byte| byte == b'=');
    &written[..equals.map_or(written.len(), |equals| named + equals + 1)]
}

/// The assignment of `items` as the builtins that declare variables have it shown.
fn array_text(assign: &Assign, items: &[(Option<Bytes>, Bytes)]) -> Bytes {
    let items = items.iter().map(|(key, value)| {
        let value = escape::quote_literal(value);
        match key {
            Some(key) => [b"[", escape::quote_literal(key).as_slice(), b"]=", &value].concat(),
            None => value,
        }
    });
    let items: Vec<Bytes> = items.collect();
    let operator: &[u8] = if assign.append { b"+=(" } else { b"=(" };
    [assign.name.as_bytes(), operator, &items.join(&b' '), b")"].concat()
}

/// `value` as the value of an assignment, where an empty one needs no quotes.
fn traced_value(value: &[u8], charset: Charset) -> Bytes {
    if value.is_empty() {
        Bytes::new()
    } else {
        escape::quote_traced(value, charset)
    }
}
