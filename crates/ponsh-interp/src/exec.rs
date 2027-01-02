//! Running commands: lists, pipelines, compound commands, simple commands and functions.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ponsh_expand::arith::{self, ArithError};
use ponsh_pattern::{Charset, Pattern};
use ponsh_syntax::ast::{
    AndOr, AndOrList, Arg, ArrayElement, AssignValue, Assignment, CaseTerminator, Command,
    CommandKind, Coproc, ForCommand, ListItem, Pipe, Pipeline, ProcessDirection, Redirect,
    RedirectFd, RedirectOp, RedirectTarget, SimpleCommand, TimeFormat, Word, WordPart,
    WordPartKind,
};
use ponsh_syntax::{Aliases, Lines, ParseError, ParseOptions, ReservedWords, Script, Span};
use ponsh_sys::{Disposition, Fd, Fork, Strings, Who};

use crate::builtins;
use crate::capture::Started;
use crate::child_trap::ChildEnds;
use crate::jobs::{Ground, Launch, Process};
use crate::redirect::FIRST_PRIVATE_FD;
use crate::script_input::ScriptInput;
use crate::shell::{
    Chunk, Commands, Exec, Flow, Function, Interrupted, Position, Shell, TrapStatus,
};
use crate::targets::{Assigned, Referent, is_seen_as_element, is_seen_to_unset};
use crate::util::{Bytes, c_string, describe, int_bytes, lossy, parse_int};
use crate::vars::{Hidden, Temporary, Value};

/// How deep function calls may nest. The interpreter recurses for each call, so this bounds
/// its stack use.
const MAX_CALL_DEPTH: usize = 5000;

/// How much here-document text is written straight into a pipe. A pipe holds at least this
/// much, so the write cannot block.
const PIPE_CAPACITY: usize = 4096;

/// The assignment of an array as the one word that a program gets of it, as in bash: the
/// elements between parentheses, with a blank between them.
fn array_as_word(chunk: &Chunk, assignment: &Assignment, elements: &[ArrayElement]) -> Word {
    let literal = |start: u32, end: u32| WordPart {
        span: Span { start, end },
        kind: WordPartKind::Literal,
    };
    let Span { start, end } = assignment.span;
    let text = assignment.span.bytes(&chunk.source);
    let open = text.iter().take_while(|&&byte| byte != b'(').count();
    let open = u32::try_from(open).map_or(end, |open| start + open + 1);
    let blank = chunk.source.iter().position(|&byte| byte == b' ');
    let blank = blank.and_then(|blank| u32::try_from(blank).ok());
    let mut parts = vec![literal(start, open)];
    for (index, element) in elements.iter().enumerate() {
        let first = element_start(element);
        if index > 0 {
            // Any blank of the source will do. One without a space has a tab here.
            let blank = blank.unwrap_or(first - 1);
            parts.push(literal(blank, blank + 1));
        }
        push_element(element, &mut parts);
    }
    parts.push(literal(end - 1, end));
    Word {
        span: assignment.span,
        parts,
    }
}

/// Where `element` starts in the source, with the bracket before its key.
fn element_start(element: &ArrayElement) -> u32 {
    let key = element.key.as_ref();
    key.map_or(element.value.span.start, |key| key.span.start - 1)
}

/// Adds the parts of `element` to `parts` as those of an ordinary word: the brackets around its
/// key are text.
fn push_element(element: &ArrayElement, parts: &mut Vec<WordPart>) {
    let literal = |start: u32, end: u32| WordPart {
        span: Span { start, end },
        kind: WordPartKind::Literal,
    };
    let value = &element.value;
    if let Some(key) = &element.key {
        parts.push(literal(element_start(element), key.span.start));
        parts.extend(key.parts.iter().cloned());
        parts.push(literal(key.span.end, value.span.start));
    }
    parts.extend(value.parts.iter().cloned());
}

/// How the words of a list are read if the first one has no subscript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListKind {
    /// As arguments: each makes as many elements as it expands to.
    Words,
    /// As the keys and the values of an associative array in turn. As in bash, each stays one
    /// string, and a subscript or a process substitution in it is text.
    Pairs,
}

impl ListKind {
    /// The kind of a list that follows `args`, the words so far of a declaration builtin. As in
    /// bash, only the options say what the variable is: a list for one that is an associative array
    /// already is split.
    fn declared_by(args: &[Bytes]) -> Self {
        let makes_pairs = |arg: &Bytes| arg.starts_with(b"-") && arg.contains(&b'A');
        if args.iter().any(makes_pairs) {
            Self::Pairs
        } else {
            Self::Words
        }
    }
}

/// An assignment with its value expanded.
#[derive(Debug)]
pub(crate) struct Assign<'a> {
    pub(crate) name: &'a str,
    pub(crate) subscript: Option<Bytes>,
    pub(crate) append: bool,
    pub(crate) value: Rhs,
}

/// The expanded right-hand side of an assignment.
#[derive(Debug)]
pub(crate) enum Rhs {
    Scalar(Bytes),
    /// The elements of an array literal, each with its key if it was written `[key]=value`.
    Array(Vec<(Option<Bytes>, Bytes)>),
}

/// Puts in `text` what `$_` is after a command whose last argument is the assignment `assign`:
/// that of an array leaves only the name.
fn assignment_text(assign: &Assign, text: &mut Bytes) {
    text.clear();
    text.extend_from_slice(assign.name.as_bytes());
    if let Rhs::Scalar(value) = &assign.value {
        if let Some(subscript) = &assign.subscript {
            text.push(b'[');
            text.extend_from_slice(subscript);
            text.push(b']');
        }
        text.extend_from_slice(if assign.append { b"+=" } else { b"=" });
        text.extend_from_slice(value);
    }
}

/// Whether an `ERR` trap was set when a command started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrTrap {
    Set,
    Unset,
}

/// Where a list is in what the shell runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// At the end of the argument of `-c`, where nothing comes after it.
    End,
    /// At the end of a subshell, which a program there stands for as far as `SHLVL` goes.
    EndOfSubshell,
    /// The same, but only for a program without redirections.
    PlainEndOfSubshell,
    Amid,
}

impl Place {
    /// What is left of it for a command with `before` in front of it: as in bash, nothing stands
    /// for the shell right after a `&`.
    fn after(self, before: Option<&ListItem>) -> Self {
        if before.is_some_and(|item| item.background) {
            Self::Amid
        } else {
            self
        }
    }
}

/// Where a process that is made for one command gets its standard input from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    /// The command in front of it in a pipeline, or the shell a coprocess belongs to.
    Pipe,
    /// The shell that made it.
    Inherited,
}

/// What a text of commands is to the shell, which says how far an error in one of its lines
/// reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extent {
    /// A script or a line that was typed: the next line runs.
    TopLevel,
    /// The text of a trap or the like: the next line of it runs, and after it what the
    /// trap is a part of. In a subshell the error ends the subshell.
    Nested,
    /// The text of `eval` or `.`, which is as `Nested`; see [`Shell::refuse`] for the
    /// difference.
    Builtin,
    /// The text of a substitution, which was shown under `set -v` when the line was read.
    Substitution,
}

/// A text that is read one line of commands after the other, each with the aliases there are when
/// its turn has come.
struct Reader {
    source: Rc<[u8]>,
    /// How many lines come before its first one, for `LINENO`.
    lines_before: i64,
    /// Where the next line starts, unless aliases are replaced.
    offset: usize,
    /// What is left of the source, since there are aliases.
    expanding: Option<Lines>,
}

impl Reader {
    fn new(source: Rc<[u8]>, lines_before: i64) -> Self {
        Reader {
            source,
            lines_before,
            offset: 0,
            expanding: None,
        }
    }

    fn is_at_end(&self) -> bool {
        self.expanding
            .as_ref()
            .map_or(self.offset >= self.source.len(), Lines::is_at_end)
    }

    /// Reads the next line with the options and the aliases of `shell`.
    fn next_line(&mut self, shell: &Shell) -> Result<(Chunk, Script), ParseError> {
        let options = shell.parse_options();
        let aliases = shell.aliases_to_replace();
        if aliases.is_none()
            && let Some(lines) = self.expanding.take_if(|lines| !lines.is_within_value())
        {
            self.offset = lines.offset();
        }
        if self.expanding.is_none() && aliases.is_none() {
            let (mut script, next) = ponsh_syntax::parse_line(&self.source, self.offset, options)?;
            self.offset = next;
            let chunk = Chunk::new(
                Rc::clone(&self.source),
                &mut script,
                self.lines_before,
                shell.vars.charset(),
            );
            return Ok((chunk, script));
        }
        let lines = self
            .expanding
            .get_or_insert_with(|| Lines::new(&self.source, self.offset));
        // The rest of a value is left where the aliases have gone.
        let expanded = lines.read(options, aliases.unwrap_or(Aliases::NONE))?;
        Ok(Chunk::expanded(
            expanded,
            &self.source,
            self.lines_before,
            shell.vars.charset(),
        ))
    }

    /// How far the lines reach that have been read. One that has an alias whose value is not
    /// read to its end counts as a whole.
    fn lines_read(&self) -> usize {
        match &self.expanding {
            Some(lines) if lines.is_within_value() => line_end(&self.source, lines.offset()),
            Some(lines) => lines.offset(),
            None => self.offset,
        }
    }
}

/// Where the line of `source` ends that `offset` is in, with its line break.
fn line_end(source: &[u8], offset: usize) -> usize {
    let rest = source.get(offset..).unwrap_or_default();
    memchr::memchr(b'\n', rest).map_or(source.len(), |length| offset + length + 1)
}

impl Shell {
    pub(crate) fn parse_options(&self) -> ParseOptions {
        let mut options = ParseOptions::default();
        options.extglob = self.shopts.extglob;
        options.posix = self.is_posix();
        options
    }

    /// Whether there are aliases to replace in what is read now.
    #[inline]
    pub(crate) fn replaces_aliases(&self) -> bool {
        self.shopts.expand_aliases && !self.aliases.is_empty()
    }

