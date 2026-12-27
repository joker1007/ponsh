//! The shell a person types to: it prompts, reads a line with the editor, runs it and
//! remembers it.

use std::collections::HashMap;
use std::error::Error;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use ponsh_complete::Completion;
use ponsh_history::History;
use ponsh_interp::Shell;
use ponsh_line::buffer::Buffer;
use ponsh_line::keymap::Keymap;
use ponsh_line::{Context, Custom, Editor, Outcome, Span};
use ponsh_prompt::Pending;

use crate::complete::Completer;
use crate::highlight;
use crate::prompt::Prompter;

/// The longest command line that is drawn with colors.
const MAX_HIGHLIGHTED: usize = 4096;

/// What the editor asks of the shell while a line is typed.
struct Typing<'a> {
    shell: &'a mut Shell,
    prompter: &'a mut Prompter,
    completer: &'a mut Completer,
    /// A prompt that is still being made.
    pending: Option<Pending>,
    /// Whether the words seen so far name commands and files: the same word is asked
    /// about at every key.
    commands: HashMap<String, bool>,
    files: HashMap<String, bool>,
}

impl Typing<'_> {
    /// `word` with the home directory in the place of a tilde at its start.
    fn with_home(&self, word: &str) -> String {
        let rest = match word.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => rest,
            _ => return word.to_owned(),
        };
        let home = self.shell.variable("HOME").unwrap_or_default();
        format!("{}{rest}", String::from_utf8_lossy(&home))
    }

    /// Hands the text to the editor the user has chosen and takes what it leaves.
    fn edit_elsewhere(&mut self, buffer: &mut Buffer) {
        let name = format!("ponsh-edit-{}.sh", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let created = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(buffer.text().as_bytes()));
        if let Err(error) = created {
            warn(&path.display().to_string(), &error);
            return;
        }
        let quoted = path.display().to_string().replace('\'', "'\\''");
        let status = self.shell.status();
        let _ = self
            .shell
            .run_line(&format!("${{VISUAL:-${{EDITOR:-vi}}}} '{quoted}'"));
        self.shell.set_status(status);
        if let Ok(text) = std::fs::read_to_string(&path) {
            buffer.set(text.trim_end_matches('\n'));
        }
        let _ = std::fs::remove_file(&path);
    }
}

impl highlight::Lookup for Typing<'_> {
    fn is_command(&mut self, word: &str) -> bool {
        if let Some(&known) = self.commands.get(word) {
            return known;
        }
        let name = self.with_home(word.strip_prefix('\\').unwrap_or(word));
        let found = self.shell.command_word(&name).is_some();
        self.commands.insert(word.to_owned(), found);
        found
    }

    fn is_file(&mut self, word: &str) -> bool {
        if word.starts_with('-') || word.len() > 255 || word.contains(['*', '?', '[']) {
            return false;
        }
        if let Some(&known) = self.files.get(word) {
            return known;
        }
        let found = std::fs::symlink_metadata(self.with_home(word)).is_ok();
        self.files.insert(word.to_owned(), found);
        found
    }
}

impl Context for Typing<'_> {
    fn history_len(&self) -> usize {
        self.shell.loaded_history().map_or(0, History::len)
    }

    fn history(&self, index: usize) -> Option<&str> {
        let entry = self.shell.loaded_history()?.entries().get(index)?;
        Some(&entry.command)
    }

    fn keymap(&self) -> &Keymap {
        self.shell.keymap()
    }

    fn word_chars(&self) -> String {
        match self.shell.variable("WORDCHARS") {
            Some(chars) => String::from_utf8_lossy(&chars).into_owned(),
            None => "*?_-.[]~=/&;!#$%^(){}<>".to_owned(),
        }
    }

    fn is_complete(&self, text: &str) -> bool {
        // A backslash at the end takes the next line into the command.
        let backslashes = text.bytes().rev().take_while(|&byte| byte == b'\\').count();
        if backslashes % 2 == 1 {
            return false;
        }
        !ponsh_syntax::parse(text).is_err_and(|error| error.is_incomplete())
    }

    fn expand(&self, text: &str) -> Result<Option<String>, Box<dyn Error + Send + Sync>> {
        let Some(history) = self.shell.loaded_history() else {
            return Ok(None);
        };
        match history.expand(text) {
            Ok(expansion) => Ok(expansion.map(|expansion| expansion.line)),
            Err(error) => Err(format!("ponsh: {error}").into()),
        }
    }

    fn highlight(&mut self, text: &str) -> Vec<Span> {
        if text.len() > MAX_HIGHLIGHTED {
            return Vec::new();
        }
        highlight::highlight(text, self)
    }

    fn abbreviation(&mut self, before: &str) -> Option<(usize, String)> {
        self.shell.abbreviation(before)
    }

    fn widget(&mut self, name: &str, buffer: &mut Buffer) -> Custom {
        let custom = self.shell.run_widget(name, buffer);
        if custom == Custom::Unknown && name == "edit-command-line" {
            self.edit_elsewhere(buffer);
            return Custom::Done(Vec::new());
        }
        custom
    }

    fn prompt(&mut self) -> Option<String> {
        let (prompt, pending) = self.prompter.next(self.shell, |_| {});
        self.pending = pending;
        Some(prompt)
    }

    fn watch(&self) -> Option<ponsh_sys::Fd> {
        self.pending.as_ref().map(Pending::fd)
    }

    fn ready(&mut self) -> Option<String> {
        let arrived = self.pending.as_mut()?.read();
        match arrived {
            Ok(None) => None,
            Ok(Some(prompt)) => {
                self.pending = None;
                self.prompter.arrived(&prompt);
                Some(prompt)
            }
            Err(error) => {
                self.pending = None;
                Some(self.prompter.failed(self.shell, &error))
            }
        }
    }

    fn has_widget(&self, name: &str) -> bool {
        self.shell.has_widget(name)
    }

    fn complete(&mut self, before: &str) -> Option<Completion> {
        // What was put off may be what knows how to complete.
        if self.shell.has_deferred() {
            self.shell.run_all_deferred();
            self.commands.clear();
            self.files.clear();
        }
        self.completer.complete(self.shell, before)
    }

    fn has_idle_work(&self) -> bool {
        self.shell.has_deferred()
    }

    fn idle(&mut self) {
        self.shell.run_deferred();
        // The commands and files there are may have changed.
        self.commands.clear();
        self.files.clear();
    }
}

