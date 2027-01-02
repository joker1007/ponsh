//! The builtins of job control: `jobs`, `fg`, `bg`, `wait` and `disown`.

use std::fmt::Write as _;

use ponsh_expand::arith::ArithError;

use super::read::refuse_name;
use super::{operands, print, usage};
use crate::jobs::{Listing, State};
use crate::shell::{Exec, JobsTold, Shell};
use crate::targets::{Referent, Target};
use crate::util::{Bytes, describe, lossy, parse_int};

/// The number of the job that the operand `operand` names, by `%` or by a process ID.
fn job_id(shell: &Shell, operand: &[u8]) -> Result<usize, String> {
    let text = lossy(operand);
    if let Some(spec) = text.strip_prefix('%') {
        return shell.jobs.find(spec);
    }
    let pid = parse_int(operand).and_then(|pid| ponsh_sys::Pid::try_from(pid).ok());
    pid.and_then(|pid| shell.jobs.by_pid(pid))
        .map(|job| job.id)
        .ok_or_else(|| format!("{text}: no such job"))
}

/// The jobs the operands name, or the current one if there is none.
fn named_jobs(shell: &Shell, name: &str, operands: &[Bytes]) -> (Vec<usize>, i32) {
    let current = [b"%".to_vec()];
    let operands = if operands.is_empty() {
        &current[..]
    } else {
        operands
    };
    let mut status = 0;
    let mut ids = Vec::new();
    for operand in operands {
        match job_id(shell, operand) {
            Ok(id) => ids.push(id),
            Err(message) => {
                let message = if operand == b"%" {
                    "current: no such job"
                } else {
                    &message
                };
                shell.report(format_args!("{name}: {message}"));
                status = 1;
            }
        }
    }
    (ids, status)
}

pub(super) fn jobs(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = operands(args);
    let mut listing = if shell.zsh_options.contains("longlistjobs") {
        Listing::Long
    } else {
        Listing::Plain
    };
    let (mut pids_only, mut running_only, mut stopped_only) = (false, false, false);
    while let Some((first, rest)) = operands.split_first() {
        let Some(flags) = first.strip_prefix(b"-").filter(|flags| !flags.is_empty()) else {
            break;
        };
        for flag in flags {
            match flag {
                b'l' => listing = Listing::Long,
                b'p' => pids_only = true,
                b'r' => running_only = true,
                b's' => stopped_only = true,
                b'n' => {}
                _ => return usage(shell, args, "usage: jobs [-lnprs] [jobspec ...]"),
            }
        }
        operands = rest;
    }
    shell.unreaped = shell.unreaped.max(shell.jobs.iter().count());
    shell.reap();
    let (ids, status) = if operands.is_empty() {
        (shell.jobs.ids(), 0)
    } else {
        named_jobs(shell, "jobs", operands)
    };
    let mut text = String::new();
    for id in ids {
        let Some(job) = shell.jobs.get(id) else {
            continue;
        };
        let state = job.state();
        let wanted = match state {
            State::Running => !stopped_only,
            State::Stopped(_) => !running_only,
            State::Done(_) => !running_only && !stopped_only,
        };
        if wanted && pids_only {
            let leader = job
                .group
                .unwrap_or_else(|| job.processes.first().map_or(0, |p| p.pid));
            let _ = writeln!(text, "{leader}");
        } else if wanted {
            text.push_str(&shell.jobs.line(job, listing));
        }
        if matches!(state, State::Done(_)) {
            shell.forget(id);
        } else if let Some(job) = shell.jobs.get_mut(id) {
            job.reported = true;
        }
    }
    if shell.is_typed() {
        shell.jobs_told = JobsTold::ByThisLine;
    }
    let printed = print(shell, text.as_bytes());
    Ok(if printed == 0 { status } else { printed })
}

pub(super) fn fg(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if !shell.options.monitor {
        shell.report(format_args!("fg: no job control"));
        return Ok(1);
    }
    let operands = operands(args);
    let (ids, status) = named_jobs(shell, "fg", &operands[..operands.len().min(1)]);
    let Some(mut job) = ids.first().and_then(|&id| shell.jobs.take(id)) else {
        return Ok(status.max(1));
    };
    print(shell, format!("{}\n", job.command).as_bytes());
    // The processes are waited for from here on.
    let alive = job.alive();
    shell.unreaped = shell.unreaped.saturating_sub(alive.len());
    shell.unwatched.retain(|pid| !alive.contains(pid));
    let terminal = shell.terminal_for_job();
    if let (Some(terminal), Some(modes)) = (terminal, job.modes.take()) {
        let _ = ponsh_sys::set_terminal_modes(terminal, &modes);
    }
    if let (Some(terminal), Some(group)) = (terminal, job.group) {
        shell.hand_terminal(terminal, group, group);
    }
    if let Err(error) = job.resume() {
        shell.report(format_args!("fg: {}", describe(&error)));
    }
    let statuses = shell.foreground(job, terminal)?;
    Ok(statuses.last().copied().unwrap_or(0))
}

