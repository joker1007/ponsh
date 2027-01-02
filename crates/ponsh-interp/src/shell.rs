//! The state of a shell and access to its variables.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::Rc;
use std::time::Instant;

use ponsh_expand::arith::{self, ArithError, Element, Expr};
use ponsh_expand::split::Ifs;
use ponsh_pattern::Charset;
use ponsh_syntax::ast::{CaseChange, Command, HereDoc, ListItem, RedirectTarget};
use ponsh_syntax::{AliasTable, Expanded, ParseOptions, Replacements, Script, Span};
use ponsh_sys::Pid;

use crate::child_trap::ChildEnds;
use crate::computed::Computed;
use crate::expand::{CaseScope, change_case};
use crate::jobs::{Jobs, Process};
use crate::live::Live;
use crate::targets::{Assigned, Referent, Route};
use crate::util::{Bytes, FastMap, int_bytes, is_name, lossy, parse_int};
use crate::vars::{Temporary, Value, Var, Vars};

/// How deep subscripts may depend on each other, as expressions may in bash.
const MOST_SUBSCRIPTS: u32 = 1024;

/// What is going on while subscripts are worked out.
#[derive(Debug, Default)]
pub(crate) struct Subscripts {
    /// How many there are, each for the one before it.
    depth: u32,
    /// The depth of the expression of `let` in which the subscript of a reference is not
    /// expanded, if there is one.
    literal_at: Option<u32>,
    /// Why the last [`ArithError::stopped`] came about.
    pub(crate) stopped: Option<Flow>,
    /// Whether command and process substitutions run.
    substitutions: Substitutions,
}

/// Whether command and process substitutions run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Substitutions {
    #[default]
    Allowed,
    /// They end the expansion that they are in.
    Barred,
    /// They are barred, and one was met.
    Met,
}

/// Why execution left the normal path. The exit status is in [`Shell::status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// `break` out of this many loops.
    Break(u32),
    /// `continue` with the next iteration of the loop this many levels up.
    Continue(u32),
    /// `return` from the function or sourced file.
    Return,
    /// `exit`, or an error that ends the shell.
    Exit,
    /// An error that abandons the command line being run; the shell goes on with the next.
    Abort,
    /// Something was refused under `set -e`, as an assignment that cannot be made. It ends the
    /// shell, also where the status is tested; see [`Shell::refuse`].
    Refused,
    /// The interrupt key, which abandons all of the text that the shell was given, whatever
    /// it was running.
    Interrupt,
    /// Abandons the command line as `Abort` does, but from within `eval` and `source` too:
    /// there are too many calls within each other, and each level that went on would call as
    /// deep again, or a builtin was given more arguments than it takes.
    AbortAll,
}

/// Whether the person at the terminal knows of the stopped jobs, and may leave them behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobsTold {
    /// They were not told of, or another line ran since.
    No,
    /// The line that runs, or that ran last, listed them or did not end the shell for them.
    ByThisLine,
    /// The line before the one that runs did.
    ByLastLine,
}

/// The status that a trap being run found, which is what `exit` without a status gives there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrapStatus {
    /// No trap runs, or it is `DEBUG`: `exit` gives the status of the last command.
    None,
    /// The shell goes on after the trap.
    Passing(i32),
    /// The trap is `EXIT`: the status is also what an expansion that fails leaves.
    Ending(i32),
}

/// The result of running something: `Ok` when execution goes on with what follows.
pub(crate) type Exec<T = ()> = Result<T, Flow>;

/// Source text with the here-documents that were parsed from it.
///
/// Syntax trees refer to their source by offsets, so whoever runs a tree needs its chunk.
#[derive(Debug, Clone)]
pub(crate) struct Chunk {
    /// The source. It need not be text: only what the grammar gives a meaning to is ASCII.
    pub(crate) source: Rc<[u8]>,
    pub(crate) heredocs: Rc<[HereDoc]>,
    /// How many lines come before its first one, for `LINENO`.
    pub(crate) lines_before: i64,
    /// What the characters were when it was read, which `$'\u...'` in it is a matter of.
    pub(crate) charset: Charset,
    /// What the source was read from, if aliases were to be replaced in it.
    pub(crate) written: Option<Rc<Written>>,
}

/// What was written where a source has the values of aliases. It is what lines are counted in.
#[derive(Debug)]
pub(crate) struct Written {
    text: Rc<[u8]>,
    replacements: Replacements,
}

impl Written {
    /// Where `offset` of the source is in the text.
    fn offset(&self, offset: u32) -> u32 {
        let written = self.replacements.written(offset as usize);
        u32::try_from(written).unwrap_or(u32::MAX)
    }
}

/// Where in which text the command being run is.
#[derive(Debug, Clone)]
pub(crate) struct Position {
    /// An offset and how many line breaks come before it, as they were last counted. The
    /// next ones are counted from there, so that a long script is not read for every line.
    pub(crate) counted: Cell<(u32, i64)>,
    pub(crate) source: Rc<[u8]>,
    /// What the source was read from, as in a [`Chunk`].
    pub(crate) written: Option<Rc<Written>>,
    pub(crate) offset: u32,
    /// Where the command ends.
    pub(crate) end: u32,
    /// How many lines come before the first one of the text: the text of `eval` or of a trap
    /// is numbered from the line where it runs.
    pub(crate) lines_before: i64,
}

/// A command that a trap comes in front of or after. How it is shown is worked out only when
/// `BASH_COMMAND` asks for it.
#[derive(Debug, Clone)]
pub(crate) enum Interrupted {
    /// The command at `range` of `source`.
    Source {
        source: Rc<[u8]>,
        /// The here-documents of the source, if they are known.
        heredocs: Option<Rc<[HereDoc]>>,
        range: Range<usize>,
    },
    /// A part of a command, as it is shown.
    Text(Bytes),
}

impl Interrupted {
    /// The text of the command as `BASH_COMMAND` has it: the whole of a simple command, and
    /// of a loop or a `case` only what comes before its body.
    pub(crate) fn text(&self, options: ParseOptions) -> Bytes {
        let (source, heredocs, range) = match self {
            Interrupted::Text(text) => return text.clone(),
            Interrupted::Source {
                source,
                heredocs,
                range,
            } => (source, heredocs.as_deref().unwrap_or_default(), range),
        };
        let written = source.get(range.clone()).unwrap_or_default();
        // The texts of the here-documents come after the line that the command is on.
        let mut text = written.to_vec();
        let mut documents = 0;
        for document in heredocs {
            let body = document.body.span.start as usize..document.terminator.end as usize;
            if range.contains(&(document.delimiter.span.start as usize)) && body.start >= range.end
            {
                text.push(b'\n');
                text.extend_from_slice(source.get(body).unwrap_or_default());
                documents += 1;
            }
        }
        let shown = ponsh_syntax::parse_with(&text, options)
            .ok()
            .and_then(|script| {
                let [item] = script.items.as_slice() else {
                    return None;
                };
                let command = &item.list.first.first;
                let wanted = command
                    .redirects
                    .iter()
                    .filter(|redirect| matches!(redirect.target, RedirectTarget::HereDoc(_)));
                (wanted.count() <= documents)
                    .then(|| crate::shown::head(command, &script.heredocs, &text))
            });
        shown.unwrap_or_else(|| written.to_vec())
    }
}

impl Position {
    /// The start of `source`, in front of which there are `lines_before`.
    pub(crate) fn new(source: Rc<[u8]>, lines_before: i64) -> Self {
        Position {
            source,
            written: None,
            offset: 0,
            end: 0,
            lines_before,
            counted: Cell::new((0, 0)),
        }
    }

    /// Whether `chunk` was read from the same text, in which aliases were to be replaced.
    pub(crate) fn is_in_text_of(&self, chunk: &Chunk) -> bool {
        match (&self.written, &chunk.written) {
            (Some(own), Some(other)) => Rc::ptr_eq(&own.text, &other.text),
            _ => false,
        }
    }

    /// Goes on to `chunk`, the next line of the text.
    pub(crate) fn enter(&mut self, chunk: &Chunk) {
        // Without aliases every line has the same source.
        if let Some(written) = &self.written {
            (self.offset, self.end) = (written.offset(self.offset), written.offset(self.end));
        } else if chunk.written.is_none() {
            return;
        }
        if chunk.written.is_some() {
            (self.offset, self.end) = (0, 0);
        }
        self.source = Rc::clone(&chunk.source);
        self.written.clone_from(&chunk.written);
    }

