//! Jobs: the commands the shell started and has not forgotten, and how it starts them,
//! waits for them and hands them the terminal.

use std::collections::HashSet;
use std::ffi::CStr;
use std::io;

use ponsh_sys::{
    ContinueWatch, Disposition, Fd, Fork, Handover, NotStarted, Pid, Setup, Strings, TerminalModes,
    Wait, WaitStatus,
};

use crate::exec::read_to_end;
use crate::redirect::FIRST_PRIVATE_FD;
use crate::shell::{Exec, Flow, Shell};
use crate::util::{Bytes, describe};

/// How many statuses of ended background commands are kept for `wait` to ask for.
const MAX_FINISHED: usize = 1024;

/// How many ended jobs a shell that reports to nobody keeps in its table.
const MAX_DONE_JOBS: usize = 64;

/// How often a shell that starts in the background asks to be stopped until it is in front.
const FOREGROUND_TRIES: usize = 16;

/// The signals an interactive shell does not take the way a program does.
const SHELL_SIGNALS: [i32; 6] = [
    ponsh_sys::SIGINT,
    ponsh_sys::SIGQUIT,
    ponsh_sys::SIGTERM,
    ponsh_sys::SIGTSTP,
    ponsh_sys::SIGTTIN,
    ponsh_sys::SIGTTOU,
];

/// How a process ends that dies of the interrupt key.
const INTERRUPTED: WaitStatus = WaitStatus::Signaled(ponsh_sys::SIGINT);

/// How deep `eval`, `.` and the like may be within each other before the shell takes them for
/// something that repeats itself.
const MOST_NESTED: u32 = 4;

/// Whether one of `names` is there more than once.
fn has_repeats<'a>(mut names: impl Iterator<Item = &'a Bytes>) -> bool {
    let mut seen = HashSet::new();
    !names.all(|name| seen.insert(name))
}

/// What the processes of a command in the foreground made of the interrupt key. It is known in
/// which order they ended only as far as the shell had to wait for them.
#[derive(Debug, Default)]
struct Ends {
    /// The status of the last one that the shell had to wait for after the key was hit.
    last: Option<WaitStatus>,
    /// Whether any died of the key.
    any: bool,
}

impl Ends {
    /// Whether the command as a whole counts as ended by the key. If nothing is known of the
    /// order, one process is enough: a loop that cannot be stopped is worse than one that ends.
    fn by_interrupt(&self) -> bool {
        self.last.map_or(self.any, |last| last == INTERRUPTED)
    }
}

/// One process of a job.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Process {
    pub(crate) pid: Pid,
    /// The last change of state, or `None` while the process runs.
    pub(crate) status: Option<WaitStatus>,
}

impl Process {
    /// One that runs.
    pub(crate) fn new(pid: Pid) -> Self {
        Process { pid, status: None }
    }
}

/// What a job is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    /// Every process that has not ended is stopped; the signal is the one that stopped it.
    Stopped(i32),
    /// Every process has ended; the status is that of the last one.
    Done(WaitStatus),
}

/// A pipeline or a background list that the shell started.
#[derive(Debug)]
pub(crate) struct Job {
    /// The number after `%`, or zero for a job that is not in the table yet.
    pub(crate) id: usize,
    /// The process group of the job, if it has one of its own.
    pub(crate) group: Option<Pid>,
    pub(crate) processes: Vec<Process>,
    /// The source text of the command.
    pub(crate) command: String,
    /// Whether the user has been told of the state the job is in.
    pub(crate) reported: bool,
    /// The modes the terminal was in when the job stopped.
    pub(crate) modes: Option<TerminalModes>,
    /// When the job was last started, stopped or continued, on the clock of the table.
    touched: u64,
}

impl Job {
    pub(crate) fn new(group: Option<Pid>, pids: &[Pid], command: String) -> Self {
        Job {
            id: 0,
            group,
            processes: pids.iter().copied().map(Process::new).collect(),
            command,
            reported: true,
            modes: None,
            touched: 0,
        }
    }

    pub(crate) fn state(&self) -> State {
        let mut stopped = None;
        for process in &self.processes {
            match process.status {
                None => return State::Running,
                Some(WaitStatus::Stopped(signal)) => stopped = Some(signal),
                Some(_) => {}
            }
        }
        if let Some(signal) = stopped {
            return State::Stopped(signal);
        }
        let last = self.processes.last().and_then(|process| process.status);
        State::Done(last.unwrap_or(WaitStatus::Exited(0)))
    }

    /// The exit status `wait` reports for the job.
    pub(crate) fn status(&self) -> i32 {
        match self.state() {
            State::Running => 0,
            State::Stopped(signal) => 128 + signal,
            State::Done(status) => status.code(),
        }
    }

    /// The process `$!` names: the last of the job.
    pub(crate) fn last_pid(&self) -> Pid {
        self.processes.last().map_or(0, |process| process.pid)
    }

    /// The processes that have not ended.
    pub(crate) fn alive(&self) -> Vec<Pid> {
        let alive = |process: &&Process| {
            !matches!(
                process.status,
                Some(WaitStatus::Exited(_) | WaitStatus::Signaled(_))
            )
        };
        let alive = self.processes.iter().filter(alive);
        alive.map(|process| process.pid).collect()
    }

    /// Sends `signal` to the processes of the job.
    pub(crate) fn signal(&self, signal: i32) -> io::Result<()> {
        if let Some(group) = self.group {
            return ponsh_sys::kill_group(group, signal);
        }
        let mut result = Ok(());
        for process in &self.processes {
            if process
                .status
                .is_none_or(|status| matches!(status, WaitStatus::Stopped(_)))
            {
                result = result.and(ponsh_sys::kill(process.pid, signal));
            }
        }
        result
    }

    /// Lets the stopped processes go on.
    pub(crate) fn resume(&mut self) -> io::Result<()> {
        for process in &mut self.processes {
            if matches!(process.status, Some(WaitStatus::Stopped(_))) {
                process.status = None;
            }
        }
        self.signal(ponsh_sys::SIGCONT)
    }