/// `suspend [-f]`: stops the shell until whoever started it continues it.
pub(super) fn suspend(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let force = match operands(args) {
        [] => false,
        [flag] if flag == b"-f" => true,
        _ => return super::usage(shell, args, "usage: suspend [-f]"),
    };
    // A subshell has no job control of its own: it would stop the shell it came from.
    if shell.subshell || !(force || shell.options.monitor) {
        shell.report(format_args!("suspend: cannot suspend: no job control"));
        return Ok(1);
    }
    // Nobody is there to continue a login shell.
    if !force && shell.login {
        shell.report(format_args!("suspend: cannot suspend a login shell"));
        return Ok(1);
    }
    // The signal cannot be caught, ignored or blocked: the shell stops in this call, and
    // goes on from it when it is continued.
    if let Err(error) = ponsh_sys::kill_group(shell.group, ponsh_sys::SIGSTOP) {
        shell.report(format_args!("suspend: {}", describe(&error)));
        return Ok(1);
    }
    // Whoever continued the shell may have left it in the background, and whoever had the
    // terminal meanwhile may have left it in other modes.
    if shell.interactive {
        shell.await_foreground();
        shell.reclaim_terminal();
        shell.restore_terminal();
    }
    Ok(0)
}

pub(super) fn bg(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if !shell.options.monitor {
        shell.report(format_args!("bg: no job control"));
        return Ok(1);
    }
    let (ids, mut status) = named_jobs(shell, "bg", operands(args));
    for id in ids {
        let Some(job) = shell.jobs.get_mut(id) else {
            continue;
        };
        if job.state() == State::Running {
            shell.report(format_args!("bg: job {id} already in background"));
            continue;
        }
        job.reported = true;
        let resumed = job.resume();
        shell.jobs.touch(id);
        let Some(job) = shell.jobs.get(id) else {
            continue;
        };
        let line = format!("[{id}]+ {} &\n", job.command);
        match resumed {
            Ok(()) => {
                print(shell, line.as_bytes());
            }
            Err(error) => {
                shell.report(format_args!("bg: {}", describe(&error)));
                status = 1;
            }
        }
    }
    Ok(status)
}

pub(super) fn disown(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = operands(args);
    let (mut all, mut running_only, mut keep) = (false, false, false);
    while let Some((first, rest)) = operands.split_first() {
        let Some(flags) = first.strip_prefix(b"-").filter(|flags| !flags.is_empty()) else {
            break;
        };
        for flag in flags {
            match flag {
                b'a' => all = true,
                b'r' => running_only = true,
                // The shell sends no hang-up signal to its jobs, so there is none to hold
                // back, and the job stays in the table.
                b'h' => keep = true,
                _ => {
                    return usage(
                        shell,
                        args,
                        "usage: disown [-h] [-ar] [jobspec ... | pid ...]",
                    );
                }
            }
        }
        operands = rest;
    }
    let (ids, status) = if all || (running_only && operands.is_empty()) {
        (shell.jobs.ids(), 0)
    } else {
        named_jobs(shell, "disown", operands)
    };
    for id in ids {
        let running = shell
            .jobs
            .get(id)
            .is_some_and(|job| job.state() == State::Running);
        if !keep && (running || !running_only) {
            // The processes are still collected when they end.
            shell.jobs.take(id);
        }
    }
    Ok(status)
}

pub(super) fn wait(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    // For children that ended while the trap ran: there may be none left to wait for.
    shell.run_child_trap_in_wait()?;
    let mut operands = operands(args);
    let mut next = false;
    let mut variable = None;
    while let Some((first, rest)) = operands.split_first() {
        match first.as_slice() {
            b"-n" => next = true,
            b"-f" => {}
            b"-p" => {
                let Some((name, rest)) = rest.split_first() else {
                    return usage(shell, args, "-p: option requires an argument");
                };
                let Some(target) = Target::parse(name) else {
                    return Ok(refuse_name(shell, "wait", name));
                };
                variable = Some(target);
                operands = rest;
                continue;
            }
            _ => break,
        }
        operands = rest;
    }
    // As in bash, this comes before anything is waited for.
    if let Some(target) = variable
        && let Err(error) = empty_result(shell, target)
    {
        shell.report(format_args!("wait: {error}"));
        return Ok(1);
    }
    if next {
        let mut among = Vec::new();
        for operand in operands {
            match job_id(shell, operand) {
                Ok(id) => among.push(id),
                Err(message) => shell.report(format_args!("wait: {message}")),
            }
        }
        if among.is_empty() && !operands.is_empty() {
            return Ok(127);
        }
        return wait_next(shell, variable, &among);
    }
    if operands.is_empty() {
        while shell.jobs.iter().any(|job| shell.awaits(job)) {
            if let Some(status) = shell.wait_for_change()? {
                return Ok(status);
            }
        }
        for id in shell.jobs.ids() {
            let job = shell.jobs.get(id);
            if job.is_some_and(|job| matches!(job.state(), State::Done(_))) {
                shell.jobs.take(id);
            }
        }
        shell.finished.clear();
        return Ok(0);
    }
    let (mut status, mut last) = (0, None);
    for operand in operands {
        (status, last) = match wait_operand(shell, operand)? {
            Waited::Ended { pid, status } => (status, Some(pid)),
            Waited::Unknown => (127, None),
            Waited::Interrupted(status) => return Ok(status),
        };
    }
    if let (Some(target), Some(pid)) = (variable, last) {
        // As in bash, the status is that of the job in any case.
        let _ = shell.assign_target(target, pid.to_string().into_bytes())?;
    }
    Ok(status)
}

