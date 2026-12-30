//! Drives a program through a pseudoterminal, as a terminal emulator would.

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{error, fmt, thread};

use memchr::memmem;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};
use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{Termios, Winsize, tcgetattr, tcgetpgrp, tcsetwinsize};

/// The terminal size given to the program.
const WINDOW: Winsize = Winsize {
    ws_row: 40,
    ws_col: 120,
    ws_xpixel: 0,
    ws_ypixel: 0,
};

/// How long a program may take to exit after its terminal hangs up before it is killed.
const HANGUP_GRACE: Duration = Duration::from_millis(200);
/// How often a program that was hung up is checked for having exited.
const HANGUP_POLL: Duration = Duration::from_micros(500);

/// Terminal queries and the replies a terminal would send.
///
/// Shells and prompts block on these, so a session answers them as it reads output.
const QUERIES: [(&[u8], &[u8]); 3] = [
    // Cursor position report.
    (b"\x1b[6n", b"\x1b[1;1R"),
    // Primary device attributes, in both spellings: a VT220 with no extensions.
    (b"\x1b[c", b"\x1b[?62c"),
    (b"\x1b[0c", b"\x1b[?62c"),
];

/// A program running on the slave side of a pseudoterminal.
///
/// The session keeps everything the program has written, so waits can search output that
/// arrived earlier. Dropping the session hangs up the terminal and then kills the program and
/// its process group.
#[derive(Debug)]
pub struct PtySession {
    master: OwnedFd,
    child: Child,
    output: Vec<u8>,
    /// How much of `output` has been searched for terminal queries.
    answered: usize,
    last_output_at: Option<Instant>,
}

impl PtySession {
    /// Starts `command` as the leader of a new session whose controlling terminal is a new pty.
    ///
    /// The standard streams of `command` are replaced by the pty.
    ///
    /// # Errors
    ///
    /// Fails when the pty cannot be allocated or the program cannot be started.
    pub fn spawn(mut command: Command) -> io::Result<Self> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let master = openpt(flags)?;
        grantpt(&master)?;
        unlockpt(&master)?;
        tcsetwinsize(&master, WINDOW)?;
        let slave = ioctl_tiocgptpeer(&master, flags)?;

