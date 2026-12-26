//! Runs spec cases against a shell and compares the result with the expectation.

use std::ffi::OsString;
use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::spec::SpecCase;

/// How often a running case is checked for completion.
const POLL_INTERVAL: Duration = Duration::from_micros(200);

/// A shell under test: a program and the arguments that precede `-c script`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    program: OsString,
    args: Vec<OsString>,
}

impl Shell {
    /// Creates a shell that is run as `program -c script`.
    pub fn new(program: impl Into<OsString>) -> Self {
        Shell {
            program: program.into(),
            args: Vec::new(),
        }
    }

    /// Adds arguments that are passed before `-c`.
    #[must_use]
    pub fn with_args<A: Into<OsString>>(mut self, args: impl IntoIterator<Item = A>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Splits a command line such as `bash --norc` on whitespace.
    ///
    /// Returns `None` when the line holds no program. Quoting is not interpreted.
    #[must_use]
    pub fn from_command_line(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let program = words.next()?;
        Some(Shell::new(program).with_args(words))
    }
}

impl fmt::Display for Shell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.program.display())?;
        for arg in &self.args {
            write!(f, " {}", arg.display())?;
        }
        Ok(())
    }
}

/// What a script produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// The bytes written to standard output.
    pub stdout: Vec<u8>,
    /// The bytes written to standard error.
    pub stderr: Vec<u8>,
    /// The exit status, or `None` when a signal ended the shell.
    pub status: Option<i32>,
}

/// The result of running one case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The output matched the expectation.
    Pass,
    /// The shell finished with a different stdout or status.
    Fail(Output),
    /// The shell was still running at the time limit and was killed.
    TimedOut,
}

impl Outcome {
    /// Returns whether the case passed.
    #[must_use]
    pub fn is_pass(&self) -> bool {
        matches!(self, Outcome::Pass)
    }
}

/// Runs `case` in `shell` and compares its stdout and exit status with the expectation.
///
/// The script runs in an empty temporary directory, which is also `HOME`, with a minimal
/// environment (`PATH=/usr/bin:/bin`, `LC_ALL=C`, `TZ=UTC`) and no standard input. A script that
/// outlives `timeout` is killed together with the processes it started.
///
/// # Errors
///
/// Fails when the temporary directory cannot be set up or the shell cannot be started.
pub fn run_case(shell: &Shell, case: &SpecCase, timeout: Duration) -> io::Result<Outcome> {
    let scratch = tempfile::tempdir()?;
    let work_dir = scratch.path().join("work");
    let stdout_path = scratch.path().join("stdout");
    let stderr_path = scratch.path().join("stderr");
    fs::create_dir(&work_dir)?;

    let mut child = Command::new(&shell.program)
        .args(&shell.args)
        .arg("-c")
        .arg(&case.script)
        .current_dir(&work_dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &work_dir)
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(File::create(&stdout_path)?)
        .stderr(File::create(&stderr_path)?)
        .spawn()?;

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            // The script may have started other processes; they share its process group.
            let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
            child.wait()?;
            return Ok(Outcome::TimedOut);
        }
        thread::sleep(POLL_INTERVAL);
    };

    let output = Output {
        stdout: fs::read(&stdout_path)?,
        stderr: fs::read(&stderr_path)?,
        status: status.code(),
    };
    let stdout_matches = case
        .expected
        .stdout
        .as_ref()
        .is_none_or(|expected| expected.as_bytes() == output.stdout);
    if stdout_matches && output.status == Some(case.expected.status) {
        Ok(Outcome::Pass)
    } else {
        Ok(Outcome::Fail(output))
    }
}