    /// The aliases to replace in what is read now, if there are any.
    fn aliases_to_replace(&self) -> Option<Aliases<'_>> {
        if !self.replaces_aliases() {
            return None;
        }
        Some(Aliases::new(
            &self.aliases,
            self.reserved_words_to_replace(),
        ))
    }

    /// Whether an alias can take the place of a reserved word now.
    pub(crate) fn reserved_words_to_replace(&self) -> ReservedWords {
        if self.is_posix() {
            ReservedWords::Kept
        } else {
            ReservedWords::Replaceable
        }
    }

    /// Whether `source` is all of a command, so that no further line could complete it.
    pub(crate) fn is_whole(&self, source: &[u8]) -> bool {
        let options = self.parse_options();
        let error = match self.aliases_to_replace() {
            Some(aliases) => ponsh_syntax::parse_expanding(source, options, aliases).err(),
            None => ponsh_syntax::parse_with(source, options).err(),
        };
        !error.is_some_and(|error| error.is_incomplete())
    }

    /// Parses all of `source`. Reports a syntax error and returns `None` if there is one.
    pub(crate) fn parse(&mut self, source: &[u8]) -> Option<(Chunk, Script)> {
        let options = self.parse_options();
        let charset = self.vars.charset();
        let parsed = match self.aliases_to_replace() {
            Some(aliases) => ponsh_syntax::parse_expanding(source, options, aliases)
                .map(|expanded| Chunk::expanded(expanded, &Rc::from(source), 0, charset)),
            None => ponsh_syntax::parse_with(source, options).map(|mut script| {
                let chunk = Chunk::new(Rc::from(source), &mut script, 0, charset);
                (chunk, script)
            }),
        };
        match parsed {
            Ok(parsed) => Some(parsed),
            Err(error) => {
                self.report(format_args!("syntax error: {error}"));
                self.status = 2;
                None
            }
        }
    }

    /// Runs `source` the way a script is read: one line of commands is parsed and run before
    /// the next is looked at, so a command can change how what follows it is read.
    ///
    /// How far an error reaches that abandons a command line is a matter of `extent`.
    pub(crate) fn run_lines(&mut self, source: &[u8], extent: Extent) -> Exec {
        self.interruptible(|shell| shell.run_any_lines(source, extent, 0))
            .map(|_| ())
    }

    /// Does what [`Shell::run_lines`] does, and returns whether there was anything to run.
    /// Before the first line of `source` there are `lines_before` for `LINENO`.
    pub(crate) fn run_any_lines(
        &mut self,
        source: &[u8],
        extent: Extent,
        lines_before: i64,
    ) -> Exec<bool> {
        let source: Rc<[u8]> = Rc::from(source);
        let refusals_passed = self.refusals_pass;
        if extent == Extent::Builtin {
            self.refusals_pass = self.no_errexit > 0;
        }
        let nested = matches!(extent, Extent::Nested | Extent::Builtin);
        let position = Position::new(Rc::clone(&source), lines_before);
        let saved = self.position.replace(position);
        let mut reader = Reader::new(Rc::clone(&source), lines_before);
        let mut shown = 0;
        let mut any = false;
        let mut result = Ok(());
        while !reader.is_at_end() {
            match reader.next_line(self) {
                Ok((chunk, script)) => {
                    if extent != Extent::Substitution {
                        self.show_input(&source, &mut shown, reader.lines_read());
                    }
                    any |= !script.items.is_empty();
                    if self.options.noexec {
                        continue;
                    }
                    if let Some(position) = &mut self.position {
                        position.enter(&chunk);
                    }
                    let ran = match extent {
                        Extent::TopLevel if self.command_string && reader.is_at_end() => {
                            self.run_last_line(&chunk, &script.items)
                        }
                        Extent::Substitution if reader.is_at_end() => {
                            self.run_list_to(&chunk, &script.items, Place::PlainEndOfSubshell)
                        }
                        _ => self.run_list(&chunk, &script.items),
                    };
                    match ran {
                        Ok(()) => {}
                        Err(Flow::Abort | Flow::AbortAll) if extent == Extent::TopLevel => {}
                        // The rest is still searched for errors, but the caller stops.
                        Err(Flow::Abort) if self.options.noexec => result = Err(Flow::Abort),
                        // An error ends a subshell, and otherwise the line of the text.
                        Err(Flow::Abort) if nested && !self.subshell => {}
                        Err(flow) => {
                            result = Err(flow);
                            break;
                        }
                    }
                }
                Err(error) => {
                    if extent != Extent::Substitution {
                        // The line with the error was read too.
                        let read = usize::try_from(error.span().start).unwrap_or(source.len());
                        self.show_input(&source, &mut shown, line_end(&source, read));
                    }
                    self.report(format_args!("syntax error: {error}"));
                    self.status = 2;
                    any = true;
                    break;
                }
            }
        }
        self.position = saved;
        // A subshell that ends in the text runs its trap for EXIT as a part of that, as in bash.
        let ends = matches!(
            result,
            Err(Flow::Abort | Flow::AbortAll | Flow::Exit | Flow::Refused)
        );
        if !(self.subshell && ends) {
            self.refusals_pass = refusals_passed;
        }
        result.map(|()| any)
    }

    /// Runs `items`, the last line of the argument of `-c`. As in bash, a program at its very end
    /// takes the place of a shell that has nothing left to do: a signal for the process is then
    /// one for the program.
    fn run_last_line(&mut self, chunk: &Chunk, items: &[ListItem]) -> Exec {
        let Some((last, before)) = items.split_last() else {
            return Ok(());
        };
        self.run_list(chunk, before)?;
        // As in bash, it does not do so at the end of an `&&` or `||` with something before it on
        // the line.
        let place = if before.is_empty() || last.list.rest.is_empty() {
            Place::End
        } else {
            Place::Amid
        };
        self.run_item_at(chunk, last, place.after(before.last()))
    }

    /// Runs `items`, with the last of which the shell is at `place`.
    fn run_list_to(&mut self, chunk: &Chunk, items: &[ListItem], place: Place) -> Exec {
        let Some((last, before)) = items.split_last() else {
            return Ok(());
        };
        self.run_list(chunk, before)?;
        self.run_item_at(chunk, last, place.after(before.last()))
    }

    fn run_item_at(&mut self, chunk: &Chunk, item: &ListItem, place: Place) -> Exec {
        if item.background {
            return self.run_list(chunk, std::slice::from_ref(item));
        }
        self.run_and_or_at(chunk, &item.list, place)?;
        if self.traps_armed {
            self.run_pending_traps()?;
        }
        Ok(())
    }

    /// Says how `pipeline`, the last that runs at `place`, is started if it is a program.
    #[cold]
    fn prepare_last(&mut self, pipeline: &Pipeline, place: Place) {
        let level = if place == Place::EndOfSubshell && self.enclosure != Enclosure::Pipeline {
            ProgramLevel::OfShell
        } else {
            self.level_at_plain_end(&pipeline.first)
        };
        match place {
            Place::Amid => {}
            Place::End => {
                if self.gives_way_to(pipeline) {
                    self.next_spawn = Spawn::Replace(level);
                }
            }
            // The shell may wait for the program here, which bash puts in its place.
            Place::EndOfSubshell | Place::PlainEndOfSubshell => {
                if is_plain(pipeline) && self.traps.values().all(Vec::is_empty) {
                    self.next_spawn = match self.next_spawn {
                        Spawn::Fork(_) => Spawn::Fork(level),
                        Spawn::Replace(_) => Spawn::Replace(level),
                    };
                }
            }
        }
    }

    /// The level of `command`, a program at the end of a command substitution or the like. As in
    /// bash, it is below the shell if it has redirections, and in a process of a pipeline.
    pub(crate) fn level_at_plain_end(&self, command: &Command) -> ProgramLevel {
        if command.redirects.is_empty() && self.enclosure != Enclosure::Pipeline {
            ProgramLevel::OfShell
        } else {
            ProgramLevel::Below
        }
    }

    /// Whether `pipeline`, with which the argument of `-c` ends, is a program for which the shell
    /// has to do nothing any more.
    fn gives_way_to(&self, pipeline: &Pipeline) -> bool {
        let alone = if self.options.monitor {
            // The program would not see to the jobs.
            self.jobs.iter().all(|job| job.alive().is_empty())
        } else {
            pipeline.first.redirects.is_empty()
        };
        alone
            && !self.interactive
            && !self.subshell
            && is_plain(pipeline)
            && self.traps.values().all(Vec::is_empty)
    }

    /// Writes the lines of `source` up to `read` to standard error under `set -v`, but for those
    /// up to `shown`, which came before.
    pub(crate) fn show_input(&self, source: &[u8], shown: &mut usize, read: usize) {
        let lines = source.get(*shown..read).unwrap_or_default();
        *shown = read.max(*shown);
        if !self.options.verbose || lines.is_empty() {
            return;
        }
        let end: &[u8] = if lines.ends_with(b"\n") { b"" } else { b"\n" };
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &[lines, end].concat());
    }

    /// Runs `source` as part of what the shell is doing, as for a trap.
    pub(crate) fn run_text(&mut self, source: &[u8]) -> Exec {
        self.nested(|shell| shell.run_lines(source, Extent::Nested))
    }

    /// Runs `source` as the work of a builtin, for `eval` and `.`. Its commands see the
    /// status of the command before the builtin; without any commands the status is 0. Its
    /// lines are numbered from that of the builtin.
    pub(crate) fn run_as_builtin(&mut self, source: &[u8]) -> Exec {
        let lines_before = self.line_number() - 1;
        if !self.nested(|shell| shell.run_any_lines(source, Extent::Builtin, lines_before))? {
            self.status = 0;
        }
        Ok(())
    }

    /// Runs `source` as a script and returns the exit status.
    ///
    /// Call [`Shell::finish`] afterwards to run the `EXIT` trap.
    pub fn run(&mut self, source: &[u8]) -> i32 {
        // Whatever stopped the script, its status is the shell's.
        let _ = self.run_lines(source, Extent::TopLevel);
        self.status
    }

    /// Runs the script that comes from the standard input and returns the exit status. If it was
    /// given by a name that stands for that, `path` is this name.
    ///
    /// Its commands can read from there too: they get what follows the line they are on, and the
    /// script goes on behind what they have read.
    ///
    /// Call [`Shell::finish`] afterwards to run the `EXIT` trap.
    pub fn run_input(&mut self, path: Option<Vec<u8>>) -> i32 {
        self.script = path;
        // As in bash the commands do not have to expect an input that does not wait. Whether there
        // is one at all shows when it is read.
        let _ = ponsh_sys::make_waiting(ponsh_sys::STDIN);
        // Whatever stopped the script, its status is the shell's.
        let _ = self.run_input_lines();
        self.status
    }

    fn run_input_lines(&mut self) -> Exec {
        let mut input = ScriptInput::new();
        self.position = Some(Position::new(Rc::default(), 0));
        let result = loop {
            let (chunk, script) = match input.next_line(self) {
                Ok(Some(Ok(line))) => line,
                Ok(Some(Err(error))) => {
                    self.report(format_args!("syntax error: {error}"));
                    self.status = 2;
                    break Ok(());
                }
                Ok(None) => break Ok(()),
                Err(flow) => break Err(flow),
            };
            if self.options.noexec {
                continue;
            }
            match &mut self.position {
                // Its lines are counted on from the last command.
                Some(position) if position.is_in_text_of(&chunk) => position.enter(&chunk),
                position => {
                    let start = Position::new(Rc::clone(&chunk.source), chunk.lines_before);
                    position.insert(start).enter(&chunk);
                }
            }
            // A signal may have come while the line did.
            let ran = self
                .run_pending_traps()
                .and_then(|()| self.run_list(&chunk, &script.items));
            match ran {
                Ok(()) | Err(Flow::Abort | Flow::AbortAll) => {}
                Err(flow) => break Err(flow),
            }
        };
        self.position = None;
        result
    }

    /// Runs `source`, the contents of the script `path`, and returns the exit status.
    pub fn run_file(&mut self, path: Vec<u8>, source: &[u8]) -> i32 {
        self.script = Some(path);
        self.run(source)
    }

    /// Runs `source` as the argument of `-c` and returns the exit status.
    ///
    /// bash reports some errors with another status when the commands come from `-c` than
    /// when they come from a file; this is the entry point that does the same.
    pub fn run_command_string(&mut self, source: &[u8]) -> i32 {
        self.command_string = true;
        self.command_text = Some(source.to_vec());
        // One that came with the environment is about another shell.
        self.vars.remove("BASH_EXECUTION_STRING");
        self.run(source)
    }

    /// Runs the `EXIT` trap, if one is set, and returns the status the shell exits with.
    ///
    /// Does not return if a signal has come that ends the shell and was held off for the trap:
    /// the shell dies of it then.
    pub fn finish(&mut self) -> i32 {
        // Whoever started the shell may read on there.
        self.peeking.settle_script();
        let signal = self.release_ending_signals();
        // The trap writes to where the shell does, and not into a substitution it comes in.
        self.leave_captures();
        if !std::mem::replace(&mut self.exit_trap_ran, true)
            && !self.options.noexec
            && let Some(command) = self.traps.get("EXIT").cloned()
        {
            let status = self.status;
            self.trap_status = TrapStatus::Ending(status);
            // Only in a subshell `set -x` shows its commands as nested ones.
            let result = if self.subshell {
                self.run_text(&command)
            } else {
                self.run_lines(&command, Extent::Nested)
            };
            if !matches!(result, Err(Flow::Exit | Flow::Refused)) {
                self.status = status;
            }
        }
        if let Some(signal) = signal {
            ponsh_sys::die_of(signal);
        }
        self.status & 0xff
    }

    /// Catches the signals that would end the shell, if there is an `EXIT` trap to run before
    /// that, and lets them go if there is none any more. One that has a trap of its own or is
    /// ignored does not end the shell.
    ///
    /// An interactive shell is left alone: it catches or ignores some of these for itself, and
    /// waits for keys where no command runs.
    pub(crate) fn arm_ending_signals(&mut self) {
        let trap = self.traps.get("EXIT");
        let wanted = !self.interactive
            && !self.exit_trap_ran
            && trap.is_some_and(|command| !command.is_empty());
        for signal in ponsh_sys::ENDING_SIGNALS {
            let free =
                ponsh_sys::signal_name(signal).is_some_and(|name| !self.traps.contains_key(name));
            if wanted && free {
                if matches!(
                    ponsh_sys::disposition(signal),
                    Some(Disposition::Default | Disposition::Held)
                ) {
                    let _ = ponsh_sys::catch_ending(signal);
                }
            } else if ponsh_sys::is_ending(signal) {
                let came = ponsh_sys::release_ending(signal);
                if free && came {
                    ponsh_sys::die_of(signal);
                } else if free {
                    self.reset_signal(signal);
                }
            }
        }
        self.ending_armed = wanted;
        self.traps_armed |= wanted;
    }

    /// Lets the signals go that [`Shell::arm_ending_signals`] caught. Returns one that has
    /// come.
    pub(crate) fn release_ending_signals(&mut self) -> Option<i32> {
        if !std::mem::take(&mut self.ending_armed) {
            return None;
        }
        let mut found = None;
        for signal in ponsh_sys::ENDING_SIGNALS {
            if ponsh_sys::is_ending(signal) {
                self.reset_signal(signal);
                if ponsh_sys::release_ending(signal) {
                    ponsh_sys::forget_pending(signal);
                    found = found.or(Some(signal));
                }
            }
        }
        found
    }

    /// Whether a signal has come that ends the shell once the `EXIT` trap has run.
    pub(crate) fn is_told_to_end(&self) -> bool {
        self.ending_armed && ponsh_sys::ending_signal().is_some()
    }

    /// Runs the `EXIT` trap and ends the shell if a signal has come that does that. As in bash
    /// the trap runs right here, with the functions and redirections there are.
    pub(crate) fn end_if_told(&mut self) {
        if self.is_told_to_end() {
            let status = self.finish();
            ponsh_sys::exit(status);
        }
    }

    /// Ends the shell or the command line that runs if `error`, of a wait, is about a signal that
    /// does so.
    pub(crate) fn end_if_given_up(&mut self, error: &io::Error) -> Exec {
        if error.kind() == io::ErrorKind::Interrupted {
            self.run_pending_traps()?;
        }
        Ok(())
    }

    /// Runs `command`, that of the trap `name`, in front of or after `interrupted`, which
    /// `BASH_COMMAND` is meanwhile. An `exit` in it gives the status `found`. The status and
    /// `PIPESTATUS` are afterwards what they were before.
    fn run_trap_command(
        &mut self,
        name: &'static str,
        command: &[u8],
        interrupted: Interrupted,
        found: TrapStatus,
    ) -> Exec {
        let status = self.status;
        let pipestatus = self.pipestatus.clone();
        let lines_before = self.line_number() - 1;
        let outer = self.trap_command.replace(interrupted);
        self.running_traps.push(name);
        let around = std::mem::replace(&mut self.trap_status, found);
        let result =
            self.nested(|shell| shell.run_any_lines(command, Extent::Nested, lines_before));
        self.trap_status = around;
        let result = result.map(|_| ());
        self.running_traps.pop();
        self.trap_command = outer;
        self.pipestatus = pipestatus;
        if result.is_ok() {
            self.status = status;
        }
        result
    }

    /// Runs the trap of the condition `name`, if one is set and it is not running, for
    /// `interrupted`.
    pub(crate) fn run_trap(&mut self, name: &'static str, interrupted: Interrupted) -> Exec {
        if self.running_traps.contains(&name) {
            return Ok(());
        }
        match self.traps.get(name).cloned() {
            Some(command) => {
                // As in bash, `exit` in the trap `DEBUG` gives the status of that trap.
                let found = if name == "DEBUG" {
                    TrapStatus::None
                } else {
                    TrapStatus::Passing(self.status)
                };
                self.run_trap_command(name, &command, interrupted, found)
            }
            None => Ok(()),
        }
    }

    /// Runs the `RETURN` trap after a function or a sourced file that ended with `result`.
    /// The trap sees the status of the command before the `return`, not that of `return`.
    /// Without a `return`, what ran ends at `start`, as far as its lines go.
    pub(crate) fn run_return_trap<T>(&mut self, result: Exec<T>, start: Option<u32>) -> Exec<T> {
        let Some(command) = self.traps.get("RETURN").cloned() else {
            return result;
        };
        // As in bash, a function that the trap `DEBUG` calls does not run this one.
        if self
            .running_traps
            .iter()
            .any(|name| matches!(*name, "RETURN" | "DEBUG"))
        {
            return result;
        }
        let interrupted = self.interrupted(None);
        let status = self.status;
        match result {
            Ok(_) => {
                if let (Some(start), Some(position)) = (start, &mut self.position) {
                    position.offset = start;
                }
            }
            Err(Flow::Return) => self.status = self.status_before_return,
            Err(_) => return result,
        }
        let found = TrapStatus::Passing(self.status);
        self.run_trap_command("RETURN", &command, interrupted, found)?;
        self.status = status;
        result
    }

    /// Runs the traps of the signals that have arrived.
    pub(crate) fn run_pending_traps(&mut self) -> Exec {
        self.end_if_told();
        for signal in ponsh_sys::take_pending_signals() {
            if signal == ponsh_sys::SIGCHLD && self.traps.contains_key("CHLD") {
                // The signal only says that there may be something to collect.
                self.collect_ended();
                self.run_child_trap()?;
                continue;
            }
            let command = ponsh_sys::signal_name(signal).and_then(|name| self.traps.get(name));
            let Some(command) = command.cloned() else {
                // The interrupt key ends the command line an interactive shell is running.
                if signal == ponsh_sys::SIGINT && self.interactive {
                    self.status = 128 + signal;
                    return Err(Flow::Interrupt);
                }
                continue;
            };
            self.run_signal_trap(&command)?;
        }
        self.run_child_trap()
    }

    /// Runs `command`, that of the trap of a signal. The status and `PIPESTATUS` are afterwards
    /// what they were before.
    pub(crate) fn run_signal_trap(&mut self, command: &[u8]) -> Exec {
        let status = self.status;
        let pipestatus = self.pipestatus.clone();
        let around = std::mem::replace(&mut self.trap_status, TrapStatus::Passing(status));
        let outer = self.trap_command.clone();
        self.trap_command = Some(self.interrupted(None));
        let result = self.run_text(command);
        self.trap_command = outer;
        self.trap_status = around;
        self.pipestatus = pipestatus;
        result?;
        self.status = status;
        Ok(())
    }

    fn pipe(&mut self) -> Exec<(Fd, Fd)> {
        match ponsh_sys::pipe() {
            Ok(ends) => Ok(ends),
            Err(error) => self.fail(format_args!("pipe: {}", describe(&error))),
        }
    }

    /// Makes this process, a fresh copy of the shell, a subshell.
    pub(crate) fn enter_subshell(&mut self) {
        self.subshell = true;
        self.subshell_depth += 1;
        self.trap_status = TrapStatus::None;
        self.exit_trap_ran = false;
        if self.parent_traps.is_none() {
            self.parent_traps = Some(self.traps.clone());
        }
        // A subshell has no part in the coprocesses of the shell it came from: with their
        // pipes open here too, they would never see the end of their input.
        for coprocess in std::mem::take(&mut self.coprocesses) {
            coprocess
                .fds
                .into_iter()
                .flatten()
                .for_each(ponsh_sys::close);
        }
        // The jobs can still be listed and signalled, though no longer waited for.
        self.finished.clear();
        self.unreaped = 0;
        self.ahead.clear();
        self.unwatched.clear();
        self.child_ends = ChildEnds::default();
        // Traps are not inherited, except that ignored signals stay ignored, and those for
        // what commands do where an option asks for it.
        let (errtrace, functrace) = (self.options.errtrace, self.options.functrace);
        let caught: Vec<String> = self
            .traps
            .iter()
            .filter(|(name, command)| match name.as_str() {
                "ERR" => !errtrace,
                "DEBUG" | "RETURN" => !functrace,
                _ => !command.is_empty(),
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in caught {
            self.traps.remove(&name);
            if let Some(signal) = ponsh_sys::signal_number(&name) {
                match signal {
                    ponsh_sys::SIGINT | ponsh_sys::SIGQUIT if self.ignores_keys => {}
                    // Only the shell itself pays no heed to this.
                    ponsh_sys::SIGQUIT => {
                        let _ = ponsh_sys::set_disposition(signal, Disposition::Default);
                    }
                    _ => self.reset_signal(signal),
                }
                // One that came before was for the shell, whose trap runs for it.
                ponsh_sys::forget_pending(signal);
            }
        }
        self.traps_armed = false;
        self.debug_armed = self.traps.contains_key("DEBUG");
        self.debug_ran = false;
    }

    /// Ends a subshell with the status of what it ran.
    pub(crate) fn leave_subshell(&mut self, _result: Exec) -> ! {
        let status = self.finish();
        ponsh_sys::exit(status)
    }

    /// Runs the commands of `list` in order.
    pub(crate) fn run_list(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec {
        for item in list {
            if item.background {
                self.run_background(chunk, &item.list)?;
            } else {
                self.run_and_or(chunk, &item.list)?;
            }
            if self.traps_armed {
                self.run_pending_traps()?;
            }
        }
        Ok(())
    }

    fn run_background(&mut self, chunk: &Chunk, list: &AndOrList) -> Exec {
        // As in bash, one that is timed runs the trap only in the process that is made for it.
        let announced = self.debug_armed && list.rest.is_empty() && list.first.timed.is_none();
        if announced {
            self.debug_parts(chunk, parts(&list.first))?;
        }
        let mut launch = self.launch(Ground::Back);
        // A background command does not take the input of the script or the terminal away from
        // the shell. One that was given input for the commands around it may read that, and
        // job control stops what reads the terminal.
        let gets_input = launch.is_job() || self.input_given || asks_for_input(list);
        let first = if gets_input {
            ponsh_sys::STDIN
        } else {
            ponsh_sys::STDOUT
        };
        self.peeking.share_open(first);
        match self.fork_in(&mut launch)? {
            Fork::Child => {
                self.enter_subshell();
                self.debug_ran = self.debug_armed
                    && announced
                    && (!list.first.rest.is_empty()
                        || matches!(list.first.first.kind, CommandKind::Simple(_)));
                if !gets_input
                    && let Ok(null) = ponsh_sys::open(c"/dev/null", ponsh_sys::OpenMode::Read)
                    && null != ponsh_sys::STDIN
                {
                    let _ = ponsh_sys::dup2(null, ponsh_sys::STDIN);
                    ponsh_sys::close(null);
                }
                let lone = list.rest.is_empty() && is_plain(&list.first);
                self.enclosure = Enclosure::None;
                if lone {
                    self.next_spawn = Spawn::Replace(ProgramLevel::OfShell);
                }
                // The status of a subshell was judged where it ran.
                let subshell = list.rest.is_empty()
                    && !list.first.negated
                    && list.first.timed.is_none()
                    && list.first.rest.is_empty()
                    && matches!(list.first.first.kind, CommandKind::Subshell(_));
                let result = if lone || subshell {
                    self.run_as_process(chunk, &list.first.first, Input::Inherited)
                } else {
                    self.run_and_or(chunk, list)
                };
                self.leave_subshell(result)
            }
            Fork::Parent(_) => {
                self.add_background(&launch, list_text(chunk, list));
                self.status = 0;
                Ok(())
            }
        }
    }

    /// Runs `run` with `set -e` suspended, as for a command whose status is tested.
    fn tested(&mut self, run: impl FnOnce(&mut Self) -> Exec) -> Exec {
        self.no_errexit += 1;
        let result = run(self);
        self.no_errexit -= 1;
        result
    }

    fn run_and_or(&mut self, chunk: &Chunk, list: &AndOrList) -> Exec {
        self.run_and_or_at(chunk, list, Place::Amid)
    }

    fn run_and_or_at(&mut self, chunk: &Chunk, list: &AndOrList, place: Place) -> Exec {
        self.reap();
        let Some(final_index) = list.rest.len().checked_sub(1) else {
            if place != Place::Amid {
                self.prepare_last(&list.first, place);
            }
            return self.run_pipeline(chunk, &list.first);
        };
        self.tested(|shell| shell.run_pipeline(chunk, &list.first))?;
        for (index, (operator, pipeline)) in list.rest.iter().enumerate() {
            if self.traps_armed {
                self.run_pending_traps()?;
            }
            let wanted = match operator {
                AndOr::And => self.status == 0,
                AndOr::Or => self.status != 0,
            };
            if !wanted {
                continue;
            }
            if index < final_index {
                self.tested(|shell| shell.run_pipeline(chunk, pipeline))?;
            } else {
                if place != Place::Amid {
                    self.prepare_last(pipeline, place);
                }
                self.run_pipeline(chunk, pipeline)?;
            }
        }
        Ok(())
    }

    fn run_pipeline(&mut self, chunk: &Chunk, pipeline: &Pipeline) -> Exec {
        let trap = self.err_trap();
        let started = pipeline.timed.map(|format| {
            let (own, children) = (
                ponsh_sys::cpu_time(Who::Own),
                ponsh_sys::cpu_time(Who::Children),
            );
            (format, Instant::now(), own, children)
        });
        let run = |shell: &mut Self| {
            if pipeline.rest.is_empty() {
                let result = shell.run_command(chunk, &pipeline.first);
                // PIPESTATUS is then the status of this one command.
                shell.pipestatus.clear();
                result
            } else {
                shell.run_pipes(chunk, pipeline)
            }
        };
        let result = if pipeline.negated {
            self.tested(run)
        } else {
            run(self)
        };
        if let Some((format, start, own, children)) = started {
            let real = start.elapsed();
            let (own_now, children_now) = (
                ponsh_sys::cpu_time(Who::Own),
                ponsh_sys::cpu_time(Who::Children),
            );
            let user = (own_now.user + children_now.user).saturating_sub(own.user + children.user);
            let system =
                (own_now.system + children_now.system).saturating_sub(own.system + children.system);
            let report: Bytes = match format {
                TimeFormat::Posix => format!(
                    "real {:.2}\nuser {:.2}\nsys {:.2}\n",
                    real.as_secs_f64(),
                    user.as_secs_f64(),
                    system.as_secs_f64()
                )
                .into_bytes(),
                TimeFormat::Default if self.vars.get("TIMEFORMAT").is_some() => {
                    let format = self.lookup("TIMEFORMAT").unwrap_or_default();
                    time_report(&format, real, user, system)
                }
                TimeFormat::Default => {
                    let line = |label: &str, time: std::time::Duration| {
                        let seconds = time.as_secs_f64() % 60.0;
                        format!("{label}\t{}m{seconds:.3}s\n", time.as_secs() / 60)
                    };
                    format!(
                        "\n{}{}{}",
                        line("real", real),
                        line("user", user),
                        line("sys", system)
                    )
                    .into_bytes()
                }
            };
            let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &report);
        }
        result?;
        if pipeline.negated {
            self.status = i32::from(self.status == 0);
            return Ok(());
        }
        if pipeline.rest.is_empty() && passes_status_on(&pipeline.first.kind) {
            return Ok(());
        }
        self.heed_failure(chunk, trap)
    }

    /// Whether there is an `ERR` trap for the command that starts now.
    fn err_trap(&self) -> ErrTrap {
        if !self.traps.is_empty() && self.traps.contains_key("ERR") {
            ErrTrap::Set
        } else {
            ErrTrap::Unset
        }
    }

    /// Does what a command calls for that has failed, unless its status is tested: runs the
    /// `ERR` trap, and ends the shell under `set -e`. A trap that the command itself has set
    /// is for the commands after it.
    fn heed_failure(&mut self, chunk: &Chunk, trap: ErrTrap) -> Exec {
        if self.status != 0 && self.no_errexit == 0 {
            if trap == ErrTrap::Set {
                self.run_trap("ERR", self.interrupted(Some(chunk)))?;
            }
            if self.options.errexit {
                return Err(Flow::Exit);
            }
        }
        Ok(())
    }

    /// Whether the last command of a pipeline runs in the shell itself: with `lastpipe` and no
    /// job control.
    fn keeps_last_pipe(&self) -> bool {
        self.shopts.lastpipe && !self.options.monitor
    }

    fn run_pipes(&mut self, chunk: &Chunk, pipeline: &Pipeline) -> Exec {
        if self.debug_armed {
            self.debug_pipeline(chunk, pipeline)?;
        }
        let in_shell = self.keeps_last_pipe();
        if in_shell {
            // The last command runs here, at the same time as the others.
            self.peeking.share_open(ponsh_sys::STDERR);
        }
        let mut launch = self.launch(Ground::Fore);
        let mut input: Option<Fd> = None;
        for (index, command) in parts(pipeline).enumerate() {
            if in_shell && index == pipeline.rest.len() {
                let outer = self.ahead.len();
                self.ahead.extend(launch.pids.into_iter().map(Process::new));
                let result = self.run_last_pipe(chunk, command, input);
                let ahead = self.ahead.split_off(outer);
                let mut statuses = self.wait_foreground(ahead);
                statuses.push(self.status);
                self.set_pipe_status(statuses);
                return result;
            }
            let pipe_kind = pipeline.rest.get(index).map(|(kind, _)| *kind);
            let output = match pipe_kind.map(|kind| self.pipe().map(|ends| (kind, ends))) {
                Some(Ok(output)) => Some(output),
                Some(Err(flow)) => {
                    if let Some(input) = input {
                        ponsh_sys::close(input);
                    }
                    self.abandon(launch);
                    return Err(flow);
                }
                None => None,
            };
            // A program is started from here, where that leaves the shell as it was.
            let mut streams = Vec::with_capacity(3);
            streams.extend(input.map(|input| (input, ponsh_sys::STDIN)));
            if let Some((kind, (_, write))) = output {
                streams.push((write, ponsh_sys::STDOUT));
                if kind == Pipe::StdoutAndStderr {
                    streams.push((write, ponsh_sys::STDERR));
                }
            }
            let started = self.spawn_command(chunk, command, &mut launch, &streams);
            let fork = match started {
                Ok(Started::Program) => Ok(None),
                Ok(started) => self.fork_in(&mut launch).map(|fork| Some((fork, started))),
                Err(flow) => Err(flow),
            };
            let fork = match fork {
                Ok(fork) => fork,
                Err(flow) => {
                    // The commands that run already would wait for input that never comes.
                    if let Some(input) = input {
                        ponsh_sys::close(input);
                    }
                    if let Some((_, (read, write))) = output {
                        ponsh_sys::close(read);
                        ponsh_sys::close(write);
                    }
                    self.abandon(launch);
                    return Err(flow);
                }
            };
            match fork {
                // What was wrong with its redirections has been said.
                Some((Fork::Child, Started::Refused)) => ponsh_sys::exit(1),
                Some((Fork::Child, _)) => {
                    let source = if input.is_some() {
                        Input::Pipe
                    } else {
                        Input::Inherited
                    };
                    connect(input, output);
                    self.enter_subshell();
                    // The other commands of the pipeline have the same descriptors, but for
                    // the input and the output. The shell itself only waits.
                    self.peeking.share_open(ponsh_sys::STDERR);
                    let simple = matches!(command.kind, CommandKind::Simple(_));
                    self.debug_ran = self.debug_armed && simple;
                    self.enclosure = Enclosure::Pipeline;
                    if simple {
                        self.next_spawn = Spawn::Replace(ProgramLevel::Below);
                    }
                    let result = self.run_as_process(chunk, command, source);
                    self.leave_subshell(result)
                }
                Some((Fork::Parent(_), _)) | None => {
                    if let Some(input) = input.take() {
                        ponsh_sys::close(input);
                    }
                    if let Some((_, (read, write))) = output {
                        ponsh_sys::close(write);
                        input = Some(read);
                    }
                }
            }
        }
        let statuses = self.wait_launch(launch, || pipeline_text(chunk, pipeline))?;
        self.set_pipe_status(statuses);
        // The status is that of the last one.
        if let Some((_, last)) = pipeline.rest.last() {
            self.locate(last);
        }
        Ok(())
    }

    /// Makes `statuses`, those of the commands of a pipeline, the status of the pipeline.
    fn set_pipe_status(&mut self, statuses: Vec<i32>) {
        let last = statuses.last().copied().unwrap_or(0);
        self.status = if self.options.pipefail {
            let failed = statuses.iter().rev().copied().find(|&status| status != 0);
            failed.unwrap_or(0)
        } else {
            last
        };
        self.pipestatus = statuses;
    }

    /// Runs `command`, the last of a pipeline, in the shell itself, reading from `input`.
    fn run_last_pipe(&mut self, chunk: &Chunk, command: &Command, input: Option<Fd>) -> Exec {
        self.peeking.settle_script();
        let saved = if ponsh_sys::is_open(ponsh_sys::STDIN) {
            match self.own_fds.copy(ponsh_sys::STDIN, SAVED_FDS_FROM) {
                Ok(saved) => Some(saved),
                // Reading from the pipe anyway would lose the standard input for good.
                Err(error) => {
                    input.into_iter().for_each(ponsh_sys::close);
                    self.report(format_args!("{}: {}", ponsh_sys::STDIN, describe(&error)));
                    self.status = 1;
                    return Ok(());
                }
            }
        } else {
            None
        };
        if let Some(input) = input {
            let _ = ponsh_sys::dup2(input, ponsh_sys::STDIN);
            ponsh_sys::close(input);
        }
        let result = self.run_command(chunk, command);
        match saved {
            Some(saved) => {
                let _ = ponsh_sys::dup2(self.own_fds.now(saved), ponsh_sys::STDIN);
                self.own_fds.close(saved);
            }
            // The shell had no standard input before.
            None => ponsh_sys::close(ponsh_sys::STDIN),
        }
        result
    }

    /// Whether the command `args`, which is no function and no builtin, is the name of a
    /// directory to change to, as `shopt -s autocd` has it in a shell someone types at.
    fn is_autocd(&mut self, simple: &SimpleCommand, args: &[Bytes]) -> bool {
        let [name] = args else {
            return false;
        };
        if !self.interactive || !simple.assignments.is_empty() || !self.shopt("autocd") {
            return false;
        }
        // A program of the name comes first.
        let is_directory =
            std::fs::metadata(crate::util::os_str(name)).is_ok_and(|file| file.is_dir());
        is_directory && (name.contains(&b'/') || self.find_command(name).is_none())
    }

    /// `select`: shows the words as a numbered menu, reads a choice and runs the body with
    /// it, again and again until a `break` or the end of the input.
    fn run_select(&mut self, chunk: &Chunk, command: &ForCommand) -> Exec {
        let items = match &command.words {
            Some(words) => self.expand_args(chunk, words)?,
            None => self.positional.clone(),
        };
        let variable = chunk.word(command.variable);
        if items.is_empty() {
            self.status = 0;
            return Ok(());
        }
        let mut shown = false;
        let mut ended = false;
        let mut refused = false;
        self.run_loop(|shell| {
            let line = loop {
                if !shown {
                    let columns = shell.lookup("COLUMNS").and_then(|text| parse_int(&text));
                    let columns = columns.and_then(|columns| usize::try_from(columns).ok());
                    let menu = select_menu(&items, columns.unwrap_or(80));
                    let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &menu);
                    shown = true;
                }
                let prompt = shell
                    .lookup("PS3")
                    .map_or_else(|| b"#? ".to_vec(), Cow::into_owned);
                let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &prompt);
                // The answer is read as that builtin does it, up to the variable it is left in.
                let read = builtins::read::read(shell, &[b"read".to_vec()])?;
                shell.end_if_told();
                let line = shell.lookup("REPLY").map(Cow::into_owned);
                let Some(line) = line.filter(|_| read == 0) else {
                    // Not where the prompt is, but that is what bash does.
                    let _ = ponsh_sys::write_all(ponsh_sys::STDOUT, b"\n");
                    ended = true;
                    return Ok(false);
                };
                if !line.is_empty() {
                    break line;
                }
                // An empty line asks for the menu again.
                shown = false;
            };
            let choice = parse_int(&line).and_then(|number| usize::try_from(number).ok());
            let chosen = choice.and_then(|number| items.get(number.checked_sub(1)?));
            let chosen = chosen.cloned().unwrap_or_default();
            if !shell.assign_or_report(variable, None, chosen)?.is_done() {
                refused = true;
                return Ok(false);
            }
            shell.run_list(chunk, &command.body)?;
            Ok(true)
        })?;
        // As in bash, a refused assignment is no failure that the `ERR` trap hears of.
        if ended || refused {
            self.status = 1;
        }
        Ok(())
    }

    /// `coproc`: starts `coprocess` in the background with a pipe to its input and one from
    /// its output, and names the shell's ends of them in an array.
    fn run_coproc(&mut self, chunk: &Chunk, command: &Command, coprocess: &Coproc) -> Exec {
        let name = coprocess.name.map_or("COPROC", |name| chunk.word(name));
        // It has an input of its own, which nobody shares.
        self.peeking.share_open(ponsh_sys::STDOUT);
        let (to_read, to_write) = self.pipe()?;
        let (from_read, from_write) = match self.pipe() {
            Ok(ends) => ends,
            Err(flow) => {
                ponsh_sys::close(to_read);
                ponsh_sys::close(to_write);
                return Err(flow);
            }
        };
        let all = [to_read, to_write, from_read, from_write];
        let mut launch = self.launch(Ground::Back);
        let fork = self.fork_in(&mut launch).inspect_err(|_| {
            all.into_iter().for_each(ponsh_sys::close);
        })?;
        match fork {
            Fork::Child => {
                let _ = ponsh_sys::dup2(to_read, ponsh_sys::STDIN);
                let _ = ponsh_sys::dup2(from_write, ponsh_sys::STDOUT);
                all.into_iter().for_each(ponsh_sys::close);
                self.enter_subshell();
                if matches!(coprocess.body.kind, CommandKind::Subshell(_)) {
                    // As in bash, it counts twice, though it is one process.
                    self.subshell_depth += 1;
                }
                // As in bash, `exec` is there as in parentheses, and a program is not.
                self.enclosure = Enclosure::Parentheses;
                if matches!(coprocess.body.kind, CommandKind::Simple(_)) {
                    self.next_spawn = Spawn::Fork(ProgramLevel::OfShell);
                }
                let result = self.run_as_process(chunk, &coprocess.body, Input::Pipe);
                self.leave_subshell(result)
            }
            Fork::Parent(pid) => {
                ponsh_sys::close(to_read);
                ponsh_sys::close(from_write);
                // The shell's ends go out of the range scripts use, and no program that
                // the shell starts gets them.
                let away = |fd: Fd| {
                    let moved = ponsh_sys::dup_above(fd, COPROC_FDS_FROM).unwrap_or(fd);
                    if moved != fd {
                        ponsh_sys::close(fd);
                    }
                    moved
                };
                let fds = [away(from_read), away(to_write)];
                // With a reference, it is the variable behind it that goes when the coprocess
                // ends, and not the reference.
                let array = self.list_target(name).map(Cow::into_owned);
                let named = array.as_deref().unwrap_or(name).to_owned();
                self.coprocesses.push(crate::shell::Coprocess {
                    pid,
                    name: named.clone(),
                    fds: fds.map(Some),
                });
                match array {
                    Ok(array) => {
                        self.set_array(&array, fds.map(|fd| fd.to_string().into_bytes()))?;
                        self.set(&format!("{array}_PID"), pid.to_string());
                    }
                    Err(error) => {
                        let _ = self.report_unassigned(&error)?;
                    }
                }
                self.add_background(&launch, command_text(chunk, command));
                self.status = 0;
                Ok(())
            }
        }
    }

    /// Runs one command with its redirections.
    pub(crate) fn run_command(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        // The pipes of the process substitutions in this command are its own to close.
        let process_fds = self.process_fds.len();
        let result = self.run_redirected(chunk, command);
        for fd in self.process_fds.drain(process_fds..) {
            ponsh_sys::close(fd);
        }
        result
    }

    /// Runs `command`, which this process was made for: a part of a pipeline, a coprocess, or
    /// all of a command in the background.
    fn run_as_process(&mut self, chunk: &Chunk, command: &Command, input: Input) -> Exec {
        self.input_given = input == Input::Pipe
            || if matches!(command.kind, CommandKind::Subshell(_)) {
                gives_input(&command.redirects)
            } else {
                self.input_given
            };
        if let CommandKind::Subshell(list) = &command.kind {
            // The process is the subshell: a signal for the one is for the other.
            if self.redirect(chunk, &command.redirects, None)? {
                self.locate(command);
                return self.run_in_subshell(chunk, list);
            }
            // The subshell has not begun, so no `ERR` trap of its own is there to run.
            return Ok(());
        }
        self.run_with_redirects(chunk, command)
    }

    /// Runs `list`, what is in the parentheses of a subshell, in the process made for it.
    fn run_in_subshell(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec {
        self.enclosure = Enclosure::Parentheses;
        let place = match list {
            [only] if only.list.rest.is_empty() => Place::EndOfSubshell,
            _ => Place::PlainEndOfSubshell,
        };
        let result = self.run_list_to(chunk, list, place);
        // As in bash, the `!` of a subshell that is nothing else also turns around an error
        // that gives up the line.
        if result == Err(Flow::Abort)
            && !self.options.errexit
            && self.status != 0
            && let [item] = list
            && item.list.rest.is_empty()
            && item.list.first.negated
        {
            self.status = 0;
        }
        result
    }

    fn run_redirected(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        match &command.kind {
            CommandKind::Simple(simple) => return self.run_simple(chunk, command, simple),
            CommandKind::Subshell(_) => {}
            _ if command.redirects.is_empty() => return self.run_compound(chunk, command),
            _ => {}
        }
        // Without a redirection of its own that gives it input, a subshell does not pass on
        // what the commands around it were given, nor does a command with other redirections.
        let around = std::mem::replace(&mut self.input_given, gives_input(&command.redirects));
        let result = self.run_with_redirects(chunk, command);
        self.input_given = around;
        result
    }

    fn run_with_redirects(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        if let CommandKind::Simple(simple) = &command.kind {
            return self.run_simple(chunk, command, simple);
        }
        if command.redirects.is_empty() {
            return self.run_compound(chunk, command);
        }
        let mut saved = Vec::new();
        let result = match self.redirect(chunk, &command.redirects, Some(&mut saved)) {
            Ok(true) => self.run_compound(chunk, command),
            Ok(false) => {
                self.restore(saved);
                // No command in it has run that could have failed.
                return if passes_status_on(&command.kind) {
                    self.heed_failure(chunk, self.err_trap())
                } else {
                    Ok(())
                };
            }
            Err(flow) => Err(flow),
        };
        self.restore(saved);
        result
    }

    /// Closes the pipe with which `read` looks into others, unless a loop runs that is likely
    /// to read on.
    pub(crate) fn end_peeking(&mut self) {
        if self.loops_running == 0 {
            self.peeking.end(&mut self.own_fds);
        }
    }

    /// Runs a loop: `step` runs the condition and the body of one iteration and returns
    /// `Ok(false)` when the loop is over. A break or continue for this loop is handled here.
    fn run_loop(&mut self, mut step: impl FnMut(&mut Self) -> Exec<bool>) -> Exec {
        self.loop_depth += 1;
        self.loops_running += 1;
        let mut status = 0;
        let result = loop {
            // `continue` leaves the list before it looks for signals.
            let stepped = match step(self) {
                Err(Flow::Continue(0 | 1)) if self.traps_armed => {
                    self.run_pending_traps().map(|()| true)
                }
                stepped => stepped,
            };
            match stepped {
                Ok(true) | Err(Flow::Continue(0 | 1)) => status = self.status,
                Ok(false) => break Ok(()),
                Err(Flow::Break(0 | 1)) => {
                    status = self.status;
                    break Ok(());
                }
                Err(Flow::Break(levels)) => break Err(Flow::Break(levels - 1)),
                Err(Flow::Continue(levels)) => break Err(Flow::Continue(levels - 1)),
                Err(flow) => break Err(flow),
            }
        };
        self.loop_depth -= 1;
        self.loops_running -= 1;
        self.end_peeking();
        if result.is_ok() {
            self.status = status;
        }
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each kind of compound command"
    )]
    fn run_compound(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        match &command.kind {
            CommandKind::Simple(simple) => self.run_simple(chunk, command, simple),
            CommandKind::BraceGroup(list) => self.run_list(chunk, list),
            CommandKind::Subshell(list) => {
                self.locate(command);
                let mut launch = self.launch(Ground::Fore);
                match self.fork_in(&mut launch)? {
                    Fork::Child => {
                        self.enter_subshell();
                        let result = self.run_in_subshell(chunk, list);
                        self.leave_subshell(result)
                    }
                    Fork::Parent(_) => {
                        let text = || command_text(chunk, command);
                        let statuses = self.wait_launch(launch, text)?;
                        self.status = statuses.last().copied().unwrap_or(0);
                        Ok(())
                    }
                }
            }
            CommandKind::If(command) => {
                for branch in &command.branches {
                    self.tested(|shell| shell.run_list(chunk, &branch.condition))?;
                    if self.status == 0 {
                        return self.run_list(chunk, &branch.body);
                    }
                }
                if let Some(body) = &command.else_body {
                    self.run_list(chunk, body)
                } else {
                    self.status = 0;
                    Ok(())
                }
            }
            CommandKind::While(body) | CommandKind::Until(body) => {
                let until = matches!(&command.kind, CommandKind::Until(_));
                let command = body;
                let mut ran = false;
                let result = self.run_loop(|shell| {
                    let tested = shell.tested(|shell| shell.run_list(chunk, &command.condition));
                    let over = (shell.status == 0) == until;
                    // A `continue` in the condition does not go on with a loop that is over.
                    if !(over && matches!(tested, Err(Flow::Continue(0 | 1)))) {
                        tested?;
                    }
                    if over {
                        if !ran {
                            shell.status = 0;
                        }
                        return Ok(false);
                    }
                    ran = true;
                    shell.run_list(chunk, &command.body)?;
                    Ok(true)
                });
                if !ran && result.is_ok() {
                    self.status = 0;
                }
                result
            }
            CommandKind::For(head) => {
                self.locate(command);
                let values = match &head.words {
                    Some(words) => self.expand_args(chunk, words)?,
                    None => self.positional.clone(),
                };
                let variable = chunk.word(head.variable);
                let mut values = values.into_iter();
                let mut refused = false;
                self.run_loop(|shell| {
                    let Some(value) = values.next() else {
                        return Ok(false);
                    };
                    let left = if shell.is_watched() {
                        shell.announce(chunk, command)?
                    } else {
                        None
                    };
                    // A reference goes from one variable to the next.
                    let assigned = if shell.vars.is_reference(variable) {
                        match shell.bind_last(variable, value) {
                            Ok(()) => Assigned::Done,
                            Err(error) => shell.report_unassigned(&error)?,
                        }
                    } else {
                        shell.assign_or_report(variable, None, value)?
                    };
                    if !assigned.is_done() {
                        refused = true;
                        return Ok(false);
                    }
                    if let Some(flow) = left {
                        return Err(flow);
                    }
                    shell.run_list(chunk, &head.body)?;
                    Ok(true)
                })?;
                // As in bash, this is no failure that the `ERR` trap hears of.
                if refused {
                    self.status = 1;
                }
                Ok(())
            }
            CommandKind::ArithFor(head) => {
                // An error in one of the expressions ends the loop, which has failed then.
                self.loop_depth += 1;
                let started = self.eval_loop_part(chunk, command, &head.init);
                self.loop_depth -= 1;
                match started {
                    // The `DEBUG` trap can leave the loop before it starts.
                    Ok(None) | Err(Flow::Break(0 | 1)) => return Ok(()),
                    Err(Flow::Break(levels)) => return Err(Flow::Break(levels - 1)),
                    Err(Flow::Continue(levels)) => return Err(Flow::Continue(levels - 1)),
                    Err(flow) => return Err(flow),
                    Ok(Some(_)) => {}
                }
                let mut first = true;
                let mut failed = false;
                let result = self.run_loop(|shell| {
                    let status = shell.status;
                    if !first
                        && shell
                            .eval_loop_part(chunk, command, &head.update)?
                            .is_none()
                    {
                        failed = true;
                        return Ok(false);
                    }
                    first = false;
                    let wanted = shell.eval_loop_part(chunk, command, &head.condition)?;
                    failed = wanted.is_none();
                    shell.status = status;
                    if wanted.unwrap_or(0) == 0 {
                        return Ok(false);
                    }
                    shell.run_list(chunk, &head.body)?;
                    Ok(true)
                });
                if failed && result.is_ok() {
                    self.status = 1;
                }
                result
            }
            CommandKind::Case(head) => {
                self.locate(command);
                if self.is_watched()
                    && let Some(flow) = self.announce(chunk, command)?
                {
                    return Err(flow);
                }
                let subject = self.expand_unsplit(chunk, &head.subject)?.text;
                let mut options = self.match_options();
                options.ignore_case = self.shopts.nocasematch;
                // The commands see the status from before; without any it is 0.
                let mut status = 0;
                let mut fall_through = false;
                for arm in &head.arms {
                    let mut matched = fall_through;
                    for pattern in &arm.patterns {
                        if matched {
                            break;
                        }
                        let pattern = self.expand_unsplit(chunk, pattern)?.pattern();
                        matched = Pattern::new(&pattern, options).matches(&subject);
                    }
                    if !matched {
                        continue;
                    }
                    self.run_list(chunk, &arm.body)?;
                    status = if arm.body.is_empty() { 0 } else { self.status };
                    match arm.terminator {
                        CaseTerminator::Break => break,
                        CaseTerminator::FallThrough => fall_through = true,
                        CaseTerminator::Continue => fall_through = false,
                    }
                }
                self.status = status;
                Ok(())
            }
            CommandKind::Cond(expression) => {
                self.locate(command);
                let after = if self.is_watched() {
                    self.announce(chunk, command)?
                } else {
                    None
                };
                self.status = self.eval_cond(chunk, expression)?.status();
                after.map_or(Ok(()), Err)
            }
            CommandKind::Arith(expression) => {
                self.locate(command);
                let after = if self.is_watched() {
                    self.announce(chunk, command)?
                } else {
                    None
                };
                let value = if self.options.xtrace {
                    let text = self.expand_quoted(chunk, expression)?;
                    self.trace_arith(&text);
                    self.try_arith(&text)?
                } else {
                    self.try_expand_arith(chunk, expression)?
                };
                self.status = i32::from(value.unwrap_or(0) == 0);
                after.map_or(Ok(()), Err)
            }
            CommandKind::Function(definition) => {
                let name = definition.name.bytes(&chunk.source).to_vec();
                if self.readonly_functions.contains(&name) {
                    self.report(format_args!("{}: readonly function", lossy(&name)));
                    self.status = 1;
                    return Ok(());
                }
                let body = definition.body.span.start;
                let breaks = self
                    .position
                    .as_ref()
                    .map_or(0, |position| position.breaks_before(body));
                let function = Function {
                    breaks,
                    name: name.clone(),
                    chunk: chunk.clone(),
                    body: (*definition.body).clone(),
                    file: self.current_file().to_vec(),
                };
                self.functions.insert(name, Rc::new(function));
                self.status = 0;
                Ok(())
            }
            CommandKind::Select(select) => {
                self.locate(command);
                if self.is_watched()
                    && let Some(flow) = self.announce(chunk, command)?
                {
                    return Err(flow);
                }
                self.run_select(chunk, select)
            }
            CommandKind::Coproc(coprocess) => self.run_coproc(chunk, command, coprocess),
        }
    }

    /// How the value of `assignment` is read if it is a list for a variable that is there.
    fn list_kind(&self, chunk: &Chunk, assignment: &Assignment) -> ListKind {
        match &assignment.value {
            AssignValue::Array(elements)
                if elements.first().is_some_and(|first| first.key.is_none())
                    && self.is_associative(chunk.word(assignment.name)) =>
            {
                ListKind::Pairs
            }
            _ => ListKind::Words,
        }
    }

    /// Expands a word of a list of the kind [`ListKind::Pairs`].
    fn expand_pair_word(&mut self, chunk: &Chunk, element: &ArrayElement) -> Exec<Bytes> {
        let value = &element.value;
        let runs = |part: &WordPart| matches!(part.kind, WordPartKind::ProcessSubst(..));
        if element.key.is_none() && !value.parts.iter().any(runs) {
            return self.expand_string(chunk, value);
        }
        let mut parts = Vec::new();
        push_element(element, &mut parts);
        for part in parts.iter_mut().filter(|part| runs(part)) {
            part.kind = WordPartKind::Literal;
        }
        let span = Span {
            start: element_start(element),
            end: value.span.end,
        };
        self.expand_string(chunk, &Word { span, parts })
    }

    /// Expands the value of `assignment`. A list in it is read as `kind` says.
    pub(crate) fn eval_assignment<'a>(
        &mut self,
        chunk: &'a Chunk,
        assignment: &Assignment,
        kind: ListKind,
    ) -> Exec<Assign<'a>> {
        let subscript = match &assignment.subscript {
            Some(word) => Some(self.expand_string(chunk, word)?),
            None => None,
        };
        let value = match &assignment.value {
            AssignValue::Scalar(word) => Rhs::Scalar(self.expand_assignment(chunk, word)?),
            AssignValue::Array(elements)
                if kind == ListKind::Pairs
                    && elements.first().is_some_and(|first| first.key.is_none()) =>
            {
                let words = elements.iter();
                let words = words.map(|word| Ok((None, self.expand_pair_word(chunk, word)?)));
                Rhs::Array(words.collect::<Exec<_>>()?)
            }
            AssignValue::Array(elements) => {
                let mut items = Vec::with_capacity(elements.len());
                for element in elements {
                    if let Some(key) = &element.key {
                        let key = self.expand_string(chunk, key)?;
                        items.push((Some(key), self.expand_assignment(chunk, &element.value)?));
                    } else {
                        let mut values = Vec::new();
                        self.expand_element_into(chunk, &element.value, &mut values)?;
                        items.extend(values.into_iter().map(|value| (None, value)));
                    }
                }
                Rhs::Array(items)
            }
        };
        Ok(Assign {
            name: chunk.word(assignment.name),
            subscript,
            append: assignment.append,
            value,
        })
    }

    /// Performs an assignment. The errors are those of [`Shell::try_assign`].
    pub(crate) fn apply_assign(&mut self, assign: Assign) -> Result<(), ArithError> {
        match assign.value {
            Rhs::Scalar(value) => self.try_assign(
                assign.name,
                assign.subscript.as_deref(),
                value,
                assign.append,
            ),
            Rhs::Array(items) => self.assign_array(
                assign.name,
                assign.subscript.as_deref(),
                items,
                assign.append,
            ),
        }
    }

    /// Performs the assignments before a command name for the duration of the command, and
    /// returns what to put back afterwards.
    #[inline]
    fn push_temporary(&mut self, chunk: &Chunk, assignments: &[Assignment]) -> Exec<Hidden> {
        if assignments.is_empty() {
            return Ok(Hidden::new());
        }
        self.push_assignments(chunk, assignments)
    }

    /// Kept apart from [`Shell::push_temporary`]: most commands have no assignments.
    #[inline(never)]
    fn push_assignments(&mut self, chunk: &Chunk, assignments: &[Assignment]) -> Exec<Hidden> {
        let mut hidden = Vec::with_capacity(assignments.len());
        for assignment in assignments {
            let assign = match self.eval_assignment(chunk, assignment, ListKind::Words) {
                Ok(assign) => assign,
                Err(flow) => {
                    // The ones before it do not stay.
                    self.pop_temporary(hidden);
                    return Err(flow);
                }
            };
            if let Some(subscript) = &assign.subscript {
                // The command runs without it.
                self.report(format_args!(
                    "`{}[{}]': not a valid identifier",
                    assign.name,
                    lossy(subscript)
                ));
                continue;
            }
            // Through a name reference, it is the variable that this stands for.
            let variable = match self.follow(assign.name) {
                Referent::Variable(name) => Some(name.into_owned()),
                _ => None,
            };
            let leads_nowhere = variable.is_none();
            let name = variable.unwrap_or_else(|| assign.name.to_owned());
            // What the command gets hides the reference, not the global variable over it.
            let leads_nowhere = self.vars.uncover_reference(&name) || leads_nowhere;
            // With two assignments to it, what is hidden is what was there before both.
            let again = hidden.iter().any(|(hidden, _)| *hidden == name);
            self.read_live(&name);
            let outer = self.vars.get(&name).filter(|_| !again).cloned();
            if leads_nowhere {
                // The command gets a variable of the name of the reference: an element cannot be
                // there for a command only.
                self.vars.remove(&name);
            }
            self.suspend_live(&name, assign.append);
            if let Some(computed) = self.computed(&name).filter(|found| found.is_array()) {
                if !computed.can_be_local() {
                    continue;
                }
                // The command gets a variable like any other in its place.
                self.vars.entry(&name);
            }
            if self.options.xtrace && !is_plain_value(assignment) {
                self.trace_assignment(chunk, assignment, Some(&assign.value));
            }
            let applied = self.apply_assign(assign);
            if self.options.xtrace && applied.is_ok() && is_plain_value(assignment) {
                self.trace_temporary(chunk, assignment, &name);
            }
            match applied {
                Ok(()) => {
                    self.vars.mark_temporary(&name);
                }
                // The command runs without it.
                Err(error) => {
                    if error.is_stopped() {
                        // That was reported. As in bash, it ends neither the command nor the shell.
                        self.subscripts.stopped = None;
                    } else {
                        self.report(format_args!("{error}"));
                    }
                    if error.is_refused() {
                        let status = self.status;
                        if let Err(flow) = self.refuse() {
                            self.pop_temporary(hidden);
                            return Err(flow);
                        }
                        self.status = status;
                    }
                    if self.vars.get(&name).is_some_and(|var| var.readonly) {
                        // It is as it was, so there is nothing to put back.
                        continue;
                    }
                }
            }
            if !again {
                hidden.push((name, outer));
            }
        }
        Ok(hidden)
    }

    /// Puts back what `push_temporary` returned.
    pub(crate) fn pop_temporary(&mut self, hidden: Hidden) {
        for (name, var) in hidden.into_iter().rev() {
            match var {
                Some(var) => {
                    let is_reference = var.nameref;
                    *self.vars.entry(&name) = var;
                    self.vars.exports_changed();
                    if is_reference {
                        self.vars.cover_reference(&name);
                    }
                }
                None => {
                    self.vars.remove(&name);
                }
            }
        }
    }

    /// Makes the redirections of a command with `assignments` in front of it, which have
    /// hidden what is in `hidden`. As in bash, what the redirections expand and assign is what
    /// was there before.
    fn redirect_behind(
        &mut self,
        chunk: &Chunk,
        redirects: &[Redirect],
        hidden: &mut Hidden,
        make: impl FnOnce(&mut Self, &Chunk, &[Redirect]) -> Exec<bool>,
    ) -> Exec<bool> {
        if hidden.is_empty() || redirects.is_empty() {
            return make(self, chunk, redirects);
        }
        for (name, var) in hidden.iter_mut().rev() {
            if let Some(var) = var {
                // An assignment takes the mark away.
                var.temporary = Temporary::Untouched;
            }
            self.vars.exchange(name, var);
        }
        let result = make(self, chunk, redirects);
        for (name, var) in hidden.iter_mut() {
            self.vars.exchange(name, var);
            // What a redirection has assigned is also what the command sees.
            if let Some(written) = var
                .as_ref()
                .filter(|var| var.temporary != Temporary::Untouched)
            {
                self.vars.entry(name).value.clone_from(&written.value);
            }
        }
        result
    }

    /// Readies the assignments in front of the builtin `args`, which have hidden what is in
    /// `hidden`. Returns whether what it assigns to their variables is to stay.
    #[inline]
    fn ready_behind(&mut self, hidden: &Hidden, args: &[Bytes]) -> bool {
        if hidden.is_empty() {
            return false;
        }
        if builtins::runs_commands(args) {
            self.vars.mark_for_commands(hidden);
        }
        builtins::writes_through(args)
    }

    /// Has what a builtin assigned to the variables of the assignments in front of it stay
    /// in the variables that these have hidden.
    #[inline(never)]
    fn keep_written(&self, hidden: &mut Hidden) {
        for (name, outer) in hidden {
            match self.vars.get(name) {
                Some(var) => match var.temporary {
                    Temporary::Untouched => {}
                    Temporary::No => {
                        let outer = outer.get_or_insert_default();
                        outer.value.clone_from(&var.value);
                        outer.bare = var.bare;
                    }
                    Temporary::AmongWritten => {
                        let outer = outer.get_or_insert_default();
                        outer.bare = var.bare;
                        let zero = outer.scalar().map(<[u8]>::to_vec);
                        outer.value.clone_from(&var.value);
                        if let Some(value) = &mut outer.value {
                            value.replace_zero(zero);
                        }
                    }
                },
                None => *outer = None,
            }
        }
    }

    /// Ends the assignments in front of the command `name`, whose redirections were made or
    /// not as `redirected` says. In the POSIX mode, those in front of some builtins stay.
    fn end_temporary(&mut self, name: &[u8], redirected: Exec<bool>, hidden: Hidden) {
        let stay = !hidden.is_empty()
            && redirected == Ok(true)
            && builtins::is_special(name)
            && self.is_posix();
        if stay {
            self.vars.mark_as_lasting(&hidden);
            for (name, outer) in &hidden {
                self.resume_live(name, outer.as_ref());
            }
        } else {
            self.pop_temporary(hidden);
        }
    }

    /// Makes `command` the one that `LINENO` and `BASH_COMMAND` are about.
    pub(crate) fn locate(&mut self, command: &Command) {
        if let Some(position) = &mut self.position {
            position.offset = command.span.start;
            position.end = command.span.end;
        }
    }

    /// Whether something follows what the shell does: only then does a compound command, or
    /// a round of a loop, say that it starts.
    fn is_watched(&self) -> bool {
        self.debug_armed || self.options.xtrace
    }

    /// Says that `command`, a compound one, or a round of it starts: runs the `DEBUG` trap, and
    /// shows its head under `set -x`.
    #[cold]
    fn announce(&mut self, chunk: &Chunk, command: &Command) -> Exec<Option<Flow>> {
        self.locate(command);
        let after = if self.debug_armed {
            self.run_debug_trap(self.interrupted(Some(chunk)))?
        } else {
            None
        };
        if self.options.xtrace {
            self.trace_head(chunk, command);
        }
        Ok(after)
    }

    /// Runs the `DEBUG` trap in front of `interrupted`. As in bash, a `break` or `continue` in it
    /// comes only after that command, and is returned.
    #[cold]
    fn run_debug_trap(&mut self, interrupted: Interrupted) -> Exec<Option<Flow>> {
        match self.run_trap("DEBUG", interrupted) {
            Ok(()) => Ok(None),
            Err(flow @ (Flow::Break(_) | Flow::Continue(_))) => Ok(Some(flow)),
            Err(flow) => Err(flow),
        }
    }

    /// Evaluates `part`, one of the three expressions of `command`, a `for (( ))`. One that is
    /// left out is true.
    #[inline]
    fn eval_loop_part(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        part: &Word,
    ) -> Exec<Option<i64>> {
        if self.is_watched() {
            self.locate(command);
            return self.eval_watched_part(chunk, part);
        }
        if part.parts.is_empty() {
            return Ok(Some(1));
        }
        let value = self.try_expand_arith(chunk, part);
        // Only blanks are 0 as an expression too, so they are looked for only then.
        if matches!(value, Ok(Some(0))) && is_blank(chunk, part) {
            return Ok(Some(1));
        }
        value
    }

    /// Evaluates `part`, an expression of a `for (( ))`, behind the `DEBUG` trap.
    #[cold]
    fn eval_watched_part(&mut self, chunk: &Chunk, part: &Word) -> Exec<Option<i64>> {
        let written = loop_part(chunk, part);
        let mut after = None;
        if self.debug_armed {
            let interrupted = match &self.trap_command {
                Some(outer) => outer.clone(),
                None => Interrupted::Text([b"((", written, b"))"].concat()),
            };
            after = self.run_debug_trap(interrupted)?;
        }
        let value = self.eval_shown_part(chunk, part, written)?;
        match after {
            // The loop goes on after an expression anyway.
            None | Some(Flow::Continue(0 | 1)) => Ok(value),
            Some(flow) => Err(flow),
        }
    }

    /// Evaluates `part`, which is written as `written`, and shows it under `set -x`.
    fn eval_shown_part(&mut self, chunk: &Chunk, part: &Word, written: &[u8]) -> Exec<Option<i64>> {
        if self.options.xtrace {
            if is_blank(chunk, part) {
                self.trace_arith(written);
                return Ok(Some(1));
            }
            // The blanks at the start of the source are not shown, those of a value are.
            let blanks = part.span.range().len() - written.len();
            let expanded = self.expand_quoted(chunk, part)?;
            let text = &expanded[blanks..];
            self.trace_arith(text);
            return self.try_arith(text);
        }
        if is_blank(chunk, part) {
            return Ok(Some(1));
        }
        self.try_expand_arith(chunk, part)
    }

    /// Runs the `DEBUG` trap for the commands of `pipeline` that processes are made for, if it
    /// has not run for them.
    #[cold]
    fn debug_pipeline(&mut self, chunk: &Chunk, pipeline: &Pipeline) -> Exec {
        if std::mem::take(&mut self.debug_ran) {
            return Ok(());
        }
        // The last command runs the trap by itself if it runs in this shell.
        let made = pipeline.rest.len() + usize::from(!self.keeps_last_pipe());
        self.debug_parts(chunk, parts(pipeline).take(made))
    }

    /// Runs the `DEBUG` trap for those of `commands`, the parts of a pipeline or a command in
    /// the background, that are simple ones. As in bash it runs in this shell, not in the
    /// processes that are made for them; here it runs before any of these is made.
    #[cold]
    fn debug_parts<'a>(
        &mut self,
        chunk: &Chunk,
        commands: impl Iterator<Item = &'a Command>,
    ) -> Exec {
        for command in commands {
            if !matches!(command.kind, CommandKind::Simple(_)) {
                continue;
            }
            self.locate(command);
            if let Some(flow) = self.run_debug_trap(self.interrupted(Some(chunk)))? {
                return Err(flow);
            }
        }
        Ok(())
    }

    fn run_simple(&mut self, chunk: &Chunk, command: &Command, simple: &SimpleCommand) -> Exec {
        self.locate(command);
        // Only this command may take the place of the process, not one that it runs.
        let spawn = std::mem::take(&mut self.next_spawn);
        let after = if self.debug_armed && !std::mem::take(&mut self.debug_ran) {
            self.run_debug_trap(self.interrupted(Some(chunk)))?
        } else {
            None
        };
        self.substitution_status = None;
        let result = self.run_simple_inner(chunk, command, simple, spawn);
        match after {
            None => result,
            Some(flow) => result.and(Err(flow)),
        }
    }

    /// Adds what `assignment` expands to where the parser took it for the argument of a
    /// declaration builtin, but the name in `args` stands for a function or, after
    /// `enable -n`, for a program.
    fn expand_undeclared(
        &mut self,
        chunk: &Chunk,
        assignment: &Assignment,
        args: &mut Vec<Bytes>,
    ) -> Exec {
        let is_program = self.disabled_builtins.contains(&args[0]);
        let value = match &assignment.value {
            AssignValue::Scalar(value) => value,
            AssignValue::Array(elements) if is_program => {
                let word = array_as_word(chunk, assignment, elements);
                return self.expand_word_into(chunk, &word, args);
            }
            AssignValue::Array(_) => {
                // As in bash, a function gets only the name of an array.
                args.push(assignment.name.bytes(&chunk.source).to_vec());
                return Ok(());
            }
        };
        let target = Span {
            start: assignment.span.start,
            end: value.span.start,
        };
        if !is_program {
            // The value is not split for a function that hides the builtin.
            let mut word = target.bytes(&chunk.source).to_vec();
            word.extend(self.expand_assignment(chunk, value)?);
            args.push(word);
            return Ok(());
        }
        // An ordinary word: what is before the value is plain text of it.
        let target = WordPart {
            span: target,
            kind: WordPartKind::Literal,
        };
        let word = Word {
            span: assignment.span,
            parts: std::iter::once(target)
                .chain(value.parts.iter().cloned())
                .collect(),
        };
        self.expand_word_into(chunk, &word, args)
    }

    fn run_simple_inner(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
        spawn: Spawn,
    ) -> Exec {
        let mut args = Vec::with_capacity(simple.args.len());
        let mut declared = Vec::new();
        let mut elements = Vec::new();
        let unsets = is_seen_to_unset(chunk, &simple.args);
        for arg in &simple.args {
            match arg {
                Arg::Word(word) => {
                    let before = args.len();
                    self.expand_word_into(chunk, word, &mut args)?;
                    if unsets && is_seen_as_element(chunk, word) {
                        elements.extend(before..args.len());
                    }
                }
                Arg::Assignment(assignment)
                    if !self.functions.contains_key(&args[0])
                        && builtins::declares(self, &args[0]) =>
                {
                    let kind = ListKind::declared_by(&args);
                    let assign = self.eval_assignment(chunk, assignment, kind)?;
                    declared.push((args.len(), assign));
                    args.push(chunk.source[assignment.span.range()].to_vec());
                }
                Arg::Assignment(assignment) => {
                    self.expand_undeclared(chunk, assignment, &mut args)?;
                }
            }
        }
        if args.is_empty() {
            let result = self.run_assignments(chunk, command, simple);
            self.last_argument.clear();
            return result;
        }
        let assigned = declared.last().filter(|(index, _)| index + 1 == args.len());
        let assigned = assigned.map(|(_, assign)| {
            let mut text = std::mem::take(&mut self.spare_argument);
            assignment_text(assign, &mut text);
            text
        });
        let seen = Seen { declared, elements };
        let result = self.run_words(chunk, command, simple, &mut args, seen, spawn);
        if result == Err(Flow::Exit) {
            // The `EXIT` trap sees that of the command before.
            return result;
        }
        if let Some(text) = assigned {
            self.spare_argument = std::mem::replace(&mut self.last_argument, text);
        } else if let Some(last) = args.last() {
            self.last_argument.clone_from(last);
        }
        result
    }

    /// Runs the simple command `command`, whose words are expanded to `args`. What they were seen
    /// to be before that is in `seen`. A function takes the words with it, and `$_` is then set
    /// here.
    fn run_words(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
        args: &mut Vec<Bytes>,
        seen: Seen,
        spawn: Spawn,
    ) -> Exec {
        let Seen {
            mut declared,
            elements,
        } = seen;
        // The assignments are the shell's to expand, also for a program: what that changes stays.
        let mut hidden = self.push_temporary(chunk, &simple.assignments)?;
        if self.options.xtrace {
            self.trace_simple(chunk, simple, args, &declared);
        }
        if let Some(function) = self.functions.get(&args[0]).map(Rc::clone) {
            let mut saved = Vec::new();
            let redirected = self.redirect_behind(
                chunk,
                &command.redirects,
                &mut hidden,
                |shell, chunk, all| shell.redirect(chunk, all, Some(&mut saved)),
            );
            let result = match redirected {
                Ok(true) => {
                    let last = args.last().cloned();
                    args.remove(0);
                    let args = std::mem::take(args);
                    let result =
                        self.call_function_behind(std::mem::take(&mut hidden), &function, args);
                    if result != Err(Flow::Exit) {
                        self.last_argument = last.unwrap_or_default();
                    }
                    result
                }
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            self.pop_temporary(hidden);
            return result;
        }
        if let Some(before) = builtins::words_before_declaration(self, args) {
            if before > 0 {
                // Behind `command` or `builtin`, an assignment is a word as any other.
                declared.clear();
            }
            let mut saved = Vec::new();
            let redirected = self.redirect_behind(
                chunk,
                &command.redirects,
                &mut hidden,
                |shell, chunk, all| shell.redirect(chunk, all, Some(&mut saved)),
            );
            let result = match redirected {
                Ok(true) => self.run_declaration(args.split_at(before), declared, &mut hidden),
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            self.end_temporary(&args[0], redirected, hidden);
            return result;
        }
        if let Some(builtin) = builtins::enabled(self, &args[0]) {
            let mut saved = Vec::new();
            let is_exec = builtins::is_exec(args);
            let redirected = self.redirect_behind(
                chunk,
                &command.redirects,
                &mut hidden,
                |shell, chunk, all| {
                    if is_exec {
                        shell.redirect_for_exec(chunk, all, &mut saved)
                    } else {
                        shell.redirect(chunk, all, Some(&mut saved))
                    }
                },
            );
            let writes_through = self.ready_behind(&hidden, args);
            // Those of exec without a command stay in effect, if all of them could be made.
            let stay = is_exec && redirected == Ok(true);
            let result = match redirected {
                Ok(true) => {
                    if !elements.is_empty() {
                        // `command` takes words from the front away.
                        self.expanded_keys = elements.iter().map(|at| args.len() - at).collect();
                    }
                    let result = builtin(self, args).map(|status| self.status = status);
                    if !elements.is_empty() {
                        self.expanded_keys.clear();
                    }
                    result
                }
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            if stay && result == Ok(()) && self.status == 0 {
                self.make_permanent(saved);
            } else {
                self.restore(saved);
            }
            if writes_through {
                self.keep_written(&mut hidden);
            }
            self.end_temporary(&args[0], redirected, hidden);
            return result;
        }
        self.run_external(chunk, command, simple, args, hidden, spawn)
    }

    /// Runs a declaration builtin, whose name comes first in `args`, behind `words`: none, or
    /// `command` and `builtin` with their options.
    fn run_declaration(
        &mut self,
        (words, args): (&[Bytes], &[Bytes]),
        declared: Vec<(usize, Assign)>,
        hidden: &mut Hidden,
    ) -> Exec {
        let around = self.refusals_pass;
        self.refusals_pass |= words.iter().any(|word| word == b"command");
        let status = builtins::declare(self, args, declared, hidden);
        self.refusals_pass = around;
        self.status = status?;
        Ok(())
    }

    /// Runs a command that has no words: its assignments and redirections.
    fn run_assignments(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
    ) -> Exec {
        for assignment in &simple.assignments {
            let array = matches!(assignment.value, AssignValue::Array(_));
            if array && self.options.xtrace {
                self.trace_assignment(chunk, assignment, None);
            }
            let kind = self.list_kind(chunk, assignment);
            let assign = self.eval_assignment(chunk, assignment, kind)?;
            if !array && self.options.xtrace {
                self.trace_assignment(chunk, assignment, Some(&assign.value));
            }
            let subscript = assignment.subscript.as_ref();
            if !array && subscript.is_some_and(|subscript| subscript.parts.is_empty()) {
                let name = chunk.word(assignment.name);
                let error = ArithError::refused(format!("{name}[]: bad array subscript"));
                return self.fail_for(&error);
            }
            if let Err(error) = self.apply_assign(assign) {
                return self.fail_for(&error);
            }
        }
        if !command.redirects.is_empty() {
            let mut saved = Vec::new();
            let redirected = self.redirect(chunk, &command.redirects, Some(&mut saved));
            self.restore(saved);
            if !redirected? {
                return Ok(());
            }
        }
        self.status = self.substitution_status.unwrap_or(0);
        Ok(())
    }

    fn run_external(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
        args: &[Bytes],
        hidden: Hidden,
        spawn: Spawn,
    ) -> Exec {
        if self.is_autocd(simple, args) {
            let command = [b"cd".to_vec(), b"--".to_vec(), args[0].clone()];
            return self.run_argv(&command);
        }
        // The assignments are there while the program is looked for, and in the environment it
        // gets.
        let path = self.find_command(&args[0]);
        let (Spawn::Fork(level) | Spawn::Replace(level)) = spawn;
        let environment = self.environment_at(level);
        self.pop_temporary(hidden);
        let Some(path) = path else {
            let mut saved = Vec::new();
            let redirected = self.redirect(chunk, &command.redirects, Some(&mut saved));
            if redirected == Ok(true) {
                self.report(format_args!("{}: command not found", lossy(&args[0])));
                self.status = 127;
            }
            self.restore(saved);
            return redirected.map(|_| ());
        };
        let mut launch = self.launch(Ground::Fore);
        let text = || command_text(chunk, command);
        if matches!(spawn, Spawn::Fork(_)) && self.can_spawn(chunk, command) {
            let mut saved = Vec::new();
            let redirected = self
                .as_subshell(|shell| shell.redirect(chunk, &command.redirects, Some(&mut saved)));
            let started = match redirected {
                Ok(true) => self.spawn_in(&mut launch, &path, args, &environment),
                Ok(false) => Ok(false),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            if started? {
                let statuses = self.wait_launch(launch, text)?;
                self.status = statuses.last().copied().unwrap_or(0);
            }
            return Ok(());
        }
        let fork = match spawn {
            Spawn::Replace(_) => Fork::Child,
            Spawn::Fork(_) => self.fork_in(&mut launch)?,
        };
        match fork {
            Fork::Child => {
                if self.redirect(chunk, &command.redirects, None) != Ok(true) {
                    ponsh_sys::exit(1);
                }
                let status = self.exec_with(&path, args, &environment);
                ponsh_sys::exit(status)
            }
            Fork::Parent(_) => {
                let statuses = self.wait_launch(launch, text)?;
                self.status = statuses.last().copied().unwrap_or(0);
                Ok(())
            }
        }
    }

    /// Whether `command`, a program, can be started without a copy of the shell to set
    /// things up in: its redirections are then done here and undone again, so nothing they
    /// expand may change the shell or end it.
    fn can_spawn(&self, chunk: &Chunk, command: &Command) -> bool {
        command.redirects.is_empty()
            || (!self.options.nounset
                && !self.shopts.failglob
                && self.redirects_are_pure(chunk, &command.redirects))
    }

    /// Starts the program at `path` as the next process of `launch`, with the descriptors
    /// the shell has now. Returns `false`, with the status set, if it could not be started.
    pub(crate) fn spawn_in(
        &mut self,
        launch: &mut Launch,
        path: &[u8],
        args: &[Bytes],
        environment: &Strings,
    ) -> Exec<bool> {
        self.peeking.settle_script();
        match self.start_program(launch, &c_string(path), &strings(args), environment) {
            Ok(_) => Ok(true),
            Err(failure) => {
                // A copy of the shell finds out what is wrong and says so, or runs the
                // file as a script.
                match self.fork_in(launch)? {
                    Fork::Child => {
                        // The key that stopped the first attempt was meant for this one. A shell
                        // in the same group got it as well, and has stopped for it by now.
                        if launch.is_job()
                            && let Some(signal) = failure.stopped
                        {
                            let _ = ponsh_sys::kill(ponsh_sys::pid(), signal);
                        }
                        let status = self.exec_with(path, args, environment);
                        ponsh_sys::exit(status)
                    }
                    Fork::Parent(_) => Ok(true),
                }
            }
        }
    }

    /// The path of the program `name`: itself if it has a slash, else where `PATH` has it.
    pub(crate) fn find_command(&mut self, name: &[u8]) -> Option<Bytes> {
        if name.contains(&b'/') {
            return Some(name.to_vec());
        }
        let search = if self.standard_path {
            crate::shell::STANDARD_PATH.to_vec()
        } else {
            self.refresh_command_paths();
            if let Some(path) = self.command_paths.get(name) {
                return Some(path.clone());
            }
            self.lookup("PATH")?.into_owned()
        };
        for directory in search.split(|&byte| byte == b':') {
            let mut path = if directory.is_empty() {
                b".".to_vec()
            } else {
                directory.to_vec()
            };
            path.push(b'/');
            path.extend_from_slice(name);
            if crate::test::is_executable_file(&path) {
                if !self.standard_path {
                    self.command_paths.insert(name.to_vec(), path.clone());
                }
                return Some(path);
            }
        }
        None
    }

    /// The environment a program started now gets: the exported variables. It is built
    /// again only after one of them may have changed.
    pub(crate) fn environment(&self) -> Rc<Strings> {
        self.environment_with(None, &self.environment)
    }

    /// The environment that a program started now gets if it counts as being at `level`.
    pub(crate) fn environment_at(&self, level: ProgramLevel) -> Rc<Strings> {
        match level {
            ProgramLevel::Below => self.environment(),
            ProgramLevel::OfShell => match self.level_of_shell() {
                Some(level) => self.environment_with(Some(level), &self.environment_in_place),
                None => self.environment(),
            },
        }
    }

    /// The `SHLVL` for a program that stands for the shell, if it is another than that of any
    /// program. The variable stays as it is: the shell goes on with it if the program does not
    /// start.
    fn level_of_shell(&self) -> Option<i64> {
        let var = self.vars.get("SHLVL");
        if var.is_some_and(|var| var.readonly) {
            return None;
        }
        let value = match var.and_then(|var| var.value.as_ref()) {
            // There is no form for it in the environment.
            Some(Value::Indexed(_) | Value::Assoc(_)) => return None,
            Some(Value::Scalar(value)) => parse_int(value).unwrap_or(0),
            None => 0,
        };
        Some(value.saturating_sub(1).max(0))
    }

    /// The environment with `level` as `SHLVL`, or with the variable if that is `None`. It is the
    /// one in `kept` if that still holds, and is kept there if not.
    fn environment_with(
        &self,
        level: Option<i64>,
        kept: &RefCell<Option<KeptEnvironment>>,
    ) -> Rc<Strings> {
        // The text of an exported function is not watched for changes.
        if !self.exported_functions.is_empty() {
            *kept.borrow_mut() = None;
            return Rc::new(self.build_environment(level));
        }
        let changes = self.vars.export_changes();
        if let Some(kept) = &*kept.borrow()
            // A level that is not exported changes without being counted.
            && (kept.changes, kept.level) == (changes, level)
        {
            debug_assert_eq!(
                sorted(&kept.strings),
                sorted(&self.build_environment(level)),
                "an exported variable changed unseen"
            );
            return Rc::clone(&kept.strings);
        }
        let strings = Rc::new(self.build_environment(level));
        *kept.borrow_mut() = Some(KeptEnvironment {
            changes,
            level,
            strings: Rc::clone(&strings),
        });
        strings
    }

    /// The exported variables and functions. With a `level`, that is `SHLVL`, which as in bash is
    /// there even if the variable is not exported.
    fn build_environment(&self, level: Option<i64>) -> Strings {
        let mut environment = Strings::new();
        for (name, value) in self.vars.for_programs() {
            if level.is_some() && name == "SHLVL" {
                continue;
            }
            // Arrays stay behind: the environment has no form for them.
            if let Value::Scalar(value) = value {
                environment.push(&[name.as_bytes(), b"=", value]);
            }
        }
        if let Some(level) = level {
            environment.push(&[b"SHLVL=", &int_bytes(level)]);
        }
        // Functions go the way bash sends them, so that it and this shell read each
        // other's.
        for name in &self.exported_functions {
            let Some(function) = self.functions.get(name) else {
                continue;
            };
            let chunk = &function.chunk;
            let body = ponsh_syntax::print_command(&function.body, &chunk.heredocs, &chunk.source);
            environment.push(&[b"BASH_FUNC_", name, b"%%=() ", body.trim_ascii_end()]);
        }
        environment
    }

    /// The definition of the function `name` as text that defines it again.
    pub(crate) fn function_text(&self, name: &[u8]) -> Option<Bytes> {
        let function = self.functions.get(name)?;
        Some(crate::shown::function(
            name,
            &function.body,
            &function.chunk.heredocs,
            &function.chunk.source,
        ))
    }

    /// Defines the function `name` that the environment hands over as `definition`, which
    /// is its parameter list and body. Anything else than one function definition is left
    /// alone, so that nothing in the environment gets to run.
    pub(crate) fn import_function(&mut self, name: &[u8], definition: &[u8]) {
        let source = [name, b" ", definition].concat();
        let Some((chunk, script)) = self.parse(&source) else {
            return;
        };
        let [item] = script.items.as_slice() else {
            return;
        };
        let only = &item.list;
        let alone = only.rest.is_empty() && only.first.rest.is_empty();
        let CommandKind::Function(definition) = &only.first.first.kind else {
            return;
        };
        // The function that is defined is the one the environment names.
        if alone && definition.name.bytes(&chunk.source) == name {
            let _ = self.run_text(&source);
            let function = self.functions.get_mut(name).and_then(Rc::get_mut);
            if let Some(function) = function {
                function.file = b"environment".to_vec();
            }
            self.exported_functions.insert(name.to_vec());
        }
    }

    /// Replaces the process with the program at `path`. Returns the exit status to use when
    /// that fails, after reporting why.
    pub(crate) fn exec_program(&mut self, path: &[u8], args: &[Bytes]) -> i32 {
        let level = match self.enclosure {
            Enclosure::Parentheses => ProgramLevel::Below,
            Enclosure::None | Enclosure::Pipeline => ProgramLevel::OfShell,
        };
        let environment = self.environment_at(level);
        self.exec_with(path, args, &environment)
    }

    /// Replaces the process with the program at `path`, which gets `environment`. Returns
    /// only on failure, after a message, with the exit status that stands for it.
    pub(crate) fn exec_with(&mut self, path: &[u8], args: &[Bytes], environment: &Strings) -> i32 {
        self.peeking.settle_script();
        let ignored = self.ignored_by_programs();
        for &signal in ignored {
            let _ = ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Ignore);
        }
        let path_c = c_string(path);
        let mut error = ponsh_sys::exec(&path_c, &strings(args), environment);
        if error.raw_os_error() == Some(8) {
            // ENOEXEC: a script without an interpreter line is run by a shell.
            let mut arguments = Strings::new();
            arguments.push(&[b"sh"]);
            arguments.push(&[path]);
            for arg in args.iter().skip(1) {
                arguments.push(&[arg]);
            }
            error = ponsh_sys::exec(c"/bin/sh", &arguments, environment);
        }
        // The shell may go on, and has to learn how its children end.
        for &signal in ignored {
            let _ = ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Default);
        }
        let (path_text, reason) = (lossy(path), describe(&error));
        if error.kind() != io::ErrorKind::NotFound {
            self.report(format_args!("{path_text}: {reason}"));
            return 126;
        }
        // The file may be there, and what is missing the interpreter that it names.
        let Some(interpreter) = interpreter_of(path) else {
            self.report(format_args!("{path_text}: {reason}"));
            return 127;
        };
        let interpreter = lossy(&interpreter);
        self.report(format_args!(
            "{path_text}: {interpreter}: bad interpreter: {reason}"
        ));
        126
    }

    /// Takes away the traps that a function does not take over from its caller, for
    /// [`Shell::show_traps`] to put back.
    fn hide_traps(&mut self) -> Vec<(&'static str, Bytes)> {
        if self.traps.is_empty() {
            return Vec::new();
        }
        let (errtrace, functrace) = (self.options.errtrace, self.options.functrace);
        let names = [
            ("ERR", errtrace),
            ("DEBUG", functrace),
            ("RETURN", functrace),
        ];
        let hidden = names.into_iter().filter(|(_, stays)| !stays);
        let hidden = hidden
            .filter_map(|(name, _)| Some((name, self.traps.remove(name)?)))
            .collect();
        self.debug_armed = self.traps.contains_key("DEBUG");
        hidden
    }

    /// Puts back the traps that [`Shell::hide_traps`] took away, but for those that were set
    /// anew in the meantime.
    fn show_traps(&mut self, hidden: Vec<(&'static str, Bytes)>) {
        for (name, command) in hidden {
            self.traps.entry(name.to_owned()).or_insert(command);
        }
        self.debug_armed = self.traps.contains_key("DEBUG");
    }

    /// Calls `function` with `args` as its positional parameters.
    pub(crate) fn call_function(&mut self, function: &Rc<Function>, args: Vec<Bytes>) -> Exec {
        self.call_function_behind(Hidden::new(), function, args)
    }

    /// Calls `function` like [`Shell::call_function`], and ends the assignments in front of the
    /// call, which have hidden what is in `hidden`: their variables are those of the function.
    fn call_function_behind(
        &mut self,
        hidden: Hidden,
        function: &Rc<Function>,
        args: Vec<Bytes>,
    ) -> Exec {
        if self.call_stack.len() >= MAX_CALL_DEPTH {
            self.report(format_args!(
                "{}: maximum function nesting level exceeded ({MAX_CALL_DEPTH})",
                lossy(&function.name)
            ));
            self.pop_temporary(hidden);
            self.status = 1;
            return Err(Flow::AbortAll);
        }
        let args = std::mem::replace(&mut self.positional, args);
        let loop_depth = std::mem::replace(&mut self.loop_depth, 0);
        self.call_lines.push(self.line_number());
        let hidden_traps = self.hide_traps();
        let debug = self.debug_armed.then(|| self.interrupted(None));
        let start = function.body.span.start;
        let position = self.position.replace(Position {
            source: Rc::clone(&function.chunk.source),
            written: function.chunk.written.clone(),
            offset: start,
            end: start,
            lines_before: function.chunk.lines_before,
            counted: Cell::new((function.chunk.written_offset(start), function.breaks)),
        });
        self.vars.push_scope(hidden);
        self.local_options.push(None);
        self.call_stack.push(Rc::clone(function));
        // The trap runs for the call and once more in the function.
        let entered = match (debug, self.traps.get("DEBUG").cloned()) {
            (Some(call), Some(trap)) if !self.running_traps.contains(&"DEBUG") => {
                self.run_trap_command("DEBUG", &trap, call, TrapStatus::None)
            }
            _ => Ok(()),
        };
        let mut result = entered.and_then(|()| self.run_command(&function.chunk, &function.body));
        result = self.run_return_trap(result, Some(function.body.span.start));
        self.show_traps(hidden_traps);
        self.call_lines.pop();
        self.call_stack.pop();
        self.vars.pop_scope();
        if let Some(options) = self.local_options.pop().flatten() {
            self.options = options;
        }
        self.position = position;
        self.loop_depth = loop_depth;
        self.positional = args;
        match result {
            Err(Flow::Return) => Ok(()),
            other => other,
        }
    }

    /// Runs `commands` in a subshell and returns what they wrote, without the line breaks at
    /// the end.
    pub(crate) fn command_subst(&mut self, chunk: &Chunk, commands: Commands) -> Exec<Bytes> {
        self.admit_substitution()?;
        self.nested(|shell| {
            let text = match &commands {
                // Of several commands, one can change the aliases for the next.
                Commands::Written {
                    list: [_],
                    text: range,
                } if shell.has_alias(&chunk.source[range.clone()]) => range.clone(),
                _ => return shell.run_substitution(chunk, commands),
            };
            shell.run_with_aliases(chunk, text)
        })
    }

    /// Reads the text of a substitution at `text` with the aliases of now, and runs it.
    #[cold]
    fn run_with_aliases(&mut self, chunk: &Chunk, text: Range<usize>) -> Exec<Bytes> {
        let lines_before = self.lines_before(chunk, text.start);
        let source: Rc<[u8]> = Rc::from(&chunk.source[text.clone()]);
        let mut reader = Reader::new(Rc::clone(&source), lines_before);
        match reader.next_line(self) {
            Ok((read, script)) if reader.is_at_end() => {
                let mut position = Position::new(Rc::clone(&source), lines_before);
                position.enter(&read);
                let outer = self.position.replace(position);
                let output = self.run_substitution(&read, Commands::Read(&script.items));
                self.position = outer;
                output
            }
            // The subshell reads the lines one after the other, and tells what is wrong.
            Ok(_) | Err(_) => self.run_substitution(chunk, Commands::Text(text)),
        }
    }

    /// Whether `text` may have an alias in it that is to be replaced. One word too many does
    /// no harm: the text is only read once more.
    fn has_alias(&self, text: &[u8]) -> bool {
        self.replaces_aliases() && {
            let ends_word = |byte: &u8| b" \t\n;&|()<>'\"`\\".contains(byte);
            let mut words = text.split(ends_word);
            // A word can go on in the next line.
            words.any(|word| self.aliases.get(word).is_some())
                || memchr::memmem::find(text, b"\\\n").is_some()
        }
    }

    /// How many lines come before the one at `offset` of `chunk`.
    fn lines_before(&self, chunk: &Chunk, offset: usize) -> i64 {
        let offset = u32::try_from(offset).unwrap_or(u32::MAX);
        match &self.position {
            Some(position) if Rc::ptr_eq(&position.source, &chunk.source) => position
                .breaks_before(offset)
                .saturating_add(position.lines_before),
            _ => self.line_number() - 1,
        }
    }

    /// Runs the commands of a substitution, in the subshell that was made for them, which ends at
    /// `place`.
    fn run_commands(&mut self, chunk: &Chunk, commands: Commands, place: Place) -> Exec {
        let (list, text) = match commands {
            Commands::Read(list) => return self.run_list_to(chunk, list, place),
            Commands::Text(text) => return self.run_rest(chunk, text),
            Commands::Written { list, text } => (list, text),
        };
        let mut line = text.start;
        for (index, item) in list.iter().enumerate() {
            // Aliases are looked for in every line when its turn has come: the commands before
            // it can have changed them.
            let starts_line = index == 0 || {
                let before = item_end(&list[index - 1])..item_start(item);
                let start = self
                    .replaces_aliases()
                    .then(|| last_line(&chunk.source, before))
                    .flatten();
                line = start.unwrap_or(line);
                start.is_some()
            };
            if starts_line && self.replaces_aliases() {
                let next = list[index..].windows(2).find_map(|pair| {
                    last_line(&chunk.source, item_end(&pair[0])..item_start(&pair[1]))
                });
                if self.has_alias(&chunk.source[line..next.unwrap_or(text.end)]) {
                    return self.run_rest(chunk, line..text.end);
                }
            }
            let is_last = index + 1 == list.len();
            let place = if is_last {
                place.after(list[..index].last())
            } else {
                Place::Amid
            };
            self.run_item_at(chunk, item, place)?;
        }
        Ok(())
    }

    /// Reads and runs the text of a substitution at `text`, line by line.
    fn run_rest(&mut self, chunk: &Chunk, text: Range<usize>) -> Exec {
        let lines_before = self.lines_before(chunk, text.start);
        self.run_any_lines(&chunk.source[text], Extent::Substitution, lines_before)
            .map(|_| ())
    }

    fn run_substitution(&mut self, chunk: &Chunk, commands: Commands) -> Exec<Bytes> {
        let list = match &commands {
            Commands::Written { list, .. } | Commands::Read(list) => *list,
            Commands::Text(_) => &[],
        };
        if let Some(output) = self.read_file_subst(chunk, list)? {
            return Ok(output);
        }
        if let Some(mut output) = self.capture_builtin(chunk, list)? {
            self.substitution_status = Some(self.status);
            finish_substitution(&mut output);
            return Ok(output);
        }
        if let Some(mut output) = self.capture_program(chunk, list)? {
            self.substitution_status = Some(self.status);
            finish_substitution(&mut output);
            return Ok(output);
        }
        if let Some(mut output) = self.capture_function(chunk, list)? {
            self.substitution_status = Some(self.status);
            finish_substitution(&mut output);
            return Ok(output);
        }
        let (read, write) = self.pipe()?;
        let fork = self.fork().inspect_err(|_| {
            ponsh_sys::close(read);
            ponsh_sys::close(write);
        })?;
        match fork {
            Fork::Child => {
                ponsh_sys::close(read);
                let _ = ponsh_sys::dup2(write, ponsh_sys::STDOUT);
                ponsh_sys::close(write);
                self.substitutes_with_jobs = self.background_takes_keys();
                self.enter_subshell();
                if !self.shopts.inherit_errexit {
                    self.options.errexit = false;
                }
                // A lone program takes the place of the subshell, unless a trap waits for it.
                let replaced = !self.traps.contains_key("ERR")
                    && matches!(list, [item] if !item.background
                    && item.list.rest.is_empty()
                    && is_plain(&item.list.first));
                if replaced {
                    self.next_spawn = Spawn::Replace(ProgramLevel::Below);
                }
                let result = self.run_commands(chunk, commands, Place::PlainEndOfSubshell);
                self.leave_subshell(result)
            }
            Fork::Parent(pid) => {
                ponsh_sys::close(write);
                let (mut output, status) = self.collect_output(read, pid);
                self.status = status;
                self.substitution_status = Some(status);
                finish_substitution(&mut output);
                Ok(output)
            }
        }
    }

    /// What the commands of `source` write to standard output, without the line breaks at
    /// its end.
    pub(crate) fn capture(&mut self, source: &[u8]) -> Exec<Bytes> {
        if self.has_alias(source) {
            let text = 0..source.len();
            let chunk = Chunk::new(
                Rc::from(source),
                &mut Script::default(),
                0,
                self.vars.charset(),
            );
            return self.nested(|shell| shell.run_with_aliases(&chunk, text));
        }
        let Some((chunk, script)) = self.parse(source) else {
            return Ok(Bytes::new());
        };
        let list = &script.items;
        let text = 0..source.len();
        self.command_subst(&chunk, Commands::Written { list, text })
    }

    /// The contents of the file for `$(< file)`, if `list` has that form.
    fn read_file_subst(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec<Option<Bytes>> {
        let [item] = list else {
            return Ok(None);
        };
        let pipeline = &item.list.first;
        let lone = !item.background
            && item.list.rest.is_empty()
            && pipeline.rest.is_empty()
            && !pipeline.negated;
        let (CommandKind::Simple(simple), [redirect]) =
            (&pipeline.first.kind, pipeline.first.redirects.as_slice())
        else {
            return Ok(None);
        };
        let (RedirectOp::Input, RedirectTarget::Word(word)) = (redirect.op, &redirect.target)
        else {
            return Ok(None);
        };
        if !lone
            || !simple.args.is_empty()
            || !simple.assignments.is_empty()
            || redirect.fd.is_some()
        {
            return Ok(None);
        }
        let path = self.expand_unsplit(chunk, word)?.text;
        match ponsh_sys::open(&c_string(&path), ponsh_sys::OpenMode::Read) {
            Ok(fd) => {
                let mut output = Bytes::new();
                let read = read_into(fd, &mut output, ponsh_sys::read_or_give_up);
                ponsh_sys::close(fd);
                self.status = 0;
                if let Err(error) = read {
                    self.end_if_given_up(&error)?;
                    self.report(format_args!("{}: {}", lossy(&path), describe(&error)));
                    self.status = 1;
                }
                finish_substitution(&mut output);
                self.substitution_status = Some(self.status);
                Ok(Some(output))
            }
            Err(error) => {
                self.end_if_given_up(&error)?;
                self.report(format_args!("{}: {}", lossy(&path), describe(&error)));
                self.status = 1;
                self.substitution_status = Some(1);
                Ok(Some(Bytes::new()))
            }
        }
    }

    /// Starts `commands` with a pipe to or from it and returns the path that names the shell's
    /// end of the pipe.
    pub(crate) fn process_subst(
        &mut self,
        chunk: &Chunk,
        direction: ProcessDirection,
        commands: Commands,
    ) -> Exec<Bytes> {
        self.admit_substitution()?;
        let (read, write) = self.pipe()?;
        let (ours, theirs, their_target) = match direction {
            ProcessDirection::In => (read, write, ponsh_sys::STDOUT),
            ProcessDirection::Out => (write, read, ponsh_sys::STDIN),
        };
        let fork = self.fork().inspect_err(|_| {
            ponsh_sys::close(read);
            ponsh_sys::close(write);
        })?;
        match fork {
            Fork::Child => {
                if !self.background_takes_keys() {
                    self.ignore_keys();
                }
                self.substitutes_with_jobs = false;
                ponsh_sys::close(ours);
                let _ = ponsh_sys::dup2(theirs, their_target);
                ponsh_sys::close(theirs);
                self.enter_subshell();
                self.trace_depth += 1;
                let result = self.run_commands(chunk, commands, Place::EndOfSubshell);
                self.leave_subshell(result)
            }
            Fork::Parent(pid) => {
                ponsh_sys::close(theirs);
                self.leave_unwatched(&[pid]);
                // The low descriptors belong to the script: `cat <(echo a) 3</dev/null`.
                let moved = ponsh_sys::dup_above(ours, FIRST_PRIVATE_FD);
                ponsh_sys::close(ours);
                let ours = match moved {
                    Ok(ours) => ours,
                    Err(error) => return self.fail(format_args!("{}", describe(&error))),
                };
                // The command that gets the path must inherit the descriptor.
                let _ = ponsh_sys::dup2(ours, ours);
                self.peeking.note_use(ours);
                self.process_fds.push(ours);
                Ok(format!("/dev/fd/{ours}").into_bytes())
            }
        }
    }

    /// A descriptor from which `text` can be read.
    pub(crate) fn text_fd(&mut self, text: &[u8]) -> Exec<Fd> {
        let (read, write) = self.pipe()?;
        if text.len() <= PIPE_CAPACITY {
            let _ = ponsh_sys::write_all(write, text);
            ponsh_sys::close(write);
            return Ok(read);
        }
        // More than a pipe is sure to hold: a child writes it while the command reads.
        match self.fork() {
            Ok(Fork::Child) => {
                ponsh_sys::close(read);
                let _ = ponsh_sys::set_disposition(13, ponsh_sys::Disposition::Default);
                let _ = ponsh_sys::write_all(write, text);
                ponsh_sys::exit(0)
            }
            Ok(Fork::Parent(pid)) => {
                ponsh_sys::close(write);
                self.leave_unwatched(&[pid]);
                self.child_ends.note_helper(pid);
                Ok(read)
            }
            Err(flow) => {
                ponsh_sys::close(read);
                ponsh_sys::close(write);
                Err(flow)
            }
        }
    }

    /// Does what [`Shell::assign_array`] does, for the associative array `name`.
    fn assign_pairs(
        &mut self,
        name: &str,
        items: Vec<(Option<Bytes>, Bytes)>,
        append: bool,
    ) -> Result<(), ArithError> {
        let mut pairs = Vec::with_capacity(items.len());
        let keyed = items.iter().any(|(key, _)| key.is_some());
        let mut wrong = None;
        let mut items = items.into_iter();
        while let Some((key, value)) = items.next() {
            let (key, value) = match key {
                Some(key) => (key, value),
                // Without keys, the words are keys and values in turn.
                None if !keyed => {
                    let paired = items.next().map_or_default(|(_, value)| value);
                    if value.is_empty() {
                        // As in bash, only this pair is lost.
                        self.report(format_args!("'': bad array subscript"));
                        self.refuse().map_err(|flow| self.stop(flow))?;
                        continue;
                    }
                    (value, paired)
                }
                None => {
                    wrong = Some(format!(
                        "{name}: {}: must use subscript when assigning associative array",
                        lossy(&value)
                    ));
                    break;
                }
            };
            if key.is_empty() {
                wrong = Some(format!("[]={}: bad array subscript", lossy(&value)));
                break;
            }
            pairs.push((key, value));
        }
        let var = self.vars.entry(name);
        var.bare = false;
        if let Some(Value::Assoc(elements)) = &mut var.value {
            if !append {
                elements.clear();
            }
            elements.extend(pairs);
        }
        wrong.map_or(Ok(()), |wrong| Err(ArithError::refused(wrong)))
    }

    /// Replaces the array `name` with `items`, or appends them. An element `subscript` of it
    /// cannot take them, which is an error. After one in an item, those before it are there.
    pub(crate) fn assign_array(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        items: Vec<(Option<Bytes>, Bytes)>,
        append: bool,
    ) -> Result<(), ArithError> {
        let name = self.list_target(name)?.into_owned();
        if self.vars.get(&name).is_some_and(|var| var.readonly) {
            return Err(ArithError::refused(format!("{name}: readonly variable")));
        }
        if let Some(subscript) = subscript {
            return Err(ArithError::refused(format!(
                "{name}[{}]: cannot assign list to array member",
                lossy(subscript)
            )));
        }
        if let Some(computed) = self.computed(&name).filter(|found| found.is_array()) {
            return self.assign_computed_elements(computed, items);
        }
        self.store_live(&name);
        let associative = matches!(
            self.vars.get(&name).and_then(|var| var.value.as_ref()),
            Some(Value::Assoc(_))
        );
        if associative {
            return self.assign_pairs(&name, items, append);
        }
        let mut indexed = Vec::with_capacity(items.len());
        for (key, value) in items {
            let index = match &key {
                Some(key) => Some(arith::eval_text(key, self)?),
                None => None,
            };
            // The text of a subscript is needed for the error of a negative one only.
            let text = key.filter(|_| index.is_some_and(|index| index < 0));
            indexed.push((index, text, value));
        }
        let var = self.vars.entry(&name);
        let mut elements = match var.value.take() {
            Some(Value::Indexed(elements)) if append => elements,
            Some(Value::Scalar(text)) if append => std::iter::once((0, text)).collect(),
            _ => std::collections::BTreeMap::new(),
        };
        let mut wrong = Ok(());
        let mut next = elements
            .keys()
            .next_back()
            .map_or(0, |&top| top.saturating_add(1));
        for (index, text, value) in indexed {
            let mut index = index.unwrap_or(next);
            if index < 0 {
                // It counts back from one past the last element there is by now.
                let end = elements
                    .keys()
                    .next_back()
                    .map_or(0, |top| top.saturating_add(1));
                index = index.saturating_add(end);
            }
            if index < 0 {
                wrong = Err(ArithError::refused(format!(
                    "[{}]={}: bad array subscript",
                    lossy(&text.unwrap_or_default()),
                    lossy(&value)
                )));
                break;
            }
            elements.insert(index, value);
            next = index.saturating_add(1);
        }
        var.bare = false;
        var.value = Some(Value::Indexed(elements));
        wrong
    }
}

/// What words of a command were seen to be in the script, which their expansions do not tell.
/// Each has its place in the arguments.
struct Seen<'a> {
    /// The assignments of a declaration builtin.
    declared: Vec<(usize, Assign<'a>)>,
    /// The elements that `unset` gets; see [`Shell::expanded_keys`].
    elements: Vec<usize>,
}

/// Reads `fd` to its end.
/// Whether a program is started in a new process or takes the place of this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spawn {
    Fork(ProgramLevel),
    Replace(ProgramLevel),
}

impl Default for Spawn {
    fn default() -> Self {
        Self::Fork(ProgramLevel::Below)
    }
}

/// What a process was made for, as far as that decides about `SHLVL`. A process that is made for a
/// substitution is in what the shell was in that made it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Enclosure {
    /// It is the shell itself, or runs something in the background.
    #[default]
    None,
    /// What is in parentheses, or a coprocess. A program that `exec` starts counts as below the
    /// shell there.
    Parentheses,
    /// A part of a pipeline. A program at the end of a substitution counts as below the shell
    /// there.
    Pipeline,
}

/// What a program that is started gets as `SHLVL`. Each shell adds one to that, so a program
/// that takes the place of a shell gets one less than the shell has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgramLevel {
    /// The value of the shell, which is there while the program runs.
    Below,
    /// The value that the shell was started with.
    OfShell,
}