    /// What `jobs` says the job is doing. Which signal stopped it is only said in the long
    /// listing.
    fn state_text(&self, listing: Listing) -> String {
        match self.state() {
            State::Running | State::Done(WaitStatus::Continued) => "Running".to_owned(),
            State::Stopped(signal) if listing == Listing::Plain || signal == ponsh_sys::SIGTSTP => {
                "Stopped".to_owned()
            }
            State::Done(WaitStatus::Exited(0)) => "Done".to_owned(),
            State::Done(WaitStatus::Exited(status)) => format!("Exit {status}"),
            State::Stopped(signal)
            | State::Done(WaitStatus::Signaled(signal) | WaitStatus::Stopped(signal)) => {
                ponsh_sys::signal_description(signal)
            }
        }
    }
}

/// How much `jobs` shows of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listing {
    Plain,
    /// With the process ID.
    Long,
}

/// The jobs of a shell, in the order of their numbers.
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    list: Vec<Job>,
    clock: u64,
}

impl Jobs {
    /// Puts `job` in the table, with the lowest free number above the others if it has none
    /// yet, and returns its number.
    pub(crate) fn add(&mut self, mut job: Job) -> usize {
        if job.id == 0 {
            job.id = self.list.last().map_or(0, |last| last.id) + 1;
        }
        let id = job.id;
        self.clock += 1;
        job.touched = self.clock;
        let at = self.list.partition_point(|other| other.id < id);
        self.list.insert(at, job);
        id
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Job> {
        self.list.iter()
    }

    pub(crate) fn ids(&self) -> Vec<usize> {
        self.list.iter().map(|job| job.id).collect()
    }

    pub(crate) fn get(&self, id: usize) -> Option<&Job> {
        self.list.iter().find(|job| job.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: usize) -> Option<&mut Job> {
        self.list.iter_mut().find(|job| job.id == id)
    }

    /// Makes the job `id` the one touched last, which decides what `%+` names.
    pub(crate) fn touch(&mut self, id: usize) {
        self.clock += 1;
        let clock = self.clock;
        if let Some(job) = self.get_mut(id) {
            job.touched = clock;
        }
    }

    pub(crate) fn take(&mut self, id: usize) -> Option<Job> {
        let at = self.list.iter().position(|job| job.id == id)?;
        Some(self.list.remove(at))
    }

    /// The job that has the process `pid`.
    pub(crate) fn by_pid(&self, pid: Pid) -> Option<&Job> {
        let has = |job: &&Job| job.processes.iter().any(|process| process.pid == pid);
        self.list.iter().find(has)
    }

    /// Notes a change of state of the process `pid`. Returns whether a job has it.
    fn record(&mut self, pid: Pid, status: WaitStatus) -> bool {
        for job in &mut self.list {
            let Some(at) = job.processes.iter().position(|process| process.pid == pid) else {
                continue;
            };
            let before = job.state();
            job.processes[at].status = settled(status);
            if job.state() != before {
                job.reported = false;
                self.clock += 1;
                job.touched = self.clock;
            }
            return true;
        }
        false
    }

    /// The numbers of the current job, `%+`, and of the one before it, `%-`: stopped jobs
    /// come before running ones, and of each kind the one touched last comes first.
    fn ranking(&self) -> (Option<usize>, Option<usize>) {
        let mut ranked: Vec<(bool, u64, usize)> = self
            .list
            .iter()
            .map(|job| {
                (
                    matches!(job.state(), State::Stopped(_)),
                    job.touched,
                    job.id,
                )
            })
            .collect();
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        let mut ids = ranked.into_iter().map(|(_, _, id)| id);
        (ids.next(), ids.next())
    }

    /// The number of the job `spec` names; `spec` is what follows the `%`.
    pub(crate) fn find(&self, spec: &str) -> Result<usize, String> {
        let (current, previous) = self.ranking();
        let found = match spec {
            "" | "%" | "+" => current,
            "-" => previous.or(current),
            _ => {
                if let Ok(id) = spec.parse::<usize>() {
                    self.get(id).map(|job| job.id)
                } else {
                    let matches = |job: &&Job| match spec.strip_prefix('?') {
                        Some(part) => job.command.contains(part),
                        None => job.command.starts_with(spec),
                    };
                    let mut found = self.list.iter().filter(matches);
                    let first = found.next().map(|job| job.id);
                    if found.next().is_some() {
                        return Err(format!("{spec}: ambiguous job spec"));
                    }
                    first
                }
            }
        };
        found.ok_or_else(|| format!("%{spec}: no such job"))
    }

    /// The line `jobs` prints for `job`.
    pub(crate) fn line(&self, job: &Job, listing: Listing) -> String {
        let (current, previous) = self.ranking();
        let mark = match Some(job.id) {
            id if id == current => '+',
            id if id == previous => '-',
            _ => ' ',
        };
        let state = job.state_text(listing);
        let suffix = if job.state() == State::Running {
            " &"
        } else {
            ""
        };
        let (id, command) = (job.id, &job.command);
        match listing {
            Listing::Plain => format!("[{id}]{mark}  {state:<27}{command}{suffix}\n"),
            Listing::Long => {
                let pid = job.processes.first().map_or(0, |process| process.pid);
                format!("[{id}]{mark} {pid:>5} {state:<27}{command}{suffix}\n")
            }
        }
    }
}

/// Which process group a fresh process is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// One of its job.
    Own,
    /// That of the shell.
    Shared,
}

/// Whether a command is started with the terminal or without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ground {
    Fore,
    Back,
}

/// The processes of a command that is being started.
#[derive(Debug)]
pub(crate) struct Launch {
    /// Whether the processes get a process group of their own.
    grouped: bool,
    ground: Ground,
    /// The terminal, if the processes are to get it.
    terminal: Option<Fd>,
    /// The process group, or zero before the first process exists.
    group: Pid,
    pub(crate) pids: Vec<Pid>,
}

impl Launch {
    /// The start of a command whose processes stay in the group of the shell, as those of
    /// a command substitution do.
    pub(crate) fn shared() -> Self {
        Launch {
            grouped: false,
            ground: Ground::Fore,
            terminal: None,
            group: 0,
            pids: Vec::new(),
        }
    }

    /// Takes `pid`, a fresh process, as the next of the command. The shell puts it in its
    /// group as the process itself does: whichever of the two runs first, it is there
    /// before either goes on.
    fn started(&mut self, pid: Pid) {
        if self.grouped {
            if self.group == 0 {
                self.group = pid;
            }
            let _ = ponsh_sys::set_process_group(pid, self.group);
        }
        self.pids.push(pid);
    }

