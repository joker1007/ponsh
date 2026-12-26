//! Tests of the pty harness against small shell scripts.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use ponsh_testkit::pty::{PtySession, WaitError};

const TIMEOUT: Duration = Duration::from_secs(5);

fn sh(script: &str) -> PtySession {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script);
    PtySession::spawn(command).expect("a pty is available and /bin/sh starts")
}

#[test]
fn typed_input_reaches_the_program() {
    let mut session = sh("printf 'ready>'; read -r line; echo \"got:$line\"");
    session
        .wait_for(b"ready>", 0, TIMEOUT)
        .expect("the script prints its prompt");
    session.send(b"hello\n").expect("the script is reading");
    session
        .wait_for(b"got:hello", 0, TIMEOUT)
        .expect("the script echoes the line");
}

#[test]
fn program_has_a_controlling_terminal_of_the_given_size() {
    let mut session = sh("stty size < /dev/tty; echo done");
    session
        .wait_for(b"done", 0, TIMEOUT)
        .expect("the script finishes");
    let output = String::from_utf8_lossy(session.output());
    assert!(output.contains("40 120"), "output: {output:?}");
}

#[test]
fn wait_for_searches_only_from_the_offset() {
    let mut session = sh("echo marker; read -r _; echo marker");
    session
        .wait_for(b"marker", 0, TIMEOUT)
        .expect("the first marker is printed");
    let offset = session.output().len();
    let error = session
        .wait_for(b"marker", offset, Duration::from_millis(50))
        .expect_err("no second marker yet");
    assert!(matches!(error, WaitError::TimedOut), "{error:?}");
    session.send(b"\n").expect("the script is reading");
    session
        .wait_for(b"marker", offset, TIMEOUT)
        .expect("the second marker is printed");
}

#[test]
fn wait_reports_exit_as_closed() {
    let mut session = sh("echo bye");
    let error = session
        .wait_for(b"never printed", 0, TIMEOUT)
        .expect_err("the script exits");
    assert!(matches!(error, WaitError::Closed), "{error:?}");
}

#[test]
fn quiet_wait_returns_after_output_stops() {
    let mut session = sh("echo one; sleep 0.05; echo two; sleep 5");
    session
        .wait_until_quiet(Duration::from_millis(500), TIMEOUT)
        .expect("output stops after the second line");
    let output = String::from_utf8_lossy(session.output());
    assert!(output.contains("two"), "output: {output:?}");
    let settled = session.last_output_at().expect("there was output");
    assert!(
        settled.elapsed() >= Duration::from_millis(400),
        "returned before the quiet period ended"
    );
}

#[test]
fn output_wait_returns_when_new_bytes_arrive() {
    let mut session = sh("printf a; read -r _; printf b; sleep 5");
    session
        .wait_for(b"a", 0, TIMEOUT)
        .expect("the script prints a");
    let len = session.output().len();
    let sent = Instant::now();
    session.send(b"\n").expect("the script is reading");
    let seen = session
        .wait_for_output_past(len, TIMEOUT)
        .expect("the terminal echoes the newline");
    assert!(
        seen >= sent,
        "output was timestamped before it was requested"
    );
}

#[test]
fn cursor_position_query_is_answered() {
    // The script asks for the cursor position and reads the reply up to its final R.
    let script = "stty -echo; printf '\\033[6n'; IFS= read -r -d R reply; printf 'row-col=%s.' \"${reply#*[}\"";
    let mut command = Command::new("bash");
    command.arg("-c").arg(script);
    let mut session = PtySession::spawn(command).expect("a pty is available and bash starts");
    session
        .wait_for(b"row-col=1;1.", 0, TIMEOUT)
        .expect("the query is answered");
}

#[test]
fn dropping_the_session_kills_the_program() {
    let mut session = sh("echo $$; sleep 60");
    session
        .wait_for(b"\n", 0, TIMEOUT)
        .expect("the script prints its pid");
    let pid = String::from_utf8_lossy(session.output()).trim().to_owned();
    drop(session);
    assert!(
        !Path::new("/proc").join(&pid).exists(),
        "process {pid} survived"
    );
}
