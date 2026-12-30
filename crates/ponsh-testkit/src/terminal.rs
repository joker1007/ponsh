//! Types a made-up session at a shell, and checks between the steps that the shell is well.
//!
//! After every step the shell has to be back at its prompt and run a command. Then the
//! terminal has to be in the modes of the line editor and belong to the shell, the shell may
//! have no descriptors besides those it had at first, and no children besides its jobs, and
//! programs have to find the terminal, their signals and their descriptors as at first. In
//! the end the shell has to leave when it is told to, and leave nothing behind.
//!
//! Nothing here waits for a fixed time and then takes the shell to be ready: each wait is
//! for something that the shell or a program writes or changes, up to a limit.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fmt, fs, io};

use memchr::memmem;
use rustix::fs::{CWD, Mode, mkfifoat};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

use crate::pty::{PtySession, WaitError};
use crate::runner::Shell;
use crate::typing::{INTERRUPT, Press, Step, Typing};

/// What the commands that go on until they are ended write to the terminal first.
pub(crate) const BEGUN: &str = "[up]";

/// What the shell writes before each prompt. A terminal shows nothing of it.
const MARK: &[u8] = b"\x1b]777;prompt\x07";

/// The command that writes [`MARK`].
const WRITE_MARK: &str = "printf '\\033]777;prompt\\007'";

/// How long the shell has to write nothing to be taken to wait for a key. If it was only
/// slow, no more comes of it than that a key is pressed early.
const QUIET: Duration = Duration::from_millis(40);

/// How often a wait looks at what does not show in the output.
const POLL: Duration = Duration::from_millis(1);

/// How often the interrupt key is pressed at most to get out of whatever goes on: out of a
/// completion, its menu, the program that was called, and the line. A program that is just
/// ending may take one with it.
const INTERRUPTS: usize = 20;

/// The commands that sessions use, as files to put into a directory of `PATH`.
const COMMANDS: &[(&str, &str)] = &[
    // Goes on until it is ended.
    (
        "hold",
        "#!/bin/sh\nprintf '[up]' > /dev/tty\nexec sleep 1000\n",
    ),
    // Reads the terminal until its end.
    ("feed", "#!/bin/sh\nprintf '[up]\\n' > /dev/tty\nexec cat\n"),
    // Tells what a program finds: the modes of the terminal, the signals that are blocked
    // or ignored, and the open descriptors, besides the jobs it is given.
    (
        "probe",
        "#!/bin/sh
printf '<%s:' \"$1\"
stty -g
sed -n '/^Sig[BI]/p' /proc/self/status
for fd in /proc/$$/fd/*; do printf '%s ' \"${fd##*/}\"; done
id=$1
shift
printf '\\njobs %s \\n:%s>' \"$*\" \"$id\"
",
    ),
];

/// What is run first: what sessions use of the shell itself.
const SETUP: &str = "\
HISTCONTROL=ignorespace
endjob() { kill -KILL %+; }
_slow() { sleep 0.3; COMPREPLY=(slowly slower); }
complete -F _slow slow
complete -W 'build bundle bench list' tool
if [ -n \"$PONSH_VERSION\" ]; then
  _append() { BUFFER=\"$BUFFER$(echo b)\"; CURSOR=${#BUFFER}; }
  _sleep() { sleep 0.2; }
  _redraw() { cd . ; true | true; zle reset-prompt; }
  zle -N _append; zle -N _sleep; zle -N _redraw
  bindkey '^Xa' _append; bindkey '^Xs' _sleep; bindkey '^Xp' _redraw
fi
";

/// How a shell failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Trouble {
    /// It wrote the message of a panic.
    Panic,
    /// It ended without being told to.
    Ended,
    /// No prompt came back.
    Stuck,
    /// There was a prompt, but a command that was typed there did not run.
    Deaf,
    /// Some other process group had the terminal while the shell showed its prompt.
    Foreground,
    /// The terminal was not in the modes of the line editor at the prompt.
    Modes,
    /// The shell did not sleep while there was nothing to do.
    Busy,
    /// It had more descriptors than at first.
    Descriptors,
    /// It had a child that was none of its jobs, or one it had not waited for.
    Children,
    /// A program found the terminal, its signals or its descriptors other than at first.
    Surroundings,
    /// It did not end when it was told to.
    Endless,
    /// Processes were left when it had ended.
    Remains,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Trouble::Panic => "panic",
            Trouble::Ended => "ended",
            Trouble::Stuck => "stuck",
            Trouble::Deaf => "deaf",
            Trouble::Foreground => "foreground",
            Trouble::Modes => "modes",
            Trouble::Busy => "busy",
            Trouble::Descriptors => "descriptors",
            Trouble::Children => "children",
            Trouble::Surroundings => "surroundings",
            Trouble::Endless => "endless",
            Trouble::Remains => "remains",
        })
    }
}

