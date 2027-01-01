//! Scripts that come from the standard input, where their commands read from too.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(10);

/// A shell with nothing of the one that runs the test.
fn shell(home: &TempDir) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .current_dir(home.path());
    command
}

fn home() -> TempDir {
    tempfile::tempdir().expect("a scratch directory")
}

/// What `script` writes when it is a file at the standard input, and what is left of it then.
fn from_file(script: &str) -> (String, String) {
    use std::io::Read as _;

    let home = home();
    std::fs::write(home.path().join("other"), "one\ntwo\n").expect("the directory is writable");
    let path = home.path().join("script");
    std::fs::write(&path, script).expect("the directory is writable");
    let mut file = File::open(&path).expect("it was just written");
    let input = file.try_clone().expect("a descriptor is free");
    let output = shell(&home).stdin(input).output().expect("ponsh starts");
    let mut left = String::new();
    file.read_to_string(&mut left).expect("the script is text");
    let output = String::from_utf8(output.stdout).expect("the output is text");
    (output, left)
}

#[test]
fn whoever_reads_finds_the_file_where_the_script_is() {
    // What bash makes of them when they come from a pipe.
    for (script, expected) in [
        ("mapfile -tn 1 a\nx\necho $a\n", "x\n"),
        ("mapfile -t a\nx\ny\n", ""),
        ("mapfile -t a; echo ${a[1]}\nx\ny\n", "y\n"),
        ("eval 'read x'\nhey\necho $x\n", "hey\n"),
        ("exec {v}<&0; read x <&$v\nhey\necho $x\n", "hey\n"),
        ("exec 3<&0; mapfile -tu 3 a\nhey\nyou\n", ""),
        ("trap 'read x; echo $x' EXIT; exit\nhey\n", "hey\n"),
        (
            "exec 4<&0 <other; read x; exec <&4 4<&-\necho $x\n",
            "one\n",
        ),
        ("exec 4<&0-; exec <&4\necho on\n", "on\n"),
        ("v=0; exec 4<&0 {v}<&-; exec <&4\necho on\n", "on\n"),
        ("read x <other; echo $x\necho on\n", "one\non\n"),
        (
            "{ read x; } <<<here; echo $x; read x\nhey\necho $x\n",
            "here\nhey\n",
        ),
        ("x=$(read y; echo $y)\nhey\necho $x\n", "hey\n"),
        ("shopt -s lastpipe; echo p | read x\necho $x\n", "p\n"),
        ("sh -c 'read x; echo $x'\nhey\necho on\n", "hey\non\n"),
        ("cat <&0 & wait\necho on\n", "echo on\n"),
        ("exec cat\necho on\n", "echo on\n"),
        ("read x <&0 | cat\nhey\necho on\n", "on\n"),
    ] {
        assert_eq!(from_file(script).0, expected, "{script:?}");
    }
}

#[test]
fn what_a_script_does_not_reach_is_left_in_the_file() {
    for (script, expected) in [
        ("x=1\nexit\nrest\n", "rest\n"),
        ("x=1\n${y?no}\nrest\n", "rest\n"),
        ("x=1\nset -e; false\nrest\n", "rest\n"),
        ("x=1\nfi\nrest\n", "rest\n"),
        ("x=1\nexec </dev/null\nrest\n", "rest\n"),
        ("x=1\nexec true\nrest\n", "rest\n"),
        ("x=1\nexec <&-\nrest\n", "rest\n"),
        ("trap 'x=1' EXIT\nexit\nrest\n", "rest\n"),
        ("x=1\n", ""),
    ] {
        assert_eq!(from_file(script).1, expected, "{script:?}");
    }
}

/// Starts `shell` with a pipe to write a script to, and returns also the lines that it writes.
fn started(
    home: &TempDir,
) -> (
    std::process::Child,
    std::process::ChildStdin,
    impl FnMut() -> String,
) {
    let mut child = shell(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("ponsh starts");
    let input = child.stdin.take().expect("it is a pipe");
    let mut output = BufReader::new(child.stdout.take().expect("it is a pipe"));
    let next = move || {
        let mut line = String::new();
        output.read_line(&mut line).expect("the output is text");
        line
    };
    (child, input, next)
}

#[test]
fn a_line_runs_as_soon_as_it_is_there() {
    let home = home();
    let (mut child, mut input, mut next) = started(&home);
    // Each output is waited for before the next line is written.
    for (written, expected) in [
        ("echo one\n", "one\n"),
        ("# comment\n\necho two\n", "two\n"),
        ("if true\nthen echo three; fi\n", "three\n"),
        ("echo four; cat <<E\nfive\nE\n", "four\n"),
        ("", "five\n"),
        ("read x; echo \"$x\"\nsix\n", "six\n"),
        ("f() {\necho seven\n}; f\n", "seven\n"),
        ("echo 'eight\nnine'\n", "eight\n"),
        ("", "nine\n"),
        ("echo ten", ""),
    ] {
        input
            .write_all(written.as_bytes())
            .expect("the shell reads");
        if !expected.is_empty() {
            assert_eq!(next(), expected, "{written:?}");
        }
    }
    drop(input);
    assert_eq!(next(), "ten\n");
    assert!(child.wait().expect("it was started").success());
}

#[test]
fn a_signal_is_seen_while_the_next_line_is_waited_for() {
    let home = home();
    let (mut child, mut input, mut next) = started(&home);
    let signal = |name: &str| {
        let pid = child.id().to_string();
        let sent = Command::new("kill").args(["-s", name, &pid]).status();
        assert!(sent.is_ok_and(|status| status.success()));
    };
    input
        .write_all(b"trap 'echo trapped' USR1; trap 'echo bye' EXIT; echo ready\n")
        .expect("the shell reads");
    assert_eq!(next(), "ready\n");
    // One that comes just before the shell waits is seen with the next.
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(50));
        signal("USR1");
    }
    assert_eq!(next(), "trapped\n");
    // The command is not whole yet, and is given up all the same.
    input.write_all(b"if true\n").expect("the shell reads");
    signal("TERM");
    loop {
        match next().as_str() {
            "trapped\n" => {}
            line => break assert_eq!(line, "bye\n"),
        }
    }
    let start = Instant::now();
    while child.try_wait().expect("it was started").is_none() {
        assert!(start.elapsed() < TIMEOUT, "the shell goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_input_that_does_not_wait_is_made_to() {
    let home = home();
    let (input_end, mut input) = UnixStream::pair().expect("sockets can be made");
    input_end.set_nonblocking(true).expect("it is a socket");
    let mut child = shell(&home)
        .stdin(std::os::fd::OwnedFd::from(input_end))
        .stdout(Stdio::piped())
        .spawn()
        .expect("ponsh starts");
    let mut output = BufReader::new(child.stdout.take().expect("it is a pipe")).lines();
    let mut next = || output.next().expect("there is a line").expect("it is text");
    // Each output is waited for, so that the pipe is empty when the next is read.
    input.write_all(b"echo a\n").expect("the shell reads");
    assert_eq!(next(), "a");
    input
        .write_all(b"echo b; cat; echo \"c $?\"\n")
        .expect("the shell reads");
    assert_eq!(next(), "b");
    std::thread::sleep(Duration::from_millis(50));
    input.write_all(b"late\n").expect("cat reads");
    assert_eq!(next(), "late");
    drop(input);
    assert_eq!(next(), "c 0");
    assert!(child.wait().expect("it was started").success());
}