    /// Whether its processes get the keys that send signals along with the shell. A job of its
    /// own in the foreground gets an earlier interrupt handed on with the terminal, and what
    /// runs in the background is not what the key is for.
    fn shares_keys(&self) -> bool {
        !self.grouped && self.ground == Ground::Fore
    }

    /// Whether its processes are a job of their own, which the terminal can stop.
    pub(crate) fn is_job(&self) -> bool {
        self.grouped
    }

    /// The process group the processes are in, if it is one of their own.
    pub(crate) fn group(&self) -> Option<Pid> {
        (self.grouped && self.group != 0).then_some(self.group)
    }
}

impl Shell {
    /// Prepares to start the processes of one command.
    pub(crate) fn launch(&mut self, ground: Ground) -> Launch {
        let mut grouped = self.options.monitor && !self.subshell;
        // A foreground job in a group of its own needs the terminal handed to it, if there is one.
        let terminal = if grouped && ground == Ground::Fore {
            self.terminal_for_job()
        } else {
            None
        };
        // In a process namespace that has begun within the group of the shell, that has no number,
        // so nobody could give it the terminal back: the job shares the terminal and the group.
        if grouped && ground == Ground::Fore && self.terminal.is_some() && self.group == 0 {
            grouped = false;
        }
        Launch {
            grouped,
            ground,
            terminal,
            group: 0,
            pids: Vec::new(),
        }
    }

    /// Whether what runs in the background takes the keys that end what is in the foreground. With
    /// job control they do not reach it. As in bash, that goes for a command substitution too, but
    /// for no other subshell.
    pub(crate) fn background_takes_keys(&self) -> bool {
        self.options.monitor && (!self.subshell || self.substitutes_with_jobs)
    }

    /// Ends the processes of a command that could not be started whole, and takes the terminal
    /// back from them.
    pub(crate) fn abandon(&self, launch: Launch) {
        for &pid in &launch.pids {
            let _ = ponsh_sys::kill(pid, ponsh_sys::SIGTERM);
        }
        for pid in launch.pids {
            wait_for(pid);
        }
        if let Some(terminal) = launch.terminal {
            self.hand_terminal(terminal, self.group, launch.group);
        }
    }

    /// The terminal to hand to a job in the foreground. A script has one to hand out only while
    /// it is in the foreground itself; it looks for its terminal when it first has use for it.
    pub(crate) fn terminal_for_job(&mut self) -> Option<Fd> {
        if self.interactive {
            return self.terminal;
        }
        if !std::mem::replace(&mut self.terminal_sought, true) {
            self.terminal = open_terminal();
            self.group = ponsh_sys::process_group();
        }
        self.terminal.filter(|&terminal| {
            self.group != 0
                && ponsh_sys::foreground_group(terminal).is_ok_and(|front| front == self.group)
        })
    }

    /// Puts `group`, that of the job `job` or of the shell, in the foreground of `terminal`.
    ///
    /// A script does so only if the terminal is at the shell or the job, or at a group that is
    /// gone. While the script was stopped, the shell that started it may have taken the
    /// terminal back, and may have let the script go on in the background.
    pub(crate) fn hand_terminal(&self, terminal: Fd, group: Pid, job: Pid) {
        if self.interactive {
            let _ = ponsh_sys::set_foreground_group(terminal, group);
            return;
        }
        let Ok(front) = ponsh_sys::foreground_group(terminal) else {
            return;
        };
        let ours = front == self.group || front == job || !ponsh_sys::group_exists(front);
        if front != group && ours {
            // A script does not ignore the signal that stops who does this from behind.
            let _ = ponsh_sys::seize_foreground(terminal, group);
        }
    }

    /// Takes the `terminal` back from the job `job`, which has had it since `lent`, if this is a
    /// script.
    fn reclaim_from(&self, terminal: Fd, job: Pid, lent: Option<ContinueWatch>) {
        // Without a stop in between nobody else has asked for the terminal. Another group that
        // has it is one that the job has left behind, as a shell with job control does that is
        // killed.
        if let Some(lent) = lent
            && !lent.was_continued()
            && let Ok(front) = ponsh_sys::foreground_group(terminal)
            // The stop may have come before the job was waited for.
            && (front == job || !ponsh_sys::is_group_of_starter(front))
        {
            let _ = ponsh_sys::seize_foreground(terminal, self.group);
            return;
        }
        self.hand_terminal(terminal, self.group, job);
    }

    /// Creates a copy of the shell that is no part of a job.
    pub(crate) fn fork(&mut self) -> Exec<Fork> {
        self.peeking.settle_script();
        match ponsh_sys::fork() {
            Ok(Fork::Child) => {
                self.forked(Group::Shared);
                Ok(Fork::Child)
            }
            Ok(Fork::Parent(pid)) => {
                self.hand_on_interrupt(pid);
                Ok(Fork::Parent(pid))
            }
            Err(error) => self.fail(format_args!("fork: {}", describe(&error))),
        }
    }

    /// Creates a copy of the shell as the next process of `launch`.
    pub(crate) fn fork_in(&mut self, launch: &mut Launch) -> Exec<Fork> {
        self.peeking.settle_script();
        match ponsh_sys::fork() {
            Ok(Fork::Child) => {
                if launch.grouped {
                    // The shell does both of these as well: whichever of the two runs
                    // first, the process is in its group, with the terminal, before it or
                    // the shell goes on.
                    let _ = ponsh_sys::set_process_group(0, launch.group);
                    if let Some(terminal) = launch.terminal {
                        let group = ponsh_sys::process_group();
                        self.hand_terminal(terminal, group, group);
                    }
                }
                self.forked(if launch.grouped {
                    Group::Own
                } else {
                    Group::Shared
                });
                if launch.ground == Ground::Back && !self.background_takes_keys() {
                    self.ignore_keys();
                }
                self.substitutes_with_jobs = false;
                Ok(Fork::Child)
            }
            Ok(Fork::Parent(pid)) => {
                launch.started(pid);
                if launch.shares_keys() {
                    self.hand_on_interrupt(pid);
                }
                Ok(Fork::Parent(pid))
            }
            Err(error) => self.fail(format_args!("fork: {}", describe(&error))),
        }
    }