/// What went wrong in a session, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// What went wrong.
    pub trouble: Trouble,
    /// How many steps had been done before the one that showed it.
    pub step: usize,
    /// What was found in the place of what.
    pub detail: String,
    /// The last of what the shell wrote.
    pub output: String,
}

/// What became of a session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// What went wrong, if anything did.
    pub failure: Option<Failure>,
    /// The steps that the interrupt key had to be pressed more than once to get out of. That
    /// may be right, as for a completion and then the line, but it also hides an interrupt
    /// that was lost.
    pub pressed_again: Vec<String>,
}

/// Why a session was left early.
enum Stop {
    Trouble(Trouble, String),
    Io(io::Error),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Stop::Io(error)
    }
}

type Played<T> = Result<T, Stop>;

fn trouble<T>(trouble: Trouble, detail: impl Into<String>) -> Played<T> {
    Err(Stop::Trouble(trouble, detail.into()))
}

/// Types `typing` at `shell`, in a home directory of its own. Whatever the shell has to do
/// may take it `limit`.
///
/// # Errors
///
/// Fails when the shell cannot be started or the system does not tell about it.
pub fn play(shell: &Shell, typing: &Typing, limit: Duration) -> io::Result<Outcome> {
    let mut terminal = Terminal::start(shell, limit)?;
    let mut step = 0;
    let played = terminal.play(typing, &mut step);
    let pressed_again = std::mem::take(&mut terminal.pressed_again);
    let (trouble, detail) = match played {
        Ok(()) => {
            return Ok(Outcome {
                failure: None,
                pressed_again,
            });
        }
        Err(Stop::Trouble(trouble, detail)) => (trouble, detail),
        // The terminal tells nothing any more when the shell has just ended.
        Err(Stop::Io(error)) if terminal.is_over() => {
            (Trouble::Ended, format!("there is no shell: {error}"))
        }
        Err(Stop::Io(error)) => return Err(error),
    };
    let output = terminal.session.output();
    // A panic shows as something else first.
    let panicked = has_panicked(output);
    let last = &output[output.len().saturating_sub(300)..];
    let failure = Failure {
        trouble: if panicked { Trouble::Panic } else { trouble },
        step,
        detail,
        output: String::from_utf8_lossy(last).into_owned(),
    };
    Ok(Outcome {
        failure: Some(failure),
        pressed_again,
    })
}

fn has_panicked(output: &[u8]) -> bool {
    memmem::find(output, b"panicked at").is_some()
}

/// What `/proc` tells of a process.
struct Process {
    pid: i32,
    state: char,
    parent: i32,
    group: i32,
    session: i32,
}

impl Process {
    /// Returns `None` if there is no such process.
    fn read(pid: i32) -> Option<Process> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name may have blanks and parentheses in it.
        let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
        let state = fields.next()?.chars().next()?;
        let mut number = || fields.next()?.parse().ok();
        Some(Process {
            pid,
            state,
            parent: number()?,
            group: number()?,
            session: number()?,
        })
    }

    /// The processes of the session that `leader` leads, without itself.
    fn of_session(leader: i32) -> io::Result<Vec<Process>> {
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc")? {
            let name = entry?.file_name();
            let pid = name.to_str().and_then(|name| name.parse().ok());
            if let Some(process) = pid.and_then(Process::read)
                && process.session == leader
                && process.pid != leader
            {
                found.push(process);
            }
        }
        Ok(found)
    }
}