/// Unsets the variable `target` of `wait -p`, which has a value afterwards only if there was
/// something to wait for. An error is that it is read-only.
fn empty_result(shell: &mut Shell, target: Target) -> Result<(), ArithError> {
    // An element keeps its value until there is another: its subscript is evaluated only once.
    if target.subscript.is_some() {
        return Ok(());
    }
    let name = target.name;
    let emptied = match shell.follow(name) {
        Referent::Variable(target) if shell.vars.get(&target).is_some() => target,
        // As in bash, a reference to no variable is itself the one that gets the value.
        Referent::Variable(_) | Referent::Unbound(_) | Referent::Circle => name.into(),
        Referent::Element { .. } => return Ok(()),
    };
    shell.unset(&emptied, None)
}

/// `wait -n`: waits for the next job to end, of those in `among` if it names any, and
/// returns its status. Its process id is left in `variable`.
fn wait_next(shell: &mut Shell, variable: Option<Target>, among: &[usize]) -> Exec<i32> {
    let wanted = |job: &&crate::jobs::Job| among.is_empty() || among.contains(&job.id);
    let had_jobs = shell.jobs.iter().any(|job| wanted(&job));
    loop {
        let done = shell
            .jobs
            .iter()
            .filter(wanted)
            .find(|job| matches!(job.state(), State::Done(_)))
            .map(|job| (job.id, job.last_pid(), job.status()));
        if let Some((id, pid, status)) = done {
            shell.jobs.take(id);
            if let Some(target) = variable {
                // As in bash, the status is that of the job in any case.
                let _ = shell.assign_target(target, pid.to_string().into_bytes())?;
            }
            return Ok(status);
        }
        if !shell
            .jobs
            .iter()
            .filter(wanted)
            .any(|job| shell.awaits(job))
        {
            return Ok(if had_jobs { 0 } else { 127 });
        }
        if let Some(status) = shell.wait_for_change()? {
            return Ok(status);
        }
    }
}

/// How waiting for one operand of `wait` ended.
enum Waited {
    /// The process `pid`, or the job whose last one it is, has ended.
    Ended { pid: ponsh_sys::Pid, status: i32 },
    /// It is no child of the shell, which was reported.
    Unknown,
    /// With a signal that has a trap; the status is the one `wait` ends with.
    Interrupted(i32),
}

fn wait_operand(shell: &mut Shell, operand: &[u8]) -> Exec<Waited> {
    let by_job = operand.starts_with(b"%");
    let pid = parse_int(operand)
        .and_then(|pid| ponsh_sys::Pid::try_from(pid).ok())
        .filter(|_| !by_job);
    let Ok(id) = job_id(shell, operand) else {
        let ended = shell
            .finished
            .iter()
            .position(|&(ended, _)| Some(ended) == pid);
        if let Some(at) = ended {
            let (pid, status) = shell.finished.remove(at);
            return Ok(Waited::Ended { pid, status });
        }
        let what = lossy(operand);
        if by_job {
            shell.report(format_args!("wait: {what}: no such job"));
        } else {
            shell.report(format_args!(
                "wait: pid {what} is not a child of this shell"
            ));
        }
        return Ok(Waited::Unknown);
    };
    // A process ID waits for that process, a job for all of its processes.
    let own = |shell: &Shell| {
        let job = shell.jobs.get(id)?;
        job.processes
            .iter()
            .find(|process| Some(process.pid) == pid)
            .copied()
    };
    loop {
        let Some(job) = shell.jobs.get(id) else {
            return Ok(Waited::Unknown);
        };
        let running = match own(shell) {
            Some(process) => process.status.is_none() || shell.awaits(job),
            None => shell.awaits(job),
        };
        if !running {
            break;
        }
        if let Some(status) = shell.wait_for_change()? {
            return Ok(Waited::Interrupted(status));
        }
    }
    let Some(job) = shell.jobs.get(id) else {
        return Ok(Waited::Unknown);
    };
    let process = own(shell);
    let status = match process.and_then(|process| process.status) {
        Some(status) => status.code(),
        None => job.status(),
    };
    let pid = process.map_or_else(|| job.last_pid(), |process| process.pid);
    if matches!(job.state(), State::Done(_)) {
        shell.jobs.take(id);
    }
    Ok(Waited::Ended { pid, status })
}
