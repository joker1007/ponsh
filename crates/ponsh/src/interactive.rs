//! The shell a person types to: it prompts, reads a line with the editor, runs it and
//! remembers it.

use std::collections::HashSet;
use std::error::Error;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::ops::ControlFlow;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use ponsh_history::History;
use ponsh_interp::{CommandSearch, Shell};
use ponsh_line::buffer::Buffer;
use ponsh_line::keymap::Keymap;
use ponsh_line::layout::Prompts;
use ponsh_line::{Asked, Context, Custom, Editor, Outcome, Plain, Recalled, Request, Span, Styles};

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
    /// Hands the text to the editor the user has chosen and takes what it leaves. Returns
    /// whether the shell goes on, which it does not after an `exit` in a trap.
    fn edit_elsewhere(&mut self, buffer: &mut Buffer) -> ControlFlow<()> {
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
            return ControlFlow::Continue(());
        }
        let quoted = path.display().to_string().replace('\'', "'\\''");
        let outcome = self.shell.outcome();
        let next = self
            .shell
            .run_untyped(format!("${{VISUAL:-${{EDITOR:-vi}}}} '{quoted}'").as_bytes());
        if next.is_continue() {
            self.shell.restore_outcome(outcome);
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            buffer.set(text.trim_end_matches('\n'));
        }
        let _ = std::fs::remove_file(&path);
        next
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

    fn recall_len(&self) -> usize {
        self.shell.loaded_history().map_or(0, History::recall_len)
    }

    fn recall(&self, index: usize) -> Option<Recalled<'_>> {
        Some(match self.shell.loaded_history()?.recall(index)? {
            ponsh_history::Recalled::Kept(entry) => Recalled::Kept(&entry.command),
            ponsh_history::Recalled::Unsaved(line) => Recalled::Unsaved(line),
        })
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
        self.shell.is_complete(text)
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
            let ended = self.edit_elsewhere(buffer).is_break();
            return Custom::Done(ended.then_some(Request::Exit).into_iter().collect());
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

    fn collect_children(&mut self) -> bool {
        self.shell.collect_children()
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

/// The file of the system that login shells of every kind read.
const SYSTEM_PROFILE: &str = "/etc/profile";

/// Whether the shell seems to be started by the server of ssh to run a command: it is the first
/// one of a session. The programs of a session have `SSH_CLIENT` too, but mostly a higher `SHLVL`.
/// A shell that counts as in the place of the first one cannot be told from it, as in
/// `exec ponsh -c ...` or `$(ponsh -c ...)`, and reads the files once more.
pub(crate) fn is_run_by_ssh(shell: &Shell) -> bool {
    shell.variable("SSH_CLIENT").is_some() && shell.variable("SHLVL").as_deref() == Some(b"1")
}

/// Runs the files that set up the environment for the programs of a session, which is all
/// that a shell that nobody types to reads: `/etc/profile` in a login shell, and
/// `env.ponsh`. Returns whether the shell goes on.
pub(crate) fn run_environment_files(shell: &mut Shell, startup: &Startup) -> ControlFlow<()> {
    run_environment_files_with(Path::new(SYSTEM_PROFILE), shell, startup)
}

fn run_environment_files_with(
    profile: &Path,
    shell: &mut Shell,
    startup: &Startup,
) -> ControlFlow<()> {
    // Who does not want the file of the system does not want such a shell to read any.
    let Startup::Files {
        system: System::Read,
        ..
    } = startup
    else {
        return ControlFlow::Continue(());
    };
    run_system_profile(shell, profile)?;
    let file = config_directory(shell).map(|directory| directory.join("env.ponsh"));
    run_files(shell, file)
}

/// Runs `profile`, the file of the system, in a login shell.
fn run_system_profile(shell: &mut Shell, profile: &Path) -> ControlFlow<()> {
    if !shell.is_login() {
        return ControlFlow::Continue(());
    }
    run_file(profile, |source| {
        shell.run_system_profile(profile.as_os_str().as_bytes().to_vec(), source)
    })
}

/// `file`, in the home directory if it starts with a tilde and a slash. No other shell has
/// expanded that if a program gave the name.
fn at_home(shell: &Shell, file: &Path) -> PathBuf {
    match (file.strip_prefix("~"), shell.variable("HOME")) {
        (Ok(rest), Some(home)) => path(home).join(rest),
        _ => file.to_owned(),
    }
}

/// Runs the startup files of an interactive shell that are there.
fn run_startup_files(shell: &mut Shell, startup: &Startup) -> ControlFlow<()> {
    run_startup_files_with(Path::new(SYSTEM_PROFILE), shell, startup)
}

fn run_startup_files_with(profile: &Path, shell: &mut Shell, startup: &Startup) -> ControlFlow<()> {
    let Startup::Files {
        system,
        configuration,
    } = startup
    else {
        return ControlFlow::Continue(());
    };
    if *system == System::Read {
        run_system_profile(shell, profile)?;
    }
    let files = match configuration {
        Configuration::OfUser => startup_files(shell),
        Configuration::File(file) => vec![at_home(shell, file)],
    };
    run_files(shell, files)
}

/// Runs those of `files` that are there, in order.
fn run_files(shell: &mut Shell, files: impl IntoIterator<Item = PathBuf>) -> ControlFlow<()> {
    for path in files {
        run_file(&path, |source| {
            shell.run_startup_file(path.as_os_str().as_bytes().to_vec(), source)
        })?;
    }
    ControlFlow::Continue(())
}

/// Has `run` run the contents of `path`, if it is there. Tells why if it cannot be read.
fn run_file(path: &Path, run: impl FnOnce(&[u8]) -> ControlFlow<()>) -> ControlFlow<()> {
    match std::fs::read(path) {
        Ok(source) => return run(&source),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => warn(&path.display().to_string(), &error),
    }
    ControlFlow::Continue(())
}

/// Reads commands from the terminal and runs them until `shell`, which is interactive, is
/// told to exit. Returns the status it exits with.
pub(crate) fn run(shell: &mut Shell, startup: &Startup, editing: Editing) -> i32 {
    read_commands(shell, startup, editing);
    finish(shell)
}

/// Ends an interactive shell and returns its status. The `EXIT` trap may run programs, which
/// need the terminal: only then does it go back to whoever started the shell.
fn finish(shell: &mut Shell) -> i32 {
    let status = shell.finish();
    shell.leave_interactive();
    status
}

/// Runs `command`, the argument of `-c`, in `shell`, which is interactive: with the user's startup
/// files read, but without a prompt. Returns the status the shell exits with.
pub(crate) fn run_command(shell: &mut Shell, startup: &Startup, command: &[u8]) -> i32 {
    if run_startup_files(shell, startup).is_continue() {
        // Nobody will be waited for: what was put off until then runs now.
        shell.run_all_deferred();
        shell.run_command_string(command);
    }
    finish(shell)
}

fn read_commands(shell: &mut Shell, startup: &Startup, editing: Editing) {
    // The signal itself does nothing; it ends the wait for a key, and the line is drawn
    // again for the new size.
    let _ = ponsh_sys::catch_signal(ponsh_sys::SIGWINCH);
    if run_startup_files(shell, startup).is_break() {
        return;
    }
    let mut editor = Editor::new(ponsh_sys::STDIN, ponsh_sys::STDERR);
    // A terminal that can only print gets a line that is only printed.
    let only_prints =
        editing == Editing::Plain || shell.variable("TERM").as_deref() == Some(b"dumb");
    let mut plain = only_prints.then(|| Plain::new(ponsh_sys::STDIN, ponsh_sys::STDERR));
    let mut prompter = Prompter::default();
    let mut completer = Completer::default();
    let mut files = Files::default();
    let mut colors = Colors::default();
    // A shell that has read what its user wants kept of the history tidies the file.
    let mut tidies = startup.reads_configuration();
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
        // Before anything runs a program, which would take such a signal for its own.
        if shell.settle_signals().is_break() {
            return;
        }
        let line = match read {
            Ok(Outcome::Line(line)) => line,
            Ok(Outcome::Interrupted) => {
                shell.set_status(130);
                continue;
            }
            Ok(Outcome::Eof) => {
                if !shell.may_end() {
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
        let remembered = if kept {
            shell.remember(&line, started)
        } else {
            shell.remember_unsaved(&line)
        };
        if let Err(error) = remembered {
            warn("cannot write the history", &error);
        }
        if next.is_break() {
            return;
        }
    }
}

/// Which startup files a shell reads. What it reads of them depends on the kind of the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Startup {
    Files {
        system: System,
        configuration: Configuration,
    },
    /// None, whatever else is asked for.
    Bare,
}

/// Whether a login shell reads the file of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    Read,
    Skipped,
}

/// What an interactive shell is set up with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Configuration {
    /// The files that the user keeps for every shell.
    OfUser,
    /// This one in the place of all of those.
    File(PathBuf),
}