    /// How many line breaks were written before `offset`.
    pub(crate) fn breaks_before(&self, offset: u32) -> i64 {
        let (text, offset) = match &self.written {
            Some(written) => (&written.text, written.offset(offset)),
            None => (&self.source, offset),
        };
        let (counted, breaks) = self.counted.get();
        let between = |from: u32, to: u32| {
            let end = text.len();
            let text = &text[(from as usize).min(end)..(to as usize).min(end)];
            let found = memchr::memchr_iter(b'\n', text).count();
            i64::try_from(found).unwrap_or(i64::MAX)
        };
        let breaks = if offset >= counted {
            breaks.saturating_add(between(counted, offset))
        } else if offset > counted / 2 {
            breaks - between(offset, counted)
        } else {
            between(0, offset)
        };
        self.counted.set((offset, breaks));
        breaks
    }
}

/// The commands of a substitution, in the text of a [`Chunk`].
#[derive(Debug, Clone)]
pub(crate) enum Commands<'a> {
    /// They were read as they are written at `text`, where aliases are to be replaced now.
    Written {
        list: &'a [ListItem],
        text: Range<usize>,
    },
    /// They were read with the aliases of this moment.
    Read(&'a [ListItem]),
    /// The text at this place is still to be read, line by line.
    Text(Range<usize>),
}

impl<'a> Commands<'a> {
    /// The commands `list` of the substitution at `span`, such as `$(...)` or `<(...)`.
    pub(crate) fn written(list: &'a [ListItem], span: Span) -> Self {
        let span = span.range();
        Commands::Written {
            list,
            text: span.start + 2..span.end - 1,
        }
    }
}

impl Chunk {
    /// The chunk of `script`, which was parsed from `source`. Takes its here-documents.
    pub(crate) fn new(
        source: Rc<[u8]>,
        script: &mut Script,
        lines_before: i64,
        charset: Charset,
    ) -> Self {
        Chunk {
            source,
            heredocs: Rc::from(std::mem::take(&mut script.heredocs)),
            lines_before,
            charset,
            written: None,
        }
    }

    /// The chunk and the commands of `expanded`, which was read in `text`.
    pub(crate) fn expanded(
        expanded: Expanded,
        text: &Rc<[u8]>,
        lines_before: i64,
        charset: Charset,
    ) -> (Self, Script) {
        let mut script = expanded.script;
        let written = Written {
            text: Rc::clone(text),
            replacements: expanded.replacements,
        };
        let mut chunk = Chunk::new(expanded.text, &mut script, lines_before, charset);
        chunk.written = Some(Rc::new(written));
        (chunk, script)
    }

    /// Where `offset` of the source is in what was written.
    pub(crate) fn written_offset(&self, offset: u32) -> u32 {
        let written = self.written.as_ref();
        written.map_or(offset, |written| written.offset(offset))
    }

    /// The text at `span`, where the grammar has a name or an operator. What is not text
    /// there is neither, and comes back empty.
    pub(crate) fn word(&self, span: Span) -> &str {
        std::str::from_utf8(span.bytes(&self.source)).unwrap_or_default()
    }
}

/// A shell function.
#[derive(Debug)]
pub(crate) struct Function {
    pub(crate) name: Bytes,
    pub(crate) chunk: Chunk,
    pub(crate) body: Command,
    /// How many line breaks come before the body in the source.
    pub(crate) breaks: i64,
    /// The file it was defined in, or the name of the shell.
    pub(crate) file: Bytes,
}

/// A file that `.` is reading.
#[derive(Debug, Clone)]
pub(crate) struct SourceFile {
    pub(crate) path: Bytes,
    /// The line it is read from.
    pub(crate) line: i64,
    /// How many functions were running when it was opened.
    pub(crate) calls: usize,
}

/// One of the calls that led to where the shell is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame<'a> {
    /// What `FUNCNAME` shows for it.
    pub(crate) name: &'a [u8],
    /// The file that the commands are in.
    pub(crate) file: &'a [u8],
    /// The line it was called from.
    pub(crate) line: i64,
}

impl Function {
    /// Its frame for a call from `line`.
    fn frame(&self, line: i64) -> Frame<'_> {
        Frame {
            name: &self.name,
            file: &self.file,
            line,
        }
    }
}

impl SourceFile {
    fn frame(&self) -> Frame<'_> {
        Frame {
            name: SOURCE_FRAME,
            file: &self.path,
            line: self.line,
        }
    }
}

/// The frame of the script `file`, which was not called from any line.
fn script_frame(file: &[u8]) -> Frame<'_> {
    Frame {
        name: SCRIPT_FRAME,
        file,
        line: 0,
    }
}

/// The name of a file read by `.` among those of the functions.
const SOURCE_FRAME: &[u8] = b"source";

/// The name of the script among those of the functions.
const SCRIPT_FRAME: &[u8] = b"main";

/// A command that `coproc` started, with the pipes to and from it.
#[derive(Debug, Clone)]
pub(crate) struct Coprocess {
    pub(crate) pid: ponsh_sys::Pid,
    /// The array that holds the descriptors.
    pub(crate) name: String,
    /// The end the shell reads of the pipe from the command, and the end it writes of the
    /// pipe to it; `None` once the script has closed it or put something else there.
    pub(crate) fds: [Option<ponsh_sys::Fd>; 2],
}

/// The options of `set`.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is an independent shell option"
)]
pub(crate) struct Options {
    pub(crate) allexport: bool,
    /// Braces are expanded.
    pub(crate) braceexpand: bool,
    pub(crate) errexit: bool,
    /// Functions and subshells take over the trap for `ERR`.
    pub(crate) errtrace: bool,
    /// Functions, files that `.` reads and subshells take over the traps for `DEBUG` and
    /// `RETURN`.
    pub(crate) functrace: bool,
    /// References to the history are expanded in the lines that are typed.
    pub(crate) histexpand: bool,
    /// The lines that are typed go into the history.
    pub(crate) history: bool,
    pub(crate) noclobber: bool,
    /// Nothing runs: what follows is only read.
    pub(crate) noexec: bool,
    pub(crate) noglob: bool,
    pub(crate) nounset: bool,
    /// Job control: every command gets a process group of its own.
    pub(crate) monitor: bool,
    pub(crate) pipefail: bool,
    pub(crate) verbose: bool,
    pub(crate) xtrace: bool,
}

/// The options of `shopt`.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is an independent shell option"
)]
pub(crate) struct Shopts {
    pub(crate) dotglob: bool,
    pub(crate) extglob: bool,
    pub(crate) failglob: bool,
    pub(crate) globstar: bool,
    pub(crate) nocaseglob: bool,
    pub(crate) nocasematch: bool,
    pub(crate) nullglob: bool,
    pub(crate) expand_aliases: bool,
    pub(crate) lastpipe: bool,
    pub(crate) inherit_errexit: bool,
    pub(crate) execfail: bool,
}

/// The key of an array element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    Index(i64),
    Text(Bytes),
}

/// What [`Shell::find_element`] found for a name and a subscript.
struct FoundElement {
    /// The value; `None` if the element is not set.
    value: Option<Bytes>,
    place: Place,
}

/// Where a subscript leads.
#[derive(Clone, Copy)]
enum Place {
    /// The subscript was evaluated, to this index.
    Index(i64),
    /// The subscript is itself the key of an associative array.
    Key,
    /// The name is a reference that leads to no variable, so the subscript was not looked at.
    Nowhere,
}

