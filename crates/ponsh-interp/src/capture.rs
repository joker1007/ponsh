//! What the shell can do itself where a subshell would otherwise do it.
//!
//! `$(echo ...)` and `$(printf ...)` only write. When expanding their words changes
//! nothing in the shell either, running them here gives what a subshell would have given,
//! without the fork. The same test tells whether the redirections of a program can be done
//! in the shell and undone, so that the program can be started without a copy of the shell.

use std::rc::Rc;

use ponsh_syntax::ast::{
    Arg, Command, CommandKind, ListItem, Param, ParamOp, Redirect, RedirectFd, RedirectTarget,
    SimpleCommand, Subscript, TestKind, Word, WordPart, WordPartKind,
};

use ponsh_sys::{Fd, Strings};

use crate::builtins;
use crate::exec::read_to_end;
use crate::jobs::Launch;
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
        let source: &[u8] = &chunk.source;
        let Some(Arg::Word(first)) = simple.args.first() else {
            return Ok(None);
        };
        let name = chunk.word(first.span);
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
            chunk,
            substitutions: Substitutions::Pure,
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
        !self.is_aliased(name)
            && !self.functions.contains_key(name.as_bytes())
            && !self.disabled_builtins.contains(name.as_bytes())
            && self.is_unwatched()
    }

    fn is_aliased(&self, name: &str) -> bool {
        self.shopts.expand_aliases && self.aliases.contains_key(name.as_bytes())
    }

    /// Whether nothing shows or follows what the shell does around a command, or ends it
    /// for what a word expands to.
    fn is_unwatched(&self) -> bool {
        !self.options.xtrace && !self.options.nounset && !self.shopts.failglob && !self.debug_armed
    }

    /// Whether `name` is nothing that the shell runs itself.
    fn is_program_name(&self, name: &[u8]) -> bool {
        !self.functions.contains_key(name)
            && !builtins::is_declaration(name)
            && builtins::enabled(self, name).is_none()
    }

    /// The program that `command` runs, if it is a simple command that runs one, and
    /// finding that out here leaves the shell as it was: the words and the redirections
    /// expand to what they would in a subshell, and change nothing.
    fn program_of(&mut self, chunk: &Chunk, command: &Command) -> Exec<Option<Program>> {
        let CommandKind::Simple(simple) = &command.kind else {
            return Ok(None);
        };
        let Some(Arg::Word(first)) = simple.args.first() else {
            return Ok(None);
        };
        let [part] = first.parts.as_slice() else {
            return Ok(None);
        };
        // A substitution among the words would run here and not in the subshell: before
        // the program has its descriptors, and with its status left in the shell.
        let purity = Purity {
            shell: self,
            chunk,
            substitutions: Substitutions::Impure,
        };
        let name = chunk.word(first.span);
        if !simple.assignments.is_empty()
            || !matches!(part.kind, WordPartKind::Literal)
            || self.is_aliased(name)
            || !self.is_program_name(name.as_bytes())
            || !self.is_unwatched()
            // A subshell closes the pipes to the coprocesses, which a program must not get.
            || !self.coprocesses.is_empty()
            || !simple.args.iter().all(|arg| purity.arg(arg))
            || !purity.redirects(&command.redirects)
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
        let Some(name) = args.first() else {
            return Ok(None);
        };
        // The name may have been a pattern or the like, and be another now.
        if !self.is_program_name(name) {
            return Ok(None);
        }
        // Where the program is, a subshell would have found out for itself alone.
        let known = name.contains(&b'/') || self.command_paths.contains_key(name);
        let path = self.find_command(name);
        if !known {
            self.command_paths.remove(name);
        }
        Ok(path.map(|path| Program {
            path,
            args,
            environment: self.environment(),
        }))
    }

    /// Starts the program that `command` runs as the next process of `launch`, without a
    /// copy of the shell, if that can be done: see [`Started`]. Each pair of `streams` is a
    /// descriptor and the one that the program has it as; the redirections of the command
    /// come after them.
    pub(crate) fn spawn_command(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        launch: &mut Launch,
        streams: &[(Fd, Fd)],
    ) -> Exec<Started> {
        let Some(program) = self.program_of(chunk, command)? else {
            return Ok(Started::Nothing);
        };
        // The descriptors are set up here, for the program to start with, and put back.
        let mut saved = Vec::new();
        let diverted = streams
            .iter()
            .all(|&(from, to)| self.divert(&mut saved, from, to));
        let redirected = if diverted {
            self.redirect(chunk, &command.redirects, Some(&mut saved))
        } else {
            Ok(false)
        };
        // A program that does not start is looked into by a copy of the shell, made while
        // the descriptors are set up: nothing is expanded or redirected a second time.
        let started = match redirected {
            Ok(true) => self
                .spawn_in(launch, &program.path, &program.args, &program.environment)
                .map(|_| Started::Program),
            Ok(false) => Ok(Started::Refused),
            Err(flow) => Err(flow),
        };
        self.restore(saved);
        started
    }

    /// What `list` writes, if it is one program that can be started from the shell itself.
    /// `None` if it needs a subshell.
    pub(crate) fn capture_program(
        &mut self,
        chunk: &Chunk,
        list: &[ListItem],
    ) -> Exec<Option<Bytes>> {
        let [item] = list else {
            return Ok(None);
        };
        let pipeline = &item.list.first;
        let lone = !item.background
            && item.list.rest.is_empty()
            && pipeline.rest.is_empty()
            && !pipeline.negated
            && pipeline.timed.is_none();
        if !lone {
            return Ok(None);
        }
        let Ok((read, write)) = ponsh_sys::pipe() else {
            return Ok(None);
        };
        // The program stays in the group of the shell, as a subshell would.
        let mut launch = Launch::shared();
        let streams = [(write, ponsh_sys::STDOUT)];
        let started = self.spawn_command(chunk, &pipeline.first, &mut launch, &streams);
        ponsh_sys::close(write);
        let output = match started {
            Ok(Started::Program) => {
                let output = read_to_end(read);
                let statuses = self.wait_launch(launch, String::new);
                statuses.map(|statuses| {
                    self.status = statuses.last().copied().unwrap_or(0);
                    Some(output)
                })
            }
            Ok(Started::Refused) => {
                self.status = 1;
                Ok(Some(Bytes::new()))
            }
            Ok(Started::Nothing) => Ok(None),
            Err(flow) => Err(flow),
        };
        ponsh_sys::close(read);
        output
    }
}

