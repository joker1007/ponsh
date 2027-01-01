//! Starting a program without a copy of the shell.
//!
//! The `posix_spawn` of the C library sleeps until the new process has become the program, and
//! nothing but the death of the caller ends that sleep. The suspend key can stop the new process
//! before that, once its group has the terminal: then both would sleep for ever. So this shares the
//! memory with the new process as `posix_spawn` does, but does the waiting itself, and looks
//! from time to time whether the process was stopped.

use std::ffi::{CStr, c_int, c_void};
use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::{
    Fd, Handover, NotStarted, Pid, Setup, SignalMask, Strings, UNHEEDED, block_signals, check,
    kill, restore_signals,
};

/// How long a program may take to start before the shell looks whether it was stopped. Most
/// need a fraction of a millisecond.
static PATIENCE: libc::timespec = libc::timespec {
    tv_sec: 0,
    tv_nsec: 10_000_000,
};

/// The room for the stack of the new process, until it is the program. Nothing guards its end:
/// all that runs on it is `start`, which makes a few system calls, and no handler for a signal.
const STACK: usize = 64 * 1024;

/// What the new process works with. It lies in the memory of the shell.
struct Plan<'a> {
    path: &'a CStr,
    arguments: &'a [*const libc::c_char],
    environment: &'a [*const libc::c_char],
    defaults: &'a [i32],
    ignored: &'a [i32],
    group: Option<Pid>,
    terminal: Option<(Fd, Handover)>,
    mask: &'a SignalMask,
    /// Why the program could not be started, or zero.
    error: AtomicI32,
}

/// Starts a program as [`crate::spawn`] does.
pub(crate) fn spawn(
    path: &CStr,
    args: &Strings,
    env: &Strings,
    setup: &Setup,
) -> Result<Pid, NotStarted> {
    let (arguments, environment) = (args.pointers(), env.pointers());
    let mut stack = Vec::<u8>::with_capacity(STACK);
    // No handler of the shell may run in the new process, which has the same memory, but for
    // those that end the process. For this flag that one does, and the shell has no use for it
    // while it blocks signals.
    let mask = block_signals();
    let unheeded = UNHEEDED.swap(false, Ordering::Relaxed);
    let plan = Plan {
        path,
        arguments: &arguments,
        environment: &environment,
        defaults: setup.defaults,
        ignored: setup.ignored,
        group: setup.group,
        terminal: setup.terminal,
        mask: &mask,
        error: AtomicI32::new(0),
    };
    // The system sets this to zero, and wakes who waits for that, when the new process no
    // longer uses the memory: it has become the program, or is gone.
    let shares_memory = AtomicI32::new(1);
    // SAFETY: the stack is aligned as every platform wants it, and is within the allocation.
    // The new process uses it, `plan` and what that refers to only until `shares_memory` is
    // zero, and none of them is dropped or changed before `wait_for_start` has seen that. The
    // process runs only `start`, which neither unwinds nor returns.
    let pid = check(unsafe {
        let top = stack.as_mut_ptr().add(STACK);
        let top = top.sub(top as usize % 16);
        libc::clone(
            start,
            top.cast::<c_void>(),
            libc::CLONE_VM | libc::CLONE_CHILD_CLEARTID | libc::SIGCHLD,
            (&raw const plan).cast_mut().cast::<c_void>(),
            std::ptr::null_mut::<Pid>(),
            std::ptr::null_mut::<c_void>(),
            shares_memory.as_ptr(),
        )
    });
    let result = pid.map_err(NotStarted::from).and_then(|pid| {
        let stopped = wait_for_start(pid, &shares_memory);
        match plan.error.load(Ordering::Acquire) {
            0 => {
                // The key was meant for the program, which can be continued as any other.
                if let Some(signal) = stopped {
                    let _ = kill(pid, signal);
                }
                Ok(pid)
            }
            error => {
                let _ = crate::wait(pid);
                Err(NotStarted {
                    error: io::Error::from_raw_os_error(error),
                    stopped,
                })
            }
        }
    });
    UNHEEDED.store(unheeded, Ordering::Relaxed);
    restore_signals(&mask);
    result
}

