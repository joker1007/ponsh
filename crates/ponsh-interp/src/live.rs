//! `SECONDS` and `RANDOM`: variables that the shell computes, and that can be assigned.
//!
//! Both are in the table of variables, with a mark that the shell works out their value
//! ([`Var::is_live`]). So what hides them, brings them back or unsets them is what does so for any
//! other variable, and one without the mark is a variable like any other: that of a function, the
//! one in front of a command, and one that is assigned after `unset`.
//!
//! The table has the value that was assigned last, or the text from the environment, and programs
//! get that. What a script has read since matters only for the next assignment, as in bash:
//! `SECONDS` takes expressions, and `+=` adds to the number that was read. [`Shell::settle_live`]
//! brings that into the table.

use std::borrow::Cow;
use std::cell::Cell;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ponsh_expand::arith::ArithError;

use crate::shell::Shell;
use crate::targets::Route;
use crate::util::{Bytes, int_bytes, parse_int};
use crate::vars::{Value, Var};

/// The name of the variable that gives random numbers. The other one is `SECONDS`.
const RANDOM: &str = "RANDOM";

/// What the values of the two variables are worked out from.
#[derive(Debug)]
pub(crate) struct Live {
    /// When `SECONDS` was assigned, or the shell started.
    since: Instant,
    /// What `SECONDS` was then.
    from: i64,
    reads: Cell<Reads>,
}

/// What changes when one of the variables is read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reads {
    /// The state of the generator. It is never 0, which would stay 0.
    random: u32,
    /// How many subshells deep the sequence was started.
    depth: u32,
    /// The number last read from `SECONDS`, if none was assigned since.
    last_seconds: Option<i64>,
    /// The same for `RANDOM`.
    last_random: Option<i64>,
}

impl Live {
    /// For a shell that starts now, with a sequence that depends on `seed`.
    pub(crate) fn new(seed: u32) -> Live {
        Live {
            since: Instant::now(),
            from: 0,
            reads: Cell::new(Reads {
                random: scatter(seed),
                depth: 0,
                last_seconds: None,
                last_random: None,
            }),
        }
    }

    /// What reading has changed so far, for [`Live::restore`] after something that a subshell
    /// does, or would do.
    pub(crate) fn reads(&self) -> Reads {
        self.reads.get()
    }

    pub(crate) fn restore(&self, reads: Reads) {
        self.reads.set(reads);
    }

    fn seconds(&self) -> i64 {
        let elapsed = i64::try_from(self.since.elapsed().as_secs()).unwrap_or(i64::MAX);
        let seconds = self.from.wrapping_add(elapsed);
        self.reads.set(Reads {
            last_seconds: Some(seconds),
            ..self.reads.get()
        });
        seconds
    }

    /// The next random number, in a shell that is `depth` subshells deep.
    fn random(&self, depth: u32) -> i64 {
        let mut reads = self.reads.get();
        if reads.depth != depth {
            // As in bash, a subshell does not repeat what the shell it came from gives.
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.unwrap_or_default().subsec_nanos();
            let process = scatter(ponsh_sys::pid().unsigned_abs());
            reads.random = scatter(reads.random ^ process ^ now);
            reads.depth = depth;
        }
        // xorshift32; bash documents only that the values are between 0 and 32767.
        let mut state = reads.random;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        reads.random = state;
        let number = i64::from(state & 0x7fff);
        reads.last_random = Some(number);
        self.reads.set(reads);
        number
    }

    /// Starts the sequence of random numbers that belongs to `seed`.
    fn seed(&self, seed: i64, depth: u32) {
        let low = u32::try_from(seed & i64::from(u32::MAX)).unwrap_or_default();
        self.reads.set(Reads {
            random: scatter(low),
            depth,
            ..self.reads.get()
        });
    }
}

/// A state for the generator that has nothing in common with that of a seed close to `seed`.
fn scatter(seed: u32) -> u32 {
    let mut state = seed ^ 0x9e37_79b9;
    state = (state ^ (state >> 16)).wrapping_mul(0x85eb_ca6b);
    state = (state ^ (state >> 13)).wrapping_mul(0xc2b2_ae35);
    state ^= state >> 16;
    if state == 0 { 0x9e37_79b9 } else { state }
}

impl Shell {
    /// Puts the two variables into the table. As in bash, `SECONDS` goes on from a number in the
    /// environment, and `RANDOM` does not care.
    pub(crate) fn init_live(&mut self) {
        let random = self.vars.entry(RANDOM);
        random.live = true;
        random.integer = true;
        let seconds = self.vars.entry("SECONDS");
        seconds.live = true;
        // The text stays for the programs that the shell starts.
        self.live.from = seconds.scalar().and_then(parse_int).unwrap_or(0);
    }

    /// The value that the live variable `name` has now.
    #[cold]
    pub(crate) fn live_number(&self, name: &str) -> i64 {
        if name == RANDOM {
            self.live.random(self.subshell_depth)
        } else {
            self.live.seconds()
        }
    }

    /// The number that was last read from the live variable `name`, if none was assigned since.
    fn last_read(&self, name: &str) -> Option<i64> {
        let reads = self.live.reads();
        if name == RANDOM {
            reads.last_random
        } else {
            reads.last_seconds
        }
    }

    /// Brings what reading the live variable `name` has changed into the table.
    fn settle_live(&mut self, name: &str) {
        let Some(number) = self.last_read(name) else {
            return;
        };
        let mut reads = self.live.reads();
        if name == RANDOM {
            reads.last_random = None;
        } else {
            reads.last_seconds = None;
        }
        self.live.restore(reads);
        let var = self.vars.entry(name);
        var.integer = true;
        var.value = Some(Value::Scalar(int_bytes(number)));
    }

