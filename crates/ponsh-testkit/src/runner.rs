//! Runs spec cases against a shell and compares the result with the expectation.

use std::ffi::OsString;
use std::fs::{self, File};
use std::os::fd::BorrowedFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use rustix::io::{FdFlags, fcntl_setfd};
use rustix::process::{
    Pid, Resource, Rlimit, Signal, WaitId, WaitIdOptions, kill_process_group, setrlimit, waitid,
};

use crate::spec::SpecCase;

/// What a script may use at most: seconds of the processor, bytes of memory, bytes in a file.
/// The memory includes the gigabyte that ponsh sets aside for its stack.
const LIMITS: [(Resource, u64); 4] = [
    (Resource::Cpu, 20),
    (Resource::Data, 2 << 30),
    (Resource::Fsize, 64 << 20),
    (Resource::Core, 0),
];

/// The descriptors that scripts use by number. What the runner was itself started with there
/// is not for them.
const SCRIPT_FDS: std::ops::Range<i32> = 3..10;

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

    /// The command that starts the shell with its arguments and nothing else.
    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        command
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
    /// The signal that ended the shell, if one did.
    pub signal: Option<i32>,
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
/// outlives `timeout` is killed. What it started is
/// killed when it ends, and it has limits on memory, time and the size of files.
///
/// # Errors
///
/// Fails when the temporary directory cannot be set up or the shell cannot be started.
pub fn run_case(shell: &Shell, case: &SpecCase, timeout: Duration) -> io::Result<Outcome> {
    let scratch = tempfile::tempdir()?;
    let Some(output) = run_script(shell, &[&case.script], timeout, scratch.path())? else {
        return Ok(Outcome::TimedOut);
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

/// The directory in `scratch` that [`run_script`] runs a script in.
pub(crate) fn work_dir(scratch: &Path) -> PathBuf {
    scratch.join("work")
}

/// Runs `script`, the text and what the shell takes after it, in the empty directory `scratch`, as [`run_case`] describes. Returns `None`
/// if it was still running after `timeout`.
pub(crate) fn run_script(
    shell: &Shell,
    script: &[&str],
    timeout: Duration,
    scratch: &Path,
) -> io::Result<Option<Output>> {
    let work_dir = work_dir(scratch);
    let stdout_path = scratch.join("stdout");
    let stderr_path = scratch.join("stderr");
    fs::create_dir(&work_dir)?;

    let mut command = Command::new(&shell.program);
    command
        .args(&shell.args)
        .arg("-c")
        .args(script)
        .current_dir(&work_dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &work_dir)
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .stdout(File::create(&stdout_path)?)
        .stderr(File::create(&stderr_path)?);
    #[expect(
        unsafe_code,
        reason = "the standard library offers no stable way to give a child a session of its own"
    )]
    // SAFETY: the closure runs between fork and exec, where only async-signal-safe calls are
    // allowed. It makes system calls alone and neither allocates nor takes a lock. A borrowed
    // descriptor is used for one call, which fails if it is not open.
    unsafe {
        // Without a terminal of its own, an interactive shell in the script would take the
        // one that the tests are run from.
        command.pre_exec(|| {
            rustix::process::setsid()?;
            for (resource, most) in LIMITS {
                let limit = Rlimit {
                    current: Some(most),
                    maximum: Some(most),
                };
                setrlimit(resource, limit)?;
            }
            for fd in SCRIPT_FDS {
                let fd = BorrowedFd::borrow_raw(fd);
                let _ = fcntl_setfd(fd, FdFlags::CLOEXEC);
            }
            Ok(())
        });
    }
    let mut child = command.spawn()?;

    let group = Pid::from_child(&child);
    let deadline = Instant::now() + timeout;
    // The shell is not taken off the list of processes before its group is killed, so that
    // the number still belongs to it.
    let look = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
    while waitid(WaitId::Pid(group), look)?.is_none() {
        if Instant::now() >= deadline {
            // The script may have started other processes; they share its process group.
            let _ = kill_process_group(group, Signal::KILL);
            child.wait()?;
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }

    // What the script left running could still write to the directory that is about to go.
    let _ = kill_process_group(group, Signal::KILL);
    let status = child.wait()?;
    Ok(Some(Output {
        stdout: fs::read(&stdout_path)?,
        stderr: fs::read(&stderr_path)?,
        status: status.code(),
        signal: status.signal(),
    }))
}
