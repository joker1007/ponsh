//! The shell a person types to: it prompts, reads a line with the editor, runs it and
//! remembers it.

use std::collections::HashSet;
use std::error::Error;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use ponsh_history::History;
use ponsh_interp::{CommandSearch, Shell};
use ponsh_line::buffer::Buffer;
use ponsh_line::keymap::Keymap;
use ponsh_line::layout::Prompts;
use ponsh_line::{Asked, Context, Custom, Editor, Outcome, Plain, Span, Styles};

use crate::complete::Completer;
use crate::files::Files;
use crate::highlight::{self, Colors};
use crate::prompt::{Prompter, Waiting};

/// The longest command line that is drawn with colors.
const MAX_HIGHLIGHTED: usize = 4096;

/// What the editor asks of the shell while a line is typed.
struct Typing<'a> {
    shell: &'a mut Shell,
    prompter: &'a mut Prompter,
    completer: &'a mut Completer,
    /// Prompts that are still being drawn.
    pending: Option<Waiting>,
    /// The words seen so far that the shell has as commands itself: the same word is asked
    /// about at every key.
    commands: HashSet<String>,
    files: &'a mut Files,
    colors: &'a Colors,
}

/// `word` with the home directory in the place of a tilde at its start.
fn with_home(shell: &Shell, word: &str) -> String {
    let rest = match word.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => rest,
        _ => return word.to_owned(),
    };
    let home = shell.variable("HOME").unwrap_or_default();
    format!("{}{rest}", String::from_utf8_lossy(&home))
}

impl Typing<'_> {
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
            .run_line(format!("${{VISUAL:-${{EDITOR:-vi}}}} '{quoted}'").as_bytes());
        self.shell.set_status(status);
        if let Ok(text) = std::fs::read_to_string(&path) {
            buffer.set(text.trim_end_matches('\n'));
        }
        let _ = std::fs::remove_file(&path);
    }
}

impl highlight::Lookup for Typing<'_> {
    fn is_command(&mut self, word: &str) -> bool {
        if self.commands.contains(word) {
            return true;
        }
        // Whether there is a program of the name is asked off this thread, which does not
        // wait for a directory that does not answer.
        if let Some(found) = self.files.program(word) {
            return found;
        }
        let name = with_home(self.shell, word.strip_prefix('\\').unwrap_or(word));
        match self.shell.command_search(&name) {
            CommandSearch::Programs(paths) => self.files.has_program(word, paths),
            // What the shell has itself, it knows at once.
            CommandSearch::Known(_) => {
                self.commands.insert(word.to_owned());
                true
            }
            _ => false,
        }
    }

    fn is_file(&mut self, word: &str) -> bool {
        if word.starts_with('-') || word.len() > 255 || word.contains(['*', '?', '[']) {
            return false;
        }
        let Typing { shell, files, .. } = self;
        files.has(word, || PathBuf::from(with_home(shell, word)))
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
        let history = self.shell.loaded_history();
        let Some(history) = history.filter(|_| self.shell.expands_history()) else {
            return Ok(None);
        };
        match history.expand(text) {
            Ok(expansion) => Ok(expansion.map(|expansion| expansion.line)),
            Err(error) => Err(format!("ponsh: {error}").into()),
        }
    }

    fn verifies_history(&self) -> bool {
        self.shell.verifies_history()
    }

    fn completes_to_end(&self) -> bool {
        self.shell.completes_to_end()
    }

    fn highlight(&mut self, text: &str) -> Vec<Span> {
        if text.len() > MAX_HIGHLIGHTED {
            return Vec::new();
        }
        let colors = self.colors;
        highlight::highlight(text, self, colors)
    }

    fn styles(&self) -> Styles {
        self.colors.editor().clone()
    }

    fn abbreviation(&mut self, before: &str) -> Option<(usize, String)> {
        self.shell.abbreviation(before)
    }

    fn widget(&mut self, name: &str, keys: &[u8], buffer: &mut Buffer) -> Custom {
        let custom = self.shell.run_widget(name, keys, buffer);
        if custom == Custom::Unknown && name == "edit-command-line" {
            self.edit_elsewhere(buffer);
            return Custom::Done(Vec::new());
        }
        custom
    }

    fn continuation(&mut self) -> String {
        self.prompter.continuation(self.shell)
    }

    fn prompt(&mut self) -> Option<Prompts> {
        let (prompts, pending) = self.prompter.next(self.shell, |_| {});
        self.pending = pending;
        Some(prompts)
    }

    fn watch(&self) -> Option<ponsh_sys::Fd> {
        self.pending.as_ref().and_then(Waiting::fd)
    }

    fn ready(&mut self) -> Option<Prompts> {
        let waiting = self.pending.take()?;
        let (pending, prompts) = self.prompter.arrived(self.shell, waiting);
        self.pending = pending;
        prompts
    }

    fn has_widget(&self, name: &str) -> bool {
        self.shell.has_widget(name)
    }

    fn forget_completion(&mut self) {
        self.completer.forget();
    }

    fn complete(&mut self, before: &str) -> Asked {
        // What was put off may be what knows how to complete.
        if self.shell.has_deferred() {
            self.shell.run_all_deferred();
            self.commands.clear();
            self.files.forget();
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
        self.files.forget();
    }
}

fn warn(what: &str, error: &std::io::Error) {
    eprintln!("ponsh: {what}: {error}");
}