fn warn(what: &str, error: &std::io::Error) {
    eprintln!("ponsh: {what}: {error}");
}

/// The files of commands a user keeps for every interactive shell, in the order they are
/// read: `env.ponsh`, `config.ponsh` and then the files of `conf.d` in the directory of ponsh under
/// `XDG_CONFIG_HOME`, and `~/.ponshrc`.
fn startup_files(shell: &Shell) -> Vec<PathBuf> {
    let path = |bytes: Vec<u8>| PathBuf::from(std::ffi::OsString::from_vec(bytes));
    let home = shell.variable("HOME").map(path);
    let config = shell
        .variable("XDG_CONFIG_HOME")
        .filter(|config| !config.is_empty())
        .map(path)
        .or_else(|| home.as_ref().map(|home| home.join(".config")));
    let mut files = Vec::new();
    if let Some(config) = config {
        let directory = config.join("ponsh");
        files.push(directory.join("env.ponsh"));
        files.push(directory.join("config.ponsh"));
        let mut parts: Vec<PathBuf> = std::fs::read_dir(directory.join("conf.d"))
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|part| {
                part.extension()
                    .is_some_and(|extension| extension == "ponsh")
            })
            .collect();
        parts.sort();
        files.extend(parts);
    }
    files.extend(home.map(|home| home.join(".ponshrc")));
    files
}

/// Runs the startup files that are there.
fn run_startup_files(shell: &mut Shell) -> ControlFlow<()> {
    for path in startup_files(shell) {
        match std::fs::read_to_string(&path) {
            Ok(source) => shell.run_line(&source)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => warn(&path.display().to_string(), &error),
        }
    }
    ControlFlow::Continue(())
}

/// Reads commands from the terminal and runs them until the shell is told to exit.
pub(crate) fn run(shell: &mut Shell, startup: Startup) {
    shell.set_interactive();
    read_commands(shell, startup);
    shell.leave_interactive();
}

fn read_commands(shell: &mut Shell, startup: Startup) {
    // The signal itself does nothing; it ends the wait for a key, and the line is drawn
    // again for the new size.
    let _ = ponsh_sys::catch_signal(ponsh_sys::SIGWINCH);
    if startup == Startup::File && run_startup_files(shell).is_break() {
        return;
    }
    let mut editor = Editor::new(ponsh_sys::STDIN, ponsh_sys::STDERR);
    let mut prompter = Prompter::default();
    let mut completer = Completer::default();
    let mut warned_of_jobs = false;
    loop {
        shell.report_jobs();
        if shell.before_prompt().is_break() {
            return;
        }
        // The history is read, the first time, and what other shells added to it is taken
        // in, while the prompt is being drawn.
        let (prompt, pending) = prompter.next(shell, |shell| {
            if let Err(error) = shell.history().and_then(History::sync) {
                warn("cannot read the history", &error);
            }
        });
        let mut typing = Typing {
            shell: &mut *shell,
            prompter: &mut prompter,
            completer: &mut completer,
            pending,
            commands: HashMap::new(),
            files: HashMap::new(),
        };
        let line = match editor.read_line(&prompt, &mut typing) {
            Ok(Outcome::Line(line)) => line,
            Ok(Outcome::Interrupted) => {
                shell.set_status(130);
                continue;
            }
            Ok(Outcome::Eof) => {
                if shell.has_stopped_jobs() && !warned_of_jobs {
                    eprintln!("ponsh: there are stopped jobs");
                    warned_of_jobs = true;
                    continue;
                }
                eprintln!("exit");
                return;
            }
            Err(error) => {
                warn("cannot read the terminal", &error);
                return;
            }
        };
        warned_of_jobs = false;
        if line.trim().is_empty() {
            continue;
        }
        // A line typed faster than the shell got ready still finds everything set up.
        shell.run_all_deferred();
        let kept = shell.wants_in_history(&line);
        if shell.before_command(&line).is_break() {
            return;
        }
        let started = SystemTime::now();
        let clock = Instant::now();
        let next = shell.run_line(&line);
        prompter.duration = Some(clock.elapsed());
        if kept && let Err(error) = shell.remember(&line, started) {
            warn("cannot write the history", &error);
        }
        if next.is_break() {
            return;
        }
    }
}

/// Whether an interactive shell runs the user's startup file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Startup {
    File,
    Bare,
}