/// An environment that was built for a program, for the next one.
#[derive(Debug)]
pub(crate) struct KeptEnvironment {
    /// What [`Vars::export_changes`](crate::vars::Vars::export_changes) was.
    changes: u64,
    /// The `SHLVL` in it, if that is not the one of the variable.
    level: Option<i64>,
    strings: Rc<Strings>,
}

/// The arguments `args` as a program takes them.
fn strings(args: &[Bytes]) -> Strings {
    let mut strings = Strings::new();
    for arg in args {
        strings.push(&[arg]);
    }
    strings
}

/// The strings of `environment` in an order that does not depend on how the variables are
/// stored.
fn sorted(environment: &Strings) -> Vec<&[u8]> {
    let mut strings: Vec<&[u8]> = environment.slices().collect();
    strings.sort_unstable();
    strings
}

/// Makes `input` the standard input of this process, a part of a pipeline, and the end to write
/// to of `output` its standard output.
fn connect(input: Option<Fd>, output: Option<(Pipe, (Fd, Fd))>) {
    if let Some(input) = input {
        let _ = ponsh_sys::dup2(input, ponsh_sys::STDIN);
        ponsh_sys::close(input);
    }
    if let Some((kind, (read, write))) = output {
        ponsh_sys::close(read);
        let _ = ponsh_sys::dup2(write, ponsh_sys::STDOUT);
        if kind == Pipe::StdoutAndStderr {
            let _ = ponsh_sys::dup2(write, ponsh_sys::STDERR);
        }
        ponsh_sys::close(write);
    }
}