/// Waits until `pid` no longer shares the memory. If it is stopped before that, it is made to
/// go on, and the signal that stopped it is returned.
fn wait_for_start(pid: Pid, shares_memory: &AtomicI32) -> Option<i32> {
    let mut stopped = None;
    while shares_memory.load(Ordering::Acquire) != 0 {
        // SAFETY: the word and the time live through the call. It returns at once if the word
        // has changed by now, and whatever it returns, the loop looks at the word again.
        unsafe {
            libc::syscall(
                libc::SYS_futex,
                shares_memory.as_ptr(),
                libc::FUTEX_WAIT,
                1,
                &raw const PATIENCE,
            );
        }
        if shares_memory.load(Ordering::Acquire) == 0 {
            break;
        }
        if let Some(signal) = take_change(pid, libc::WSTOPPED) {
            stopped = Some(signal);
            let _ = kill(pid, libc::SIGCONT);
            // Nobody else is to hear of it: the program has not stopped yet.
            take_change(pid, libc::WCONTINUED);
        } else if take_change(pid, libc::WEXITED | libc::WNOWAIT).is_some() {
            // It is gone, whatever the word says. Whoever waits for it collects it.
            break;
        }
    }
    stopped
}

/// Takes note of a change of `pid` of the `kind` that waitid knows, if there was one, and
/// returns the signal that made it.
fn take_change(pid: Pid, kind: c_int) -> Option<i32> {
    let id = libc::id_t::try_from(pid).ok()?;
    // SAFETY: the information is plain data, for which all zeros is a value, and a valid place
    // to write to. waitid fills in the fields that are read, or leaves them zero.
    unsafe {
        let mut change: libc::siginfo_t = std::mem::zeroed();
        let options = kind | libc::WNOHANG;
        check(libc::waitid(libc::P_PID, id, &raw mut change, options)).ok()?;
        (change.si_pid() == pid).then(|| change.si_status())
    }
}

/// What the new process does. It has the memory of the shell and shares it with its running
/// threads, so it allocates nothing, takes no locks and does not unwind.
extern "C" fn start(plan: *mut c_void) -> c_int {
    // SAFETY: `spawn` passes a plan that lives until this process no longer uses the memory.
    let plan = unsafe { &*plan.cast::<Plan>() };
    let error = become_program(plan);
    plan.error.store(error, Ordering::Release);
    // SAFETY: _exit has no preconditions.
    unsafe { libc::_exit(127) }
}

/// Sets the process up as `plan` says and replaces it with the program. Returns the system's
/// error if something fails.
fn become_program(plan: &Plan) -> c_int {
    let errno = || {
        io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or(libc::EINVAL)
    };
    // SAFETY: the structures are plain data, for which all zeros is a value, and each lives
    // through the calls that get it. The strings and the arrays are as execve wants them. All
    // of the functions may be called in a process that shares its memory.
    unsafe {
        // The program would get these with their usual meaning, but this process has to have it
        // now, before it lets signals in.
        for signal in crate::caught_signals() {
            let mut action: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &raw mut action);
            if action.sa_sigaction != libc::SIG_IGN {
                libc::signal(signal, libc::SIG_DFL);
            }
        }
        for &signal in plan.defaults {
            libc::signal(signal, libc::SIG_DFL);
        }
        for &signal in plan.ignored {
            libc::signal(signal, libc::SIG_IGN);
        }
        let terminal = plan.terminal.filter(|&(terminal, handover)| {
            handover == Handover::Always || {
                // Meanwhile the shell may have been stopped, and who started it may have the
                // terminal.
                let front = libc::tcgetpgrp(terminal);
                front == libc::getpgrp() || !crate::group_exists(front)
            }
        });
        if let Some(group) = plan.group
            && libc::setpgid(0, group) != 0
        {
            return errno();
        }
        // The signal for doing this from the background is blocked, as all are.
        if let Some((terminal, _)) = terminal
            && libc::tcsetpgrp(terminal, libc::getpgrp()) != 0
        {
            return errno();
        }
        libc::pthread_sigmask(
            libc::SIG_SETMASK,
            &raw const plan.mask.0,
            std::ptr::null_mut(),
        );
        libc::execve(
            plan.path.as_ptr(),
            plan.arguments.as_ptr(),
            plan.environment.as_ptr(),
        );
    }
    errno()
}
