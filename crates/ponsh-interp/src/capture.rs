//! What the shell can do itself where a subshell would otherwise do it.
//!
//! `$(echo ...)` and `$(pwd)` only write, as a few other builtins do. When expanding their
//! words changes nothing in the shell either, running them here gives what a subshell would
//! have given, without the fork. The same test tells whether the redirections of a program
//! can be done in the shell and undone, so that the program can be started without a copy of
//! the shell.

use std::rc::Rc;

use ponsh_syntax::ast::{
    Arg, AssignValue, Assignment, Command, CommandKind, CondExpr, ListItem, Param, ParamOp,
    Redirect, RedirectFd, RedirectTarget, SimpleCommand, Subscript, TestKind, Word, WordPart,
    WordPartKind,
};

use ponsh_sys::{Fd, Strings};

use crate::builtins;
use crate::exec::{read_stored_until_error, read_to_end};
use crate::expand::bare_name;
use crate::jobs::Launch;
use crate::redirect::FIRST_PRIVATE_FD;
use crate::shell::{Chunk, Exec, Flow, Function, Shell};
use crate::util::{Bytes, describe};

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
    /// What `list` writes, if it is one builtin that can run in the shell itself with nothing
    /// but its output and its status to show for it: see [`Telling`]. `None` if it needs a
    /// subshell.
    pub(crate) fn capture_builtin(
        &mut self,
        chunk: &Chunk,
        list: &[ListItem],
    ) -> Exec<Option<Bytes>> {
        let Some((command, simple)) = lone_simple(list) else {
            return Ok(None);
        };
        let Some(Arg::Word(first)) = simple.args.first() else {
            return Ok(None);
        };
        let name = chunk.word(first.span);
        let Some(telling) = Telling::of(chunk, name, &simple.args[1..]) else {
            return Ok(None);
        };
        let [part] = first.parts.as_slice() else {
            return Ok(None);
        };
        let purity = Purity {
            shell: self,
            chunk,
            substitutions: Substitutions::Pure,
        };
        if !matches!(part.kind, WordPartKind::Literal)
            || !self.runs_builtin(name)
            || self.awaits_children()
            || !simple.args.iter().all(|arg| purity.arg(arg))
        {
            return Ok(None);
        }
        let mut args = Vec::with_capacity(simple.args.len());
        let place = self.position.as_ref().map(|at| (at.offset, at.end));
        if telling == Telling::Finds {
            // What it reports has the line that a subshell would give it.
            self.locate(command);
        }
        // The substitutions among the words are those of a subshell.
        self.subshell_depth += 1;
        let expanded = self.as_subshell(|shell| {
            simple.args.iter().try_for_each(|arg| match arg {
                Arg::Word(word) => shell.expand_word_into(chunk, word, &mut args),
                Arg::Assignment(_) => Ok(()),
            })
        });
        self.subshell_depth -= 1;
        let result = expanded.map(|()| self.tell(name, telling, &args));
        if let (Some(position), Some((offset, end))) = (&mut self.position, place) {
            (position.offset, position.end) = (offset, end);
        }
        let (output, status) = result?;
        let status = status?;
        self.status = status;
        Ok(Some(output))
    }

    /// Runs the builtin `name` with `args`, and returns what it writes and its status.
    fn tell(&mut self, name: &str, telling: Telling, args: &[Bytes]) -> (Bytes, Exec<i32>) {
        debug_assert!(
            name != "printf" || args.get(1).is_some_and(|format| !format.starts_with(b"-")),
            "the format of printf was taken for an operand: {args:?}"
        );
        // Where a program is, a subshell would have found out for itself alone.
        let unknown: Vec<&Bytes> = match telling {
            Telling::Writes => Vec::new(),
            Telling::Finds => {
                self.refresh_command_paths();
                args.iter()
                    .filter(|&name| !self.command_paths.contains_key(name))
                    .collect()
            }
        };
        let Some(builtin) = builtins::find(name.as_bytes()) else {
            debug_assert!(false, "{name} is no builtin");
            return (Bytes::new(), Ok(127));
        };
        let outer = self.captured.replace(Some(Bytes::new()));
        let status = builtin(self, args);
        let output = self.captured.replace(outer).unwrap_or_default();
        for name in unknown {
            self.command_paths.remove(name);
        }
        (output, status)
    }

    /// What `list` writes, if it is one call of a function that can run in the shell itself
    /// with nothing but its output and its status to show for it: see [`Confined`].
    /// `None` if it needs a subshell.
    pub(crate) fn capture_function(
        &mut self,
        chunk: &Chunk,
        list: &[ListItem],
    ) -> Exec<Option<Bytes>> {
        let Some((_, simple)) = lone_simple(list) else {
            return Ok(None);
        };
        let Some(Arg::Word(first)) = simple.args.first() else {
            return Ok(None);
        };
        let [part] = first.parts.as_slice() else {
            return Ok(None);
        };
        let name = chunk.word(first.span);
        let Some(function) = self.functions.get(name.as_bytes()).cloned() else {
            return Ok(None);
        };
        let purity = Purity {
            shell: self,
            chunk,
            substitutions: Substitutions::Pure,
        };
        // A subshell does not end the shell where a command fails, has no part in the
        // coprocesses, and runs none of the traps for what functions do.
        if !matches!(part.kind, WordPartKind::Literal)
            || self.is_aliased(name)
            || !self.is_unwatched()
            || self.options.errexit
            || self.traps_a_subshell_drops()
            // The name is looked up as it is written, and run as what it expands to.
            || name.bytes().any(|byte| EXPANDING.contains(&byte))
            || !simple.args.iter().all(|arg| purity.arg(arg))
        {
            return Ok(None);
        }
        // The file is made before anything is expanded: there is no going back to a subshell
        // after that.
        let capture = match Confined::writes(self, &function) {
            None => return Ok(None),
            Some(Writes::Builtins) => None,
            Some(Writes::Descriptor) => match self.open_capture() {
                None => return Ok(None),
                made => made,
            },
        };
        let mut args = Vec::with_capacity(simple.args.len());
        // The substitutions among the words are those of a subshell.
        self.subshell_depth += 1;
        let expanded = self.as_subshell(|shell| {
            simple.args[1..].iter().try_for_each(|arg| match arg {
                Arg::Word(word) => shell.expand_word_into(chunk, word, &mut args),
                Arg::Assignment(_) => Ok(()),
            })
        });
        self.subshell_depth -= 1;
        if let Err(flow) = expanded {
            self.drop_capture(capture.as_ref());
            return Err(flow);
        }
        if let Some(made) = &capture
            && let Err(error) = ponsh_sys::dup2(self.own_fds.now(made.file), ponsh_sys::STDOUT)
        {
            self.drop_capture(capture.as_ref());
            return self.fail(format_args!("standard output: {}", describe(&error)));
        }
        // What a subshell would have had for itself alone is put back afterwards.
        let printed = capture.is_none().then(Bytes::new);
        let outer = self.captured.replace(printed);
        let capturing = self.capturing;
        if let Some(made) = &capture {
            self.capturing = Some(made.identity);
        }
        let pipestatus = self.pipestatus.clone();
        let last_argument = self.last_argument.clone();
        let was_subshell = std::mem::replace(&mut self.subshell, true);
        self.subshell_depth += 1;
        let result = self.call_function(&function, args);
        self.subshell_depth -= 1;
        self.subshell = was_subshell;
        self.pipestatus = pipestatus;
        self.last_argument = last_argument;
        self.capturing = capturing;
        let printed = self.captured.replace(outer);
        let output = if let Some(made) = &capture {
            self.close_capture(made)
        } else {
            printed.unwrap_or_default()
        };
        match result {
            // The interrupt key ends the command line, as it does when a subshell dies of it.
            Err(Flow::Interrupt) => Err(Flow::Interrupt),
            // Anything else that ends the function early would have ended the subshell,
            // and no more than that.
            Ok(()) | Err(_) => Ok(Some(output)),
        }
    }

    /// Makes the file that a function writes to in the place of standard output, and
    /// keeps standard output for afterwards. Nothing is changed yet. `None` if the system
    /// has no descriptor to spare.
    fn open_capture(&mut self) -> Option<Capture> {
        // A file may be limited in its size, and writing more to it ends the shell.
        let (unlimited, _) = ponsh_sys::resource_limit(ponsh_sys::Resource::FileSize).ok()?;
        if unlimited.is_some() {
            return None;
        }
        // Asked first: with standard output closed, the file would be opened as it.
        let was_open = ponsh_sys::is_open(ponsh_sys::STDOUT);
        let made = ponsh_sys::memory_file().ok()?;
        let file = self.own_fds.copy(made, FIRST_PRIVATE_FD);
        ponsh_sys::close(made);
        let file = file.ok()?;
        let identity = ponsh_sys::identity(self.own_fds.now(file)).ok();
        let kept = if was_open {
            self.own_fds.copy(ponsh_sys::STDOUT, FIRST_PRIVATE_FD).ok()
        } else {
            None
        };
        let (Some((device, inode)), true) = (identity, kept.is_some() == was_open) else {
            self.own_fds.close(file);
            if let Some(kept) = kept {
                self.own_fds.close(kept);
            }
            return None;
        };
        Some(Capture {
            file,
            kept,
            identity: Capturing {
                file,
                own: self.own_capturing().map_or(kept, |outer| outer.own),
                process: ponsh_sys::pid(),
                device,
                inode,
            },
        })
    }

    /// Gives up what [`Shell::open_capture`] made, if anything, before it was put to use.
    fn drop_capture(&mut self, capture: Option<&Capture>) {
        if let Some(capture) = capture {
            self.own_fds.close(capture.file);
            if let Some(kept) = capture.kept {
                self.own_fds.close(kept);
            }
        }
    }

    /// Puts standard output back, and returns what was written to the file in its place. If
    /// that cannot be read, the status is that of a failure, after a message.
    fn close_capture(&mut self, capture: &Capture) -> Bytes {
        match capture.kept {
            Some(kept) => {
                let _ = ponsh_sys::dup2(self.own_fds.now(kept), ponsh_sys::STDOUT);
                self.own_fds.close(kept);
            }
            None => ponsh_sys::close(ponsh_sys::STDOUT),
        }
        let file = self.own_fds.now(capture.file);
        let (output, result) = match ponsh_sys::rewind(file) {
            Ok(()) => read_stored_until_error(file),
            Err(error) => (Bytes::new(), Err(error)),
        };
        self.own_fds.close(capture.file);
        // The output was not read then, and no command is to run without it.
        self.end_if_told();
        if let Err(error) = result {
            self.report(format_args!("command substitution: {}", describe(&error)));
            self.status = 1;
        }
        output
    }

    /// Makes standard output what it was before the substitutions that run in the shell
    /// itself, for a shell that ends within them.
    pub(crate) fn leave_captures(&mut self) {
        self.captured.replace(None);
        if let Some(capturing) = self.own_capturing() {
            self.capturing = None;
            match capturing.own {
                Some(own) => {
                    let _ = ponsh_sys::dup2(self.own_fds.now(own), ponsh_sys::STDOUT);
                }
                None => ponsh_sys::close(ponsh_sys::STDOUT),
            }
        }
    }

    /// What standard output is in the place of, if this very process made it so.
    fn own_capturing(&self) -> Option<Capturing> {
        self.capturing
            .filter(|capturing| capturing.process == ponsh_sys::pid())
    }

    /// A descriptor for the file that a function writes to in the place of standard
    /// output, if `path` names that file, as `/dev/stdout` does. Opening the file by its
    /// name would write over what is there, where a pipe takes what comes after it.
    pub(crate) fn open_captured(&self, path: &[u8]) -> Option<Fd> {
        use std::os::unix::fs::MetadataExt as _;
        let capturing = self.capturing?;
        let named = std::fs::metadata(crate::util::os_str(path)).ok()?;
        if (named.dev(), named.ino()) != (capturing.device, capturing.inode) {
            return None;
        }
        ponsh_sys::dup_above(self.own_fds.now(capturing.file), 0).ok()
    }

    /// Whether a trap is set that the shell would run while a function runs in it, and a
    /// subshell would not: any that has commands, but for the one for the end of the shell.
    fn traps_a_subshell_drops(&self) -> bool {
        self.traps
            .iter()
            .any(|(name, command)| name != "EXIT" && !command.is_empty())
    }

    /// Whether a trap is set that runs when a subshell has ended.
    fn awaits_children(&self) -> bool {
        let trap = self.traps.get("CHLD");
        trap.is_some_and(|command| !command.is_empty())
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
        let watches_failures = self.options.errtrace && self.traps.contains_key("ERR");
        !self.options.xtrace
            && !self.options.nounset
            && !self.shopts.failglob
            && !self.debug_armed
            && !watches_failures
    }

    /// Whether `name` is nothing that the shell runs itself.
    fn is_program_name(&self, name: &[u8]) -> bool {
        !self.functions.contains_key(name)
            && !builtins::declares(self, name)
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
        let expanded = self.as_subshell(|shell| {
            simple.args.iter().try_for_each(|arg| match arg {
                Arg::Word(word) => shell.expand_word_into(chunk, word, &mut args),
                Arg::Assignment(_) => Ok(()),
            })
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
        match self.program_of(chunk, command)? {
            Some(program) => self.spawn_program(chunk, command, &program, launch, streams),
            None => Ok(Started::Nothing),
        }
    }

    /// Does what [`Shell::spawn_command`] does for `program`, which is what `command` runs.
    fn spawn_program(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        program: &Program,
        launch: &mut Launch,
        streams: &[(Fd, Fd)],
    ) -> Exec<Started> {
        // The descriptors are set up here, for the program to start with, and put back.
        let mut saved = Vec::new();
        let diverted = streams
            .iter()
            .all(|&(from, to)| self.divert(&mut saved, from, to));
        let redirected = if diverted {
            self.as_subshell(|shell| shell.redirect(chunk, &command.redirects, Some(&mut saved)))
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
        // Most of what comes here is no program, and has no use for a pipe.
        let Some(program) = self.program_of(chunk, &pipeline.first)? else {
            return Ok(None);
        };
        let Ok((read, write)) = ponsh_sys::pipe() else {
            return Ok(None);
        };
        // The program stays in the group of the shell, as a subshell would.
        let mut launch = Launch::shared();
        let streams = [(write, ponsh_sys::STDOUT)];
        let started = self.spawn_program(chunk, &pipeline.first, &program, &mut launch, &streams);
        ponsh_sys::close(write);
        let output = match started {
            Ok(Started::Program) => {
                let output = read_to_end(read);
                self.end_if_told();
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

/// What a builtin does that has only its output, its errors and its status to show for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Telling {
    /// It writes what it is given, or what the shell knows.
    Writes,
    /// It looks for commands too, and the shell remembers where they were found.
    Finds,
}

impl Telling {
    /// What the builtin `name` does with the arguments `rest`. `None` if it may do more than
    /// tell something, or is not known not to.
    fn of(chunk: &Chunk, name: &str, rest: &[Arg]) -> Option<Self> {
        match name {
            "echo" | "pwd" => Some(Self::Writes),
            "printf" => printf_writes(chunk, rest).then_some(Self::Writes),
            "type" => Some(Self::Finds),
            // It runs a command unless one of these options comes before that. What follows
            // the option is only looked up, whatever it expands to.
            "command" => {
                let mut options = rest.iter().map(|arg| match arg {
                    Arg::Word(word) => chunk.word(word.span),
                    Arg::Assignment(_) => "",
                });
                let first = options.find(|&option| option != "-p")?;
                matches!(first, "-v" | "-V").then_some(Self::Finds)
            }
            _ => None,
        }
    }
}

/// The file that a function writes to in the place of standard output, and what is kept
/// to put standard output back.
struct Capture {
    /// The name the shell keeps the file under.
    file: Fd,
    /// The name it keeps standard output under, if that was open.
    kept: Option<Fd>,
    identity: Capturing,
}

/// The file that standard output is while a function runs in the shell for a command
/// substitution.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Capturing {
    /// The name the shell keeps the file under.
    file: Fd,
    /// The name it keeps its own standard output under, if that was open: the one from before
    /// the outermost of the functions that run this way.
    own: Option<Fd>,
    /// The process that runs the function. A subshell of it is a process of its own, and
    /// writes to the file as its standard output until it ends.
    process: ponsh_sys::Pid,
    device: u64,
    inode: u64,
}

/// How deep the functions that a function calls are looked into.
const MAX_CONFINED_CALLS: usize = 8;

/// The builtins that only write, test, or end what they are in.
const CONFINED_BUILTINS: [&str; 8] = [
    ":", "break", "continue", "echo", "false", "pwd", "return", "true",
];

/// The options of `local` that make variables of a kind, and nothing else. A number is
/// none: what is assigned to it is arithmetic, which can assign.
const LOCAL_KINDS: &[u8] = b"aAlrux";

/// Tells whether a function is confined: whether running it in the shell leaves nothing
/// behind but what it wrote and its status, as running it in a subshell does.
///
/// That is so when all it does is write, test, call other functions that are confined,
/// and assign to variables that it has made its own with `local` before, in a command
/// that is sure to run: one of the commands of its body itself. What its words expand to
/// must change nothing either. Anything else, such as an assignment to another variable,
/// `cd`, `eval`, a trap or a command in the background, is taken for something that only
/// a subshell may do.
///
/// What such a function writes comes from the builtins it runs, and is collected where they
/// print, unless a redirection is about: then a file in memory is standard output for as long
/// as the function runs. See [`Writes`].
///
/// Anything that makes a process is for a subshell too: a program, a pipeline, a subshell of
/// its own. The file that stands for standard output is no pipe. A program can tell, and can
/// open it anew by the name of `/dev/stdout` and write over what is there; and what a process
/// writes after the function has returned would be lost, where a pipe waits for it.
///
/// A command substitution among its words makes processes too, but they write to a pipe
/// of their own. They can reach the file only where a redirection has made another
/// descriptor a copy of standard output, so a function that has both is not confined.
struct Confined<'a> {
    shell: &'a Shell,
    /// The functions being looked into, the outermost first.
    calls: Vec<&'a [u8]>,
    /// The functions that have been found to be confined.
    proven: Vec<&'a [u8]>,
    /// What a command substitution among the words is taken for.
    substitutions: Substitutions,
    /// Whether a redirection may make another descriptor a copy of standard output.
    copies: bool,
    /// Whether there is any redirection.
    redirected: bool,
}

/// How what a confined function writes gets out of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writes {
    /// Builtins print it, and nothing is done to the descriptors.
    Builtins,
    /// It matters which descriptor it goes to: there are redirections.
    Descriptor,
}

/// The variables a function has made its own so far.
type Locals = Vec<String>;

impl<'a> Confined<'a> {
    /// How `function` writes, or `None` if it is not confined.
    fn writes(shell: &'a Shell, function: &'a Function) -> Option<Writes> {
        let confined = |substitutions| Confined {
            shell,
            calls: Vec::new(),
            proven: Vec::new(),
            substitutions,
            copies: false,
            redirected: false,
        };
        let mut lenient = confined(Substitutions::Pure);
        let holds = lenient.function(function)
            // With a copy of standard output about, no word may make a process.
            && (!lenient.copies || confined(Substitutions::Impure).function(function));
        holds.then_some(if lenient.redirected {
            Writes::Descriptor
        } else {
            Writes::Builtins
        })
    }

    fn function(&mut self, function: &'a Function) -> bool {
        let name = function.name.as_slice();
        if self.proven.contains(&name) {
            return true;
        }
        if self.calls.len() >= MAX_CONFINED_CALLS || self.calls.contains(&name) {
            return false;
        }
        self.calls.push(name);
        let mut locals = Locals::new();
        let chunk = &function.chunk;
        let confined = match &function.body.kind {
            CommandKind::BraceGroup(list) => {
                self.redirects(chunk, &function.body.redirects)
                    && self.list(chunk, list, &mut locals, Level::Body)
            }
            _ => self.command(chunk, &function.body, &mut locals, Level::Within),
        };
        self.calls.pop();
        if confined {
            self.proven.push(name);
        }
        confined
    }

    fn purity(&self, chunk: &'a Chunk) -> Purity<'a> {
        Purity {
            shell: self.shell,
            chunk,
            substitutions: self.substitutions,
        }
    }

    /// Whether performing `redirects` changes nothing but the descriptors. It is noted if
    /// there are any, and if one of them may make another descriptor a copy of standard output.
    fn redirects(&mut self, chunk: &'a Chunk, redirects: &[Redirect]) -> bool {
        self.redirected |= !redirects.is_empty();
        self.copies |= redirects
            .iter()
            .any(|redirect| copies_stdout(chunk, redirect));
        self.purity(chunk).redirects(redirects)
    }

    fn list(
        &mut self,
        chunk: &'a Chunk,
        list: &'a [ListItem],
        locals: &mut Locals,
        level: Level,
    ) -> bool {
        list.iter().all(|item| {
            let pipelines = std::iter::once(&item.list.first)
                .chain(item.list.rest.iter().map(|(_, next)| next));
            // Only a command that nothing stands before is sure to run.
            let alone = item.list.rest.is_empty() && !item.list.first.negated;
            let level = if alone { level } else { Level::Within };
            !item.background
                && pipelines.into_iter().all(|pipeline| {
                    pipeline.timed.is_none()
                        && pipeline.rest.is_empty()
                        && self.command(chunk, &pipeline.first, locals, level)
                })
        })
    }

    fn command(
        &mut self,
        chunk: &'a Chunk,
        command: &'a Command,
        locals: &mut Locals,
        level: Level,
    ) -> bool {
        if !self.redirects(chunk, &command.redirects) {
            return false;
        }
        let purity = self.purity(chunk);
        let within = Level::Within;
        match &command.kind {
            CommandKind::Simple(simple) => {
                // A redirection that fails keeps the command from running at all.
                let level = if command.redirects.is_empty() {
                    level
                } else {
                    Level::Within
                };
                (command.redirects.is_empty() || !declares(chunk, simple))
                    && self.simple(chunk, simple, locals, level)
            }
            CommandKind::BraceGroup(list) => self.list(chunk, list, locals, within),
            CommandKind::If(command) => {
                command.branches.iter().all(|branch| {
                    self.list(chunk, &branch.condition, locals, within)
                        && self.list(chunk, &branch.body, locals, within)
                }) && command
                    .else_body
                    .as_ref()
                    .is_none_or(|body| self.list(chunk, body, locals, within))
            }
            CommandKind::While(command) | CommandKind::Until(command) => {
                self.list(chunk, &command.condition, locals, within)
                    && self.list(chunk, &command.body, locals, within)
            }
            CommandKind::For(command) => {
                let variable = chunk.word(command.variable);
                locals.iter().any(|local| local == variable)
                    && command
                        .words
                        .as_ref()
                        .is_none_or(|words| words.iter().all(|word| purity.word(word)))
                    && self.list(chunk, &command.body, locals, within)
            }
            CommandKind::Case(command) => {
                purity.word(&command.subject)
                    && command.arms.iter().all(|arm| {
                        arm.patterns.iter().all(|pattern| purity.word(pattern))
                            && self.list(chunk, &arm.body, locals, within)
                    })
            }
            CommandKind::Cond(test) => condition_is_pure(purity, test),
            // Arithmetic can assign, a subshell is a process, and the others make things
            // that stay.
            CommandKind::Arith(_)
            | CommandKind::Subshell(_)
            | CommandKind::ArithFor(_)
            | CommandKind::Select(_)
            | CommandKind::Function(_)
            | CommandKind::Coproc(_) => false,
        }
    }

    fn simple(
        &mut self,
        chunk: &'a Chunk,
        simple: &'a SimpleCommand,
        locals: &mut Locals,
        level: Level,
    ) -> bool {
        let purity = self.purity(chunk);
        let assigns_local = |assignment: &Assignment, locals: &Locals| {
            let name = chunk.word(assignment.name);
            locals.iter().any(|local| local == name) && value_is_pure(purity, assignment)
        };
        let Some(first) = simple.args.first() else {
            return simple
                .assignments
                .iter()
                .all(|assignment| assigns_local(assignment, locals));
        };
        let Arg::Word(first) = first else {
            return false;
        };
        let [part] = first.parts.as_slice() else {
            return false;
        };
        let name = chunk.word(first.span);
        let shell = self.shell;
        // A name with a pattern in it is run as what it expands to.
        let patterned = name != "[" && name.bytes().any(|byte| EXPANDING.contains(&byte));
        if !matches!(part.kind, WordPartKind::Literal) || shell.is_aliased(name) || patterned {
            return false;
        }
        let rest = &simple.args[1..];
        let pure_args = || rest.iter().all(|arg| purity.arg(arg));
        if let Some(function) = shell.functions.get(name.as_bytes()) {
            return simple.assignments.is_empty() && pure_args() && self.function(function);
        }
        // A builtin that is turned off is a program.
        if !simple.assignments.is_empty() || shell.disabled_builtins.contains(name.as_bytes()) {
            return false;
        }
        match name {
            "local" => rest.iter().all(|arg| {
                let declared = match arg {
                    Arg::Word(word) => {
                        let text = chunk.word(word.span);
                        if let Some(kinds) = text.strip_prefix('-') {
                            return kinds.bytes().all(|kind| LOCAL_KINDS.contains(&kind));
                        }
                        text
                    }
                    Arg::Assignment(assignment) => {
                        if !value_is_pure(purity, assignment) {
                            return false;
                        }
                        chunk.word(assignment.name)
                    }
                };
                if !is_plain_name(declared) {
                    return false;
                }
                if level == Level::Body {
                    locals.push(declared.to_owned());
                }
                true
            }),
            "read" => {
                let names = match rest.split_first() {
                    Some((Arg::Word(option), names)) if chunk.word(option.span) == "-r" => names,
                    _ => rest,
                };
                !names.is_empty()
                    && names.iter().all(|arg| match arg {
                        Arg::Word(word) => {
                            let name = chunk.word(word.span);
                            locals.iter().any(|local| local == name)
                        }
                        Arg::Assignment(_) => false,
                    })
            }
            "printf" => printf_writes(chunk, rest) && pure_args(),
            "[" | "test" => {
                pure_args() && tests_no_variable(chunk, rest) && tests_no_descriptor(chunk, rest)
            }
            _ => CONFINED_BUILTINS.contains(&name) && pure_args(),
        }
    }
}

/// Whether `redirect` may make a descriptor other than standard output a copy of it: by
/// copying it, or by opening it under a name such as `/dev/stdout`.
fn copies_stdout(chunk: &Chunk, redirect: &Redirect) -> bool {
    use ponsh_syntax::ast::RedirectOp;
    let text = match &redirect.target {
        RedirectTarget::Word(word) => match word.parts.as_slice() {
            [part] if matches!(part.kind, WordPartKind::Literal) => Some(chunk.word(part.span)),
            _ => None,
        },
        RedirectTarget::HereDoc(_) => None,
    };
    let (default, copies) = match redirect.op {
        // What is opened for reading cannot be written to.
        RedirectOp::Input
        | RedirectOp::HereString
        | RedirectOp::HereDoc
        | RedirectOp::HereDocStripTabs => return false,
        RedirectOp::OutputBoth | RedirectOp::AppendBoth => return text != Some("/dev/null"),
        RedirectOp::Output | RedirectOp::Append | RedirectOp::Clobber => {
            (1, text != Some("/dev/null"))
        }
        RedirectOp::ReadWrite => (0, text != Some("/dev/null")),
        RedirectOp::DupInput | RedirectOp::DupOutput => {
            // Another descriptor that is named by its number, or none.
            let other = text.is_some_and(|text| {
                let number = text.strip_suffix('-').unwrap_or(text);
                number != "1" && number.bytes().all(|byte| byte.is_ascii_digit())
            });
            (i32::from(redirect.op == RedirectOp::DupOutput), !other)
        }
    };
    let fd = match redirect.fd {
        Some(RedirectFd::Number(fd)) => i64::from(fd),
        Some(RedirectFd::Variable(_)) | None => i64::from(default),
    };
    fd != 1 && copies
}

/// Whether `simple` is `local`.
fn declares(chunk: &Chunk, simple: &SimpleCommand) -> bool {
    matches!(simple.args.first(), Some(Arg::Word(first)) if chunk.word(first.span) == "local")
}

/// What a word that `test` is given can be known to be before it is expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    /// One word that is not the operator `-v`.
    Fixed,
    /// One word, which may be anything.
    Single,
    /// Any number of words.
    Unknown,
}

/// Whether `test` with `args` is sure not to be asked whether a variable is set: the
/// index of an element is arithmetic, which can assign. It is asked that by `-v` and the
/// word after it, so neither two words of which nothing is known may follow each other,
/// nor may a word become several.
fn tests_no_variable(chunk: &Chunk, args: &[Arg]) -> bool {
    let operand = |arg: &Arg| {
        let Arg::Word(word) = arg else {
            return Operand::Unknown;
        };
        match word.parts.as_slice() {
            [first, ..] if matches!(first.kind, WordPartKind::Literal) => {
                let quoted = word.parts.iter().all(|part| match part.kind {
                    WordPartKind::Literal => !chunk
                        .word(part.span)
                        .bytes()
                        .any(|byte| EXPANDING.contains(&byte)),
                    WordPartKind::Escaped
                    | WordPartKind::SingleQuoted
                    | WordPartKind::DoubleQuoted(_) => true,
                    _ => false,
                });
                // Only text that is all there to see is known not to be the operator.
                match (quoted, word.parts.len()) {
                    (false, _) => Operand::Unknown,
                    (true, 1) if chunk.word(first.span) != "-v" => Operand::Fixed,
                    (true, _) => Operand::Single,
                }
            }
            [part] => match &part.kind {
                WordPartKind::SingleQuoted | WordPartKind::DoubleQuoted(_) => Operand::Single,
                // The number of arguments and the last status are numbers.
                WordPartKind::Param(param)
                    if param.op.is_none() && matches!(chunk.word(param.name), "#" | "?") =>
                {
                    Operand::Fixed
                }
                _ => Operand::Unknown,
            },
            _ => Operand::Unknown,
        }
    };
    let operands: Vec<Operand> = args.iter().map(operand).collect();
    !operands.contains(&Operand::Unknown)
        && !operands
            .windows(2)
            .any(|pair| pair == [Operand::Single, Operand::Single])
}

/// Whether `text`, a word as it is written, may name a file by which a descriptor can be looked
/// at: `/dev/stdout`, `/dev/fd/1`, `/proc/self/fd/1` and the like. In a directory that has
/// such files, a name that is not all there to see counts too.
fn names_descriptor(text: &str) -> bool {
    if !text.contains('/') {
        return false;
    }
    // Quotes do not matter to the name, but for those with escapes in them.
    let escapes = text.contains("$'");
    let text: String = text
        .chars()
        .filter(|quote| !matches!(quote, '"' | '\'' | '\\'))
        .collect();
    let plain = |part: &str| {
        !escapes
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-+,:=%".contains(&byte))
    };
    let mut parts = text.split('/').filter(|part| !matches!(*part, "" | "."));
    let goes_up = parts.clone().any(|part| part == "..");
    while let Some(directory) = parts.next() {
        let found = match directory {
            "dev" => parts.clone().next().is_some_and(|name| {
                !plain(name) || matches!(name, "stdin" | "stdout" | "stderr" | "fd")
            }),
            "proc" => parts
                .clone()
                .any(|name| !plain(name) || matches!(name, "fd" | "fdinfo")),
            _ => false,
        };
        if found || goes_up && matches!(directory, "dev" | "proc") {
            return true;
        }
    }
    false
}

/// Whether `test` with `args` is not seen to look at a descriptor by its name, which would tell
/// that standard output is not the pipe that a subshell writes to. A name that is compared as
/// text is no matter. One that comes out of a variable is not seen.
fn tests_no_descriptor(chunk: &Chunk, args: &[Arg]) -> bool {
    let compares = |arg: Option<&Arg>| match arg {
        Some(Arg::Word(word)) => matches!(chunk.word(word.span), "=" | "==" | "!="),
        _ => false,
    };
    !args.iter().enumerate().any(|(at, arg)| match arg {
        Arg::Word(word) => {
            names_descriptor(chunk.word(word.span))
                && !compares(args.get(at + 1))
                && !at
                    .checked_sub(1)
                    .is_some_and(|before| compares(args.get(before)))
        }
        Arg::Assignment(_) => false,
    })
}

/// Where a command stands in a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// It is one of the commands of the body, with nothing before it that decides whether
    /// it runs: what it declares is declared for all that follows.
    Body,
    /// It is within another command, which may not run it.
    Within,
}

/// Whether `text` can be the name of a variable that a confined function makes its own.
/// The variables that mean something to the shell are spelled in capitals, and giving one
/// of them a value may do more than that: none but `IFS` and `REPLY` is taken.
fn is_plain_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    let spelled = bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let plain = text.bytes().any(|byte| byte.is_ascii_lowercase());
    spelled && (plain || matches!(text, "IFS" | "REPLY"))
}

