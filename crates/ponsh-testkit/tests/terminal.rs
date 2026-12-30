//! Whether the checks of a typed session see a shell that is not well: a bash in which the
//! command `true` does damage.

use std::fs;
use std::time::Duration;

use ponsh_testkit::runner::Shell;
use ponsh_testkit::terminal::{Failure, Trouble, play};
use ponsh_testkit::typing::{End, Press, Step, Typing};

/// Types `steps` at a bash that has the functions `functions`.
fn played(functions: &str, limit: Duration, steps: Vec<Step>) -> Option<Failure> {
    let directory = tempfile::tempdir().expect("a scratch directory");
    let script = directory.path().join("shell");
    let text = format!("set -a\n{functions}\nexec bash --noprofile --norc -i\n");
    fs::write(&script, text).expect("the scratch directory can be written");
    let shell = Shell::new("bash").with_args([script]);
    play(&shell, &Typing::from(steps), limit)
        .expect("the shell starts")
        .failure
}

/// What is found when `true` does `damage`, in the second of three steps.
fn found(damage: &str) -> Option<Trouble> {
    let limit = Duration::from_secs(3);
    let functions = format!("true() {{ {damage}; }}");
    let line = |line| Step::Lines(vec![line]);
    let steps = vec![line("echo one"), line("true"), line("echo one")];
    let failure = played(&functions, limit, steps)?;
    let in_the_end = matches!(failure.trouble, Trouble::Endless | Trouble::Remains);
    assert_eq!(failure.step, if in_the_end { 3 } else { 1 }, "{failure:?}");
    Some(failure.trouble)
}

#[test]
fn a_shell_that_is_well_passes() {
    let steps = vec![
        Step::Lines(vec!["echo one", "sleep 0.01 &", "nosuch"]),
        Step::Held("hold", vec![Press::Resize(24, 80)], End::Stop),
        Step::Lines(vec!["jobs", "bg"]),
        Step::Resume("fg", vec![Press::Pause(100)], End::Interrupt),
        Step::Resume("fg", Vec::new(), End::Interrupt),
        Step::Held("feed", vec![Press::Keys("typed\r")], End::EndOfInput),
        Step::Edit(vec![Press::Keys("echo \x01"), Press::Look]),
        Step::Open("echo 'one"),
        Step::Hurried("hold", vec![Press::Keys("\x03")]),
        Step::Signals(vec![Press::Keys("\x03"), Press::Keys("\x1a")]),
    ];
    assert_eq!(played("", Duration::from_secs(20), steps), None);
}

#[test]
fn damage_to_what_programs_find_is_seen() {
    for damage in ["exec 9< /dev/null", "stty -echo", "trap '' USR1"] {
        assert_eq!(found(damage), Some(Trouble::Surroundings), "{damage}");
    }
}

#[test]
fn a_child_that_is_no_job_is_seen() {
    assert_eq!(found("sleep 100 & disown"), Some(Trouble::Children));
}

#[test]
fn a_shell_that_ends_or_panics_is_seen() {
    assert_eq!(found("exit 0"), Some(Trouble::Ended));
    assert_eq!(found("echo panicked at; exit 0"), Some(Trouble::Panic));
    // The shell itself goes on when a copy of it panics.
    assert_eq!(found("(echo panicked at)"), Some(Trouble::Panic));
}

#[test]
fn a_shell_that_ends_while_a_job_keeps_the_terminal_is_seen() {
    // The terminal is still there, but belongs to no session any more.
    let functions = "true() { trap '' HUP; sleep 100 & exit 0; }";
    let steps = vec![Step::Resume("true", Vec::new(), End::Interrupt)];
    let failure = played(functions, Duration::from_secs(20), steps);
    assert_eq!(failure.map(|failure| failure.trouble), Some(Trouble::Ended));
}

#[test]
fn a_shell_that_does_not_come_back_is_seen() {
    assert_eq!(found("sleep 100"), Some(Trouble::Stuck));
}

#[test]
fn a_shell_that_runs_nothing_more_is_seen() {
    assert_eq!(found("probe() { :; }"), Some(Trouble::Deaf));
}

#[test]
fn a_shell_that_does_not_leave_cleanly_is_seen() {
    assert_eq!(found("trap 'sleep 100' EXIT"), Some(Trouble::Endless));
    assert_eq!(
        found("trap 'sleep 100 & disown' EXIT"),
        Some(Trouble::Remains)
    );
}
