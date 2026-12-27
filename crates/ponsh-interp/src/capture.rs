//! What the shell can do itself where a subshell would otherwise do it.
//!
//! `$(echo ...)` and `$(printf ...)` only write. When expanding their words changes
//! nothing in the shell either, running them here gives what a subshell would have given,
//! without the fork. The same test tells whether the redirections of a program can be done
//! in the shell and undone, so that the program can be started without a copy of the shell.

use ponsh_syntax::ast::{
    Arg, CommandKind, ListItem, Param, ParamOp, Redirect, RedirectFd, RedirectTarget,
    SimpleCommand, Subscript, TestKind, Word, WordPart, WordPartKind,
};

use crate::builtins;
use crate::shell::{Chunk, Exec, Shell};
use crate::util::Bytes;

/// Parameters whose value in a subshell is not the one they have in the shell.
const SUBSHELL_PARAMS: [&str; 5] = [
    "BASHPID",
    "BASH_COMMAND",
    "BASH_SUBSHELL",
    "RANDOM",
    "SRANDOM",
];

/// What makes literal text expand to something that need not start the way it does: a
/// tilde, a brace, or a pattern, including the `+(`, `@(` and `!(` of extended ones.
const EXPANDING: &[u8] = b"~{*?[+@!";

impl Shell {
    /// What `list` writes, if it is one `echo` or `printf` that can run in the shell
    /// itself with nothing but its output to show for it. `None` if it needs a subshell.
    pub(crate) fn capture_builtin(
        &mut self,
        chunk: &Chunk,
        list: &[ListItem],
    ) -> Exec<Option<Bytes>> {
        let Some(simple) = lone_simple(list) else {
            return Ok(None);
        };
        let source: &str = &chunk.source;
        let Some(Arg::Word(first)) = simple.args.first() else {
            return Ok(None);
        };
        let name = first.span.text(source);
        let writes_only = match name {
            "echo" => true,
            // With -v it assigns. An option can only come first.
            "printf" => simple.args.get(1).is_some_and(|format| match format {
                Arg::Word(format) => starts_as_operand(source, format),
                Arg::Assignment(_) => false,
            }),
            _ => false,
        };
        let [part] = first.parts.as_slice() else {
            return Ok(None);
        };
        let purity = Purity {
            shell: self,
            source,
        };
        if !writes_only
            || !matches!(part.kind, WordPartKind::Literal)
            || !self.runs_builtin(name)
            || !simple.args.iter().all(|arg| purity.arg(arg))
        {
            return Ok(None);
        }
        let mut args = Vec::with_capacity(simple.args.len());
        // The substitutions among the words are those of a subshell.
        self.subshell_depth += 1;
        let expanded = simple.args.iter().try_for_each(|arg| match arg {
            Arg::Word(word) => self.expand_word_into(chunk, word, &mut args),
            Arg::Assignment(_) => Ok(()),
        });
        self.subshell_depth -= 1;
        expanded?;
        let Some(builtin) = builtins::find(name.as_bytes()) else {
            return Ok(None);
        };
        debug_assert!(
            name != "printf" || args.get(1).is_some_and(|format| !format.starts_with(b"-")),
            "the format of printf was taken for an operand: {args:?}"
        );
        let outer = self.captured.replace(Some(Bytes::new()));
        let result = builtin(self, &args);
        let output = self.captured.replace(outer).unwrap_or_default();
        let status = result?;
        self.status = status;
        Ok(Some(output))
    }

    /// Whether the word `name` runs the builtin of that name, and nothing shows or follows
    /// what the shell does around a command.
    fn runs_builtin(&self, name: &str) -> bool {
        let aliased = self.shopts.expand_aliases && self.aliases.contains_key(name);
        !aliased
            && !self.functions.contains_key(name.as_bytes())
            && !self.disabled_builtins.contains(name.as_bytes())
            && !self.options.xtrace
            && !self.options.nounset
            && !self.shopts.failglob
            && !self.debug_armed
    }
}

/// The command of `list`, if it is one simple command and nothing else: no pipe, no
/// redirection, no assignment before it.
fn lone_simple(list: &[ListItem]) -> Option<&SimpleCommand> {
    let [item] = list else {
        return None;
    };
    let pipeline = &item.list.first;
    let command = &pipeline.first;
    let lone = !item.background
        && item.list.rest.is_empty()
        && pipeline.rest.is_empty()
        && !pipeline.negated
        && pipeline.timed.is_none()
        && command.redirects.is_empty();
    match &command.kind {
        CommandKind::Simple(simple) if lone && simple.assignments.is_empty() => Some(simple),
        _ => None,
    }
}

