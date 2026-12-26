//! The shell a person types to: it prompts, reads a line with the editor, runs it and
//! remembers it.

use std::ops::ControlFlow;
use std::os::unix::ffi::OsStringExt as _;
use std::time::SystemTime;

use ponsh_history::History;
use ponsh_interp::Shell;
use ponsh_line::{Context, Editor, Outcome};

/// What the editor asks of the shell while a line is typed.
struct Typing<'a> {
    history: Option<&'a History>,
}

impl Context for Typing<'_> {
    fn history_len(&self) -> usize {
        self.history.map_or(0, History::len)
    }

    fn history(&self, index: usize) -> Option<&str> {
        let entry = self.history?.entries().get(index)?;
        Some(&entry.command)
    }

    fn is_complete(&self, text: &str) -> bool {
        // A backslash at the end takes the next line into the command.
        let backslashes = text.bytes().rev().take_while(|&byte| byte == b'\\').count();
        if backslashes % 2 == 1 {
            return false;
        }
        !ponsh_syntax::parse(text).is_err_and(|error| error.is_incomplete())
    }

    fn expand(&self, text: &str) -> Result<Option<String>, String> {
        let Some(history) = self.history else {
            return Ok(None);
        };
        match history.expand(text) {
            Ok(expansion) => Ok(expansion.map(|expansion| expansion.line)),
            Err(error) => Err(format!("ponsh: {error}")),
        }
    }
}

fn warn(what: &str, error: &std::io::Error) {
    eprintln!("ponsh: {what}: {error}");
}

/// Runs the file of commands a user keeps for every interactive shell, if there is one.
fn run_startup_file(shell: &mut Shell) -> ControlFlow<()> {
    let Some(home) = shell.variable("HOME") else {
        return ControlFlow::Continue(());
    };
    let mut path = home;
    path.extend_from_slice(b"/.ponshrc");
    let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(path));
    match std::fs::read_to_string(&path) {
        Ok(source) => shell.run_line(&source),
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                warn(&path.display().to_string(), &error);
            }
            ControlFlow::Continue(())
        }
    }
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
    if let Err(error) = shell.history() {
        warn("cannot read the history", &error);
    }
    if startup == Startup::File && run_startup_file(shell).is_break() {
        return;
    }
    let mut editor = Editor::new(ponsh_sys::STDIN, ponsh_sys::STDERR);
    let mut warned_of_jobs = false;
    loop {
        shell.report_jobs();
        if let Err(error) = shell.history().and_then(History::sync) {
            warn("cannot read the history", &error);
        }
        let prompt = shell.prompt("PS1");
        let typing = Typing {
            history: shell.loaded_history(),
        };
        let line = match editor.read_line(&prompt, &typing) {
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
        let started = SystemTime::now();
        let next = shell.run_line(&line);
        if let Err(error) = shell.remember(&line, started) {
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
