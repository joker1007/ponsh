//! What a shell that a person types to needs beyond running commands: a prompt, the
//! history of what was typed, and command lines that end without ending the shell.

use std::ffi::CString;
use std::io;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use ponsh_history::{Duplicates, Entry, History, Keeping, Stage};
use ponsh_syntax::PromptValue;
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

/// The byte that an octal escape stands for, and how many digits it has. `text` is what is behind
/// the backslash. An escape has three digits, or fewer at the end of the prompt, as in bash.
fn octal_byte(text: &[u8]) -> Option<(u8, usize)> {
    let digits = text.iter().take(3);
    let digits = digits
        .take_while(|byte| matches!(byte, b'0'..=b'7'))
        .count();
    if digits == 0 || digits < 3 && digits < text.len() {
        return None;
    }
    // As in bash, what does not fit a byte loses its high bit.
    let value = text[..digits]
        .iter()
        .fold(0_u8, |value, digit| (value << 3) | (digit - b'0'));
    Some((value, digits))
}

/// A value as a prompt shows it: a control character would act on the terminal, or be the end
/// of a command where the prompt runs one, and is written as a caret and a character. A tab
/// stays, as in bash.
fn visible(value: &[u8]) -> Bytes {
    let mut shown = Bytes::with_capacity(value.len());
    for &byte in value {
        if byte.is_ascii_control() && byte != b'\t' {
            shown.extend([b'^', byte ^ 0x40]);
        } else {
            shown.push(byte);
        }
    }
    shown
}

/// Whether the marks around what does not move the cursor are put into a prompt: they
/// are for a line editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marks {
    Kept,
    Dropped,
}

/// A prompt whose escapes have been replaced.
#[derive(Debug, Default)]
struct DecodedPrompt {
    text: Bytes,
    /// What belongs into the text and is not to be expanded with it.
    values: Vec<PromptValue>,
}

impl DecodedPrompt {
    /// Puts a value at the end.
    fn push_value(&mut self, text: Bytes) {
        let at = self.text.len();
        self.values.push(PromptValue { at, text });
    }

    /// The text with the values in it as they are.
    fn filled(&self) -> Bytes {
        let mut filled = Bytes::with_capacity(self.text.len());
        let mut from = 0;
        for value in &self.values {
            filled.extend_from_slice(&self.text[from..value.at]);
            filled.extend_from_slice(&value.text);
            from = value.at;
        }
        filled.extend_from_slice(&self.text[from..]);
        filled
    }
}