/// A program to start: where it is, and what it is started with.
struct Program {
    path: Bytes,
    args: Vec<Bytes>,
    environment: Rc<Strings>,
}

/// What became of starting the program of a command without a copy of the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Started {
    /// The program runs.
    Program,
    /// A redirection of the command failed, which has been reported: there is nothing to
    /// run, and the command has failed.
    Refused,
    /// Nothing was done or said: the command needs a copy of the shell to run in.
    Nothing,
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
fn starts_as_operand(source: &[u8], word: &Word) -> bool {
    let Some(first) = word.parts.first() else {
        return false;
    };
    let text = first.span.bytes(source);
    let stands = |text: &[u8]| text.first().is_some_and(|&byte| byte != b'-');
    match &first.kind {
        WordPartKind::Literal => stands(text) && !EXPANDING.contains(&text[0]),
        WordPartKind::SingleQuoted => stands(&text[1..]),
        WordPartKind::DoubleQuoted(parts) => parts.first().is_some_and(|inner| {
            matches!(inner.kind, WordPartKind::Literal) && stands(inner.span.bytes(source))
        }),
        _ => false,
    }
}

/// Tells whether expanding something leaves the shell as it was and gives what a subshell
/// would get.
#[derive(Clone, Copy)]
struct Purity<'a> {
    shell: &'a Shell,
    chunk: &'a Chunk,
    /// Whether a command substitution among the words counts as leaving the shell as it
    /// was. It does where the words are expanded once and in the place of the subshell;
    /// not where its commands would run a second time, or with other descriptors.
    substitutions: Substitutions,
}

/// What a command substitution among words that are looked at is taken for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Substitutions {
    /// It changes nothing: it runs in a subshell of its own.
    Pure,
    /// It is something that only a subshell may do.
    Impure,
}

impl Shell {
    /// Whether performing `redirects` leaves the shell as it was, but for the descriptors,
    /// and does what a subshell would do.
    pub(crate) fn redirects_are_pure(&self, chunk: &Chunk, redirects: &[Redirect]) -> bool {
        // A substitution in one of them runs once, and where the command is.
        let purity = Purity {
            shell: self,
            chunk,
            substitutions: Substitutions::Pure,
        };
        purity.redirects(redirects)
    }
}

impl Purity<'_> {
    fn redirects(self, redirects: &[Redirect]) -> bool {
        let (purity, chunk) = (self, self.chunk);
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
            | WordPartKind::AnsiC => true,
            // These run in subshells of their own.
            WordPartKind::CommandSubst(_) | WordPartKind::Backquote => {
                self.substitutions == Substitutions::Pure
            }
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
        let name = self.chunk.word(param.name);
        // A reference may stand for any of the parameters that are left out here.
        let reference = self.shell.vars.get(name).is_some_and(|var| var.nameref);
        if param.indirect || reference || SUBSHELL_PARAMS.contains(&name) {
            return false;
        }
        let plain_subscript = match &param.subscript {
            None | Some(Subscript::At | Subscript::Star) => true,
            // Any other index is arithmetic, which can assign.
            Some(Subscript::Index(index)) => {
                let text = self.chunk.word(index.span);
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