/// Whether `list`, run in the background, is to have the input of the shell. As in bash, that is
/// a pipeline, or one command with a redirection of its input, as `<&0` is one of the input
/// that the shell has.
fn asks_for_input(list: &AndOrList) -> bool {
    let pipeline = &list.first;
    list.rest.is_empty()
        && (!pipeline.rest.is_empty()
            || pipeline.timed.is_none() && gives_input(&pipeline.first.redirects))
}

/// Whether `redirects` give a command input to read. As in bash, one that opens a file for
/// reading does whatever its descriptor is, and a copy only if it is the standard input. Bash
/// leaves out those that move a descriptor, as `<&3-`.
fn gives_input(redirects: &[Redirect]) -> bool {
    redirects.iter().any(|redirect| match redirect.op {
        RedirectOp::Input
        | RedirectOp::ReadWrite
        | RedirectOp::HereString
        | RedirectOp::HereDoc
        | RedirectOp::HereDocStripTabs => !matches!(redirect.fd, Some(RedirectFd::Variable(_))),
        RedirectOp::DupInput => matches!(redirect.fd, None | Some(RedirectFd::Number(0))),
        _ => false,
    })
}

/// Whether the status of `command` is that of a command in it. Whatever a failure there
/// calls for was done when that command ended.
fn passes_status_on(command: &CommandKind) -> bool {
    matches!(
        command,
        CommandKind::BraceGroup(_)
            | CommandKind::If(_)
            | CommandKind::While(_)
            | CommandKind::Until(_)
            | CommandKind::For(_)
            | CommandKind::ArithFor(_)
            | CommandKind::Case(_)
            | CommandKind::Select(_)
    )
}