/// Whether `assignment` gives a whole variable one value that expanding changes nothing
/// for.
fn value_is_pure(purity: Purity, assignment: &Assignment) -> bool {
    match &assignment.value {
        AssignValue::Scalar(word) => assignment.subscript.is_none() && purity.word(word),
        AssignValue::Array(_) => false,
    }
}

/// The operators of `[[` that take their operands for arithmetic, which can assign.
const ARITHMETIC_TESTS: [&str; 6] = ["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];

/// Whether evaluating `test` leaves the shell as it was, and does not look at a descriptor by
/// its name: see [`tests_no_descriptor`]. A match against a regular expression leaves what
/// matched in a variable, and the index of an element that is asked for with `-v` is
/// arithmetic.
fn condition_is_pure(purity: Purity, test: &CondExpr) -> bool {
    let names_none = |word: &Word| !names_descriptor(purity.chunk.word(word.span));
    match test {
        CondExpr::Or(left, right) | CondExpr::And(left, right) => {
            condition_is_pure(purity, left) && condition_is_pure(purity, right)
        }
        CondExpr::Not(inner) | CondExpr::Group(inner) => condition_is_pure(purity, inner),
        CondExpr::Unary(operator, word) => {
            let operator = purity.chunk.word(*operator);
            operator != "-v"
                && (names_none(word) || matches!(operator, "-n" | "-z"))
                && purity.word(word)
        }
        CondExpr::Word(word) => purity.word(word),
        CondExpr::Binary(left, operator, right) => {
            let operator = purity.chunk.word(*operator);
            operator != "=~"
                && !ARITHMETIC_TESTS.contains(&operator)
                && (names_none(left) && names_none(right)
                    || !matches!(operator, "-ef" | "-nt" | "-ot"))
                && purity.word(left)
                && purity.word(right)
        }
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
fn lone_simple(list: &[ListItem]) -> Option<(&Command, &SimpleCommand)> {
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
        CommandKind::Simple(simple) if lone && simple.assignments.is_empty() => {
            Some((command, simple))
        }
        _ => None,
    }
}

/// Whether `printf` with the arguments `rest` is sure to write what it makes. With `-v` it
/// assigns that, and an option can only come first.
fn printf_writes(chunk: &Chunk, rest: &[Arg]) -> bool {
    match rest.first() {
        Some(Arg::Word(format)) => starts_as_operand(&chunk.source, format),
        Some(Arg::Assignment(_)) | None => false,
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
            // To a builtin that tells, this is a word like any other, and it is not expanded.
            Arg::Assignment(_) => false,
        }
    }

    fn word(self, word: &Word) -> bool {
        // Braces can make another name of one that is written without them: `$BASH{PID,x}`.
        let source: &[u8] = &self.chunk.source;
        let completed = matches!(word.parts.as_slice(), [_, _, ..])
            && word.parts.iter().any(|part| {
                matches!(part.kind, WordPartKind::Literal)
                    && part.span.bytes(source).contains(&b'{')
            })
            && word
                .parts
                .iter()
                .any(|part| bare_name(self.chunk, part).is_some());
        !completed && word.parts.iter().all(|part| self.part(part))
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
