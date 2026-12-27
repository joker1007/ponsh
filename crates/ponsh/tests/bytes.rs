//! Scripts that are not UTF-8, from each of the places the shell reads commands from.

use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::process::{Command, Stdio};

use tempfile::TempDir;

/// A script with a byte that is not text in a word, in a comment and in a here-document.
const SCRIPT: &[u8] = b"x=\xe9 # \xff\necho \"$x\" \xff\ncat <<E\xfe\nin \xfd\nE\xfe\n";
const WRITTEN: &[u8] = b"\xe9 \xff\nin \xfd\n";

fn ponsh() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ponsh"))
}

#[test]
fn a_script_file_that_is_not_text_runs_as_it_is_written() {
    let home = TempDir::new().expect("a temporary directory");
    let script = home.path().join("script");
    std::fs::write(&script, SCRIPT).expect("the script is written");
    let output = ponsh().arg(&script).output().expect("ponsh runs");
    assert_eq!(output.stdout, WRITTEN, "{output:?}");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn the_argument_of_c_that_is_not_text_runs_as_it_is_written() {
    let source = std::ffi::OsStr::from_bytes(SCRIPT);
    let output = ponsh().arg("-c").arg(source).output().expect("ponsh runs");
    assert_eq!(output.stdout, WRITTEN, "{output:?}");
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn commands_from_standard_input_that_are_not_text_run_as_they_are_written() {
    let mut child = ponsh()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("ponsh starts");
    let mut input = child.stdin.take().expect("the input is a pipe");
    input.write_all(SCRIPT).expect("the script is written");
    drop(input);
    let output = child.wait_with_output().expect("ponsh ends");
    assert_eq!(output.stdout, WRITTEN, "{output:?}");
    assert!(output.status.success(), "{output:?}");
}