/// A shell: its variables, functions, options and what it is doing.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the process, not a state to choose among"
)]
pub struct Shell {
    pub(crate) vars: Vars,
    pub(crate) functions: FastMap<Bytes, Rc<Function>>,
    pub(crate) aliases: AliasTable,
    /// `$1` and up.
    pub(crate) positional: Vec<Bytes>,
    /// Whether `set` gave them anew, outside functions, in the file that `.` reads.
    pub(crate) positional_set: bool,
    /// The status that the last `return` found, for the trap that runs after it.
    pub(crate) status_before_return: i32,
    /// `$0`.
    pub(crate) name: Bytes,
    /// `$?`.
    pub(crate) status: i32,
    /// `$_`: the last argument of the last simple command.
    pub(crate) last_argument: Bytes,
    /// Room for the next `last_argument`, so that a long one is not allocated each time.
    pub(crate) spare_argument: Bytes,
    /// What the trap being run found.
    pub(crate) trap_status: TrapStatus,
    /// Whether the stopped jobs were told of, so that the shell may end.
    pub(crate) jobs_told: JobsTold,
    /// Whether what runs is a line that was typed, and not what the shell runs of itself,
    /// such as `PROMPT_COMMAND`, a hook or a widget.
    pub(crate) typed_line: bool,
    /// Whether the commands that run were given input of their own, by a redirection or a
    /// pipe, that those in the background may read.
    pub(crate) input_given: bool,
    /// `$!`.
    pub(crate) last_background: Option<Pid>,
    /// `$$`: the process that started as this shell, even inside a subshell.
    pub(crate) pid: Pid,
    pub(crate) options: Options,
    pub(crate) shopts: Shopts,
    /// The commands of `trap`, by condition: `EXIT`, `ERR` or a signal name.
    pub(crate) traps: BTreeMap<String, Bytes>,
    /// Whether the `EXIT` trap that is set has begun to run. It is still listed then.
    pub(crate) exit_trap_ran: bool,
    /// The descriptors the shell keeps where a script does not see them.
    pub(crate) own_fds: crate::redirect::OwnFds,
    /// How the shell looks into the pipes that `read` reads. Apart from the rest, which every
    /// command uses and is to stay close together.
    pub(crate) peeking: Box<crate::builtins::read::Peeking>,
    /// The options that `setopt` turned on, by their names in zsh.
    pub(crate) zsh_options: std::collections::BTreeSet<&'static str>,
    /// The builtins that `enable -n` turned off.
    pub(crate) disabled_builtins: std::collections::BTreeSet<Bytes>,
    /// For each function being run, the options to put back when it returns, if it asked
    /// for that with `local -`.
    pub(crate) local_options: Vec<Option<Options>>,
    /// The coprocesses that run.
    pub(crate) coprocesses: Vec<Coprocess>,
    /// The functions that `readonly -f` keeps from being changed or removed.
    pub(crate) readonly_functions: std::collections::BTreeSet<Bytes>,
    /// The functions that programs started by the shell are given, as `export -f` asks.
    pub(crate) exported_functions: std::collections::BTreeSet<Bytes>,
    /// The traps of the shell a subshell came from, which `trap` lists until the subshell
    /// sets one of its own.
    pub(crate) parent_traps: Option<BTreeMap<String, Bytes>>,
    /// Whether a `DEBUG` trap is set, which runs before every simple command and at the head
    /// of most compound ones.
    pub(crate) debug_armed: bool,
    /// Whether the `DEBUG` trap has run for the next simple command or pipeline already: the
    /// shell that made this process ran it.
    pub(crate) debug_ran: bool,
    /// The command a trap interrupted, for `BASH_COMMAND` while the trap runs.
    pub(crate) trap_command: Option<Interrupted>,
    /// How deep the commands that run are within others, for `set -x` to show; see
    /// [`Shell::nested`].
    pub(crate) trace_depth: u32,
    /// The lines the running functions were called from, innermost last.
    pub(crate) call_lines: Vec<i64>,
    /// How many subshells deep this process is.
    pub(crate) subshell_depth: u32,
    /// How many enclosing constructs test the status, which keeps `set -e` from acting.
    pub(crate) no_errexit: u32,
    /// Whether `set -e` does not end the shell for what is refused; see [`Shell::refuse`].
    pub(crate) refusals_pass: bool,
    /// Whether programs are looked for where the system keeps its own, for `command -p`,
    /// and not in `PATH`.
    pub(crate) standard_path: bool,
    /// Which operands of the `unset` that is about to run have a subscript that was expanded as
    /// one, and is not expanded again. Each is counted from the last argument, which is 1.
    pub(crate) expanded_keys: Vec<usize>,
    /// The functions being run, innermost last.
    pub(crate) call_stack: Vec<Rc<Function>>,
    /// Whether a trap for a signal is set, so that arrived signals have to be looked for.
    pub(crate) traps_armed: bool,
    /// Whether signals that would end the shell are caught, for the `EXIT` trap to run first.
    pub(crate) ending_armed: bool,
    /// Whether this process was made to run something in the background, and began by ignoring the
    /// keys that end what is in the foreground. Traps of the shell it came from do not change that.
    pub(crate) ignores_keys: bool,
    /// Whether this process runs a command substitution of a shell with job control.
    pub(crate) substitutes_with_jobs: bool,
    /// Whether this is an interactive shell that runs commands, which the interrupt key ends.
    /// [`Shell::interruptible`] says so.
    pub(crate) line_runs: bool,
    /// Where `getopts` stopped.
    pub(crate) getopts_state: crate::builtins::GetoptsState,
    pub(crate) loop_depth: u32,
    /// How many loops run, also those around the function that does.
    pub(crate) loops_running: u32,
    /// Whether `mapfile` runs its callback, which it does once for so many lines.
    pub(crate) calls_back: bool,
    /// How many `.` files are being read.
    pub(crate) source_depth: u32,
    /// The directories of `pushd`, most recent last. The current directory is not in it.
    pub(crate) dir_stack: Vec<Bytes>,
    /// The commands that were typed, once something has asked for them.
    pub(crate) history: Option<ponsh_history::History>,
    /// What the line editor is set up with.
    pub(crate) line: crate::line::Line,
    /// What `complete` has set up.
    pub(crate) completions: crate::complete::Completions,
    /// The files being read by `.`, innermost last.
    pub(crate) sources: Vec<SourceFile>,
    /// The file the shell was started with, if it was.
    pub(crate) script: Option<Bytes>,
    /// The options of `set -o` that are kept and have no effect.
    pub(crate) other_options: BTreeMap<&'static str, bool>,
    /// Whether `posix` is on among those, which is asked for each time something is parsed.
    pub(crate) posix: bool,
    /// The options of `shopt` that are kept and have no effect.
    pub(crate) other_shopts: BTreeMap<&'static str, bool>,
    /// The commands that run in the background or are stopped.
    pub(crate) jobs: Jobs,
    /// Whether a person types the commands; see [`Shell::set_interactive`].
    pub(crate) interactive: bool,
    /// Whether this is such a shell or a copy of one.
    pub(crate) from_interactive: bool,
    /// The terminal of an interactive shell, or the one that a script with job control hands to
    /// its jobs, if it has one.
    pub(crate) terminal: Option<ponsh_sys::Fd>,
    /// Whether a script has looked for its terminal; see [`Shell::terminal_for_job`].
    pub(crate) terminal_sought: bool,
    /// The process group of the shell where it has a terminal, which has that while no job does.
    pub(crate) group: Pid,
    /// The process group the shell was in before it made its own, to go back to.
    pub(crate) original_group: Option<Pid>,
    /// The modes the terminal was in when the shell became interactive.
    pub(crate) modes: Option<ponsh_sys::TerminalModes>,
    /// How the next simple command is started, if it is a program.
    pub(crate) next_spawn: crate::exec::Spawn,
    /// What this process was made for.
    pub(crate) enclosure: crate::exec::Enclosure,
    /// What the builtin of a command substitution that runs without a subshell has
    /// written; `None` while builtins write to standard output.
    pub(crate) captured: RefCell<Option<Bytes>>,
    /// The file that standard output is while a function runs in the shell for a command
    /// substitution.
    pub(crate) capturing: Option<crate::capture::Capturing>,
    /// The environment that the last program got.
    pub(crate) environment: RefCell<Option<crate::exec::KeptEnvironment>>,
    /// The same for a program that stands for the shell as far as `SHLVL` goes.
    pub(crate) environment_in_place: RefCell<Option<crate::exec::KeptEnvironment>>,
    /// The last processes of jobs that are gone from the table, with their status.
    pub(crate) finished: Vec<(Pid, i32)>,
    /// How many children run with nothing waiting for them; see `reap`.
    pub(crate) unreaped: usize,
    /// The commands of pipelines whose last command runs in the shell right now, those of the
    /// outermost pipeline first. What the shell collects of them meanwhile is noted here.
    pub(crate) ahead: Vec<Process>,
    /// The children that the `CHLD` trap is still to run for.
    pub(crate) child_ends: ChildEnds,
    /// Which children those are, in an interactive shell; see `collect_children`.
    pub(crate) unwatched: Vec<Pid>,
    /// Where commands were found in `PATH`.
    pub(crate) command_paths: FastMap<Bytes, Bytes>,
    paths_stamp: u64,
    /// Parsed arithmetic expressions, by their text.
    pub(crate) arith_cache: FastMap<Bytes, Rc<Expr>>,
    /// The statuses of the commands of the last pipeline. Empty after a single command,
    /// whose status is then the only element of `PIPESTATUS`.
    pub(crate) pipestatus: Vec<i32>,
    /// Whether the shell runs the argument of `-c`.
    pub(crate) command_string: bool,
    /// The argument of `-c`.
    pub(crate) command_text: Option<Bytes>,
    /// The arguments of the shell, once something has asked for them; see `computed`.
    pub(crate) first_arguments: OnceCell<Vec<Bytes>>,
    /// The computed variables that were unset.
    pub(crate) forgotten: Vec<Computed>,
    /// The variables that were unset though they are always computed. Only `declare -p` asks.
    pub(crate) unset_names: Vec<String>,
    /// The status of the last command substitution of the command being expanded.
    pub(crate) substitution_status: Option<i32>,
    pub(crate) subscripts: Subscripts,
    /// Whether this process is a subshell of the shell that was started.
    pub(crate) subshell: bool,
    /// Whether the shell was started as a login shell.
    pub(crate) login: bool,
    /// The startup file that is being read, which is what its mistakes are reported
    /// under in place of the name of the shell.
    pub(crate) startup_file: Option<Bytes>,
    /// Descriptors of process substitutions, to close when the command has run.
    pub(crate) process_fds: Vec<ponsh_sys::Fd>,
    /// The command being run, for `LINENO`.
    pub(crate) position: Option<Position>,
    ifs: Rc<Ifs>,
    ifs_stamp: u64,
    started: Instant,
    /// What `SECONDS` and `RANDOM` are worked out from.
    pub(crate) live: Live,
    /// The traps for `DEBUG`, `ERR` and `RETURN` that run, innermost last. None of them runs
    /// within itself.
    pub(crate) running_traps: Vec<&'static str>,
}

