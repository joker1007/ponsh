//! What the keys that send signals do to scripts.

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use ponsh_testkit::pty::PtySession;

const TIMEOUT: Duration = Duration::from_secs(20);

const SIGINT: i32 = 2;

fn script(text: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    command
        .args(["-c", text])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null());
    command
}

/// Interrupts `shell` alone, and not the programs it runs.
fn interrupt(shell: &Child) {
    let pid = i32::try_from(shell.id()).expect("a process has a small number");
    ponsh_sys::kill(pid, SIGINT).expect("the shell has not been waited for");
}

/// Waits until `shell` has ended, and does `meanwhile` again and again.
fn end_of(shell: &mut Child, mut meanwhile: impl FnMut(&Child)) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = shell.try_wait().expect("the shell is a child") {
            return status;
        }
        if start.elapsed() > TIMEOUT {
            let _ = shell.kill();
            let _ = shell.wait();
            panic!("the script does not end");
        }
        meanwhile(shell);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_script_that_an_interrupt_ends_dies_of_the_signal() {
    let dies = "sh -c 'kill -INT $PPID; kill -INT $$'";
    for text in [
        "kill -INT $$; echo no".to_owned(),
        format!("{dies}; echo no"),
        format!("trap : EXIT; {dies}; echo no"),
        format!("x=$({dies}); echo no"),
        "x=$(sh -c 'kill -INT $PPID'); echo no".to_owned(),
        // This takes the place of the shell.
        "sh -c 'kill -INT $$'".to_owned(),
    ] {
        let output = script(&text).output().expect("ponsh starts");
        assert_eq!(output.status.signal(), Some(SIGINT), "{text}: {output:?}");
        assert!(output.stdout.is_empty(), "{text}: {output:?}");
    }
}

/// The signal may come while a program is being started, runs, or is collected.
#[test]
fn a_script_ends_or_goes_on_whenever_an_interrupt_comes() {
    let text =
        "for i in 1 2 3 4 5 6 7 8 9 10; do /bin/true; x=$(/bin/true); (/bin/true); done; echo end";
    for delay in 0..60 {
        let mut shell = script(text)
            .stdout(Stdio::piped())
            .spawn()
            .expect("ponsh starts");
        std::thread::sleep(Duration::from_micros(300 * delay));
        interrupt(&shell);
        let status = end_of(&mut shell, |_| {});
        let output = shell.wait_with_output().expect("the output can be read");
        // It may come even after the last command.
        if status.signal() != Some(SIGINT) {
            assert_eq!(status.code(), Some(0), "after {delay}");
            assert_eq!(output.stdout, b"end\n", "after {delay}");
        }
    }
}

#[test]
fn a_script_that_never_ends_can_be_interrupted() {
    for body in [
        ":",
        "/bin/true",
        "x=$(/bin/true)",
        "x=$(echo)",
        "(:)",
        ": | :",
        "read x < /dev/null",
    ] {
        let mut shell = script(&format!("while :; do {body}; done"))
            .spawn()
            .expect("ponsh starts");
        std::thread::sleep(Duration::from_millis(50));
        // One that comes while a program runs is for that alone.
        let status = end_of(&mut shell, interrupt);
        assert_eq!(status.signal(), Some(SIGINT), "{body}: {status:?}");
    }
}

/// Runs `text` at a terminal and in the directory `home`, types `keys` once it has written "ready",
/// and then runs `after`. Returns what is on the screen after "ready", with the status of the script
/// in brackets.
#[track_caller]
fn typed(home: &Path, text: &str, keys: &str, after: &str) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    command
        .args([
            "-c",
            r#"trap : INT QUIT; "$0" -c "$1"; echo "[$?]"; eval "$2"; echo over"#,
        ])
        .args([env!("CARGO_BIN_EXE_ponsh"), text, after])
        .current_dir(home)
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    let mut session = PtySession::spawn(command).expect("a pty is available and ponsh starts");
    let ready = session.wait_for(b"ready", 0, TIMEOUT);
    assert!(ready.is_ok(), "{ready:?}: {:?}", session.output());
    session
        .send(keys.as_bytes())
        .expect("the terminal is there");
    let found = session.wait_for(b"over\r\n", 0, TIMEOUT);
    let output = String::from_utf8_lossy(session.output()).into_owned();
    assert!(found.is_ok(), "{found:?}: {output:?}");
    let (_, shown) = output.split_once("ready").expect("it was waited for");
    shown.replace("\r\n", "\n")
}

