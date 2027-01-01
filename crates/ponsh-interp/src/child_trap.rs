//! The trap for `CHLD`: for which children it runs, and when.
//!
//! It runs once for each child that ended, or that stopped under job control. Children are
//! counted where the shell collects them and not by their signals, of which several may arrive
//! as one. The trap never runs within itself: children that end while it runs are kept, and it
//! runs for them together with the next child that ends after it, as in bash.

use ponsh_sys::Pid;

use crate::shell::{Exec, Flow, Shell};

/// The children the trap has not run for yet.
#[derive(Debug, Default)]
pub(crate) struct ChildEnds {
    /// How many ended while the trap did not run. It is due for them.
    due: usize,
    /// How many that the trap itself had started ended while it ran.
    kept_own: usize,
    /// How many others ended while the trap ran.
    kept_others: usize,
    /// While the trap runs, the children it has started and does not wait for.
    started: Option<Vec<Pid>>,
    /// Children that only the shell knows of, for which the trap does not run.
    helpers: Vec<Pid>,
}

impl ChildEnds {
    /// Notes that `pids` were started and are not waited for.
    pub(crate) fn note_started(&mut self, pids: &[Pid]) {
        if let Some(started) = &mut self.started {
            started.extend(pids);
        }
    }

    /// Notes that `pid` was started for something that is no command.
    pub(crate) fn note_helper(&mut self, pid: Pid) {
        self.helpers.push(pid);
    }

    /// Forgets the helper `pid`, which something else has collected. Another process may get its
    /// number.
    pub(crate) fn forget_helper(&mut self, pid: Pid) {
        self.helpers.retain(|&helper| helper != pid);
    }

    /// Forgets all the helpers, when there is no child left.
    pub(crate) fn forget_helpers(&mut self) {
        self.helpers.clear();
    }

    /// Notes that no trap runs, where the shell goes on after an `exit` in one.
    pub(crate) fn leave_trap(&mut self) {
        self.started = None;
    }
}

impl Shell {
    /// Whether a trap is set that runs when a child has ended.
    pub(crate) fn awaits_children(&self) -> bool {
        let trap = self.traps.get("CHLD");
        trap.is_some_and(|command| !command.is_empty())
    }

    /// Notes that a child the shell was waiting for has ended or stopped.
    pub(crate) fn foreground_ended(&mut self) {
        if !self.traps_armed || !self.awaits_children() {
            return;
        }
        let ends = &mut self.child_ends;
        if ends.started.is_some() {
            ends.kept_own = ends.kept_own.saturating_add(1);
        } else {
            ends.due = ends.due.saturating_add(1);
        }
    }

    /// Notes that the child `pid`, which nothing was waiting for, has ended or stopped.
    pub(crate) fn background_ended(&mut self, pid: Pid) {
        let helpers = &mut self.child_ends.helpers;
        if let Some(at) = helpers.iter().position(|&helper| helper == pid) {
            helpers.swap_remove(at);
            return;
        }
        let started = self.child_ends.started.as_ref();
        if started.is_some_and(|started| !started.contains(&pid)) {
            if self.awaits_children() {
                let others = &mut self.child_ends.kept_others;
                *others = others.saturating_add(1);
            }
        } else {
            self.foreground_ended();
        }
    }

    /// Runs the trap if it is due, for the children that were kept too.
    pub(crate) fn run_child_trap(&mut self) -> Exec {
        let ends = &self.child_ends;
        if ends.due == 0 || ends.started.is_some() {
            return Ok(());
        }
        let kept = ends.kept_own.saturating_add(ends.kept_others);
        let times = ends.due.saturating_add(kept);
        self.run_child_trap_times(times)
    }

    /// Runs the trap for `wait`, until it has run for every child that it has not started itself:
    /// a script that waits for its children may have no other one later. Those that the trap had
    /// started are forgotten, as in bash. Returns whether the trap ran.
    pub(crate) fn run_child_trap_in_wait(&mut self) -> Exec<bool> {
        let mut ran = false;
        loop {
            let ends = &self.child_ends;
            let times = ends.due.saturating_add(ends.kept_others);
            if times == 0 || ends.started.is_some() || !self.awaits_children() {
                return Ok(ran);
            }
            self.run_child_trap_times(times)?;
            self.child_ends.kept_own = 0;
            ran = true;
        }
    }

    fn run_child_trap_times(&mut self, times: usize) -> Exec {
        let ends = &mut self.child_ends;
        ends.due = 0;
        ends.kept_own = 0;
        ends.kept_others = 0;
        // As in bash, one that the trap sets in its place is for the children after these.
        let Some(command) = self.traps.get("CHLD").filter(|text| !text.is_empty()) else {
            // It was taken away meanwhile. One that is set later runs for them.
            self.child_ends.kept_others = times;
            return Ok(());
        };
        let command = command.clone();
        self.child_ends.started = Some(Vec::new());
        let result = (0..times).try_for_each(|_| self.run_signal_trap(&command));
        // Those that ended just now ended while it ran.
        self.collect_ended();
        // As in bash it does not run again once it has ended the shell, which would cut short the
        // trap for `EXIT`.
        if !matches!(result, Err(Flow::Exit)) {
            self.child_ends.started = None;
        }
        result
    }

    /// Collects the children that have ended and that nothing waits for.
    pub(crate) fn collect_ended(&mut self) {
        self.collect_ahead();
        if self.interactive {
            // Others may be waited for by what makes the prompt.
            self.collect_children();
        } else {
            self.reap();
        }
    }
}