impl fmt::Display for Process {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let command = fs::read(format!("/proc/{}/cmdline", self.pid)).unwrap_or_default();
        let command = String::from_utf8_lossy(&command).replace('\0', " ");
        write!(
            f,
            "{} {} (parent {}, group {}) {command}",
            self.pid, self.state, self.parent, self.group
        )
    }
}

/// How the shell and its terminal are at the first prompt, and have to be at every one.
struct Baseline {
    modes: String,
    descriptors: BTreeMap<String, String>,
    surroundings: String,
}

struct Terminal {
    session: PtySession,
    /// The shell, which leads the session.
    shell: Pid,
    limit: Duration,
    /// How often the shell was probed.
    probes: usize,
    /// See [`Outcome`].
    pressed_again: Vec<String>,
    _home: TempDir,
}

impl Drop for Terminal {
    /// Ends every process of the session. The shell has not been waited for yet, so no other
    /// session can have its number.
    fn drop(&mut self) {
        let _ = self.end_children();
        let _ = kill_process(self.shell, Signal::KILL);
        let _ = self.end_children();
    }
}

fn write_command(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// Makes what the sessions find in their home directory.
fn furnish(home: &Path) -> io::Result<()> {
    let bin = home.join("bin");
    fs::create_dir(&bin)?;
    for (name, text) in COMMANDS {
        write_command(&bin.join(name), text)?;
    }
    fs::write(home.join("setup"), SETUP)?;
    fs::write(home.join("plain"), "plain\n")?;
    fs::write(home.join("held"), "hold\n")?;
    mkfifoat(CWD, home.join("pipe"), Mode::RWXU)?;
    let many = home.join("many");
    fs::create_dir_all(many.join("inner/most"))?;
    for number in 0..60 {
        fs::write(many.join(format!("file {number}")), "")?;
    }
    fs::write(many.join("\u{3042}\u{3044}'\n"), "")
}

impl Terminal {
    fn start(shell: &Shell, limit: Duration) -> io::Result<Self> {
        let home = tempfile::tempdir()?;
        furnish(home.path())?;
        let mut command = shell.command();
        command
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", home.path().join("bin").display()),
            )
            .env("HOME", home.path())
            .env("PONSH_HISTFILE", home.path().join("history"))
            .env("LANG", "C.UTF-8")
            .env("TERM", "xterm")
            .env("EDITOR", "true")
            .env("PS1", "ready> ")
            .env("PROMPT_COMMAND", WRITE_MARK)
            .current_dir(home.path());
        let session = PtySession::spawn(command)?;
        Ok(Terminal {
            shell: session.pid(),
            session,
            limit,
            probes: 0,
            pressed_again: Vec::new(),
            _home: home,
        })
    }

    fn play(&mut self, typing: &Typing, step: &mut usize) -> Played<()> {
        self.prompt_after(0)?;
        self.keys(" . ./setup\r")?;
        // What is set up at first use is there afterwards.
        self.edit(&[Press::Keys("tool \t"), Press::Look])?;
        self.edit(&[Press::Keys("slow \t"), Press::Look])?;
        self.probe()?;
        let baseline = self.baseline()?;
        for next in typing.steps() {
            if self.step(next)? > 1 {
                self.pressed_again.push(next.to_string());
            }
            self.check(&baseline)?;
            *step += 1;
        }
        self.leave()?;
        self.check_copies()
    }

    /// Whether the shell has ended, or does so within the limit.
    fn is_over(&mut self) -> bool {
        let shell = self.shell.as_raw_nonzero().get();
        let ended = self.wait(|_| {
            let ended = Process::read(shell).is_none_or(|process| process.state == 'Z');
            Ok(ended.then_some(()))
        });
        matches!(ended, Ok(Some(())) | Err(Stop::Trouble(Trouble::Ended, _)))
    }

    /// Looks for the panic of a copy of the shell, as for a substitution or a pipeline: the
    /// shell itself goes on after it.
    fn check_copies(&self) -> Played<()> {
        if has_panicked(self.session.output()) {
            return trouble(Trouble::Panic, "a copy of the shell panicked");
        }
        Ok(())
    }

    /// Waits until `met` returns something.
    fn wait<T>(
        &mut self,
        mut met: impl FnMut(&Terminal) -> io::Result<Option<T>>,
    ) -> Played<Option<T>> {
        let deadline = Instant::now() + self.limit;
        loop {
            if let Some(found) = met(self)? {
                return Ok(Some(found));
            }
            if Instant::now() > deadline {
                return Ok(None);
            }
            let length = self.session.output().len();
            match self.session.wait_for_output_past(length, POLL) {
                Ok(_) | Err(WaitError::TimedOut) => {}
                Err(WaitError::Closed) => return trouble(Trouble::Ended, "the terminal is closed"),
                Err(WaitError::Io(error)) => return Err(error.into()),
            }
        }
    }

    /// Where `text` ends in the output after `from`.
    fn find(&self, text: &[u8], from: usize) -> Option<usize> {
        let found = memmem::find(&self.session.output()[from..], text)?;
        Some(from + found + text.len())
    }

    /// Waits for a prompt in the output after `from`. Returns where in the output that is.
    fn prompt_after(&mut self, from: usize) -> Played<usize> {
        match self.wait(|terminal| Ok(terminal.find(MARK, from)))? {
            Some(at) => Ok(at),
            None => trouble(Trouble::Stuck, "no prompt came back"),
        }
    }

    fn keys(&mut self, keys: &str) -> Played<()> {
        Ok(self.session.send(keys.as_bytes())?)
    }

    /// Waits until nothing more comes.
    fn look(&mut self) -> Played<()> {
        match self.session.wait_until_quiet(QUIET, self.limit) {
            Ok(()) | Err(WaitError::TimedOut) => Ok(()),
            Err(WaitError::Closed) => trouble(Trouble::Ended, "the terminal is closed"),
            Err(WaitError::Io(error)) => Err(error.into()),
        }
    }

    fn press(&mut self, presses: &[Press]) -> Played<()> {
        for press in presses {
            match *press {
                Press::Keys(keys) => self.keys(keys)?,
                Press::Resize(rows, columns) => self.session.resize(rows, columns)?,
                Press::Pause(time) => std::thread::sleep(Press::time(time)),
                Press::Look => self.look()?,
            }
        }
        Ok(())
    }

    /// Presses the interrupt key until there is a prompt in the output after `from`, once
    /// for everything that may go on. Returns how often it was pressed.
    fn interrupt(&mut self, from: usize) -> Played<usize> {
        for pressed in 0..INTERRUPTS {
            self.look()?;
            if self.find(MARK, from).is_some() {
                return Ok(pressed);
            }
            self.keys(INTERRUPT)?;
        }
        self.prompt_after(from)?;
        Ok(INTERRUPTS)
    }

    /// Whether something other than the shell has the terminal and is running.
    fn job_runs(&self) -> io::Result<bool> {
        let group = self.session.foreground()?;
        if group == self.shell {
            return Ok(false);
        }
        let mut members = Process::of_session(self.shell.as_raw_nonzero().get())?;
        members.retain(|process| process.group == group.as_raw_nonzero().get());
        // A job that is continued stays stopped for a moment.
        Ok(!members.is_empty() && members.iter().all(|process| process.state != 'T'))
    }

    /// Returns how often the interrupt key was pressed to get back to the prompt.
    fn step(&mut self, step: &Step) -> Played<usize> {
        let start = self.session.output().len();
        let mut interrupts = 0;
        match step {
            Step::Lines(lines) => {
                for line in lines {
                    self.keys(line)?;
                    self.keys("\r")?;
                }
                let mut from = start;
                for _ in lines {
                    from = self.prompt_after(from)?;
                }
            }
            Step::Held(line, presses, end) => {
                self.keys(line)?;
                self.keys("\r")?;
                let begun = |terminal: &Terminal| Ok(terminal.find(BEGUN.as_bytes(), start));
                if self.wait(begun)?.is_none() {
                    return trouble(Trouble::Stuck, "the command did not begin");
                }
                self.press(presses)?;
                self.keys(end.key())?;
                self.prompt_after(start)?;
            }
            Step::Resume(line, presses, end) => {
                self.keys(line)?;
                self.keys("\r")?;
                let there = self.wait(|terminal| {
                    if terminal.find(MARK, start).is_some() {
                        return Ok(Some(false));
                    }
                    Ok(terminal.job_runs()?.then_some(true))
                })?;
                match there {
                    Some(true) => {
                        self.press(presses)?;
                        self.keys(end.key())?;
                        self.prompt_after(start)?;
                    }
                    Some(false) => {}
                    None => return trouble(Trouble::Stuck, "neither a job nor a prompt came"),
                }
            }
            Step::Edit(presses) => interrupts = self.edit(presses)?,
            Step::Recall(presses) => {
                self.press(presses)?;
                self.look()?;
                self.keys("\r")?;
                interrupts = self.interrupt(start)?;
            }
            Step::Open(line) => {
                self.keys(line)?;
                self.keys("\r")?;
                interrupts = self.interrupt(start)?;
            }
            Step::Hurried(line, presses) => {
                self.keys(line)?;
                self.keys("\r")?;
                self.press(presses)?;
                interrupts = self.interrupt(start)?;
            }
            Step::Signals(presses) => {
                self.press(presses)?;
                interrupts = self.interrupt(start)?;
            }
        }
        Ok(interrupts)
    }

    fn edit(&mut self, presses: &[Press]) -> Played<usize> {
        self.press(presses)?;
        // The interrupt key right after an escape would be taken for a part of one key.
        self.keys("\x05")?;
        // A key may have left the line already, and others have started the next one.
        self.look()?;
        let start = self.session.output().len();
        self.keys(INTERRUPT)?;
        Ok(self.interrupt(start)? + 1)
    }

    /// Runs a program that tells what it finds. Returns that, and the jobs of the shell.
    fn probe(&mut self) -> Played<(String, BTreeSet<i32>)> {
        self.look()?;
        self.probes += 1;
        let id = self.probes;
        let start = self.session.output().len();
        self.keys(&format!(" probe {id} $(jobs -p)\r"))?;
        let end = format!(":{id}>");
        let Some(at) = self.wait(|terminal| Ok(terminal.find(end.as_bytes(), start)))? else {
            return trouble(Trouble::Deaf, "a command that was typed did not run");
        };
        self.prompt_after(at)?;
        let report = String::from_utf8_lossy(&self.session.output()[start..at]).into_owned();
        let begin = format!("<{id}:");
        let told = report.split_once(&begin).map_or("", |(_, told)| told);
        let (surroundings, jobs) = told.split_once("jobs").unwrap_or((told, ""));
        let jobs = jobs.split_whitespace().filter_map(|job| job.parse().ok());
        Ok((surroundings.to_owned(), jobs.collect()))
    }

    fn baseline(&mut self) -> Played<Baseline> {
        let (surroundings, _) = self.probe()?;
        self.look()?;
        Ok(Baseline {
            modes: self.modes()?,
            descriptors: self.descriptors()?,
            surroundings,
        })
    }

    fn modes(&self) -> io::Result<String> {
        Ok(format!("{:?}", self.session.modes()?))
    }

    /// The descriptors of the shell, and what each stands for.
    fn descriptors(&self) -> io::Result<BTreeMap<String, String>> {
        let mut found = BTreeMap::new();
        let directory = format!("/proc/{}/fd", self.shell.as_raw_nonzero());
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            // It may be closed by now.
            if let Ok(target) = fs::read_link(entry.path()) {
                let target = target.to_string_lossy();
                // Each pipe has a number of its own.
                let target = target.split_once(":[").map_or(&*target, |(kind, _)| kind);
                let name = entry.file_name().to_string_lossy().into_owned();
                found.insert(name, target.to_owned());
            }
        }
        Ok(found)
    }

    /// The children of the shell.
    fn children(&self) -> io::Result<Vec<Process>> {
        let shell = self.shell.as_raw_nonzero().get();
        let mut found = Process::of_session(shell)?;
        found.retain(|process| process.parent == shell);
        Ok(found)
    }

    /// Runs a command, and compares how the shell is then with how it was.
    fn check(&mut self, baseline: &Baseline) -> Played<()> {
        let (surroundings, jobs) = self.probe()?;
        self.check_copies()?;
        if surroundings != baseline.surroundings {
            let detail = format!("{:?}, not {:?}", surroundings, baseline.surroundings);
            return trouble(Trouble::Surroundings, detail);
        }
        // The prompt is announced a moment before the shell has settled down.
        let mut wrong = None;
        let settled = self.wait(|terminal| {
            wrong = terminal.unsettled(baseline, &jobs)?;
            Ok(wrong.is_none().then_some(()))
        })?;
        match (settled, wrong) {
            (None, Some((kind, detail))) => trouble(kind, detail),
            _ => Ok(()),
        }
    }

    /// What is not as it has to be at a prompt.
    fn unsettled(
        &self,
        baseline: &Baseline,
        jobs: &BTreeSet<i32>,
    ) -> io::Result<Option<(Trouble, String)>> {
        let group = self.session.foreground()?;
        if group != self.shell {
            let detail = format!("group {group:?}, not {:?}", self.shell);
            return Ok(Some((Trouble::Foreground, detail)));
        }
        let modes = self.modes()?;
        if modes != baseline.modes {
            let detail = format!("{modes}, not {}", baseline.modes);
            return Ok(Some((Trouble::Modes, detail)));
        }
        let strays = self.children()?;
        let mut strays = strays
            .iter()
            .filter(|child| child.state == 'Z' || !jobs.contains(&child.group));
        if let Some(stray) = strays.next() {
            return Ok(Some((Trouble::Children, stray.to_string())));
        }
        let descriptors = self.descriptors()?;
        if descriptors != baseline.descriptors {
            let detail = format!("{descriptors:?}, not {:?}", baseline.descriptors);
            return Ok(Some((Trouble::Descriptors, detail)));
        }
        match Process::read(self.shell.as_raw_nonzero().get()) {
            Some(shell) if shell.state == 'S' => Ok(None),
            Some(shell) => Ok(Some((Trouble::Busy, shell.to_string()))),
            None => Ok(Some((Trouble::Ended, "there is no shell".to_owned()))),
        }
    }

    /// Ends the processes that the shell started, and those that they started.
    fn end_children(&self) -> io::Result<()> {
        for process in Process::of_session(self.shell.as_raw_nonzero().get())? {
            if let Some(pid) = Pid::from_raw(process.pid) {
                // It may have ended by now.
                let _ = kill_process(pid, Signal::KILL);
            }
        }
        Ok(())
    }

    /// Ends the jobs and then the shell, by typing `exit`.
    fn leave(&mut self) -> Played<()> {
        self.end_children()?;
        self.probe()?;
        let shell = self.shell.as_raw_nonzero().get();
        let mut child = None;
        let waited_for = self.wait(|terminal| {
            child = terminal.children()?.pop();
            Ok(child.is_none().then_some(()))
        })?;
        if let (None, Some(child)) = (waited_for, child) {
            return trouble(Trouble::Children, child.to_string());
        }
        self.look()?;
        self.keys("exit\r")?;
        let ended = self.wait(|_| {
            let ended = Process::read(shell).is_none_or(|process| process.state == 'Z');
            Ok(ended.then_some(()))
        });
        match ended {
            Ok(Some(())) | Err(Stop::Trouble(Trouble::Ended, _)) => {}
            Ok(None) => return trouble(Trouble::Endless, "it did not end"),
            Err(stop) => return Err(stop),
        }
        match Process::of_session(shell)?.first() {
            Some(process) => trouble(Trouble::Remains, process.to_string()),
            None => Ok(()),
        }
    }
}
