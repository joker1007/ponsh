//! `read` at a terminal, whose modes it changes while it waits.

use std::process::Command;
use std::time::Duration;

use ponsh_testkit::pty::PtySession;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Runs `script` at a terminal, types `keys` once it has written "ready", and returns what
/// is on the screen after that, up to "over".
#[track_caller]
fn typed(script: &str, keys: &str) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    // The shell under test is not the last program, so that one that dies is seen too.
    let outer = r#""$0" -c "$1"; echo "[$?]"; stty -a | grep -o -- '-\?echo '; echo over"#;
    command
        .args(["-c", outer, env!("CARGO_BIN_EXE_ponsh"), script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    let mut session = PtySession::spawn(command).expect("a pty is available and ponsh starts");
    let wait = |session: &mut PtySession, text: &str, from: usize| {
        let found = session.wait_for(text.as_bytes(), from, TIMEOUT);
        let output = String::from_utf8_lossy(&session.output()[from..]).into_owned();
        assert!(found.is_ok(), "waiting for {text:?}: {found:?}: {output:?}");
        output
    };
    let before = wait(&mut session, "ready", 0);
    // What follows may have come along with it.
    let seen = before.find("ready").expect("it was waited for") + "ready".len();
    session.send(keys.as_bytes()).expect("the shell is reading");
    let output = wait(&mut session, "over\r\n", seen);
    output.replace("\r\n", "\n")
}

#[test]
fn what_is_typed_is_hidden_with_s_and_shown_again_afterwards() {
    let shown = typed("read -s -p ready x; echo \"<$x>\"", "secret\r");
    assert_eq!(shown, "<secret>\n[0]\necho \nover\n");
}

#[test]
fn a_count_or_a_delimiter_is_waited_for_and_not_the_end_of_the_line() {
    let shown = typed("read -sn 1 -p ready x; echo \"<$x>\"", "y");
    assert_eq!(shown, "<y>\n[0]\necho \nover\n");
    let shown = typed("read -n 1 -p ready x; echo \"<$x>\"", "あ");
    assert_eq!(shown, "あ<あ>\n[0]\necho \nover\n");
    let shown = typed("read -s -d . -p ready x; echo \"<$x>\"", "ab.");
    assert_eq!(shown, "<ab>\n[0]\necho \nover\n");
}

#[test]
fn time_runs_out_while_nothing_is_typed() {
    let shown = typed("read -st 0.2 -p ready x; echo \"$? <$x>\"", "");
    assert_eq!(shown, "142 <>\n[0]\necho \nover\n");
}

#[test]
fn a_signal_that_ends_the_shell_leaves_the_terminal_as_it_was() {
    let shown = typed(
        "(sleep 0.3; kill -TERM $$) & read -s -p ready x; echo no",
        "",
    );
    assert!(!shown.contains("no\n"), "{shown:?}");
    assert!(shown.ends_with("[143]\necho \nover\n"), "{shown:?}");
}

#[test]
fn a_trap_runs_while_the_input_stays_hidden() {
    let script = "trap 'mode=$(stty -a | grep -o -- \"-\\?echo \"); printf ready' USR1
        (sleep 0.3; kill -USR1 $$) & read -s x; echo \"<$x>$mode\"";
    let shown = typed(script, "a\r");
    assert_eq!(shown, "<a>-echo \n[0]\necho \nover\n");
}

#[test]
fn a_trap_can_arrange_something_else_for_a_signal_or_be_ended_by_one() {
    let script = "trap 'trap \"echo got\" TERM; printf ready' USR1
        (sleep 0.3; kill -USR1 $$) & read -s x; echo \"<$x>\"; kill -TERM $$; echo end";
    let shown = typed(script, "a\r");
    assert_eq!(shown, "<a>\ngot\nend\n[0]\necho \nover\n");

    let script = "trap 'printf ready; kill -TERM $$; echo no' USR1
        (sleep 0.3; kill -USR1 $$) & read -s x; echo no";
    let shown = typed(script, "");
    assert!(!shown.contains("no\n"), "{shown:?}");
    assert!(shown.contains("[143]\n"), "{shown:?}");
}