/// The format, in the notation of `strftime`, of the time that the escape `escape` of a
/// prompt stands for; `None` if it is not one for a time. The format of `\D{...}` is
/// taken from `rest`.
fn time_format<'p>(escape: u8, rest: &mut &'p [u8]) -> Option<&'p [u8]> {
    Some(match escape {
        b't' => b"%H:%M:%S",
        b'T' => b"%I:%M:%S",
        b'@' => b"%I:%M %p",
        b'A' => b"%H:%M",
        b'd' => b"%a %b %d",
        b'D' => {
            let format = rest.strip_prefix(b"{")?;
            // A format that is not closed reaches to the end, as in bash.
            let length = format.iter().position(|&byte| byte == b'}');
            let (format, behind) = format.split_at(length.unwrap_or(format.len()));
            *rest = behind.get(1..).unwrap_or_default();
            if format.is_empty() { b"%X" } else { format }
        }
        _ => return None,
    })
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
        let raw = raw.unwrap_or_else(|| unset.as_bytes().to_vec());
        lossy(&self.expand_prompt(&raw, Marks::Kept)).into_owned()
    }

    /// The prompt that `raw` describes, which is what `${name@P}` gives too.
    pub(crate) fn expand_prompt(&mut self, raw: &[u8], marks: Marks) -> Bytes {
        let expands = self.shopt("promptvars");
        // A dollar sign that the escape made is not the start of an expansion.
        let dollar: &[u8] = if expands { b"\\$" } else { b"$" };
        let decoded = self.decode_prompt(raw, marks, dollar);
        if !expands || !decoded.text.iter().any(|byte| b"$`\\".contains(byte)) {
            return decoded.filled();
        }
        let outcome = self.outcome();
        let options = self.parse_options();
        // A value that means nothing wherever it stands needs no look at where that is.
        let text = if decoded.values.iter().all(PromptValue::is_plain) {
            Ok(decoded.filled())
        } else {
            ponsh_syntax::fill_prompt(&decoded.text, &decoded.values, options)
        };
        let expanded = match text {
            Ok(text) => self.interruptible(|shell| shell.expand_decoded_prompt(&text)),
            Err(error) => {
                self.report(format_args!("syntax error: {error}"));
                None
            }
        };
        self.restore_outcome(outcome);
        expanded.unwrap_or_else(|| decoded.filled())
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
    fn short_directory(&self) -> Bytes {
        let pwd = self.variable("PWD").unwrap_or_default();
        let home = self.variable("HOME").unwrap_or_default();
        if home.is_empty() || home == b"/" {
            return pwd;
        }
        match pwd.strip_prefix(home.as_slice()) {
            Some(rest) if rest.is_empty() || rest.starts_with(b"/") => [b"~", rest].concat(),
            _ => pwd,
        }
    }

    /// Replaces the escapes in `raw`, and `\$` by `dollar` for a user who is not root.
    fn decode_prompt(&self, raw: &[u8], marks: Marks, dollar: &[u8]) -> DecodedPrompt {
        let time = |format: &[u8]| {
            let format = CString::new(format).ok()?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
            let now = i64::try_from(now.as_secs()).ok()?;
            ponsh_sys::format_time(&format, now)
        };
        let mut out = DecodedPrompt::default();
        let mut rest = raw;
        while let Some((&byte, behind)) = rest.split_first() {
            rest = behind;
            if byte != b'\\' {
                out.text.push(byte);
                continue;
            }
            if let Some((byte, digits)) = octal_byte(rest) {
                rest = &rest[digits..];
                // A text cannot hold a byte that is zero.
                out.text.extend(Some(byte).filter(|&byte| byte != 0));
                continue;
            }
            let Some((&escape, behind)) = rest.split_first() else {
                out.text.push(b'\\');
                break;
            };
            rest = behind;
            if let Some(format) = time_format(escape, &mut rest) {
                // What the prompt itself says is shown as it is.
                out.push_value(time(format).unwrap_or_default());
                continue;
            }
            match escape {
                b'a' => out.text.push(0x07),
                b'e' => out.text.push(0x1b),
                b'n' => out.text.push(b'\n'),
                b'r' => out.text.push(b'\r'),
                b'[' | b']' if marks == Marks::Dropped => {}
                b'[' => out.text.push(0x01),
                b']' => out.text.push(0x02),
                b's' => {
                    let name = self.name.rsplit(|&byte| byte == b'/').next();
                    let name = name.unwrap_or(b"ponsh");
                    let dashes = name.iter().take_while(|&&byte| byte == b'-').count();
                    out.push_value(visible(&name[dashes..]));
                }
                b'u' => {
                    let user = self.variable("USER");
                    out.push_value(user.map_or_else(|| b"?".to_vec(), |user| visible(&user)));
                }
                b'h' | b'H' => {
                    let host = std::fs::read("/proc/sys/kernel/hostname");
                    let host = host.unwrap_or_else(|_| b"localhost".to_vec());
                    let host = host.trim_ascii();
                    let short = host.split(|&byte| byte == b'.').next().unwrap_or(host);
                    out.push_value(visible(if escape == b'h' { short } else { host }));
                }
                b'w' => out.push_value(visible(&self.short_directory())),
                b'W' => {
                    let directory = self.short_directory();
                    let last = directory.rsplit(|&byte| byte == b'/').next();
                    let last = last.filter(|last| !last.is_empty());
                    out.push_value(visible(last.unwrap_or(&directory)));
                }
                b'$' if ponsh_sys::user_ids().1 == 0 => out.text.push(b'#'),
                b'$' => out.text.extend_from_slice(dollar),
                // The version of bash that the shell says it is: 5.2, and 5.2.0.
                b'v' | b'V' => {
                    let patched = BASH_VERSION.split('(').next().unwrap_or(BASH_VERSION);
                    let short = patched.rsplit_once('.').map_or(patched, |(short, _)| short);
                    let version = if escape == b'v' { short } else { patched };
                    out.text.extend_from_slice(version.as_bytes());
                }
                b'j' => {
                    let jobs = self.jobs.iter().count();
                    out.text.extend_from_slice(jobs.to_string().as_bytes());
                }
                b'!' | b'#' => {
                    let number = self.history.as_ref().map_or(0, History::len) + 1;
                    out.text.extend_from_slice(number.to_string().as_bytes());
                }
                // One backslash, which the expansion that follows takes for a quote.
                b'\\' => out.text.push(b'\\'),
                other => out.text.extend([b'\\', other]),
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

    /// Remembers the command line `line`, which has just ended and does not go into the
    /// history, for the keys that step through earlier lines. It may be a secret, and is
    /// written nowhere.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the history file, if it was not read before.
    pub fn remember_unsaved(&mut self, line: &str) -> io::Result<()> {
        self.history()?.remember_unsaved(line);
        Ok(())
    }
}

/// `time` as the history keeps it.
fn seconds_since_epoch(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}