    /// Starts the program at `path` as the next process of `launch`, without a copy of the
    /// shell: with the descriptors the shell has now, in the group and with the terminal
    /// that a copy would have given itself, and taking signals the way a program does.
    ///
    /// # Errors
    ///
    /// Returns the system's error when the program cannot be started; a copy of the shell
    /// can then find out and say why.
    pub(crate) fn start_program(
        &self,
        launch: &mut Launch,
        path: &CStr,
        args: &Strings,
        environment: &Strings,
    ) -> Result<Pid, NotStarted> {
        let group = if launch.grouped {
            Group::Own
        } else {
            Group::Shared
        };
        let defaults: Vec<i32> = self.released_signals(group).collect();
        let handover = if self.interactive {
            Handover::Always
        } else {
            Handover::FromCaller
        };
        let setup = Setup {
            defaults: &defaults,
            ignored: self.ignored_by_programs(),
            group: launch.grouped.then_some(launch.group),
            terminal: launch.terminal.map(|terminal| (terminal, handover)),
        };
        let pid = ponsh_sys::spawn(path, args, environment, &setup)?;
        launch.started(pid);
        if launch.shares_keys() {
            self.hand_on_interrupt(pid);
        }
        Ok(pid)
    }

    /// Interrupts `pid`, which the shell has just started, if the interrupt key was hit
    /// before the process was there to get the signal: the shell would wait for it, and it
    /// for keys that nobody types any more.
    ///
    /// A copy of the shell knows of a signal that the shell took note of before it made the
    /// copy, but the C library holds signals back while it does that. A process that got the
    /// signal too has most likely died of it, and its number is not used again before the shell
    /// waits for it. Only one that has set a trap by now would run that twice.
    fn hand_on_interrupt(&self, pid: Pid) {
        if self.is_interrupted() {
            let _ = ponsh_sys::kill(pid, ponsh_sys::SIGINT);
        }
    }

    /// Makes a fresh copy of the shell take signals the way a program does.
    fn forked(&mut self, group: Group) {
        self.ignores_keys = false;
        // What the shell collects for a substitution of its own is not for a copy to add to.
        self.captured.replace(None);
        self.peeking.leave_to_parent(&mut self.own_fds);
        // The `EXIT` trap is not for a copy, which dies of what came before it got here.
        if let Some(signal) = self.release_ending_signals() {
            ponsh_sys::die_of(signal);
        }
        if !self.interactive {
            self.terminal = None;
            return;
        }
        // While the shell still counts as interactive: that is what holds signals back.
        self.release_signals(group);
        // One that came before that was only taken note of, and is meant for this process
        // too.
        if self.is_interrupted() {
            let _ = ponsh_sys::kill(ponsh_sys::pid(), ponsh_sys::SIGINT);
        }
        self.interactive = false;
        self.terminal = None;
        self.line_runs = false;
        self.heed_interrupts();
    }

    /// Makes a fresh copy of the shell, which runs something in the background but in the group of
    /// the shell, ignore the keys that end what is in the foreground. What it starts takes that
    /// over.
    pub(crate) fn ignore_keys(&mut self) {
        for signal in [ponsh_sys::SIGINT, ponsh_sys::SIGQUIT] {
            let _ = ponsh_sys::set_disposition(signal, Disposition::Ignore);
        }
        self.ignores_keys = true;
    }

    /// Whether the interrupt key was hit and has not ended the command line yet. Never if
    /// there is a trap for it, which then runs in place of that.
    fn is_interrupted(&self) -> bool {
        self.interactive
            && ponsh_sys::is_pending(ponsh_sys::SIGINT)
            && !self.traps.contains_key("INT")
    }

    /// Gives the signals an interactive shell holds back their usual meaning, for a
    /// program. A process that stays in the group of the shell keeps ignoring the keys
    /// that stop a job: nobody could continue it.
    pub(crate) fn release_signals(&self, group: Group) {
        for signal in self.released_signals(group) {
            let _ = ponsh_sys::set_disposition(signal, Disposition::Default);
        }
    }

    /// Holds the signals back again that [`Shell::release_signals`] let go, for a program
    /// that did not start after all.
    pub(crate) fn hold_signals(&self, group: Group) {
        for signal in self.released_signals(group) {
            self.reset_signal(signal);
        }
    }