/// Whether `assignment` gives a variable one value, and not an array or an element of one.
fn is_plain_value(assignment: &Assignment) -> bool {
    assignment.subscript.is_none() && matches!(assignment.value, AssignValue::Scalar(_))
}

/// Whether `part`, one of the expressions of a `for (( ))`, is left out.
#[cold]
fn is_blank(chunk: &Chunk, part: &Word) -> bool {
    part.span.bytes(&chunk.source).trim_ascii_start().is_empty()
}

/// The source of `part`, one of the expressions of a `for (( ))`, without the blanks at its
/// start. One that is left out is true.
fn loop_part<'a>(chunk: &'a Chunk, part: &Word) -> &'a [u8] {
    match part.span.bytes(&chunk.source).trim_ascii_start() {
        b"" => b"1",
        written => written,
    }
}

/// The commands of `pipeline`.
fn parts(pipeline: &Pipeline) -> impl Iterator<Item = &Command> {
    std::iter::once(&pipeline.first).chain(pipeline.rest.iter().map(|(_, command)| command))
}

/// Whether `pipeline` is one simple command and nothing else, so that a subshell made to
/// run it has nothing to do once the command has started.
fn is_plain(pipeline: &Pipeline) -> bool {
    pipeline.rest.is_empty()
        && !pipeline.negated
        && pipeline.timed.is_none()
        && matches!(pipeline.first.kind, CommandKind::Simple(_))
}