impl Default for Startup {
    fn default() -> Self {
        Startup::Files {
            system: System::Read,
            configuration: Configuration::OfUser,
        }
    }
}

impl Startup {
    /// Leaves out the file of the system.
    pub(crate) fn skip_system(&mut self) {
        if let Startup::Files { system, .. } = self {
            *system = System::Skipped;
        }
    }

    /// Puts `file` in the place of the files of the user.
    pub(crate) fn read_instead(&mut self, file: PathBuf) {
        if let Startup::Files { configuration, .. } = self {
            *configuration = Configuration::File(file);
        }
    }

    /// Whether an interactive shell reads the files of the user.
    fn reads_configuration(&self) -> bool {
        matches!(
            self,
            Startup::Files {
                configuration: Configuration::OfUser,
                ..
            }
        )
    }
}

/// How the lines that a person types are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Editing {
    /// With the line editor, where the terminal can do more than print.
    Lines,
    /// As on a terminal that can only print.
    Plain,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a login shell has after it has read `profile`.
    fn after(profile: &str) -> Shell {
        let directory = tempfile::tempdir().expect("a scratch directory");
        let path = directory.path().join("profile");
        std::fs::write(&path, profile).expect("the scratch directory can be written");
        let mut shell = Shell::new(b"-ponsh".to_vec(), Vec::new());
        shell.set_login();
        assert!(run_system_profile(&mut shell, &path).is_continue());
        shell
    }

    #[test]
    fn the_profile_of_the_system_sets_the_environment_and_not_the_prompt() {
        let before = Shell::new(b"ponsh".to_vec(), Vec::new());
        let shell = after(
            "export FROM_PROFILE=yes; PS1='the system> '\nexport HISTSIZE=7 HISTFILESIZE=7 HISTCONTROL=ignoredups\n",
        );
        assert_eq!(shell.variable("FROM_PROFILE").as_deref(), Some(&b"yes"[..]));
        for name in ["PS1", "HISTSIZE", "HISTFILESIZE", "HISTCONTROL"] {
            assert_eq!(shell.variable(name), before.variable(name), "{name}");
        }
    }

    #[test]
    fn an_error_in_the_profile_does_not_end_the_shell() {
        let shell =
            after(": ${missing?not there}\nset -u; echo $missing; set +u\nset +u; LATE=yes\n");
        assert_eq!(shell.variable("LATE").as_deref(), Some(&b"yes"[..]));
    }

    #[test]
    fn the_profile_of_the_system_sees_no_bash() {
        let shell = after("SEEN=\"${BASH-}${BASH_VERSION-}${BASH_VERSINFO-}\"\n");
        assert_eq!(shell.variable("SEEN").as_deref(), Some(&b""[..]));
        let before = Shell::new(b"ponsh".to_vec(), Vec::new());
        for name in ["BASH", "BASH_VERSION"] {
            assert!(shell.variable(name).is_some(), "{name}");
            assert_eq!(shell.variable(name), before.variable(name), "{name}");
        }
    }

    #[test]
    fn only_a_login_shell_reads_the_profile_and_it_need_not_be_there() {
        let directory = tempfile::tempdir().expect("a scratch directory");
        let path = directory.path().join("profile");
        let mut shell = Shell::new(b"-ponsh".to_vec(), Vec::new());
        shell.set_login();
        assert!(run_system_profile(&mut shell, &path).is_continue());
        std::fs::write(&path, "exit 3\n").expect("the scratch directory can be written");
        assert!(run_system_profile(&mut shell, &path).is_break());
        let mut other = Shell::new(b"ponsh".to_vec(), Vec::new());
        assert!(run_system_profile(&mut other, &path).is_continue());
    }

    /// The files that a shell reads as `run` starts it, in order.
    fn read_by(
        startup: &Startup,
        login: bool,
        run: fn(&Path, &mut Shell, &Startup) -> ControlFlow<()>,
    ) -> String {
        let home = tempfile::tempdir().expect("a scratch directory");
        let directory = home.path().join(".config/ponsh");
        std::fs::create_dir_all(&directory).expect("the scratch directory can be written");
        let profile = home.path().join("profile");
        for (path, name) in [
            (profile.clone(), "profile"),
            (directory.join("env.ponsh"), "env"),
            (directory.join("config.ponsh"), "config"),
            (home.path().join("other"), "other"),
        ] {
            let text = format!("READ=\"$READ {name}\"\n");
            std::fs::write(path, text).expect("the scratch directory can be written");
        }
        let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
        if login {
            shell.set_login();
        }
        let place = format!(
            "READ=; unset XDG_CONFIG_HOME; HOME='{0}'; cd '{0}'",
            home.path().display()
        );
        shell.run(place.as_bytes());
        // The file is named as on the command line, but the test is not in the directory.
        let startup = match startup {
            Startup::Files {
                system,
                configuration: Configuration::File(file),
            } => Startup::Files {
                system: *system,
                configuration: Configuration::File(home.path().join(file)),
            },
            other => other.clone(),
        };
        assert!(run(&profile, &mut shell, &startup).is_continue());
        let read = shell.variable("READ").expect("it was set");
        String::from_utf8_lossy(&read).trim().to_owned()
    }

    #[test]
    fn the_options_choose_the_files_of_the_system_and_of_the_user() {
        let changed = |changes: &[fn(&mut Startup)]| {
            let mut startup = Startup::default();
            for change in changes {
                change(&mut startup);
            }
            startup
        };
        let skip: fn(&mut Startup) = Startup::skip_system;
        let instead: fn(&mut Startup) = |startup| startup.read_instead("other".into());
        // What an interactive login shell, an interactive shell and another login shell read.
        for (startup, login, plain, environment) in [
            (
                changed(&[]),
                "profile env config",
                "env config",
                "profile env",
            ),
            (changed(&[skip]), "env config", "env config", ""),
            (changed(&[instead]), "profile other", "other", "profile env"),
            (changed(&[instead, skip]), "other", "other", ""),
            (Startup::Bare, "", "", ""),
        ] {
            assert_eq!(read_by(&startup, true, run_startup_files_with), login);
            assert_eq!(read_by(&startup, false, run_startup_files_with), plain);
            let read = read_by(&startup, true, run_environment_files_with);
            assert_eq!(read, environment, "{startup:?}");
        }
        let mut bare = Startup::Bare;
        skip(&mut bare);
        instead(&mut bare);
        assert_eq!(bare, Startup::Bare);
    }
}
