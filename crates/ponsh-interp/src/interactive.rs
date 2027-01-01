//! What a shell that a person types to needs beyond running commands: a prompt, the
//! history of what was typed, and command lines that end without ending the shell.

use std::ffi::CString;
use std::io;
use std::iter::Peekable;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::Chars;
use std::time::{SystemTime, UNIX_EPOCH};

use ponsh_history::{Duplicates, Entry, History, Keeping, Stage};
use ponsh_sys::Interrupts;

use crate::exec::Extent;
use crate::shell::{BASH_VERSION, Chunk, Flow, JobsTold, Shell, TrapStatus};
use crate::util::{Bytes, lossy, os_str, parse_int};

/// What a name stands for where a command is expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandWord {
    /// An alias or an abbreviation.
    Alias,
    /// A word of the language, such as `if`.
    Keyword,
    /// A function.
    Function,
    /// A builtin.
    Builtin,
    /// A program.
    Program,
}

/// What a name is where a command is expected, as far as a shell knows without looking at
/// files.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandSearch {
    /// Something the shell has itself.
    Known(CommandWord),
    /// A program, if one of these files can be run: the first of them that can is it.
    Programs(Vec<PathBuf>),
}

/// What becomes of a line that starts with a blank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlankLines {
    /// It goes into the history like any other.
    Take,
    /// It is kept out of the history.
    Skip,
}

/// What the variables of the shell say about its history.
#[derive(Debug, Clone, Copy)]
struct HistoryRules {
    keeping: Keeping,
    blank_lines: BlankLines,
}

/// The prompt of a shell whose `PS1` is not set.
const DEFAULT_PROMPT: &str = "\\s\\$ ";

/// The prompt before the further lines of a command in a shell whose `PS2` is not set.
const DEFAULT_CONTINUATION: &str = "> ";

/// The byte that the octal digit `first` and up to two more that follow it in `rest`
/// stand for.
fn octal_byte(first: char, rest: &mut Peekable<Chars<'_>>) -> Option<u8> {
    let mut value = first.to_digit(8)?;
    for _ in 0..2 {
        let Some(digit) = rest.peek().and_then(|next| next.to_digit(8)) else {
            break;
        };
        value = value * 8 + digit;
        rest.next();
    }
    // As in bash, what does not fit a byte loses its high bit.
    Some(value.to_le_bytes()[0])
}

/// The bytes that the octal escape whose first digit is `first`, and the octal escapes
/// that follow it at once, stand for: together they may be one character. A byte that
/// is zero is left out, as a text cannot hold it.
fn octal_bytes(first: char, rest: &mut Peekable<Chars<'_>>) -> Vec<u8> {
    let mut bytes: Vec<u8> = octal_byte(first, rest).into_iter().collect();
    loop {
        let mut ahead = rest.clone();
        let next = (ahead.next() == Some('\\')).then(|| ahead.next()).flatten();
        let Some(byte) = next.and_then(|digit| octal_byte(digit, &mut ahead)) else {
            bytes.retain(|&byte| byte != 0);
            return bytes;
        };
        bytes.push(byte);
        *rest = ahead;
    }
}

/// Whether the marks around what does not move the cursor are put into a prompt: they
/// are for a line editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marks {
    Kept,
    Dropped,
}

/// What becomes of the values that the escapes of a prompt stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptValues {
    /// The prompt is expanded afterwards, and what would mean something then is quoted.
    Protected,
    /// The prompt is not expanded: `shopt -u promptvars`.
    Plain,
}

/// The format, in the notation of `strftime`, of the time that the escape `escape` of a
/// prompt stands for; `None` if it is not one for a time. The format of `\D{...}` is
/// taken from `rest`.
fn time_format(escape: char, rest: &mut Peekable<Chars<'_>>) -> Option<String> {
    let format = match escape {
        't' => "%H:%M:%S",
        'T' => "%I:%M:%S",
        '@' => "%I:%M %p",
        'A' => "%H:%M",
        'd' => "%a %b %d",
        'D' if rest.peek() == Some(&'{') => {
            rest.next();
            // A format that is not closed reaches to the end, as in bash.
            let format: String = rest.take_while(|next| *next != '}').collect();
            return Some(if format.is_empty() {
                "%X".to_owned()
            } else {
                format
            });
        }
        _ => return None,
    };
    Some(format.to_owned())
}