/// Where the descriptors start that the shell keeps for itself around a command.
const SAVED_FDS_FROM: Fd = 10;

/// The interpreter that the first line of the script at `path` names, if it names one.
fn interpreter_of(path: &[u8]) -> Option<Bytes> {
    let mut start = Vec::new();
    let file = File::open(Path::new(OsStr::from_bytes(path))).ok()?;
    file.take(MAX_INTERPRETER_LINE)
        .read_to_end(&mut start)
        .ok()?;
    let line = start
        .strip_prefix(b"#!")?
        .split(|&byte| byte == b'\n')
        .next()?;
    let mut words = line.split(u8::is_ascii_whitespace);
    words.find(|word| !word.is_empty()).map(<[u8]>::to_vec)
}

/// How much of a script the kernel reads to find its interpreter.
const MAX_INTERPRETER_LINE: u64 = 256;

/// Where the descriptors of the pipes to coprocesses start.
const COPROC_FDS_FROM: Fd = 60;

/// The menu of `select` for `items` on a terminal `columns` wide: numbered, and in columns
/// that read downward when it does not fit on as many lines as there are items.
fn select_menu(items: &[Bytes], columns: usize) -> Bytes {
    /// How far apart tab stops are.
    const TAB: usize = 8;
    let digits = |number: usize| number.to_string().len();
    // The menu is laid out for the eye, whatever the characters are to the script.
    let width = |item: &Bytes| crate::util::char_count(item, Charset::Utf8);
    let longest = items.iter().map(width).max().unwrap_or(0);
    let cell = longest + digits(items.len()) + 4;
    let per_line = (columns / cell).max(1);
    let mut rows = items.len().div_ceil(per_line);
    let mut per_line = items.len().div_ceil(rows);
    if rows == 1 {
        (rows, per_line) = (per_line, 1);
    }
    let mut menu = Bytes::new();
    for row in 0..rows {
        let mut at = 0;
        for column in 0..per_line {
            let Some(item) = items.get(row + column * rows) else {
                break;
            };
            let number = row + column * rows + 1;
            let number_width = if column == 0 {
                digits(rows)
            } else {
                digits(items.len())
            };
            let label = format!("{number:number_width$}) ");
            menu.extend_from_slice(label.as_bytes());
            menu.extend_from_slice(item);
            at += label.len() + width(item);
            if row + (column + 1) * rows >= items.len() {
                break;
            }
            // Up to the next cell, with tabs where they fit.
            let next = (column + 1) * cell;
            while at < next {
                if next / TAB > at / TAB {
                    menu.push(b'\t');
                    at += TAB - at % TAB;
                } else {
                    menu.push(b' ');
                    at += 1;
                }
            }
        }
        menu.push(b'\n');
    }
    menu
}