/// What the last command left in `$?` and `$_`: see [`Shell::outcome`].
#[derive(Debug, Clone)]
pub struct Outcome {
    status: i32,
    last_argument: Bytes,
}

/// Where `command -p` looks for programs.
pub(crate) const STANDARD_PATH: &[u8] = b"/bin:/usr/bin";

/// Where commands are looked for if the environment does not say. The programs that the shell
/// starts are not told.
const DEFAULT_PATH: &[u8] = b"/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The version of bash whose language and builtins this shell follows.
pub(crate) const BASH_VERSION: &str = "5.2.0(1)-release";

impl Shell {
    /// Creates a shell named `name` with the positional parameters `args`. Its variables
    /// start as the environment of the process.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "one line for each field")]
    pub fn new(name: Vec<u8>, args: Vec<Vec<u8>>) -> Self {
        let (vars, functions) = Self::read_environment();
        let pid = ponsh_sys::pid();
        let mut shell = Shell {
            vars,
            functions: FastMap::default(),
            aliases: AliasTable::new(),
            positional: args,
            positional_set: false,
            status_before_return: 0,
            name,
            status: 0,
            last_argument: Bytes::new(),
            spare_argument: Bytes::new(),
            trap_status: TrapStatus::None,
            jobs_told: JobsTold::No,
            typed_line: false,
            input_given: false,
            last_background: None,
            pid,
            options: Options {
                braceexpand: true,
                ..Options::default()
            },
            shopts: Shopts::default(),
            traps: BTreeMap::new(),
            own_fds: crate::redirect::OwnFds::default(),
            peeking: Box::default(),
            zsh_options: crate::builtins::ZSH_OPTIONS_ON.into_iter().collect(),
            disabled_builtins: std::collections::BTreeSet::new(),
            local_options: Vec::new(),
            coprocesses: Vec::new(),
            readonly_functions: std::collections::BTreeSet::new(),
            exported_functions: std::collections::BTreeSet::new(),
            parent_traps: None,
            debug_armed: false,
            exit_trap_ran: false,
            debug_ran: false,
            trace_depth: 0,
            trap_command: None,
            call_lines: Vec::new(),
            subshell_depth: 0,
            no_errexit: 0,
            refusals_pass: false,
            standard_path: false,
            expanded_keys: Vec::new(),
            call_stack: Vec::new(),
            traps_armed: false,
            ending_armed: false,
            ignores_keys: false,
            substitutes_with_jobs: false,
            line_runs: false,
            getopts_state: crate::builtins::GetoptsState::default(),
            loop_depth: 0,
            loops_running: 0,
            calls_back: false,
            source_depth: 0,
            dir_stack: Vec::new(),
            history: None,
            jobs: Jobs::default(),
            interactive: false,
            from_interactive: false,
            terminal: None,
            terminal_sought: false,
            group: 0,
            original_group: None,
            line: crate::line::Line::default(),
            completions: crate::complete::Completions::default(),
            sources: Vec::new(),
            script: None,
            other_options: crate::builtins::OTHER_SET_OPTIONS.iter().copied().collect(),
            posix: false,
            other_shopts: crate::builtins::OTHER_SHOPTS.iter().copied().collect(),
            modes: None,
            next_spawn: crate::exec::Spawn::default(),
            enclosure: crate::exec::Enclosure::default(),
            captured: RefCell::new(None),
            capturing: None,
            environment: RefCell::new(None),
            environment_in_place: RefCell::new(None),
            finished: Vec::new(),
            unreaped: 0,
            ahead: Vec::new(),
            child_ends: ChildEnds::default(),
            unwatched: Vec::new(),
            command_paths: FastMap::default(),
            paths_stamp: 0,
            arith_cache: FastMap::default(),
            pipestatus: Vec::new(),
            command_string: false,
            command_text: None,
            first_arguments: OnceCell::new(),
            forgotten: Vec::new(),
            unset_names: Vec::new(),
            substitution_status: None,
            subscripts: Subscripts::default(),
            subshell: false,
            login: false,
            startup_file: None,
            process_fds: Vec::new(),
            position: None,
            ifs: Rc::new(Ifs::default()),
            ifs_stamp: u64::MAX,
            started: Instant::now(),
            live: Live::new(pid.unsigned_abs()),
            running_traps: Vec::new(),
        };
        shell.init_vars();
        for (name, definition) in functions {
            shell.import_function(&name, &definition);
        }
        shell
    }

    /// The variables of the environment, and the names and definitions of the functions in it.
    fn read_environment() -> (Vars, Vec<(Bytes, Bytes)>) {
        let mut vars = Vars::default();
        let mut functions = Vec::new();
        for (key, value) in std::env::vars_os() {
            let key = key.into_vec();
            // The way bash hands a function on to the shells it starts.
            let function = key.strip_prefix(b"BASH_FUNC_");
            if let Some(name) = function.and_then(|name| name.strip_suffix(b"%%")) {
                functions.push((name.to_vec(), value.into_vec()));
            } else if is_name(&key) {
                let var = vars.entry(&String::from_utf8_lossy(&key));
                var.value = Some(Value::Scalar(value.into_vec()));
                var.exported = true;
                vars.exports_changed();
            }
        }
        (vars, functions)
    }

    fn init_vars(&mut self) {
        let set = |shell: &mut Shell, name: &str, value: Bytes| {
            shell.vars.entry(name).value = Some(Value::Scalar(value));
        };
        self.init_live();
        set(self, "IFS", b" \t\n".to_vec());
        set(self, "OPTIND", b"1".to_vec());
        let arch = std::env::consts::ARCH;
        let system = match std::env::consts::OS {
            "linux" => "linux-gnu",
            other => other,
        };
        set(self, "HOSTTYPE", arch.as_bytes().to_vec());
        set(self, "OSTYPE", system.as_bytes().to_vec());
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname");
        let host = host.map_or_else(|_| "localhost".to_owned(), |host| host.trim().to_owned());
        set(self, "HOSTNAME", host.into_bytes());
        set(self, "MACHTYPE", format!("{arch}-pc-{system}").into_bytes());
        // Scripts ask these whether the shell is new enough for what they do.
        set(self, "BASH_VERSION", BASH_VERSION.as_bytes().to_vec());
        let machine = format!("{arch}-pc-{system}");
        let version = ["5", "2", "0", "1", "release", machine.as_str()];
        let version = (0..).zip(version.map(|part| part.as_bytes().to_vec()));
        self.vars.entry("BASH_VERSINFO").value = Some(Value::Indexed(version.collect()));
        self.vars.entry("BASH_VERSINFO").readonly = true;
        if let Ok(program) = std::env::current_exe() {
            set(self, "BASH", program.as_os_str().as_bytes().to_vec());
        }
        set(
            self,
            "PONSH_VERSION",
            env!("CARGO_PKG_VERSION").as_bytes().to_vec(),
        );
        set(self, "PPID", int_bytes(i64::from(ponsh_sys::parent_pid())));
        let (uid, euid) = ponsh_sys::user_ids();
        set(self, "UID", int_bytes(i64::from(uid)));
        set(self, "EUID", int_bytes(i64::from(euid)));
        if self.vars.get("PS4").is_none() {
            set(self, "PS4", b"+ ".to_vec());
        }
        if let Some(inherited) = self.vars.get("_").and_then(Var::scalar) {
            self.last_argument = inherited.to_vec();
        }
        if self.vars.get("PATH").is_none() {
            set(self, "PATH", DEFAULT_PATH.to_vec());
        }
        let level = self.vars.get("SHLVL").and_then(Var::scalar);
        let level = level.and_then(parse_int).unwrap_or(0).saturating_add(1);
        set(self, "SHLVL", int_bytes(level));
        self.vars.set_exported("SHLVL", true);
        // PWD is trusted only if it names the current directory, as a logical path may.
        let actual = std::env::current_dir().ok();
        let inherited = self
            .vars
            .get("PWD")
            .and_then(Var::scalar)
            .map(<[u8]>::to_vec);
        let trusted = inherited.filter(|path| {
            let path = std::path::Path::new(std::ffi::OsStr::from_bytes(path));
            path.is_absolute() && path.canonicalize().ok().as_deref() == actual.as_deref()
        });
        let pwd = trusted
            .or_else(|| actual.map(|path| path.into_os_string().into_vec()))
            .unwrap_or_else(|| b"/".to_vec());
        let var = self.vars.entry("PWD");
        var.value = Some(Value::Scalar(pwd));
        var.exported = true;
        self.vars.exports_changed();
    }