/// The process in the background is in the group that the key reaches, as the script is.
#[test]
fn the_interrupt_key_leaves_alone_what_runs_in_the_background() {
    for background in [
        "sleep 30 &",
        "{ sleep 30; :; } &",
        "sleep 30 | sleep 30 &",
        "coproc sleep 30;",
    ] {
        let home = tempfile::tempdir().expect("a scratch directory");
        // As in bash, a key could still end a process that was only just made.
        let text = format!(
            "{background} echo $! > pid; until grep -q 'SigIgn.*6$' /proc/$!/status; do :; done; \
             printf ready; sleep 30; echo no"
        );
        let after = "kill -0 $(< pid) && echo left";
        let shown = typed(home.path(), &text, "\x03", after);
        assert_eq!(shown, "^C[130]\nleft\nover\n", "{background}");
    }
}

#[test]
fn the_interrupt_key_ends_a_script_unless_its_program_makes_something_else_of_it() {
    let home = tempfile::tempdir().expect("a scratch directory");
    let typed = |text: &str, keys: &str| typed(home.path(), text, keys, "");
    // A key that comes before the script waits for its program ends it at once.
    let shown = typed(
        "sh -c 'trap \"exit 3\" INT; while cat /proc/$PPID/task/*/status | grep -q \"^State:.[^S]\"; do :; done; \
         printf ready; while :; do sleep 0.05; done'; echo \"after $?\"",
        "\x03",
    );
    assert_eq!(shown, "^Cafter 3\n[0]\nover\n");
    // A loop could miss a single key while it waits for its own program, as a script may.
    let shown = typed("sh -c 'printf ready; exec sleep 30'; echo no", "\x03");
    assert_eq!(shown, "^C[130]\nover\n");
    let shown = typed("read -s -p ready x; echo no", "\x03");
    assert_eq!(shown, "[130]\nover\n");
}

/// The key may come after `read` has looked for it and before it waits. That is a matter of
/// chance, and likely only on a busy machine.
#[test]
fn the_interrupt_key_ends_a_read_that_has_changed_the_terminal() {
    let home = tempfile::tempdir().expect("a scratch directory");
    for (options, echo) in [("-s", ""), ("-n 5", "^C"), ("-d x", "^C"), ("-s -t 30", "")] {
        for _ in 0..10 {
            let text = format!("read {options} -p ready x; echo no");
            let shown = typed(home.path(), &text, "\x03", "");
            assert_eq!(shown, format!("{echo}[130]\nover\n"), "{options}");
        }
    }
}

#[test]
fn the_quit_key_ends_the_program_and_not_the_script() {
    let home = tempfile::tempdir().expect("a scratch directory");
    let typed = |text: &str, keys: &str| typed(home.path(), text, keys, "");
    // Some kinds of sh pay no heed to the key themselves, but their subshells do.
    let shown = typed(
        "ulimit -c 0; sh -c '(printf ready; exec sleep 30)'; echo \"after $?\"",
        "\x1c",
    );
    assert_eq!(shown, "^\\after 131\n[0]\nover\n");
    let shown = typed("read -s -p ready x; echo \"<$x>\"", "\x1ca\r");
    assert_eq!(shown, "<a>\n[0]\nover\n");
}

/// Only the program dies of the key, and ends after the last command of the pipeline.
#[test]
fn the_interrupt_key_ends_a_script_that_waits_for_the_start_of_a_pipeline() {
    let home = tempfile::tempdir().expect("a scratch directory");
    for text in [
        "while :; do printf ready; sleep 30 | :; done",
        "printf ready; sleep 30 | sleep 0.01; echo no",
        "printf ready; (sleep 30 | :); echo no",
        "set -o pipefail; printf ready; sleep 30 | :; echo no",
        "trap : EXIT; printf ready; sleep 30 | :; echo no",
    ] {
        let shown = typed(home.path(), text, "\x03", "");
        assert_eq!(shown, "^C[130]\nover\n", "{text}");
    }
}

/// What a substitution started in the background does not take the key, and would write to the
/// shell for longer than anybody wants to wait.
#[test]
fn the_interrupt_key_ends_a_substitution_that_left_something_running() {
    let home = tempfile::tempdir().expect("a scratch directory");
    for text in [
        "x=$(sleep 30 & printf ready >&2); echo no",
        "x=$(sleep 30 & printf ready >&2; wait); echo no",
        "x=$(sleep 30 & printf ready >&2; sleep 30); echo no",
        "x=$(sh -c 'sleep 30 & trap : INT; printf ready >&2; sleep 1'); echo no",
        "trap : EXIT; x=$(sleep 30 & printf ready >&2); echo no",
    ] {
        let shown = typed(home.path(), text, "\x03", "");
        assert_eq!(shown, "^C[130]\nover\n", "{text}");
    }
}