/// What `time` reports when `TIMEFORMAT` is `format`: `%R`, `%U` and `%S` are the elapsed
/// time and the processor time in user and in system mode, in seconds; a digit before the
/// letter says how many decimals, and `l` asks for minutes and seconds. `%P` is the share
/// of the processor. Nothing is reported for an empty format.
fn time_report(format: &[u8], real: Duration, user: Duration, system: Duration) -> Bytes {
    if format.is_empty() {
        return Bytes::new();
    }
    let mut report = Bytes::new();
    let mut rest = format;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'%' {
            report.push(byte);
            continue;
        }
        let mut decimals = 3;
        if let Some((digit @ b'0'..=b'9', after)) = rest.split_first() {
            decimals = usize::from(digit - b'0').min(3);
            rest = after;
        }
        let long = rest.first() == Some(&b'l');
        if long {
            rest = &rest[1..];
        }
        let Some((&letter, after)) = rest.split_first() else {
            // A percent sign with nothing after it stands for itself.
            report.push(b'%');
            break;
        };
        rest = after;
        let time = match letter {
            b'%' => {
                report.push(b'%');
                continue;
            }
            b'P' => {
                let busy = (user + system).as_secs_f64();
                let share = if real.is_zero() {
                    0.0
                } else {
                    busy / real.as_secs_f64() * 100.0
                };
                report.extend_from_slice(format!("{share:.2}").as_bytes());
                continue;
            }
            b'R' => real,
            b'U' => user,
            b'S' => system,
            _ => continue,
        };
        // The digits are cut off, not rounded.
        let fraction = format!("{:03}", time.subsec_millis());
        let fraction = &fraction[..decimals];
        let point = if decimals > 0 { "." } else { "" };
        if long {
            let (minutes, seconds) = (time.as_secs() / 60, time.as_secs() % 60);
            let text = format!("{minutes}m{seconds}{point}{fraction}s");
            report.extend_from_slice(text.as_bytes());
        } else {
            let text = format!("{}{point}{fraction}", time.as_secs());
            report.extend_from_slice(text.as_bytes());
        }
    }
    report.push(b'\n');
    report
}