/// Whether `word`, which follows `printf`, is sure to expand to words of which the first
/// starts with something else than `-`, and so is no option. That is known when the word
/// starts with text that stands for itself.
fn starts_as_operand(source: &str, word: &Word) -> bool {
    let Some(first) = word.parts.first() else {
        return false;
    };
    let text = first.span.text(source).as_bytes();
    let stands = |text: &[u8]| text.first().is_some_and(|&byte| byte != b'-');
    match &first.kind {
        WordPartKind::Literal => stands(text) && !EXPANDING.contains(&text[0]),
        WordPartKind::SingleQuoted => stands(&text[1..]),
        WordPartKind::DoubleQuoted(parts) => parts.first().is_some_and(|inner| {
            matches!(inner.kind, WordPartKind::Literal)
                && stands(inner.span.text(source).as_bytes())
        }),
        _ => false,
    }
}

/// Tells whether expanding something leaves the shell as it was and gives what a subshell
/// would get.
#[derive(Clone, Copy)]
struct Purity<'a> {
    shell: &'a Shell,
    source: &'a str,
}

impl Shell {
    /// Whether performing `redirects` leaves the shell as it was, but for the descriptors,
    /// and does what a subshell would do.
    pub(crate) fn redirects_are_pure(&self, chunk: &Chunk, redirects: &[Redirect]) -> bool {
        let purity = Purity {
            shell: self,
            source: &chunk.source,
        };
        redirects.iter().all(|redirect| {
            // With a name before it, the redirection assigns a descriptor to a variable.
            let numbered = !matches!(redirect.fd, Some(RedirectFd::Variable(_)));
            let target = match &redirect.target {
                RedirectTarget::Word(word) => purity.word(word),
                RedirectTarget::HereDoc(index) => chunk
                    .heredocs
                    .get(*index)
                    .is_some_and(|document| document.quoted || purity.word(&document.body)),
            };
            numbered && target
        })
    }
}

impl Purity<'_> {
    fn arg(self, arg: &Arg) -> bool {
        match arg {
            Arg::Word(word) => self.word(word),
            // To echo and printf, this is a word like any other, and it is not expanded.
            Arg::Assignment(_) => false,
        }
    }

    fn word(self, word: &Word) -> bool {
        word.parts.iter().all(|part| self.part(part))
    }

    fn part(self, part: &WordPart) -> bool {
        match &part.kind {
            WordPartKind::Literal
            | WordPartKind::Escaped
            | WordPartKind::SingleQuoted
            | WordPartKind::AnsiC
            // These run in subshells of their own.
            | WordPartKind::CommandSubst(_)
            | WordPartKind::Backquote => true,
            WordPartKind::DoubleQuoted(parts) | WordPartKind::Locale(parts) => {
                parts.iter().all(|part| self.part(part))
            }
            WordPartKind::Param(param) => self.param(param),
            // Arithmetic can assign, a process substitution leaves a pipe behind, and a bad
            // substitution ends the subshell.
            WordPartKind::Arith(_)
            | WordPartKind::ProcessSubst(..)
            | WordPartKind::BadSubstitution => false,
        }
    }

    fn param(self, param: &Param) -> bool {
        let name = param.name.text(self.source);
        // A reference may stand for any of the parameters that are left out here.
        let reference = self.shell.vars.get(name).is_some_and(|var| var.nameref);
        if param.indirect || reference || SUBSHELL_PARAMS.contains(&name) {
            return false;
        }
        let plain_subscript = match &param.subscript {
            None | Some(Subscript::At | Subscript::Star) => true,
            // Any other index is arithmetic, which can assign.
            Some(Subscript::Index(index)) => {
                let text = index.span.text(self.source);
                !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
            }
        };
        let pure_op = match &param.op {
            None | Some(ParamOp::Length) => true,
            Some(ParamOp::Test { kind, word, .. }) => {
                matches!(kind, TestKind::Default | TestKind::Alternative) && self.word(word)
            }
            Some(ParamOp::Trim { pattern, .. }) => self.word(pattern),
            Some(ParamOp::Replace {
                pattern,
                replacement,
                ..
            }) => {
                self.word(pattern)
                    && replacement
                        .as_ref()
                        .is_none_or(|replacement| self.word(replacement))
            }
            Some(ParamOp::Case { pattern, .. }) => {
                pattern.as_ref().is_none_or(|pattern| self.word(pattern))
            }
            // The offsets are arithmetic; a transformation can run a prompt's commands.
            Some(
                ParamOp::Substring { .. } | ParamOp::Transform(_) | ParamOp::PrefixNames { .. },
            ) => false,
        };
        plain_subscript && pure_op
    }
}