        command
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        #[expect(
            unsafe_code,
            reason = "the standard library offers no safe way to give a child a controlling terminal"
        )]
        // SAFETY: the closure runs between fork and exec, where only async-signal-safe calls are
        // allowed. It makes two system calls and neither allocates nor takes a lock.
        unsafe {
            command.pre_exec(|| {
                rustix::process::setsid()?;
                rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
                Ok(())
            });
        }
        let child = command.spawn()?;

        Ok(PtySession {
            master,
            child,
            output: Vec::new(),
            answered: 0,
            last_output_at: None,
        })
    }

    /// Everything the program has written so far.
    #[must_use]
    pub fn output(&self) -> &[u8] {
        &self.output
    }

    /// When the most recent output was read, or `None` before any output.
    #[must_use]
    pub fn last_output_at(&self) -> Option<Instant> {
        self.last_output_at
    }

    /// The process that was started, which leads its session and its first process group.
    #[must_use]
    pub fn pid(&self) -> Pid {
        Pid::from_child(&self.child)
    }

    /// The process group that has the terminal.
    ///
    /// # Errors
    ///
    /// Fails when no group has it, as after the program has exited.
    pub fn foreground(&self) -> io::Result<Pid> {
        Ok(tcgetpgrp(&self.master)?)
    }

    /// The modes of the terminal, as the program has set them.
    ///
    /// # Errors
    ///
    /// Fails when the terminal is gone.
    pub fn modes(&self) -> io::Result<Termios> {
        // Asked on this side, Linux tells of the side of the program.
        Ok(tcgetattr(&self.master)?)
    }

    /// Changes the size of the terminal, of which the program is told by a signal.
    ///
    /// # Errors
    ///
    /// Fails when the terminal is gone.
    pub fn resize(&self, rows: u16, columns: u16) -> io::Result<()> {
        let window = Winsize {
            ws_row: rows,
            ws_col: columns,
            ..WINDOW
        };
        Ok(tcsetwinsize(&self.master, window)?)
    }

    /// Sends `bytes` to the program as if they were typed.
    ///
    /// # Errors
    ///
    /// Fails when the pty rejects the write, for example after the program has exited.
    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        write_all(&self.master, bytes)
    }

    /// Waits until `needle` appears in the output at or after byte offset `from`.
    ///
    /// Returns when the output that completed the match was read. That is the time of the last
    /// read, so it lies in the past when the match was already present.
    ///
    /// # Errors
    ///
    /// Returns [`WaitError::TimedOut`] when `timeout` passes first, and [`WaitError::Closed`] when
    /// the program exits first.
    pub fn wait_for(
        &mut self,
        needle: &[u8],
        from: usize,
        timeout: Duration,
    ) -> Result<Instant, WaitError> {
        let deadline = Instant::now() + timeout;
        let finder = memmem::Finder::new(needle);
        let mut searched = from.min(self.output.len());
        loop {
            if finder.find(&self.output[searched..]).is_some() {
                return Ok(self.last_output_at.unwrap_or_else(Instant::now));
            }
            // A match can straddle the end of what was searched, so back up by one needle.
            let overlap = needle.len().saturating_sub(1);
            searched = self.output.len().saturating_sub(overlap).max(searched);
            self.read_until(deadline)?;
        }
    }

    /// Waits until the output is longer than `len` bytes and returns when that output was read.
    ///
    /// # Errors
    ///
    /// Returns [`WaitError::TimedOut`] when `timeout` passes first, and [`WaitError::Closed`] when
    /// the program exits first.
    pub fn wait_for_output_past(
        &mut self,
        len: usize,
        timeout: Duration,
    ) -> Result<Instant, WaitError> {
        let deadline = Instant::now() + timeout;
        while self.output.len() <= len {
            self.read_until(deadline)?;
        }
        Ok(self.last_output_at.unwrap_or_else(Instant::now))
    }

    /// Reads output until none has arrived for `quiet`.
    ///
    /// Use [`last_output_at`](Self::last_output_at) afterwards to learn when the output settled.
    ///
    /// # Errors
    ///
    /// Returns [`WaitError::TimedOut`] when output keeps arriving for all of `timeout`, and
    /// [`WaitError::Closed`] when the program exits first.
    pub fn wait_until_quiet(
        &mut self,
        quiet: Duration,
        timeout: Duration,
    ) -> Result<(), WaitError> {
        let deadline = Instant::now() + timeout;
        loop {
            let quiet_deadline = Instant::now() + quiet;
            match self.read_until(quiet_deadline.min(deadline)) {
                Ok(()) => {}
                Err(WaitError::TimedOut) if quiet_deadline <= deadline => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    }

    /// Reads one chunk of output, waiting for it until `deadline`.
    fn read_until(&mut self, deadline: Instant) -> Result<(), WaitError> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec {
            tv_sec: i64::try_from(remaining.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: remaining.subsec_nanos().into(),
        };
        let ready = {
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(ready) => ready,
                Err(Errno::INTR) => return Ok(()),
                Err(errno) => return Err(WaitError::Io(errno.into())),
            }
        };
        if ready == 0 {
            return Err(WaitError::TimedOut);
        }

        let mut chunk = [0_u8; 4096];
        match rustix::io::read(&self.master, &mut chunk) {
            // Linux reports the hangup of the slave side as EIO.
            Ok(0) | Err(Errno::IO) => Err(WaitError::Closed),
            Ok(len) => {
                self.last_output_at = Some(Instant::now());
                self.output.extend_from_slice(&chunk[..len]);
                self.answer_queries().map_err(WaitError::Io)
            }
            Err(Errno::INTR | Errno::AGAIN) => Ok(()),
            Err(errno) => Err(WaitError::Io(errno.into())),
        }
    }

    /// Replies to the terminal queries in the output that has not been searched yet.
    fn answer_queries(&mut self) -> io::Result<()> {
        let mut replies = Vec::new();
        let mut position = self.answered;
        while let Some(found) = memchr::memchr(0x1b, &self.output[position..]) {
            let escape = position + found;
            let rest = &self.output[escape..];
            if let Some((query, reply)) = QUERIES.iter().find(|(query, _)| rest.starts_with(query))
            {
                replies.extend_from_slice(reply);
                position = escape + query.len();
            } else if QUERIES.iter().any(|(query, _)| query.starts_with(rest)) {
                // The output ends inside what may be a query: look again after the next read.
                self.answered = escape;
                return write_all(&self.master, &replies);
            } else {
                position = escape + 1;
            }
        }
        self.answered = self.output.len();
        write_all(&self.master, &replies)
    }
}

impl Drop for PtySession {
    /// Hangs up the terminal, then kills whatever is left of the program's process group.
    ///
    /// The program gets a short grace period to exit on the hangup, so that a shell can release its
    /// history lock and remove its temporary files. Dropping blocks for at most that long.
    fn drop(&mut self) {
        // The child leads its own process group. Signalling the group also reaches the jobs it
        // started. Errors mean the processes are already gone.
        let group = Pid::from_child(&self.child);
        let _ = kill_process_group(group, Signal::HUP);
        let deadline = Instant::now() + HANGUP_GRACE;
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(HANGUP_POLL);
        }
        let _ = kill_process_group(group, Signal::KILL);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_all(fd: &OwnedFd, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match rustix::io::write(fd, bytes) {
            Ok(written) => bytes = &bytes[written..],
            Err(Errno::INTR) => {}
            Err(errno) => return Err(errno.into()),
        }
    }
    Ok(())
}

/// Why a wait on a [`PtySession`] ended without what it waited for.
#[derive(Debug)]
#[non_exhaustive]
pub enum WaitError {
    /// The time limit passed.
    TimedOut,
    /// The program closed its side of the pty, normally by exiting.
    Closed,
    /// Reading from or writing to the pty failed.
    Io(io::Error),
}

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WaitError::TimedOut => f.write_str("timed out waiting for output"),
            WaitError::Closed => f.write_str("program closed the terminal"),
            WaitError::Io(_) => f.write_str("terminal i/o failed"),
        }
    }
}

impl error::Error for WaitError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            WaitError::Io(error) => Some(error),
            WaitError::TimedOut | WaitError::Closed => None,
        }
    }
}