/// `pipeline` as `jobs` shows it.
fn pipeline_text(chunk: &Chunk, pipeline: &Pipeline) -> String {
    let text = crate::shown::pipeline(pipeline, &chunk.heredocs, &chunk.source);
    lossy(&text).into_owned()
}

/// `list` as `jobs` shows it.
fn list_text(chunk: &Chunk, and_or: &AndOrList) -> String {
    let text = crate::shown::and_or(and_or, &chunk.heredocs, &chunk.source);
    lossy(&text).into_owned()
}

/// `command` as `jobs` shows it.
fn command_text(chunk: &Chunk, command: &Command) -> String {
    let text = crate::shown::command(command, &chunk.heredocs, &chunk.source);
    lossy(&text).into_owned()
}

/// What can be read from `fd`, up to the end or an error.
pub(crate) fn read_to_end(fd: Fd) -> Bytes {
    let mut output = Bytes::new();
    let _ = read_into(fd, &mut output, ponsh_sys::read);
    output
}

/// What can be read from `fd`, a file that is stored, which is read without ever waiting, and
/// the error that ended it before the end, if one did.
pub(crate) fn read_stored_until_error(fd: Fd) -> (Bytes, io::Result<()>) {
    let mut output = Bytes::new();
    let result = read_into(fd, &mut output, ponsh_sys::read_stored);
    (output, result)
}

/// The contents of the file at `path`. Unlike with [`std::fs::read`], a signal that is to end
/// the shell or the command line ends the wait for a pipe or a terminal.
pub(crate) fn read_file(path: &[u8]) -> io::Result<Bytes> {
    let fd = ponsh_sys::open(&c_string(path), ponsh_sys::OpenMode::Read)?;
    let mut contents = Bytes::new();
    let result = read_into(fd, &mut contents, ponsh_sys::read_or_give_up);
    ponsh_sys::close(fd);
    result.map(|()| contents)
}

/// Reads `fd` to its end with `read` and appends that to `output`.
pub(crate) fn read_into(
    fd: Fd,
    output: &mut Bytes,
    read: fn(Fd, &mut [u8]) -> io::Result<usize>,
) -> io::Result<()> {
    let mut buffer = [0_u8; 8192];
    loop {
        let count = read(fd, &mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        output.extend_from_slice(&buffer[..count]);
    }
}

/// Where the first command of `item` starts.
fn item_start(item: &ListItem) -> usize {
    item.list.first.first.span.start as usize
}

/// Where the last command of `item` ends.
fn item_end(item: &ListItem) -> usize {
    let last = item.list.rest.last();
    let pipeline = last.map_or(&item.list.first, |(_, pipeline)| pipeline);
    let last = pipeline.rest.last();
    last.map_or(&pipeline.first, |(_, command)| command)
        .span
        .end as usize
}

/// Where the last line starts that starts within `range` of `source`, if one does. A line that
/// a backslash joins to the one before it is a part of that.
fn last_line(source: &[u8], range: Range<usize>) -> Option<usize> {
    let breaks = memchr::memrchr_iter(b'\n', &source[range.clone()]);
    breaks
        .map(|offset| range.start + offset)
        .find(|&offset| {
            offset
                .checked_sub(1)
                .is_none_or(|before| source[before] != b'\\')
        })
        .map(|offset| offset + 1)
}

/// Turns the output of a command into the result of a substitution: NUL bytes cannot be in
/// a value, and the line breaks at the end are dropped.
fn finish_substitution(output: &mut Bytes) {
    if output.contains(&0) {
        output.retain(|&byte| byte != 0);
    }
    let end = output
        .iter()
        .rposition(|&byte| byte != b'\n')
        .map_or(0, |last| last + 1);
    output.truncate(end);
    // It may be kept for long. A few bytes more are not worth the call.
    if output.capacity() - end > 4096 {
        output.shrink_to_fit();
    }
}