    /// The signals that an interactive shell holds back and a program started by it in
    /// `group` takes as usual. None for a shell that is not interactive.
    fn released_signals(&self, group: Group) -> impl Iterator<Item = i32> + '_ {
        let held = self.interactive.then_some(SHELL_SIGNALS);
        held.into_iter().flatten().filter(move |&signal| {
            let stops = matches!(
                signal,
                ponsh_sys::SIGTSTP | ponsh_sys::SIGTTIN | ponsh_sys::SIGTTOU
            );
            let trapped =
                ponsh_sys::signal_name(signal).is_some_and(|name| self.traps.contains_key(name));
            // A trapped signal stays ignored, or is reset with the other traps.
            !(trapped || stops && group == Group::Shared)
        })
    }

    /// The signals that the programs the shell starts ignore, while it does not do so itself: with
    /// the signal for children ignored, the system would not keep for the shell how they end.
    pub(crate) fn ignored_by_programs(&self) -> &'static [i32] {
        let trap = self.traps.get("CHLD");
        if trap.is_some_and(Vec::is_empty) {
            &[ponsh_sys::SIGCHLD]
        } else {
            &[]
        }
    }

    /// What the shell itself does with `signal` when no trap is set for it.
    pub(crate) fn reset_signal(&self, signal: i32) {
        let job_signal = matches!(
            signal,
            ponsh_sys::SIGTSTP | ponsh_sys::SIGTTIN | ponsh_sys::SIGTTOU
        );
        let _ = match signal {
            ponsh_sys::SIGINT if self.interactive => ponsh_sys::catch_signal(signal),
            ponsh_sys::SIGINT => ponsh_sys::set_disposition(signal, Disposition::Held),
            ponsh_sys::SIGQUIT | ponsh_sys::SIGTERM if self.interactive => {
                ponsh_sys::set_disposition(signal, Disposition::Ignore)
            }
            ponsh_sys::SIGQUIT => ponsh_sys::set_disposition(signal, Disposition::Unheeded),
            _ if job_signal && self.interactive && self.terminal.is_some() => {
                ponsh_sys::set_disposition(signal, Disposition::Ignore)
            }
            _ => ponsh_sys::set_disposition(signal, Disposition::Default),
        };
    }

    /// Makes this a shell that a person types commands to: it survives the keys that
    /// interrupt and suspend programs, and gives every command a process group of its own
    /// so that those keys reach the command alone.
    pub fn set_interactive(&mut self) {
        self.interactive = true;
        self.from_interactive = true;
        self.traps_armed = true;
        // A person uses aliases; a script has to ask for them.
        self.shopts.expand_aliases = true;
        self.options.history = true;
        self.options.histexpand = true;
        if self.lookup("COMP_WORDBREAKS").is_none() {
            self.set("COMP_WORDBREAKS", b" \t\n\"'><=;|&(:".to_vec());
        }
        self.terminal = open_terminal();
        self.await_foreground();
        for signal in SHELL_SIGNALS {
            self.reset_signal(signal);
        }
        self.lead_terminal();
        if let Some(terminal) = self.terminal {
            self.modes = ponsh_sys::terminal_modes(terminal).ok();
            self.options.monitor = true;
        }
    }

    /// Gives the shell a process group of its own and that group the terminal, until
    /// [`Shell::leave_interactive`].
    pub(crate) fn lead_terminal(&mut self) {
        let Some(terminal) = self.terminal else {
            return;
        };
        let found = ponsh_sys::process_group();
        if found != ponsh_sys::pid() && ponsh_sys::set_process_group(0, 0).is_ok() {
            self.original_group = Some(found);
        }
        self.group = ponsh_sys::process_group();
        let _ = ponsh_sys::set_foreground_group(terminal, self.group);
    }

    /// Waits until the shell is in the foreground of its terminal: one that was started or
    /// continued in the background stops here until it is brought to the front.
    pub(crate) fn await_foreground(&mut self) {
        let Some(terminal) = self.terminal else {
            return;
        };
        // It gives up after a few tries: the signal does not stop a process that ignores
        // it or whose group nobody is left to continue.
        let _ = ponsh_sys::set_disposition(ponsh_sys::SIGTTIN, Disposition::Default);
        for _ in 0..FOREGROUND_TRIES {
            let own = ponsh_sys::process_group();
            match ponsh_sys::foreground_group(terminal) {
                Ok(front) if front != own => {
                    if ponsh_sys::kill_group(own, ponsh_sys::SIGTTIN).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
        self.reset_signal(ponsh_sys::SIGTTIN);
    }

    /// Undoes what [`Shell::set_interactive`] did to the terminal, before the shell exits:
    /// whoever started the shell gets the terminal back.
    pub fn leave_interactive(&mut self) {
        let (Some(terminal), Some(group)) = (self.terminal, self.original_group.take()) else {
            return;
        };
        let _ = ponsh_sys::set_foreground_group(terminal, group);
        if ponsh_sys::set_process_group(0, group).is_ok() {
            // What still runs, as a trap after an `exec` that failed, hands the terminal
            // back to this group.
            self.group = group;
        }
    }

    /// Takes the terminal back for the shell, from a job that is gone.
    pub(crate) fn reclaim_terminal(&self) {
        if let Some(terminal) = self.terminal {
            let _ = ponsh_sys::set_foreground_group(terminal, self.group);
        }
    }

    /// Whether `wait` goes on waiting for `job`: a stopped job is only waited for
    /// without job control, where nothing else would notice that it goes on.
    pub(crate) fn awaits(&self, job: &Job) -> bool {
        match job.state() {
            State::Running => true,
            State::Stopped(_) => !self.options.monitor,
            State::Done(_) => false,
        }
    }

    /// Whether it was told that it is a login shell.
    pub fn is_login(&self) -> bool {
        self.login
    }

    /// Tells the shell that it is a login shell, which nobody is there to continue.
    pub fn set_login(&mut self) {
        self.login = true;
        self.other_shopts.insert("login_shell", true);
    }

    /// Whether the shell was made interactive.
    #[must_use]
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Waits for the processes of `launch`, which run in the foreground, and returns the
    /// exit status of each. `command` gives the source text, for a job that is stopped.
    pub(crate) fn wait_launch(
        &mut self,
        launch: Launch,
        command: impl FnOnce() -> String,
    ) -> Exec<Vec<i32>> {
        if launch.group().is_none() {
            return Ok(self.wait_foreground(launch.pids.into_iter().map(Process::new)));
        }
        let job = Job::new(launch.group(), &launch.pids, command());
        self.foreground(job, launch.terminal)
    }

    /// Waits for `processes`, which run in the foreground in the group of the shell, and returns
    /// the exit status of each. It may be known already.
    pub(crate) fn wait_foreground(
        &mut self,
        processes: impl IntoIterator<Item = Process>,
    ) -> Vec<i32> {
        // Without an `EXIT` trap the key has ended the shell already if it came before this: a
        // program that was not there yet has not got it, and would be waited for to its end.
        self.end_if_told();
        let mut ends = Ends::default();
        let (statuses, interrupted) = self.hold_interrupt(|shell| {
            let wait = |process| shell.wait_in_order(process, &mut ends).code();
            processes.into_iter().map(wait).collect()
        });
        // As in bash the interrupt key is for the programs that run: if the one that ends last
        // makes something else of it, the shell does not die of it either. A job in a group of
        // its own is no such program: the key reaches it alone.
        if ends.by_interrupt() {
            if interrupted {
                ponsh_sys::die_of(ponsh_sys::SIGINT);
            }
        } else if self.ending_armed && ponsh_sys::is_ending(ponsh_sys::SIGINT) {
            ponsh_sys::forget_pending(ponsh_sys::SIGINT);
        }
        self.end_if_told();
        statuses
    }

    /// Waits for `process` if its status is not known yet, and returns that. Notes in `ends` what
    /// it says about the interrupt key.
    fn wait_in_order(&mut self, process: Process, ends: &mut Ends) -> WaitStatus {
        let interrupted = self.is_interrupt_held();
        let ended = match process.status {
            None if interrupted => ponsh_sys::poll(process.pid).ok().flatten(),
            known => known,
        };
        let status = ended.unwrap_or_else(|| self.wait_process(process.pid));
        ends.any |= status == INTERRUPTED;
        // One that had ended by the time the process before it did is not the last. Nor is one
        // that ended before the key was hit.
        if ended.is_none() && self.is_interrupt_held() {
            ends.last = Some(status);
        }
        status
    }

    /// Whether the interrupt key was hit while a script waits for what it runs in its own group,
    /// and is to be looked at when that has ended.
    fn is_interrupt_held(&self) -> bool {
        if self.ending_armed {
            ponsh_sys::is_ending(ponsh_sys::SIGINT) && ponsh_sys::is_pending(ponsh_sys::SIGINT)
        } else {
            ponsh_sys::is_interrupt_held()
        }
    }

    /// Runs `wait`, during which the interrupt key does not end a script at once. Returns whether
    /// it came, which is for the caller to judge. With an `EXIT` trap that is not told here: the
    /// shell takes note of the key all the time then, as [`Shell::is_told_to_end`] has it.
    fn hold_interrupt<T>(&mut self, wait: impl FnOnce(&mut Self) -> T) -> (T, bool) {
        if self.ending_armed {
            // A signal may run the trap in the middle of the wait, which the key has to end.
            return (wait(self), false);
        }
        ponsh_sys::hold_interrupt(|| wait(self))
    }

    /// Reads all that `pid`, the process of a command substitution, writes to the pipe `read`,
    /// and waits for it to end. Returns its exit status too.
    ///
    /// As in bash, the interrupt key ends the shell once the process has ended, whatever that made
    /// of it, but does not wait for others that still have the pipe. Only if the process has closed
    /// its output before, it is as with any other.
    pub(crate) fn collect_output(&mut self, read: Fd, pid: Pid) -> (Vec<u8>, i32) {
        let output = ponsh_sys::read_from_child(read, pid, || read_to_end(read));
        if self.is_told_to_end() {
            ponsh_sys::discard_until_end(read, pid);
            self.end_if_told();
        }
        ponsh_sys::close(read);
        let statuses = self.wait_foreground([Process::new(pid)]);
        (output, statuses.last().copied().unwrap_or(0))
    }

    /// Waits for the child `pid` to end. A signal that ends the shell does so at once, but for
    /// the interrupt key, which is looked at when the child has ended.
    pub(crate) fn wait_process(&mut self, pid: Pid) -> WaitStatus {
        let status = if self.ending_armed {
            loop {
                match ponsh_sys::wait_unless_ending(pid, Some(ponsh_sys::SIGINT)) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => self.end_if_told(),
                    result => break result,
                }
            }
        } else {
            ponsh_sys::wait(pid)
        };
        let Ok(status) = status else {
            return WaitStatus::Exited(127);
        };
        self.foreground_ended();
        status
    }

    /// Gives `job` the `terminal`, as [`Shell::terminal_for_job`] has it, and waits until it has
    /// ended or stopped. A stopped job goes into the table. Returns the exit status of each
    /// process.
    pub(crate) fn foreground(&mut self, mut job: Job, terminal: Option<Fd>) -> Exec<Vec<i32>> {
        let terminal = terminal.filter(|_| job.group.is_some());
        let mut lent = None;
        if let (Some(terminal), Some(group)) = (terminal, job.group) {
            if !self.interactive {
                lent = Some(ContinueWatch::start());
            }
            self.hand_terminal(terminal, group, group);
            // From here on the interrupt key reaches the job. Hit before, while the job
            // was started, it reached the shell alone, and the job would run on.
            if self.is_interrupted() {
                let _ = ponsh_sys::kill(-group, ponsh_sys::SIGINT);
            }
        }
        self.wait_job(&mut job);
        if let (Some(terminal), Some(group)) = (terminal, job.group) {
            self.reclaim_from(terminal, group, lent);
        }
        self.end_if_told();
        let code = |process: &Process| process.status.map_or(0, WaitStatus::code);
        let statuses: Vec<i32> = job.processes.iter().map(code).collect();
        let interrupted = job.group.is_some()
            && matches!(job.state(), State::Done(_))
            && job
                .processes
                .iter()
                .any(|process| process.status == Some(INTERRUPTED));
        let state = match job.state() {
            // The key ends the command line also if a process that ended later, or that had ended
            // before, made nothing of it.
            State::Done(_) if self.interactive && interrupted => State::Done(INTERRUPTED),
            state => state,
        };
        match state {
            State::Stopped(_) => {
                if self.interactive
                    && let Some(terminal) = terminal
                {
                    job.modes = ponsh_sys::terminal_modes(terminal).ok();
                    self.restore_terminal();
                }
                job.reported = true;
                self.leave_unwatched(&job.alive());
                let id = self.jobs.add(job);
                // A script says nothing of it, as in bash.
                if self.interactive
                    && let Some(job) = self.jobs.get(id)
                {
                    let line = self.jobs.line(job, Listing::Plain);
                    let _ = ponsh_sys::write_all(ponsh_sys::STDERR, format!("\n{line}").as_bytes());
                }
            }
            State::Done(WaitStatus::Signaled(signal)) => {
                self.restore_terminal();
                if self.interactive {
                    let text = match signal {
                        ponsh_sys::SIGINT => "\n".to_owned(),
                        ponsh_sys::SIGPIPE => String::new(),
                        _ => format!("{}\n", ponsh_sys::signal_description(signal)),
                    };
                    let _ = ponsh_sys::write_all(ponsh_sys::STDERR, text.as_bytes());
                }
                // The interrupt key ends the whole command line, not the one program. As in bash,
                // with a trap for it the line goes on, unless that might never end.
                if self.interactive
                    && signal == ponsh_sys::SIGINT
                    && (!self.traps.contains_key("INT") || self.may_repeat())
                {
                    // The shell may have got the signal as well, which must not end the
                    // next line too.
                    if self.is_interrupted() {
                        ponsh_sys::forget_pending(signal);
                    }
                    self.status = 128 + signal;
                    return Err(Flow::Interrupt);
                }
            }
            State::Done(_) => {
                // What the program left is what the user wants, as after stty.
                if self.interactive
                    && let Some(terminal) = terminal
                    && let Ok(modes) = ponsh_sys::terminal_modes(terminal)
                {
                    self.modes = Some(modes);
                }
            }
            State::Running => {}
        }
        if !self.interactive && interrupted {
            return Err(self.end_as_interrupted(statuses.len()));
        }
        Ok(statuses)
    }

    /// Whether what runs may be run again and again, so that ending one program would not end it.
    /// Unlike in bash, that is not only so right in a loop, but also in what it calls, and where
    /// commands repeat themselves without one.
    fn may_repeat(&self) -> bool {
        self.loops_running > 0
            || self.calls_back
            || has_repeats(self.call_stack.iter().map(|function| &function.name))
            || has_repeats(self.sources.iter().map(|source| &source.path))
            // Whatever else repeats itself gets deep sooner or later, as `eval` of a text that
            // has itself evaluated.
            || self.trace_depth > MOST_NESTED
    }

    /// Ends a script as the interrupt key does without job control, when it has ended a job of
    /// `processes` processes, which it reached alone. As in bash, a trap for it does not run,
    /// but the one for `ERR` does, unless the status is tested or the job was a pipeline.
    fn end_as_interrupted(&mut self, processes: usize) -> Flow {
        let status = 128 + ponsh_sys::SIGINT;
        self.status = status;
        if processes == 1 && self.no_errexit == 0 {
            let ran = self.run_trap("ERR", self.interrupted(None));
            if ran != Err(Flow::Exit) {
                self.status = status;
            }
        }
        Flow::Exit
    }

    /// Waits until the processes of `job`, which run in the foreground, have ended, or stopped if it
    /// has a group of its own.
    fn wait_job(&mut self, job: &mut Job) {
        let grouped = job.group.is_some();
        for process in &mut job.processes {
            loop {
                match process.status {
                    Some(WaitStatus::Exited(_) | WaitStatus::Signaled(_)) => break,
                    // Without job control there is nobody to continue a stopped process
                    // but whoever stopped it.
                    Some(WaitStatus::Stopped(_)) if grouped => break,
                    _ => {}
                }
                let change = if self.ending_armed {
                    // The interrupt key is looked at when the job has ended.
                    ponsh_sys::wait_change_unless_ending(process.pid, Some(ponsh_sys::SIGINT))
                } else {
                    ponsh_sys::wait_change(Some(process.pid), Wait::Block)
                };
                match change {
                    Ok(Some((_, status))) => {
                        process.status = settled(status);
                        let heeded = match status {
                            WaitStatus::Exited(_) | WaitStatus::Signaled(_) => true,
                            WaitStatus::Stopped(_) => grouped,
                            WaitStatus::Continued => false,
                        };
                        if heeded {
                            self.foreground_ended();
                        }
                    }
                    Ok(None) => {}
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => self.end_if_told(),
                    Err(_) => process.status = Some(WaitStatus::Exited(127)),
                }
            }
        }
    }

    /// Puts the terminal back into the modes the shell found it in, after a program that
    /// did not end by itself and may have left it in its own.
    pub(crate) fn restore_terminal(&self) {
        if let (Some(terminal), Some(modes)) = (self.terminal, &self.modes) {
            let _ = ponsh_sys::set_terminal_modes(terminal, modes);
        }
    }

    /// Starts keeping track of a command that was started in the background, and returns
    /// the number of its job.
    pub(crate) fn add_background(&mut self, launch: &Launch, command: String) -> usize {
        self.leave_unwatched(&launch.pids);
        let job = Job::new(launch.group(), &launch.pids, command);
        self.last_background = Some(job.last_pid());
        let (pid, id) = (job.last_pid(), self.jobs.add(job));
        if self.interactive {
            let _ = ponsh_sys::write_all(ponsh_sys::STDERR, format!("[{id}] {pid}\n").as_bytes());
        }
        id
    }

    /// Notes the change of state `status` of the child `pid`, which nothing was waiting
    /// for.
    fn record(&mut self, pid: Pid, status: WaitStatus) {
        // One that has ended already is not looked at: another process may have its number.
        let ahead = self
            .ahead
            .iter()
            .position(|process| process.pid == pid && process.status.is_none());
        if let Some(at) = ahead {
            // The pipeline waits for it to end, whatever else it does.
            if matches!(status, WaitStatus::Exited(_) | WaitStatus::Signaled(_)) {
                self.ahead[at].status = Some(status);
                self.background_ended(pid);
            }
            return;
        }
        if matches!(status, WaitStatus::Exited(_) | WaitStatus::Signaled(_)) {
            self.unreaped = self.unreaped.saturating_sub(1);
            self.unwatched.retain(|&unwatched| unwatched != pid);
            self.coprocess_ended(pid);
        }
        // Without job control a process that stops still counts as running: nobody but
        // whoever stopped it can let it go on.
        if matches!(status, WaitStatus::Stopped(_)) && !self.options.monitor {
            return;
        }
        if status != WaitStatus::Continued {
            self.background_ended(pid);
        }
        self.jobs.record(pid, status);
    }

    /// Takes away the variables of the coprocess `pid`, which has ended, and closes the
    /// pipes to it that the script has not closed itself.
    pub(crate) fn coprocess_ended(&mut self, pid: Pid) {
        let running = &self.coprocesses;
        let Some(at) = running.iter().position(|coprocess| coprocess.pid == pid) else {
            return;
        };
        let coprocess = self.coprocesses.remove(at);
        coprocess
            .fds
            .into_iter()
            .flatten()
            .for_each(ponsh_sys::close);
        let _ = self.unset(&coprocess.name, None);
        let _ = self.unset(&format!("{}_PID", coprocess.name), None);
    }

    /// Notes that the script closed `fd` or put something else there for good, so that it is
    /// no longer the pipe to a coprocess, to be closed when that ends.
    pub(crate) fn release_coprocess_fd(&mut self, fd: Fd) {
        for coprocess in &mut self.coprocesses {
            for owned in &mut coprocess.fds {
                if *owned == Some(fd) {
                    *owned = None;
                }
            }
        }
    }

    /// Collects the children that changed state with nothing waiting for them: background
    /// commands, whose status `wait` may still ask for, and the writers behind process
    /// substitutions and long here-documents. Without this they would stay around as
    /// zombies.
    pub(crate) fn reap(&mut self) {
        while self.unreaped > 0 {
            match ponsh_sys::wait_change(None, Wait::Poll) {
                Ok(Some((pid, status))) => self.record(pid, status),
                // The rest are still running.
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // There is no child left.
                Err(_) => {
                    self.unreaped = 0;
                    self.unwatched.clear();
                    self.child_ends.forget_helpers();
                }
            }
        }
        if !self.interactive {
            let done = |job: &&Job| matches!(job.state(), State::Done(_));
            while self.jobs.iter().filter(done).count() > MAX_DONE_JOBS {
                let oldest = self.jobs.iter().find(done).map(|job| job.id);
                if let Some(id) = oldest {
                    self.forget(id);
                }
            }
        }
    }

    /// Collects the commands of a pipeline that have ended while its last one still runs in the
    /// shell, as their signals say that some have.
    pub(crate) fn collect_ahead(&mut self) {
        for at in 0..self.ahead.len() {
            let Process { pid, status: None } = self.ahead[at] else {
                continue;
            };
            if let Ok(Some((pid, status))) = ponsh_sys::wait_change(Some(pid), Wait::Poll) {
                self.record(pid, status);
            }
        }
    }

    /// Notes that nothing waits for the children `pids` from here on.
    pub(crate) fn leave_unwatched(&mut self, pids: &[Pid]) {
        self.unreaped += pids.len();
        self.child_ends.note_started(pids);
        // Only a prompt looks for each of them.
        if self.interactive {
            self.unwatched.extend(pids);
        }
    }

    /// Does what `reap` does while the prompt waits for a key. Other children, such as the
    /// program that makes the prompt, are waited for by whoever started them, so this looks
    /// only for its own. Returns whether any of them still runs.
    pub fn collect_children(&mut self) -> bool {
        for pid in self.unwatched.clone() {
            loop {
                match ponsh_sys::wait_change(Some(pid), Wait::Poll) {
                    Ok(Some((pid, status))) => self.record(pid, status),
                    Ok(None) => break,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    // Something else has collected it.
                    Err(_) => {
                        self.unwatched.retain(|&unwatched| unwatched != pid);
                        self.child_ends.forget_helper(pid);
                        break;
                    }
                }
            }
        }
        !self.unwatched.is_empty()
    }

    /// Waits until a child changes state, or has done so while a trap ran. Returns the status
    /// for `wait` to end with if a signal with a trap arrives first.
    pub(crate) fn wait_for_change(&mut self) -> Exec<Option<i32>> {
        loop {
            if let Some(signal) = ponsh_sys::pending_signal_except(ponsh_sys::SIGCHLD) {
                let name = ponsh_sys::signal_name(signal);
                if name.is_some_and(|name| self.traps.contains_key(name)) {
                    return Ok(Some(128 + signal));
                }
                // This is the interrupt key of an interactive shell, or nothing.
                self.run_pending_traps()?;
            }
            if self.run_child_trap_in_wait()? {
                // What is waited for may have ended meanwhile, and be collected.
                return Ok(None);
            }
            match ponsh_sys::wait_change_or_signal() {
                Ok(Some((pid, status))) => {
                    self.record(pid, status);
                    // Before `wait` looks for what is left: the trap may start something.
                    self.run_child_trap_in_wait()?;
                    return Ok(None);
                }
                // A signal came first, and is looked at above.
                Ok(None) => {}
                Err(_) => {
                    // No child is left: whatever the table says runs has gone unseen.
                    self.unreaped = 0;
                    self.unwatched.clear();
                    self.child_ends.forget_helpers();
                    for id in self.jobs.ids() {
                        let Some(job) = self.jobs.get_mut(id) else {
                            continue;
                        };
                        for process in &mut job.processes {
                            process.status.get_or_insert(WaitStatus::Exited(127));
                        }
                    }
                    return Ok(None);
                }
            }
        }
    }

    /// Takes the job `id` out of the table, remembering the status of its last process for
    /// a `wait` that names it.
    pub(crate) fn forget(&mut self, id: usize) {
        let Some(job) = self.jobs.take(id) else {
            return;
        };
        if let State::Done(status) = job.state() {
            if self.finished.len() >= MAX_FINISHED {
                self.finished.remove(0);
            }
            self.finished.push((job.last_pid(), status.code()));
        }
    }

    /// Tells the user of the jobs that ended or stopped since the last time, as an
    /// interactive shell does before it prompts.
    pub fn report_jobs(&mut self) {
        self.unreaped = self.unreaped.max(self.jobs.iter().count());
        self.reap();
        for id in self.jobs.ids() {
            let Some(job) = self.jobs.get(id) else {
                continue;
            };
            let done = matches!(job.state(), State::Done(_));
            if !job.reported {
                let line = self.jobs.line(job, Listing::Plain);
                let _ = ponsh_sys::write_all(ponsh_sys::STDERR, line.as_bytes());
            }
            if done {
                self.forget(id);
            } else if let Some(job) = self.jobs.get_mut(id) {
                job.reported = true;
            }
        }
    }

    /// Sends `signal` to the job that `spec`, which starts with `%`, names.
    pub(crate) fn signal_job(&mut self, spec: &str, signal: i32) -> Result<(), String> {
        let id = self.jobs.find(spec.strip_prefix('%').unwrap_or(spec))?;
        let job = self.jobs.get_mut(id).ok_or("no such job")?;
        let stopped = matches!(job.state(), State::Stopped(_));
        job.signal(signal).map_err(|error| describe(&error))?;
        if signal == ponsh_sys::SIGCONT {
            let _ = job.resume();
        } else if stopped && matches!(signal, ponsh_sys::SIGTERM | ponsh_sys::SIGHUP) {
            // A stopped process does not see the signal until it goes on.
            let _ = job.signal(ponsh_sys::SIGCONT);
        }
        Ok(())
    }
}

/// What a process is noted to be in after the change `status`: one that goes on runs.
fn settled(status: WaitStatus) -> Option<WaitStatus> {
    (status != WaitStatus::Continued).then_some(status)
}

/// Waits for the child `pid` to end and returns its exit status.
pub(crate) fn wait_for(pid: Pid) -> i32 {
    ponsh_sys::wait(pid).map_or(127, WaitStatus::code)
}

/// A descriptor for the terminal the shell is at, away from those of the commands.
fn open_terminal() -> Option<Fd> {
    let opened = ponsh_sys::open(c"/dev/tty", ponsh_sys::OpenMode::ReadWrite).ok();
    let source = opened.or_else(|| {
        [ponsh_sys::STDERR, ponsh_sys::STDIN]
            .into_iter()
            .find(|&fd| ponsh_sys::is_terminal(fd))
    })?;
    let terminal = ponsh_sys::dup_above(source, FIRST_PRIVATE_FD).ok();
    if opened.is_some() {
        ponsh_sys::close(source);
    }
    terminal
}