    /// Reads the variable `name` if it is live. It is for what bash does with a variable only after
    /// it has read it. What programs get stays as it is.
    #[inline]
    pub(crate) fn read_live(&self, name: &str) {
        if self.vars.is_live(name) {
            self.live_number(name);
        }
    }

    /// Reads the variable `name` if it is live, and puts the number into the table, for what goes on
    /// from there: an array, the sum of `+=`, or the first value for programs.
    #[inline]
    pub(crate) fn store_live(&mut self, name: &str) {
        if self.vars.is_live(name) {
            self.live_number(name);
            self.settle_live(name);
        }
    }

    /// The live variable `var` of the name `name` as a list of all variables shows it. This does
    /// not count as reading it.
    pub(crate) fn listed<'v>(&self, name: &str, var: &'v Var) -> Cow<'v, Var> {
        match self.last_read(name) {
            Some(number) if var.is_live() => {
                let mut var = var.clone();
                var.integer = true;
                var.value = Some(Value::Scalar(int_bytes(number)));
                Cow::Owned(var)
            }
            _ => Cow::Borrowed(var),
        }
    }

    /// Does what [`Shell::assign_variable`] does, for a live variable that is not read-only.
    #[cold]
    pub(crate) fn assign_live(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        value: Bytes,
        append: bool,
        route: Route,
    ) -> Result<(), ArithError> {
        if subscript.is_some() || route == Route::Reference {
            // With a subscript, it becomes an array, which is none of this any more. Through a
            // reference, bash reads it first.
            self.store_live(name);
        } else {
            self.settle_live(name);
        }
        // An expression may read the variable.
        let value = match self.convert(name, value) {
            Ok(value) => value,
            Err(error) if error.is_unset() || error.is_stopped() || append => {
                return Err(error);
            }
            Err(error) => {
                // As in bash, this ends nothing. `SECONDS` starts from 0, and `RANDOM` goes on.
                self.report(format_args!("{error}"));
                if name == RANDOM {
                    return Ok(());
                }
                b"0".to_vec()
            }
        };
        self.settle_live(name);
        let var = self.vars.entry(name);
        let exported = var.exported;
        var.live = false;
        let assigned = self.assign_variable(name, subscript, value, append, route);
        let var = self.vars.entry(name);
        var.live = true;
        // As in bash, `set -a` is not for it.
        var.exported = exported;
        if assigned.is_ok() && var.is_live() {
            self.count_from_value(name);
        }
        assigned
    }

    /// Has the live variable `name` go on from the value in the table. As in bash, `SECONDS` takes
    /// what is no number for 0, and `RANDOM` does not heed it.
    fn count_from_value(&mut self, name: &str) {
        let var = self.vars.entry(name);
        let number = var.scalar().and_then(parse_int);
        var.value = Some(Value::Scalar(int_bytes(number.unwrap_or(0))));
        if name != RANDOM {
            self.live.since = Instant::now();
            self.live.from = number.unwrap_or(0);
        } else if let Some(seed) = number {
            self.live.seed(seed, self.subshell_depth);
        }
    }

    /// Makes the live variable `name` one like any other, for an assignment in front of a command.
    /// What it was comes back after that. One that is read-only stays, and refuses the assignment.
    pub(crate) fn suspend_live(&mut self, name: &str, append: bool) {
        if !self.vars.is_live(name) || self.vars.is_readonly(name) {
            return;
        }
        if append {
            // What was read still counts for the variable that comes back.
            let reads = self.live.reads();
            self.settle_live(name);
            self.live.restore(reads);
            self.vars.entry(name).live = false;
        } else {
            self.vars.remove(name);
        }
    }

    /// Makes the variable `name`, which an assignment in front of a command made, live if `outer`
    /// is, in whose place it stays.
    pub(crate) fn resume_live(&mut self, name: &str, outer: Option<&Var>) {
        let Some(outer) = outer.filter(|outer| outer.is_live()) else {
            return;
        };
        let Some(value) = self.vars.get(name).and_then(Var::scalar) else {
            return;
        };
        let value = value.to_vec();
        let var = self.vars.entry(name);
        *var = outer.clone();
        var.exported = true;
        if let Err(error) = self.assign_live(name, None, value, false, Route::Direct) {
            self.report(format_args!("{error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(live: &Live, depth: u32) -> Vec<i64> {
        (0..8).map(|_| live.random(depth)).collect()
    }

    #[test]
    fn a_seed_gives_its_own_sequence() {
        let live = Live::new(1);
        let mut of_seeds: Vec<Vec<i64>> = (-20..20)
            .map(|seed| {
                live.seed(seed, 0);
                let numbers = numbers(&live, 0);
                assert!(numbers.iter().all(|number| (0..=0x7fff).contains(number)));
                live.seed(seed, 0);
                assert_eq!(numbers, self::numbers(&live, 0));
                numbers
            })
            .collect();
        of_seeds.sort_unstable();
        of_seeds.dedup();
        assert_eq!(of_seeds.len(), 40);
    }

    #[test]
    fn no_seed_stops_the_generator() {
        // The one that the steps of `scatter` make 0 of.
        let live = Live::new(0x9e37_79b9);
        assert!(numbers(&live, 0).iter().any(|&number| number != 0));
    }

    #[test]
    fn a_subshell_has_another_sequence() {
        let live = Live::new(1);
        live.seed(42, 0);
        let before = live.reads();
        let in_subshell = numbers(&live, 1);
        live.restore(before);
        assert_ne!(in_subshell, numbers(&live, 0));
    }
}