    /// What `$?` and `$_` stand for, to put back with [`Shell::restore_outcome`] after commands
    /// that nobody typed.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        Outcome {
            status: self.status,
            last_argument: self.last_argument.clone(),
        }
    }

    /// Makes `$?` and `$_` what they were when `outcome` was taken.
    pub fn restore_outcome(&mut self, outcome: Outcome) {
        self.status = outcome.status;
        self.last_argument = outcome.last_argument;
    }

    /// The exit status of the last command.
    #[must_use]
    pub fn status(&self) -> i32 {
        self.status
    }

    /// Writes a message to standard error, prefixed with the shell's name.
    pub(crate) fn report(&self, message: fmt::Arguments<'_>) {
        // What a signal made fail that is about to end the shell is no error.
        if self.is_told_to_end() {
            return;
        }
        let text = match &self.position {
            Some(_) => format!(
                "{}: line {}: {message}\n",
                lossy(self.file_of_errors()),
                self.line_number()
            ),
            None => format!("{}: {message}\n", lossy(&self.name)),
        };
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, text.as_bytes());
    }

    /// The file that a message about an error names. As in bash, a shell that somebody types to
    /// gives its own name, also for what it has read from a file.
    fn file_of_errors(&self) -> &[u8] {
        match &self.startup_file {
            Some(file) => file,
            None if self.from_interactive => &self.name,
            None => self.current_file(),
        }
    }

    /// Reports `message` and abandons the command line with status 1.
    pub(crate) fn fail<T>(&mut self, message: fmt::Arguments<'_>) -> Exec<T> {
        self.report(message);
        self.status = 1;
        Err(Flow::Abort)
    }

    /// Reports `error`, and abandons what runs because of it: the command line, or the shell if
    /// it is for want of a value under `set -u`.
    pub(crate) fn fail_for<T>(&mut self, error: &ArithError) -> Exec<T> {
        if error.is_stopped() {
            return Err(self.subscripts.stopped.take().unwrap_or(Flow::Abort));
        }
        if error.is_unset() {
            self.report(format_args!("{error}"));
            return Err(self.end_for_unset());
        }
        self.report(format_args!("{error}"));
        if error.is_refused() {
            self.refuse()?;
        }
        self.status = 1;
        Err(Flow::Abort)
    }

    /// Has a command fail that could not assign to a variable, or for which `${!name}` leads to
    /// nothing or `${#name[@]}` has nothing to count, after a report. What else becomes of the
    /// command is up to the caller. Under `set -e` this ends the shell, as in bash, also where the
    /// status of the command is tested. The exceptions are a command behind `command`, and the
    /// text of `eval` or of a file that is read if the status of that is tested: what fails there
    /// is a command like any other.
    ///
    /// The shell ends with the status that `$?` has at that point, if that is not 0. So the caller
    /// must not have set the status for the failure.
    pub(crate) fn refuse(&mut self) -> Exec {
        if self.options.errexit && !self.refusals_pass {
            if self.status == 0 {
                self.status = 1;
            }
            return Err(Flow::Refused);
        }
        self.status = 1;
        Ok(())
    }

    /// The field separators in effect.
    pub(crate) fn ifs(&mut self) -> Rc<Ifs> {
        let stamp = self.vars.watched_changes();
        if self.ifs_stamp != stamp {
            self.ifs = Rc::new(match self.vars.get("IFS").and_then(Var::scalar) {
                Some(value) => Ifs::new(value),
                None => Ifs::default(),
            });
            self.ifs_stamp = stamp;
        }
        Rc::clone(&self.ifs)
    }

    /// Forgets where commands were found if `PATH` may have changed since they were.
    pub(crate) fn refresh_command_paths(&mut self) {
        let stamp = self.vars.watched_changes();
        if self.paths_stamp != stamp {
            self.command_paths.clear();
            self.paths_stamp = stamp;
        }
    }

    /// The value of the variable `name` as a string, if it is set. A reference to an element
    /// has none here: see [`Shell::scalar_value`].
    pub(crate) fn lookup(&self, name: &str) -> Option<Cow<'_, [u8]>> {
        let dynamic = match name {
            "RANDOM" | "SECONDS" if self.vars.is_live(name) => self.live_number(name),
            "BASHPID" => i64::from(ponsh_sys::pid()),
            "LINENO" => self.line_number(),
            "EPOCHSECONDS" => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| {
                    i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
                }),
            // Outside functions there are no names, also in a file that is being read.
            "FUNCNAME" if self.call_stack.is_empty() => return None,
            "FUNCNAME" => return Some(Cow::Borrowed(self.innermost_frame()?.name)),
            "BASH_SOURCE" => return Some(Cow::Borrowed(self.innermost_frame()?.file)),
            "PIPESTATUS" => i64::from(self.pipestatus.first().copied().unwrap_or(self.status)),
            "SHELLOPTS" => return Some(Cow::Owned(self.shell_options().into_bytes())),
            "BASHOPTS" => return Some(Cow::Owned(self.shopt_options().into_bytes())),
            "BASH_SUBSHELL" => i64::from(self.subshell_depth),
            "BASH_COMMAND" => {
                let text = self.interrupted(None).text(self.parse_options());
                return Some(Cow::Owned(text));
            }
            "EPOCHREALTIME" => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let now = now.unwrap_or_default();
                let text = format!("{}.{:06}", now.as_secs(), now.subsec_micros());
                return Some(Cow::Owned(text.into_bytes()));
            }
            "SRANDOM" => {
                use std::hash::{BuildHasher as _, Hasher as _};
                // The keys of a fresh hasher come from the system's source of randomness.
                let random = std::collections::hash_map::RandomState::new();
                i64::from(u32::try_from(random.build_hasher().finish() >> 32).unwrap_or(0))
            }
            "HISTCMD" => {
                let entries = self.history.as_ref().map_or(0, ponsh_history::History::len);
                i64::try_from(entries).unwrap_or(i64::MAX).saturating_add(1)
            }
            "BASH_LINENO" => self.innermost_frame()?.line,
            "_" => return Some(Cow::Borrowed(&self.last_argument)),
            _ => {
                let Some(var) = self.vars.get(name) else {
                    return self.computed_scalar(self.computed(name)?).map(Cow::Owned);
                };
                if var.nameref {
                    return self.lookup(&self.referred(name)?);
                }
                return var.scalar().map(Cow::Borrowed);
            }
        };
        Some(Cow::Owned(int_bytes(dynamic)))
    }

    /// The value of the variable `name`, or of its element `subscript`, if it is set.
    pub(crate) fn scalar_value(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
    ) -> Result<Option<Bytes>, ArithError> {
        if let Some(subscript) = subscript {
            return self.element(name, subscript);
        }
        if let Some(value) = self.lookup(name) {
            return Ok(Some(value.into_owned()));
        }
        if self.vars.is_reference(name)
            && let Some((array, key)) = self.referred_element(name)?
        {
            return self.element(&array, &key);
        }
        Ok(None)
    }

    /// How many seconds ago the shell started.
    pub(crate) fn seconds_running(&self) -> i64 {
        i64::try_from(self.started.elapsed().as_secs()).unwrap_or(i64::MAX)
    }

    /// The command being run, or the one a trap interrupted. Its here-documents are looked
    /// for in `chunk`, if that is what it is in.
    pub(crate) fn interrupted(&self, chunk: Option<&Chunk>) -> Interrupted {
        if let Some(command) = &self.trap_command {
            return command.clone();
        }
        let Some(position) = &self.position else {
            return Interrupted::Text(Bytes::new());
        };
        let chunk = chunk.filter(|chunk| Rc::ptr_eq(&chunk.source, &position.source));
        Interrupted::Source {
            source: Rc::clone(&position.source),
            heredocs: chunk.map(|chunk| Rc::clone(&chunk.heredocs)),
            range: position.offset as usize..position.end as usize,
        }
    }

    pub(crate) fn line_number(&self) -> i64 {
        let Some(position) = &self.position else {
            return 0;
        };
        // One line more than there are line breaks before the position.
        position
            .breaks_before(position.offset)
            .saturating_add(position.lines_before)
            .saturating_add(1)
    }

    /// The elements of `name` in order: the values of an array, or the one value of a scalar.
    pub(crate) fn elements(&self, name: &str) -> Vec<Bytes> {
        if let Some(items) = self.dynamic_array(name) {
            return items;
        }
        if self.vars.is_reference(name) {
            let target = self.referred(name);
            return target.map_or_else(Vec::new, |target| self.elements(&target));
        }
        match self.vars.get(name).and_then(|var| var.value.as_ref()) {
            None => Vec::new(),
            Some(Value::Scalar(text)) => vec![text.clone()],
            Some(Value::Indexed(elements)) => elements.values().cloned().collect(),
            Some(Value::Assoc(elements)) => elements.values().cloned().collect(),
        }
    }

    /// Notes that the file `path` is read from here on. It is popped off `sources` after that.
    pub(crate) fn enter_source(&mut self, path: Bytes) {
        self.sources.push(SourceFile {
            path,
            line: self.line_number(),
            calls: self.call_stack.len(),
        });
    }

    /// The file being read by `.`, unless a function is running that was called since.
    fn innermost_source(&self) -> Option<&SourceFile> {
        let source = self.sources.last()?;
        (source.calls == self.call_stack.len()).then_some(source)
    }

    /// The first of [`Shell::frames`].
    fn innermost_frame(&self) -> Option<Frame<'_>> {
        if let Some(source) = self.innermost_source() {
            Some(source.frame())
        } else if let Some(function) = self.call_stack.last() {
            Some(function.frame(self.call_lines.last().copied().unwrap_or(0)))
        } else {
            self.script.as_deref().map(script_frame)
        }
    }

    /// The file that what is being run comes from, for the functions it defines.
    pub(crate) fn current_file(&self) -> &[u8] {
        if let Some(source) = self.innermost_source() {
            &source.path
        } else if let Some(function) = self.call_stack.last() {
            &function.file
        } else if let Some(script) = &self.script {
            script
        } else if self.interactive {
            SCRIPT_FRAME
        } else {
            &self.name
        }
    }

    /// What `show` makes of each function that is running and each file that is being read,
    /// innermost first, and then of the script.
    pub(crate) fn frames<T>(&self, show: impl Fn(Frame) -> T) -> Vec<T> {
        let mut shown = Vec::with_capacity(self.call_stack.len() + self.sources.len() + 1);
        let mut calls = self.call_stack.iter().zip(&self.call_lines).rev();
        let mut running = self.call_stack.len();
        let function = |(function, &line): (&Rc<Function>, &i64)| show(function.frame(line));
        for source in self.sources.iter().rev() {
            shown.extend(calls.by_ref().take(running - source.calls).map(function));
            running = source.calls;
            shown.push(show(source.frame()));
        }
        shown.extend(calls.map(function));
        if let Some(script) = &self.script {
            shown.push(show(script_frame(script)));
        }
        shown
    }

    /// The elements of an array the shell computes when it is read.
    pub(crate) fn dynamic_array(&self, name: &str) -> Option<Vec<Bytes>> {
        match name {
            "RANDOM" | "SECONDS" if self.vars.is_live(name) => {
                Some(vec![int_bytes(self.live_number(name))])
            }
            // Outside functions there are no names, also in a file that is being read.
            "FUNCNAME" if self.call_stack.is_empty() => Some(Vec::new()),
            "FUNCNAME" => Some(self.frames(|frame| frame.name.to_vec())),
            "BASH_SOURCE" => Some(self.frames(|frame| frame.file.to_vec())),
            "BASH_LINENO" => Some(self.frames(|frame| int_bytes(frame.line))),
            "PIPESTATUS" if self.pipestatus.is_empty() => {
                Some(vec![int_bytes(i64::from(self.status))])
            }
            "PIPESTATUS" => Some(
                self.pipestatus
                    .iter()
                    .map(|&status| int_bytes(i64::from(status)))
                    .collect(),
            ),
            _ => self
                .computed(name)
                .map(|computed| self.computed_values(computed)),
        }
    }

    /// Whether the variable `name` has a value, be it an array without elements. One that was
    /// only declared as an array has none.
    pub(crate) fn has_value(&self, name: &str) -> bool {
        if self.vars.is_reference(name) {
            return match self.follow(name) {
                Referent::Variable(target) => self.has_value(&target),
                // The array has one, whether the element is there or not.
                Referent::Element { array, .. } => self
                    .referred(&array)
                    .is_some_and(|array| self.has_value(&array)),
                Referent::Unbound(_) | Referent::Circle => false,
            };
        }
        self.vars
            .get(name)
            .is_some_and(|var| var.value.is_some() && !var.bare)
            || self.dynamic_array(name).is_some()
            || self.lookup(name).is_some()
    }

    /// The indices of the indexed array `name`, in order; `None` if it is not one.
    pub(crate) fn indexed_keys(&self, name: &str) -> Option<Vec<i64>> {
        let var = self.vars.get(name)?;
        if var.nameref {
            return self.indexed_keys(&self.referred(name)?);
        }
        match var.value.as_ref()? {
            Value::Indexed(elements) => Some(elements.keys().copied().collect()),
            _ => None,
        }
    }

    /// The keys of `name` in order: indices, keys, or `0` for a scalar.
    pub(crate) fn keys(&self, name: &str) -> Vec<Bytes> {
        if let Some(items) = self.dynamic_array(name) {
            return (0..items.len())
                .map(|index| int_bytes(i64::try_from(index).unwrap_or(i64::MAX)))
                .collect();
        }
        if self.vars.is_reference(name) {
            let target = self.referred(name);
            return target.map_or_else(Vec::new, |target| self.keys(&target));
        }
        match self.vars.get(name).and_then(|var| var.value.as_ref()) {
            None => Vec::new(),
            Some(Value::Scalar(_)) => vec![b"0".to_vec()],
            Some(Value::Indexed(elements)) => {
                elements.keys().map(|&index| int_bytes(index)).collect()
            }
            Some(Value::Assoc(elements)) => elements.keys().cloned().collect(),
        }
    }

    /// Evaluates the subscript of an indexed array.
    pub(crate) fn index(&mut self, subscript: &[u8]) -> Result<i64, ArithError> {
        self.within_subscript(|shell| arith::eval_text(subscript, shell))
    }

    /// Runs `find`, which works out a subscript. What it reads may be an element too, whose
    /// subscript leads back to the first one, so there is a limit.
    pub(crate) fn within_subscript<T>(
        &mut self,
        find: impl FnOnce(&mut Self) -> Result<T, ArithError>,
    ) -> Result<T, ArithError> {
        if self.subscripts.depth >= MOST_SUBSCRIPTS {
            return Err(ArithError::new("expression recursion level exceeded"));
        }
        self.subscripts.depth += 1;
        let found = find(self);
        self.subscripts.depth -= 1;
        found
    }

    /// Runs `evaluate`, which reads the subscripts of references as they are, without expanding
    /// them. This is not so for what stands in another subscript.
    pub(crate) fn with_literal_references<T>(
        &mut self,
        evaluate: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let depth = self.subscripts.depth;
        let outer = self.subscripts.literal_at.replace(depth);
        let result = evaluate(self);
        self.subscripts.literal_at = outer;
        result
    }

    /// Runs `find`, and returns `None` if a command or process substitution has to run for it. None
    /// runs. The syntax alone does not tell whether one has to: a value may lead to a reference to
    /// an element, whose subscript has one.
    ///
    /// Nothing is reported about the substitution itself. But `${name@P}` goes on with the text of
    /// it, and an error that this leads to may be.
    pub(crate) fn without_substitutions<T>(
        &mut self,
        find: impl FnOnce(&mut Self) -> Result<T, ArithError>,
    ) -> Option<Result<T, ArithError>> {
        let outer = std::mem::replace(&mut self.subscripts.substitutions, Substitutions::Barred);
        let found = find(self);
        let inner = std::mem::replace(&mut self.subscripts.substitutions, outer);
        if inner == Substitutions::Met {
            // What the substitution ended goes no further.
            self.subscripts.stopped = None;
            return None;
        }
        Some(found)
    }

    /// Ends the expansion if it is one of [`Shell::without_substitutions`]. Every command or
    /// process substitution asks this before it runs.
    pub(crate) fn admit_substitution(&mut self) -> Exec {
        if self.subscripts.substitutions == Substitutions::Allowed {
            return Ok(());
        }
        self.subscripts.substitutions = Substitutions::Met;
        Err(Flow::Abort)
    }

    /// Turns the text of a subscript into the key it names in `name`.
    fn key(&mut self, name: &str, subscript: &[u8]) -> Result<Key, ArithError> {
        self.key_in(name, subscript, None)
    }

    /// Does what [`Shell::key`] does. The last index of a string is `top`.
    fn key_in(
        &mut self,
        name: &str,
        subscript: &[u8],
        top: Option<i64>,
    ) -> Result<Key, ArithError> {
        let var = self.vars.get(name);
        if matches!(var, Some(var) if matches!(var.value, Some(Value::Assoc(_)))) {
            return Ok(Key::Text(subscript.to_vec()));
        }
        let exists = var.is_some();
        if matches!(subscript, b"@" | b"*") {
            return Err(ArithError::refused(format!(
                "{name}[{}]: bad array subscript",
                lossy(subscript)
            )));
        }
        let index = self.index(subscript)?;
        if index >= 0 {
            return Ok(Key::Index(index));
        }
        // A negative index counts back from one past the last element, which the subscript may
        // have added. As in bash, it does not make a variable that was not there.
        let var = self.vars.get(name).filter(|_| exists);
        let top = var.and_then(|var| match &var.value {
            Some(Value::Indexed(elements)) => elements.keys().next_back().copied(),
            // One that is only declared is taken for an empty string.
            Some(Value::Scalar(_)) | None => top,
            Some(Value::Assoc(_)) => None,
        });
        match top.and_then(|top| top.checked_add(index + 1)) {
            Some(index) if index >= 0 => Ok(Key::Index(index)),
            _ => Err(ArithError::refused(format!(
                "{name}[{}]: bad array subscript",
                lossy(subscript)
            ))),
        }
    }

    /// The element of `name` that `subscript` names.
    pub(crate) fn element(
        &mut self,
        name: &str,
        subscript: &[u8],
    ) -> Result<Option<Bytes>, ArithError> {
        Ok(self.find_element(name, subscript)?.value)
    }

    /// The element of `name` that `subscript` names, and what the subscript turned out to be.
    fn find_element(&mut self, name: &str, subscript: &[u8]) -> Result<FoundElement, ArithError> {
        if let Some(items) = self.dynamic_array(name) {
            let index = self.index(subscript)?;
            let found = usize::try_from(index)
                .ok()
                // A negative index counts back from one past the last element.
                .or_else(|| {
                    let back = usize::try_from(index.unsigned_abs()).ok()?;
                    items.len().checked_sub(back)
                });
            let place = found.and_then(|found| i64::try_from(found).ok());
            let value = found.and_then(|found| items.into_iter().nth(found));
            let place = Place::Index(place.unwrap_or(index));
            return Ok(FoundElement { value, place });
        }
        let exists = match self.vars.get(name) {
            Some(var) if var.nameref => {
                return match self.referred(name) {
                    Some(target) => self.find_element(&target, subscript),
                    None => Ok(FoundElement {
                        value: None,
                        place: Place::Nowhere,
                    }),
                };
            }
            var => var.is_some(),
        };
        let key = self.key(name, subscript)?;
        let place = match key {
            Key::Index(index) => Place::Index(index),
            Key::Text(_) => Place::Key,
        };
        // As in bash, a variable that the subscript has created is not seen yet.
        let var = self.vars.get(name).filter(|_| exists);
        let value = match (var.and_then(|var| var.value.as_ref()), key) {
            (Some(Value::Scalar(text)), Key::Index(0)) => Some(text.clone()),
            (Some(Value::Indexed(elements)), Key::Index(index)) => elements.get(&index).cloned(),
            (Some(Value::Assoc(elements)), Key::Text(key)) => elements.get(&key).cloned(),
            _ => None,
        };
        Ok(FoundElement { value, place })
    }

    /// Applies the attributes of `var` to a value about to be assigned to it.
    pub(crate) fn convert(&mut self, name: &str, value: Bytes) -> Result<Bytes, ArithError> {
        let (integer, lower, upper) = match self.vars.get(name) {
            Some(var) => (var.integer, var.lower, var.upper),
            None => return Ok(value),
        };
        if integer {
            let number = arith::eval_text(&value, self)?;
            return Ok(int_bytes(number));
        }
        if lower || upper {
            let change = if lower {
                CaseChange::Lower
            } else {
                CaseChange::Upper
            };
            let charset = self.vars.charset();
            return Ok(change_case(&value, change, CaseScope::All, None, charset));
        }
        Ok(value)
    }

    /// Assigns `value` to `name` or to its element `subscript`, or appends it.
    ///
    /// An error is that the assignment is not allowed, or one in an expression: a subscript, or
    /// the value of an integer variable.
    #[inline]
    pub(crate) fn try_assign(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        value: Bytes,
        append: bool,
    ) -> Result<(), ArithError> {
        if self.vars.is_reference(name) {
            return self.assign_by_reference(name, subscript, value, append);
        }
        self.assign_variable(name, subscript, value, append, Route::Direct)
    }

    /// Assigns as [`Shell::try_assign`] does, to a variable that is no reference.
    pub(crate) fn assign_variable(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        value: Bytes,
        append: bool,
        route: Route,
    ) -> Result<(), ArithError> {
        match self.vars.get(name) {
            Some(var) if var.readonly => {
                if let Some(subscript) = subscript {
                    // As in bash, the subscript has its effects, and its errors, before that.
                    self.key_in(name, subscript, Some(0))?;
                }
                return Err(ArithError::refused(format!("{name}: readonly variable")));
            }
            Some(var) if var.is_live() => {
                return self.assign_live(name, subscript, value, append, route);
            }
            Some(_) => {}
            None => {
                if let Some(computed) = self.computed(name) {
                    if computed.is_array() {
                        return self.assign_computed(computed, subscript, value, append);
                    }
                    self.settle_computed(name, computed);
                }
            }
        }
        let key = match subscript {
            // The variable becomes an array, and what it has now is the first element.
            Some(subscript) => Some(self.key_in(name, subscript, Some(0))?),
            None => None,
        };
        if matches!(&key, Some(Key::Text(key)) if key.is_empty()) {
            return Err(ArithError::refused(format!(
                "{name}[]: bad array subscript"
            )));
        }
        let integer = self.vars.get(name).is_some_and(|var| var.integer);
        let mut value = self.convert(name, value)?;
        if name == "_" {
            // It keeps the value until the command that assigns it has ended.
            self.last_argument.clone_from(&value);
        }
        let allexport = self.options.allexport;
        if allexport {
            self.vars.exports_changed();
        }
        let var = self.vars.entry(name);
        var.exported |= allexport;
        var.bare = false;
        // Without a subscript, an array is assigned at its element zero.
        let key = key.unwrap_or_else(|| match var.value {
            Some(Value::Assoc(_)) => Key::Text(b"0".to_vec()),
            _ => Key::Index(0),
        });
        if var.temporary != Temporary::No && route == Route::Direct {
            var.temporary = match &key {
                Key::Index(0) => Temporary::No,
                Key::Text(key) if key == b"0" => Temporary::No,
                _ => Temporary::AmongWritten,
            };
        }
        let slot: &mut Bytes = match (&mut var.value, key) {
            (Some(Value::Assoc(elements)), Key::Text(key)) => elements.entry(key).or_default(),
            (Some(Value::Assoc(elements)), Key::Index(index)) => {
                elements.entry(int_bytes(index)).or_default()
            }
            (Some(Value::Indexed(elements)), Key::Index(index)) => {
                elements.entry(index).or_default()
            }
            (Some(Value::Scalar(text)), Key::Index(0)) if subscript.is_none() => text,
            (current, key) => {
                // A scalar or an unset variable becomes an indexed array.
                let mut elements = BTreeMap::new();
                if let Some(Value::Scalar(text)) = current.take() {
                    elements.insert(0, text);
                }
                let index = match key {
                    Key::Index(index) => index,
                    Key::Text(text) => parse_int(&text).unwrap_or(0),
                };
                if subscript.is_none() && elements.is_empty() {
                    *current = Some(Value::Scalar(Bytes::new()));
                    match current {
                        Some(Value::Scalar(text)) => text,
                        _ => unreachable!("the value was just set to a scalar"),
                    }
                } else {
                    *current = Some(Value::Indexed(elements));
                    match current {
                        Some(Value::Indexed(elements)) => elements.entry(index).or_default(),
                        _ => unreachable!("the value was just set to an indexed array"),
                    }
                }
            }
        };
        if !append {
            *slot = value;
        } else if integer {
            let sum = parse_int(slot)
                .unwrap_or(0)
                .wrapping_add(parse_int(&value).unwrap_or(0));
            *slot = int_bytes(sum);
        } else {
            slot.append(&mut value);
        }
        Ok(())
    }

    /// Assigns, reporting an error and abandoning the command line if it is not allowed.
    pub(crate) fn assign(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        value: Bytes,
        append: bool,
    ) -> Exec {
        match self.try_assign(name, subscript, value, append) {
            Ok(()) => Ok(()),
            Err(error) => self.fail_for(&error),
        }
    }

    /// Assigns as [`Shell::assign`] does, except that the command line goes on after a report if
    /// the variable cannot be assigned. Only an error in an expression abandons it.
    pub(crate) fn assign_or_report(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        value: Bytes,
    ) -> Exec<Assigned> {
        match self.try_assign(name, subscript, value, false) {
            Ok(()) => Ok(Assigned::Done),
            Err(error) => self.report_unassigned(&error),
        }
    }

    /// Reports why a command could not assign to a variable, as
    /// [`Shell::assign_or_report`] does.
    pub(crate) fn report_unassigned(&mut self, error: &ArithError) -> Exec<Assigned> {
        if error.is_name() {
            self.report(format_args!("{error}"));
            Ok(Assigned::Nowhere)
        } else if error.is_refused() {
            self.report(format_args!("{error}"));
            self.refuse()?;
            Ok(Assigned::Refused)
        } else {
            self.fail_for(error)
        }
    }

    /// Sets the scalar variable `name`, ignoring an error: for variables the shell maintains.
    pub(crate) fn set(&mut self, name: &str, value: impl Into<Bytes>) {
        let _ = self.try_assign(name, None, value.into(), false);
    }

    /// Replaces `name` with an indexed array of `values`. Returns false after a report if it is
    /// read-only or a reference to an element.
    pub(crate) fn set_array(
        &mut self,
        name: &str,
        values: impl IntoIterator<Item = Bytes>,
    ) -> Exec<bool> {
        let name = match self.list_target(name) {
            Ok(target) => target,
            Err(error) => return Ok(self.report_unassigned(&error)?.is_done()),
        };
        self.replace_array(&name, values)
    }

    /// Does what [`Shell::replace_array`] does, with what the attributes of `name` make of the
    /// values. An error in one of them abandons the command line, and those before it stay.
    pub(crate) fn fill_array(
        &mut self,
        name: &str,
        values: impl IntoIterator<Item = Bytes>,
    ) -> Exec<bool> {
        let converts = |var: &Var| var.integer || var.lower || var.upper;
        if !self.vars.get(name).is_some_and(converts) {
            return self.replace_array(name, values);
        }
        if !self.replace_array(name, [])? {
            return Ok(false);
        }
        for (index, value) in (0..).zip(values) {
            self.assign(name, Some(&int_bytes(index)), value, false)?;
        }
        Ok(true)
    }

    /// Does what [`Shell::set_array`] does, for a variable that is no reference.
    pub(crate) fn replace_array(
        &mut self,
        name: &str,
        values: impl IntoIterator<Item = Bytes>,
    ) -> Exec<bool> {
        if self.computed(name).is_some_and(Computed::is_array) {
            return Ok(true);
        }
        let var = self.vars.entry(name);
        if var.readonly {
            self.report(format_args!("{name}: readonly variable"));
            self.refuse()?;
            return Ok(false);
        }
        var.bare = false;
        var.value = Some(Value::Indexed((0..).zip(values).collect()));
        Ok(true)
    }

    /// Removes the variable `name`, or its element `subscript`. With `@` or `*` all elements of an
    /// indexed array are removed; for an associative array it is a key. An error is that the
    /// variable is read-only, or one in the expression of the subscript. It is one of a name if the
    /// variable is no array and the element is another than the first.
    pub(crate) fn unset(&mut self, name: &str, subscript: Option<&[u8]>) -> Result<(), ArithError> {
        if self.vars.get(name).is_some_and(|var| var.readonly) {
            return Err(ArithError::new(format!(
                "{name}: cannot unset: readonly variable"
            )));
        }
        let Some(subscript) = subscript else {
            self.forget_computed(name)?;
            self.note_unset(name);
            self.vars.unset(name);
            return Ok(());
        };
        let Some(var) = self.vars.get(name) else {
            // There is nothing that the subscript would be one of.
            return Ok(());
        };
        if matches!(subscript, b"@" | b"*") {
            return match &mut self.vars.entry(name).value {
                // The variable stays, without elements.
                Some(Value::Indexed(elements)) => {
                    elements.clear();
                    Ok(())
                }
                // It is a key as any other.
                Some(Value::Assoc(elements)) => {
                    elements.remove(subscript);
                    Ok(())
                }
                _ => Err(ArithError::name(format!("{name}: not an array variable"))),
            };
        }
        if !matches!(var.value, Some(Value::Indexed(_) | Value::Assoc(_))) {
            if subscript.is_empty() {
                return Ok(());
            }
            // As in bash, element 0 of a variable that is no array is the variable. This is so
            // even if the subscript has made it an array, and then nothing else can be removed.
            if self.index(subscript)? != 0 {
                return Err(ArithError::name(format!("{name}: not an array variable")));
            }
            self.vars.unset(name);
            return Ok(());
        }
        let key = self.key(name, subscript)?;
        match (self.vars.entry(name).value.as_mut(), key) {
            (Some(Value::Indexed(elements)), Key::Index(index)) => {
                elements.remove(&index);
            }
            (Some(Value::Assoc(elements)), Key::Text(key)) => {
                elements.remove(&key);
            }
            _ => {}
        }
        Ok(())
    }

    /// The status the shell exits with when an expansion fails for want of a value. As in
    /// bash, it differs for a command string, but not under `set -e`.
    pub(crate) fn unbound_status(&self) -> i32 {
        if let TrapStatus::Ending(status) = self.trap_status {
            status
        } else if self.command_string
            && !self.subshell
            && !self.interactive
            && !self.options.errexit
        {
            127
        } else {
            1
        }
    }

    /// The flags of `$-`.
    pub(crate) fn option_flags(&self) -> Bytes {
        let options = &self.options;
        let flags = [
            (options.allexport, b'a'),
            (options.errexit, b'e'),
            (options.noglob, b'f'),
            (true, b'h'),
            (self.interactive, b'i'),
            (options.monitor, b'm'),
            (options.nounset, b'u'),
            (options.verbose, b'v'),
            (options.xtrace, b'x'),
            (options.braceexpand, b'B'),
            (options.noclobber, b'C'),
            (options.errtrace, b'E'),
            (options.histexpand, b'H'),
            (options.functrace, b'T'),
            (self.command_string, b'c'),
        ];
        flags
            .iter()
            .filter(|(on, _)| *on)
            .map(|&(_, flag)| flag)
            .collect()
    }
}

