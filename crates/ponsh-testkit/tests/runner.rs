//! Tests of the spec case runner against bash.

use std::time::{Duration, Instant};

use ponsh_testkit::runner::{Outcome, Output, Shell, run_case};
use ponsh_testkit::spec::{Expectation, SpecCase};

const TIMEOUT: Duration = Duration::from_secs(10);

fn case(script: &str, stdout: Option<&str>, status: i32) -> SpecCase {
    SpecCase {
        name: "test".to_owned(),
        line: 1,
        script: script.to_owned(),
        expected: Expectation {
            stdout: stdout.map(str::to_owned),
            status,
        },
    }
}

fn run(script: &str, stdout: Option<&str>, status: i32) -> Outcome {
    let bash = Shell::new("bash").with_args(["--norc", "--noprofile"]);
    run_case(&bash, &case(script, stdout, status), TIMEOUT).expect("bash starts")
}

fn failure(outcome: Outcome) -> Output {
    match outcome {
        Outcome::Fail(output) => output,
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn matching_stdout_and_status_pass() {
    assert_eq!(run("echo hi; exit 3", Some("hi\n"), 3), Outcome::Pass);
}

#[test]
fn unchecked_stdout_is_ignored() {
    assert_eq!(run("echo anything", None, 0), Outcome::Pass);
}

#[test]
fn different_stdout_fails_with_the_actual_output() {
    let output = failure(run("echo actual; echo problem >&2", Some("expected\n"), 0));
    assert_eq!(output.stdout, b"actual\n");
    assert_eq!(output.stderr, b"problem\n");
    assert_eq!(output.status, Some(0));
}

#[test]
fn different_status_fails() {
    let output = failure(run("exit 4", None, 0));
    assert_eq!(output.status, Some(4));
}

#[test]
fn death_by_signal_has_no_status() {
    let output = failure(run("kill -KILL $$", None, 0));
    assert_eq!(output.status, None);
}

#[test]
fn script_runs_in_an_empty_directory_with_a_minimal_environment() {
    let script = "ls -A | wc -l; echo \"$PATH $LC_ALL $TZ\"; [ \"$HOME\" = \"$PWD\" ] && echo home; env | wc -l";
    // bash itself adds PWD, SHLVL and _ to the four variables the runner sets.
    assert_eq!(
        run(script, Some("0\n/usr/bin:/bin C UTC\nhome\n7\n"), 0),
        Outcome::Pass
    );
}

#[test]
fn standard_input_is_empty() {
    assert_eq!(run("cat; echo end", Some("end\n"), 0), Outcome::Pass);
}

#[test]
fn script_past_the_time_limit_is_killed_with_its_children() {
    let bash = Shell::new("bash");
    let started = Instant::now();
    let slow = case("sleep 60 & echo $!; wait", None, 0);
    let outcome = run_case(&bash, &slow, Duration::from_millis(200)).expect("bash starts");
    assert_eq!(outcome, Outcome::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the runner waited for the script"
    );
}

#[test]
fn missing_shell_is_an_error() {
    let missing = Shell::new("/nonexistent/shell");
    assert!(run_case(&missing, &case("true", None, 0), TIMEOUT).is_err());
}

#[test]
fn command_line_is_split_on_whitespace() {
    let shell =
        Shell::from_command_line("  bash  --norc --noprofile ").expect("there is a program");
    assert_eq!(
        shell,
        Shell::new("bash").with_args(["--norc", "--noprofile"])
    );
    assert_eq!(shell.to_string(), "bash --norc --noprofile");
    assert_eq!(Shell::from_command_line("   "), None);
}
