//! Prompts that another program draws. The program runs beside the shell, so that a
//! prompt that takes long to make does not keep the user from typing: the shell shows the
//! prompt it had and puts the new one in its place when it arrives.
//!
//! The program is [starship](https://starship.rs), started as `starship prompt`. Of its
//! prompts, [`Slotted`] draws what it can before starship has: see there.

mod format;
mod own;
mod slots;
mod toml;

pub use slots::{Awaited, Drawn, Slotted};

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::AsRawFd as _;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use ponsh_sys::Fd;

/// What a prompt can tell of the shell.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The exit status of the last command.
    pub status: i32,
    /// The exit statuses of the commands of the last pipeline.
    pub pipestatus: &'a [i32],
    /// How long the last command ran.
    pub duration: Option<Duration>,
    /// How many jobs there are.
    pub jobs: usize,
    /// How wide the terminal is.
    pub columns: usize,
    /// The environment of the shell, which is where the program finds the directory, the
    /// user and its own configuration.
    pub environment: &'a [(OsString, OsString)],
}

/// Which of its prompts the program is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The one before a command.
    Main,
    /// The one before the further lines of a command.
    Continuation,
    /// The one at the right end of the line that is typed.
    Right,
}

/// A prompt that is being made.
#[derive(Debug)]
pub struct Pending {
    child: Child,
    output: ChildStdout,
    text: Vec<u8>,
    /// Whether the program may write nothing, as it does for a prompt that is not set.
    may_be_empty: bool,
}

/// Starts `program` to make a prompt, with `config` as its configuration if one is given
/// and with the one of its environment if not.
///
/// # Errors
///
/// Returns the system's error if the program cannot be started.
pub fn request(
    program: &OsStr,
    part: Part,
    facts: &Facts<'_>,
    config: Option<&Path>,
) -> io::Result<Pending> {
    let mut command = Command::new(program);
    command.arg("prompt");
    match part {
        Part::Main => {}
        Part::Continuation => {
            command.arg("--continuation");
        }
        Part::Right => {
            command.arg("--right");
        }
    }
    command
        .arg(format!("--status={}", facts.status))
        .arg(format!("--jobs={}", facts.jobs))
        .arg(format!("--terminal-width={}", facts.columns));
    if !facts.pipestatus.is_empty() {
        let statuses: Vec<String> = facts.pipestatus.iter().map(i32::to_string).collect();
        command.arg(format!("--pipestatus={}", statuses.join(" ")));
    }
    if let Some(duration) = facts.duration {
        command.arg(format!("--cmd-duration={}", duration.as_millis()));
    }
    command
        .env_clear()
        .envs(facts.environment.iter().map(|(name, value)| (name, value)))
        // A shell the program does not know gets the prompt without marks around the
        // control sequences, which this shell finds by itself.
        .env("STARSHIP_SHELL", "ponsh");
    if let Some(config) = config {
        command.env("STARSHIP_CONFIG", config);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = ponsh_sys::with_default_signals(&mut command).spawn()?;
    let output = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("no pipe to the prompt"))?;
    Ok(Pending {
        child,
        output,
        text: Vec::new(),
        may_be_empty: part == Part::Right,
    })
}

impl Pending {
    /// The descriptor that can be read when more of the prompt, or its end, has arrived.
    #[must_use]
    pub fn fd(&self) -> Fd {
        self.output.as_raw_fd()
    }

    /// Reads what has arrived, which is waited for if nothing has. Returns the prompt once
    /// all of it is there.
    ///
    /// # Errors
    ///
    /// Returns the system's error if the pipe cannot be read, and an error if the program
    /// failed or wrote nothing.
    pub fn read(&mut self) -> io::Result<Option<String>> {
        let mut bytes = [0_u8; 4096];
        match ponsh_sys::read_once(self.fd(), &mut bytes) {
            Ok(0) => {
                // The shell may have collected the program with its own children; what it
                // wrote then has to do.
                let failed = self.child.wait().is_ok_and(|status| !status.success());
                if failed || (self.text.is_empty() && !self.may_be_empty) {
                    return Err(io::Error::other("the program that draws the prompt failed"));
                }
                Ok(Some(String::from_utf8_lossy(&self.text).into_owned()))
            }
            Ok(count) => {
                self.text.extend_from_slice(&bytes[..count]);
                Ok(None)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Waits for the prompt, but no longer than `limit`.
    ///
    /// # Errors
    ///
    /// Returns the prompt still being made if it is not there in time, and why if it cannot
    /// be had at all.
    pub fn wait(mut self, limit: Duration) -> Result<String, Late> {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match ponsh_sys::wait_readable(&[self.fd()], Some(left)) {
                Ok(ready) if ready[0] => match self.read() {
                    Ok(Some(prompt)) => return Ok(prompt),
                    Ok(None) => {}
                    Err(error) => return Err(Late::Failed(error)),
                },
                Ok(_) => return Err(Late::Pending(self)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(Late::Failed(error)),
            }
            if Instant::now() >= end {
                return Err(Late::Pending(self));
            }
        }
    }
}

/// Why a prompt was not there in time.
#[derive(Debug)]
pub enum Late {
    /// It is still being made.
    Pending(Pending),
    /// It cannot be had.
    Failed(io::Error),
}

impl Drop for Pending {
    fn drop(&mut self) {
        // A prompt nobody waits for any more is not finished. A program that is gone is
        // not signalled: its number may be another process's by now.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