impl arith::Env for Shell {
    fn get(&mut self, name: &str, subscript: Option<&[u8]>) -> Result<Option<Vec<u8>>, ArithError> {
        if self.options.nounset
            && (subscript.is_some() || self.vars.is_reference(name))
            && !self.has_value(name)
        {
            // Found before the subscript, or that of the reference, runs any commands.
            return Err(ArithError::unset(name));
        }
        let value = if subscript.is_none()
            && self.subscripts.literal_at == Some(self.subscripts.depth)
            && let Referent::Element { array, subscript } = self.follow(name)
        {
            self.scalar_value(&array, Some(&subscript))?
        } else {
            self.scalar_value(name, subscript)?
        };
        // An element that is not set is zero, as long as the array has a value.
        if value.is_none() && self.options.nounset && !self.has_value(name) {
            return Err(ArithError::unset(name));
        }
        Ok(value)
    }

    fn get_to_update<'s>(
        &mut self,
        name: &str,
        subscript: &'s [u8],
    ) -> Result<Element<'s>, ArithError> {
        // Found before the subscript runs any commands.
        if self.options.nounset && !self.has_value(name) {
            return Err(ArithError::unset(name));
        }
        let FoundElement { value, place } = self.find_element(name, subscript)?;
        let subscript = match place {
            // A constant stands for the same element every time.
            Place::Index(index) if !subscript.iter().all(u8::is_ascii_digit) => {
                Cow::Owned(int_bytes(index))
            }
            // Nothing was evaluated for the last two.
            Place::Index(_) | Place::Key | Place::Nowhere => Cow::Borrowed(subscript),
        };
        Ok(Element { value, subscript })
    }

    fn set(&mut self, name: &str, subscript: Option<&[u8]>, value: i64) -> Result<(), ArithError> {
        self.read_live(name);
        match self.try_assign(name, subscript, int_bytes(value), false) {
            // As in bash, the expression has its value all the same.
            Err(error) if error.is_name() => {
                self.report(format_args!("{error}"));
                Ok(())
            }
            result => result,
        }
    }
}