fn path(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}

/// The directory of ponsh under `XDG_CONFIG_HOME`, which is `~/.config` when it is not set.
fn config_directory(shell: &Shell) -> Option<PathBuf> {
    let config = shell
        .variable("XDG_CONFIG_HOME")
        .filter(|config| !config.is_empty())
        .map(path)
        .or_else(|| Some(path(shell.variable("HOME")?).join(".config")))?;
    Some(config.join("ponsh"))
}

/// The files of commands a user keeps for every interactive shell, in the order they are
/// read: `env.ponsh`, `config.ponsh` and then the files of `conf.d` in the directory of ponsh under
/// `XDG_CONFIG_HOME`, and `~/.ponshrc`.
fn startup_files(shell: &Shell) -> Vec<PathBuf> {
    let home = shell.variable("HOME").map(path);
    let mut files = Vec::new();
    if let Some(directory) = config_directory(shell) {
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

/// Runs `env.ponsh`, the one file a login shell that nobody types to reads: what sets up
/// the environment for the programs of a session. Returns whether the shell goes on.
pub(crate) fn run_login_file(shell: &mut Shell) -> ControlFlow<()> {
    let file = config_directory(shell).map(|directory| directory.join("env.ponsh"));
    run_files(shell, file)
}

/// Runs the startup files that are there.
fn run_startup_files(shell: &mut Shell) -> ControlFlow<()> {
    let files = startup_files(shell);
    run_files(shell, files)
}

/// Runs those of `files` that are there, in order.
fn run_files(shell: &mut Shell, files: impl IntoIterator<Item = PathBuf>) -> ControlFlow<()> {
    for path in files {
        match std::fs::read(&path) {
            Ok(source) => {
                shell.run_startup_file(path.into_os_string().into_vec(), &source)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => warn(&path.display().to_string(), &error),
        }
    }
    ControlFlow::Continue(())
}

/// Reads commands from the terminal and runs them until the shell is told to exit. Returns
/// the status it exits with.
pub(crate) fn run(shell: &mut Shell, startup: Startup) -> i32 {
    shell.set_interactive();
    read_commands(shell, startup);
    finish(shell)
}

/// Ends an interactive shell and returns its status. The `EXIT` trap may run programs, which
/// need the terminal: only then does it go back to whoever started the shell.
fn finish(shell: &mut Shell) -> i32 {
    let status = shell.finish();
    shell.leave_interactive();
    status
}

/// Runs `command`, the argument of `-c`, in an interactive shell: with the user's startup
/// files read, but without a prompt. Returns the status the shell exits with.
pub(crate) fn run_command(shell: &mut Shell, startup: Startup, command: &[u8]) -> i32 {
    shell.set_interactive();
    if startup == Startup::Bare || run_startup_files(shell).is_continue() {
        // Nobody will be waited for: what was put off until then runs now.
        shell.run_all_deferred();
        shell.run_command_string(command);
    }
    finish(shell)
}

fn read_commands(shell: &mut Shell, startup: Startup) {
    // The signal itself does nothing; it ends the wait for a key, and the line is drawn
    // again for the new size.
    let _ = ponsh_sys::catch_signal(ponsh_sys::SIGWINCH);
    if startup == Startup::File && run_startup_files(shell).is_break() {
        return;
    }
    let mut editor = Editor::new(ponsh_sys::STDIN, ponsh_sys::STDERR);
    // A terminal that can only print gets a line that is only printed.
    let mut plain = (shell.variable("TERM").as_deref() == Some(b"dumb"))
        .then(|| Plain::new(ponsh_sys::STDIN, ponsh_sys::STDERR));
    let mut prompter = Prompter::default();
    let mut completer = Completer::default();
    let mut files = Files::default();
    let mut colors = Colors::default();
    let mut warned_of_jobs = false;
    // A shell that has read what its user wants kept of the history tidies the file.
    let mut tidies = startup == Startup::File;
    loop {
        shell.report_jobs();
        if shell.before_prompt().is_break() {
            return;
        }
        // The history is read, the first time, and what other shells added to it is taken
        // in, while the prompt is being drawn.
        let (prompts, pending) = prompter.next(shell, |shell| {
            if std::mem::take(&mut tidies) {
                shell.tidy_history();
            }
            // A shell that does not share the history still reads it, the first time.
            let read = if shell.shares_history() {
                shell.history().and_then(History::sync).map(drop)
            } else {
                shell.history().map(drop)
            };
            if let Err(error) = read {
                warn("cannot read the history", &error);
            }
        });
        // The command that just ran may have made files, or removed them.
        files.forget();
        colors.follow(shell.variable("PONSH_COLORS").as_deref());
        let mut typing = Typing {
            shell: &mut *shell,
            prompter: &mut prompter,
            completer: &mut completer,
            pending,
            commands: HashSet::new(),
            files: &mut files,
            colors: &colors,
        };
        let read = match &mut plain {
            Some(plain) => plain.read_line(&prompts, &mut typing),
            None => editor.read_line(&prompts, &mut typing),
        };
        let unfinished = typing.pending.take();
        prompter.keep(unfinished);
        let line = match read {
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
        if kept && let Err(error) = shell.begin_command(&line, started) {
            warn("cannot write the history", &error);
        }
        let clock = Instant::now();
        let next = shell.run_line(line.as_bytes());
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