impl Shell {
    /// Runs the traps of the signals that arrived while no command line ran, and forgets
    /// the others: they are not about what runs next. Returns whether the shell goes on, which it
    /// does not after an `exit` in a trap.
    pub fn settle_signals(&mut self) -> ControlFlow<()> {
        // A completion that a trap ended is given up, and the shell goes on.
        self.child_ends.leave_trap();
        match self.run_pending_traps() {
            Err(Flow::Exit | Flow::Refused) => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        }
    }

    /// Has `run` run commands. In an interactive shell the interrupt key ends them, and until
    /// `run` is done also what the shell itself waits for.
    ///
    /// Everything that runs commands while none run goes through here: at the prompt the
    /// editor takes note of the key itself.
    pub(crate) fn interruptible<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        if !self.interactive || self.line_runs {
            return run(self);
        }
        self.line_runs = true;
        self.heed_interrupts();
        let result = run(self);
        self.line_runs = false;
        self.heed_interrupts();
        result
    }

    /// Makes the interrupt key end what the shell itself waits for, such as the other end of a
    /// pipe with a name, if it ends the commands that run. With a trap it does not.
    pub(crate) fn heed_interrupts(&self) {
        ponsh_sys::set_interrupts(if self.line_runs && !self.traps.contains_key("INT") {
            Interrupts::EndWaits
        } else {
            Interrupts::AreNoted
        });
    }

    /// Runs one command line that was typed. Returns whether the shell goes on.
    pub fn run_line(&mut self, source: &[u8]) -> ControlFlow<()> {
        if self.jobs_told == JobsTold::ByThisLine {
            self.jobs_told = JobsTold::ByLastLine;
        }
        self.typed_line = true;
        let next = self.run_untyped(source);
        self.typed_line = false;
        if self.jobs_told == JobsTold::ByLastLine {
            self.jobs_told = JobsTold::No;
        }
        next
    }

    /// Does what [`Shell::run_line`] does for a line that the shell runs of itself: it says
    /// nothing of the stopped jobs, and does not count as one that came after they were told
    /// of.
    pub fn run_untyped(&mut self, source: &[u8]) -> ControlFlow<()> {
        self.settle_signals()?;
        // Nor is what `fc` ran for a line that was kept out of the history.
        self.line.reran.clear();
        match self.run_lines(source, Extent::TopLevel) {
            Err(Flow::Exit | Flow::Refused) => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        }
    }

    /// Runs `source`, the contents of the startup file `path`, as `source` would: what
    /// goes wrong is reported with the name of the file, and `return` ends the file.
    /// Returns whether the shell goes on.
    pub fn run_startup_file(&mut self, path: Vec<u8>, source: &[u8]) -> ControlFlow<()> {
        self.settle_signals()?;
        self.source_depth += 1;
        self.enter_source(path.clone());
        let outer = self.startup_file.replace(path);
        // What the shell was started with is for what it is to run: a command that fails here
        // does not end it.
        let errexit = std::mem::take(&mut self.options.errexit);
        let result = self.run_lines(source, Extent::TopLevel);
        self.options.errexit |= errexit;
        self.startup_file = outer;
        self.sources.pop();
        self.source_depth -= 1;
        match result {
            Err(Flow::Exit | Flow::Refused) => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        }
    }

    /// Runs `source`, the contents of the system's `path` for login shells of every kind, for
    /// the environment it sets up. Returns whether the shell goes on.
    ///
    /// Such a file goes on to set up bash where it finds the variables of bash: a prompt,
    /// aliases, completions. Those are for the user's own files to say here, so while it is
    /// read there is no sign of bash. The prompt stays what it was, and so do the variables
    /// of the history: a size meant for bash would have the file of this shell cut.
    pub fn run_system_profile(&mut self, path: Vec<u8>, source: &[u8]) -> ControlFlow<()> {
        const SIGNS_OF_BASH: [&str; 3] = ["BASH", "BASH_VERSION", "BASH_VERSINFO"];
        const FOR_THE_USER: [&str; 4] = ["PS1", "HISTSIZE", "HISTFILESIZE", "HISTCONTROL"];
        let hidden = SIGNS_OF_BASH.map(|name| {
            let var = self.vars.get(name).cloned();
            self.vars.remove(name);
            (name, var)
        });
        let kept = FOR_THE_USER.map(|name| (name, self.vars.get(name).cloned()));
        let flow = self.run_startup_file(path, source);
        for (name, var) in hidden.into_iter().chain(kept) {
            self.vars.remove(name);
            if let Some(var) = var {
                *self.vars.entry(name) = var;
            }
        }
        self.vars.exports_changed();
        flow
    }

    /// Whether `text` is a whole command, with what its aliases stand for. If not, the next line
    /// that is typed belongs to it too.
    #[must_use]
    pub fn is_complete(&self, text: &str) -> bool {
        self.is_whole(text.as_bytes())
    }

    /// Sets the exit status of the last command, as for a line that was abandoned.
    pub fn set_status(&mut self, status: i32) {
        self.status = status;
    }

    /// The value of the variable `name`.
    #[must_use]
    pub fn variable(&self, name: &str) -> Option<Vec<u8>> {
        self.lookup(name).map(std::borrow::Cow::into_owned)
    }

    /// What the name `name` stands for where a command is expected, found without looking
    /// at any file, for a caller that must not wait for a file system that does not
    /// answer: what the shell knows the name to be, or else where a program of that name
    /// would be.
    pub fn command_search(&mut self, name: &str) -> CommandSearch {
        if self.line.abbreviations.regular.contains_key(name) {
            return CommandSearch::Known(CommandWord::Alias);
        }
        crate::builtins::command_search(self, name.as_bytes())
    }

    /// The exported variables, as a program started now gets them.
    #[must_use]
    pub fn exported(&self) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
        let exported = self.vars.iter().filter(|(_, var)| var.exported);
        exported
            .filter_map(|(name, var)| Some((name.into(), os_str(var.scalar()?).to_owned())))
            .collect()
    }

    /// How many jobs there are.
    #[must_use]
    pub fn job_count(&self) -> usize {
        self.jobs.iter().count()
    }

    /// The exit statuses of the commands of the last pipeline.
    #[must_use]
    pub fn pipe_statuses(&self) -> &[i32] {
        &self.pipestatus
    }

    /// Whether the command that runs was typed, itself or in a function or `eval` that was,
    /// and is not one of a trap.
    pub(crate) fn is_typed(&self) -> bool {
        self.typed_line && self.trap_command.is_none() && self.trap_status == TrapStatus::None
    }

    /// Whether the shell may end now that it is asked to. The first time that there are
    /// stopped jobs it says so and stays; it ends when it is asked again right after that,
    /// or after `jobs`.
    #[must_use]
    pub fn may_end(&mut self) -> bool {
        let stopped =
            |job: &crate::jobs::Job| matches!(job.state(), crate::jobs::State::Stopped(_));
        if self.jobs_told != JobsTold::No || !self.jobs.iter().any(stopped) {
            return true;
        }
        self.jobs_told = JobsTold::ByThisLine;
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, b"ponsh: there are stopped jobs\n");
        false
    }

    /// The text of the prompt in the variable `name`, such as `PS1`: the escapes of bash
    /// are replaced, and then parameters and command substitutions are expanded. Text
    /// between `\[` and `\]` comes out between the bytes 1 and 2.
    pub fn prompt(&mut self, name: &str) -> String {
        self.prompt_or(name, DEFAULT_PROMPT)
    }

    /// The prompt before the further lines of a command: the text of `PS2`, made as
    /// [`Shell::prompt`] makes that of `PS1`.
    pub fn continuation_prompt(&mut self) -> String {
        self.prompt_or("PS2", DEFAULT_CONTINUATION)
    }

    /// The text of the prompt in the variable `name`, or of `unset` if it is not set.
    fn prompt_or(&mut self, name: &str, unset: &str) -> String {
        let raw = self.variable(name);
        let raw = raw.map_or_else(|| unset.to_owned(), |raw| lossy(&raw).into_owned());
        self.expand_prompt(&raw, Marks::Kept)
    }

    /// The prompt that `raw` describes, which is what `${name@P}` gives too.
    pub(crate) fn expand_prompt(&mut self, raw: &str, marks: Marks) -> String {
        lossy(&self.expand_prompt_bytes(raw.as_bytes(), marks)).into_owned()
    }

    /// Does what [`Shell::expand_prompt`] does, and keeps the bytes that are no text.
    pub(crate) fn expand_prompt_bytes(&mut self, raw: &[u8], marks: Marks) -> Bytes {
        let values = if self.shopt("promptvars") {
            PromptValues::Protected
        } else {
            PromptValues::Plain
        };
        let mut decoded = Bytes::new();
        for chunk in raw.utf8_chunks() {
            decoded.extend_from_slice(self.decode_prompt(chunk.valid(), marks, values).as_bytes());
            decoded.extend_from_slice(chunk.invalid());
        }
        if values == PromptValues::Plain || !decoded.iter().any(|byte| b"$`\\".contains(byte)) {
            return decoded;
        }
        let outcome = self.outcome();
        let expanded = self.interruptible(|shell| shell.expand_decoded_prompt(&decoded));
        self.restore_outcome(outcome);
        expanded.unwrap_or(decoded)
    }

    /// The expansion of `text`, a prompt whose escapes have been replaced. A syntax error in
    /// it is reported, and gives `None`.
    fn expand_decoded_prompt(&mut self, text: &[u8]) -> Option<Bytes> {
        let (word, heredocs) = match ponsh_syntax::parse_prompt(text, self.parse_options()) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.report(format_args!("syntax error: {error}"));
                return None;
            }
        };
        let chunk = Chunk {
            source: Rc::from(text),
            heredocs: Rc::from(heredocs),
            lines_before: 0,
            charset: self.vars.charset(),
            written: None,
        };
        self.expand_prompt_text(&chunk, &word).ok()
    }

    /// The working directory, with the home directory written as a tilde.
    fn short_directory(&self) -> String {
        let text = |name: &str| self.variable(name).map(|value| lossy(&value).into_owned());
        let pwd = text("PWD").unwrap_or_default();
        match text("HOME").filter(|home| !home.is_empty() && home != "/") {
            Some(home) if pwd == home => "~".to_owned(),
            Some(home) => match pwd.strip_prefix(&home).filter(|rest| rest.starts_with('/')) {
                Some(rest) => format!("~{rest}"),
                None => pwd,
            },
            None => pwd,
        }
    }

    fn decode_prompt(&self, raw: &str, marks: Marks, values: PromptValues) -> String {
        let text = |name: &str| self.variable(name).map(|value| lossy(&value).into_owned());
        let directory = || self.short_directory();
        // What a variable or a directory name holds is text, not something to expand.
        let protect = |value: &str| {
            if values == PromptValues::Plain {
                return value.to_owned();
            }
            let mut protected = String::with_capacity(value.len());
            for character in value.chars() {
                if matches!(character, '\\' | '$' | '`' | '"') {
                    protected.push('\\');
                }
                protected.push(character);
            }
            protected
        };
        let time = |format: &str| {
            let format = CString::new(format).ok()?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
            let now = i64::try_from(now.as_secs()).ok()?;
            let written = ponsh_sys::format_time(&format, now)?;
            Some(protect(&lossy(&written)))
        };
        let mut out = String::with_capacity(raw.len());
        let mut characters = raw.chars().peekable();
        while let Some(character) = characters.next() {
            if character != '\\' {
                out.push(character);
                continue;
            }
            let Some(escape) = characters.next() else {
                out.push('\\');
                break;
            };
            if let Some(format) = time_format(escape, &mut characters) {
                out.push_str(&time(&format).unwrap_or_default());
                continue;
            }
            match escape {
                'a' => out.push('\u{7}'),
                'e' => out.push('\u{1b}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                '[' | ']' if marks == Marks::Dropped => {}
                '[' => out.push('\u{1}'),
                ']' => out.push('\u{2}'),
                's' => {
                    let name = lossy(&self.name).into_owned();
                    let name = name.rsplit('/').next().unwrap_or("ponsh");
                    out.push_str(&protect(name.trim_start_matches('-')));
                }
                'u' => out.push_str(&protect(&text("USER").unwrap_or_else(|| "?".to_owned()))),
                'h' | 'H' => {
                    let host = std::fs::read_to_string("/proc/sys/kernel/hostname");
                    let host = host.unwrap_or_else(|_| "localhost".to_owned());
                    let host = host.trim();
                    let short = host.split('.').next().unwrap_or(host);
                    out.push_str(&protect(if escape == 'h' { short } else { host }));
                }
                'w' => out.push_str(&protect(&directory())),
                'W' => {
                    let directory = directory();
                    let last = directory.rsplit('/').next().filter(|last| !last.is_empty());
                    out.push_str(&protect(last.unwrap_or(&directory)));
                }
                // A dollar sign that the escape made is not the start of an expansion.
                '$' if ponsh_sys::user_ids().1 == 0 => out.push('#'),
                '$' => out.push_str(&protect("$")),
                // The version of bash that the shell says it is: 5.2, and 5.2.0.
                'v' | 'V' => {
                    let patched = BASH_VERSION.split('(').next().unwrap_or(BASH_VERSION);
                    let short = patched.rsplit_once('.').map_or(patched, |(short, _)| short);
                    out.push_str(if escape == 'v' { short } else { patched });
                }
                'j' => out.push_str(&self.jobs.iter().count().to_string()),
                '!' | '#' => {
                    let number = self.history.as_ref().map_or(0, History::len) + 1;
                    out.push_str(&number.to_string());
                }
                '0'..='7' => {
                    let bytes = octal_bytes(escape, &mut characters);
                    out.push_str(&String::from_utf8_lossy(&bytes));
                }
                // One backslash, which the expansion that follows takes for a quote.
                '\\' => out.push('\\'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
        }
        out
    }

    /// The file the history is kept in: `PONSH_HISTFILE`, or a file in the user's data
    /// directory.
    fn history_path(&self) -> Option<PathBuf> {
        let path = |name: &str| {
            let value = self.variable(name).filter(|value| !value.is_empty())?;
            Some(PathBuf::from(os_str(&value)))
        };
        path("PONSH_HISTFILE").or_else(|| {
            let data =
                path("XDG_DATA_HOME").or_else(|| Some(path("HOME")?.join(".local/share")))?;
            Some(data.join("ponsh/history"))
        })
    }

    /// The history of the commands that were typed, read from its file the first time.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn history(&mut self) -> io::Result<&mut History> {
        if self.history.is_none() {
            let since_epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            // Two shells started in the same second still differ by their process.
            let session = (since_epoch.as_secs() << 22) ^ u64::from(self.pid.unsigned_abs());
            let opened = match self.history_path() {
                Some(path) => History::open_with(path, session, self.history_rules().keeping),
                None => Ok(History::in_memory()),
            };
            match opened {
                Ok(history) => self.history = Some(history),
                Err(error) => {
                    // The shell goes on with a history that lasts as long as it does, and
                    // says so once.
                    self.history = Some(History::in_memory());
                    return Err(error);
                }
            }
        }
        // The variables may have changed since the history was last used.
        let keeping = self.history_rules().keeping;
        let history = self.history.get_or_insert_with(History::in_memory);
        history.set_keeping(keeping);
        Ok(history)
    }

    /// What the variables say about the history. `HISTSIZE` is how many commands are
    /// remembered: all of them if it is negative, and as many as the shell sees fit if it is
    /// not set or no number. `HISTFILESIZE` is how many the file is left with when it is
    /// tidied. `HISTCONTROL` names, between colons, what is left out:
    /// `ignorespace` a line that starts with a blank, `ignoredups` a command that is the
    /// same as the one before it, `ignoreboth` both, and `erasedups` every earlier run of a
    /// command. Not set, it is `ignorespace:erasedups`.
    /// Writes the history file anew if it has much that nobody reads any more: the runs of
    /// commands that were run again since, and what is beyond `HISTFILESIZE`. This is for a
    /// shell that has read the startup files of its user, and so knows what the user wants
    /// kept. Other shells are busy with the file at times: another start will do as well.
    pub fn tidy_history(&mut self) {
        let tidied = self.history().and_then(|history| {
            if history.is_worth_tidying() {
                history.tidy()
            } else {
                Ok(())
            }
        });
        match tidied {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => {
                self.report(format_args!("cannot tidy the history: {error}"));
            }
            _ => {}
        }
    }

    /// Whether `HISTCONTROL` keeps `line` out of the history, as it stands now: a line
    /// that starts with a blank, where the variable says so.
    pub(crate) fn hides_from_history(&self, line: &str) -> bool {
        line.starts_with([' ', '\t']) && self.history_rules().blank_lines == BlankLines::Skip
    }

    fn history_rules(&self) -> HistoryRules {
        let mut keeping = Keeping::default();
        let count = |size: i64| usize::try_from(size).unwrap_or(usize::MAX);
        let size = self.variable("HISTSIZE");
        let size = size.as_deref().and_then(parse_int).map(count);
        if let Some(size) = size {
            keeping.limit = size;
        }
        // The file keeps as many commands as the shell was told to remember, unless it is
        // told how many itself; a value that is no count of commands means all of them, as
        // it does for bash. A shell that was told nothing cuts nothing from the file.
        keeping.file_limit = match self.variable("HISTFILESIZE") {
            Some(size) => parse_int(&size).map_or(usize::MAX, count),
            None => size.unwrap_or(usize::MAX),
        };
        let Some(control) = self.variable("HISTCONTROL") else {
            return HistoryRules {
                keeping,
                blank_lines: BlankLines::Skip,
            };
        };
        let mut blank_lines = BlankLines::Take;
        keeping.duplicates = Duplicates::Keep;
        for word in control.split(|&byte| byte == b':') {
            if matches!(word, b"ignorespace" | b"ignoreboth") {
                blank_lines = BlankLines::Skip;
            }
            match word {
                b"erasedups" => keeping.duplicates = Duplicates::Erase,
                b"ignoredups" | b"ignoreboth" if keeping.duplicates == Duplicates::Keep => {
                    keeping.duplicates = Duplicates::Adjacent;
                }
                _ => {}
            }
        }
        HistoryRules {
            keeping,
            blank_lines,
        }
    }

    /// Whether what other shells add to the history is taken in between commands:
    /// `setopt sharehistory`, which is on unless a configuration turns it off.
    #[must_use]
    pub fn shares_history(&self) -> bool {
        self.zsh_options.contains("sharehistory")
    }

    /// Whether a line that names earlier commands is shown with them in their place
    /// before it runs: `setopt histverify`, which is on unless a configuration turns it
    /// off.
    #[must_use]
    pub fn verifies_history(&self) -> bool {
        self.zsh_options.contains("histverify")
    }

    /// Whether the cursor goes to the end of a word that was completed within it:
    /// `setopt alwaystoend`.
    #[must_use]
    pub fn completes_to_end(&self) -> bool {
        self.zsh_options.contains("alwaystoend")
    }

    /// The history, if it has been read.
    #[must_use]
    pub fn loaded_history(&self) -> Option<&History> {
        self.history.as_ref()
    }

    /// Writes into the history file that the command line `command` starts at `started`,
    /// so that it is kept even if the shell does not see it end: [`Shell::remember`], with
    /// the same line and time, then says how it ended.
    ///
    /// # Errors
    ///
    /// Returns the error of reading or writing the history file.
    pub fn begin_command(&mut self, command: &str, started: SystemTime) -> io::Result<()> {
        let command = command.trim_end();
        if command.is_empty() {
            return Ok(());
        }
        let entry = Entry {
            started: seconds_since_epoch(started),
            cwd: self.variable("PWD").unwrap_or_default(),
            ..Entry::new(command)
        };
        self.history()?.begin(entry)
    }

    /// Adds the command line `command`, which started at `started` and has just ended, to
    /// the history. Whether it belongs there is asked before it runs: see
    /// [`Shell::wants_in_history`].
    ///
    /// # Errors
    ///
    /// Returns the error of reading or writing the history file.
    pub fn remember(&mut self, command: &str, started: SystemTime) -> io::Result<()> {
        // What `fc` ran is remembered, not the line that asked for it.
        let reran = std::mem::take(&mut self.line.reran);
        let commands = if reran.is_empty() {
            vec![command]
        } else {
            reran.iter().map(String::as_str).collect()
        };
        let mut written = Ok(());
        for command in commands {
            let command = command.trim_end();
            if command.is_empty() {
                continue;
            }
            let entry = Entry {
                command: command.to_owned(),
                started: seconds_since_epoch(started),
                duration_ms: u64::try_from(started.elapsed().unwrap_or_default().as_millis())
                    .unwrap_or(u64::MAX),
                status: self.status,
                cwd: self.variable("PWD").unwrap_or_default(),
                session: 0,
                stage: Stage::Ended,
            };
            written = self.history()?.add(entry).and(written);
        }
        // What `fc` ran took the place of the line that was written as started.
        self.history()?.end().and(written)
    }
}

/// `time` as the history keeps it.
fn seconds_since_epoch(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}
