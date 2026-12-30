//! The numbers of descriptors are the script's to use, also those the shell would keep
//! its own at.

use std::process::Command;

/// What `script` writes to its standard output, run in a directory of its own.
fn output(script: &str) -> String {
    let home = tempfile::tempdir().expect("a scratch directory");
    let ran = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .current_dir(home.path())
        .output()
        .expect("the shell runs");
    assert!(ran.stderr.is_empty(), "{ran:?}");
    String::from_utf8(ran.stdout).expect("text")
}

#[test]
fn a_script_opens_the_number_at_which_the_shell_kept_a_descriptor() {
    // Within the group the shell keeps what 2 was at 10, where the script then opens a file.
    let script = "{ exec 10>out; echo in >&10; echo lost >&2; } 2>/dev/null
        echo after >&10; echo shown >&2
        cat out";
    let ran = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir(tempfile::tempdir().expect("a scratch directory").path())
        .output()
        .expect("the shell runs");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "in\nafter\n");
    assert_eq!(String::from_utf8_lossy(&ran.stderr), "shown\n");
}

#[test]
fn every_redirection_of_a_command_is_undone_though_the_script_took_the_numbers() {
    let script = "{ echo inner >&14; } 14>&1 13>/dev/null 12>/dev/null 11>/dev/null 10>/dev/null
        f() { exec 11>&1 12>&1; echo f >&11; }
        f 3>/dev/null 4>/dev/null
        echo kept >&12";
    assert_eq!(output(script), "inner\nf\nkept\n");
}

#[test]
fn a_descriptor_of_the_shell_is_not_one_that_a_script_can_copy() {
    let script = "{ echo copied >&10; } 2>/dev/null 9>/dev/null || echo closed";
    assert_eq!(output(script), "closed\n");
}

#[test]
fn a_file_that_cannot_be_read_to_its_end_is_an_error() {
    // Other shells lose the lines without a word.
    for command in ["mapfile x </", "mapfile -n 1 x </", "x=$(</)"] {
        let script = format!("exec 2>message; {command}; echo $?; [ -s message ] && echo told");
        assert_eq!(output(&script), "1\ntold\n", "{command}");
    }
}

#[test]
fn a_descriptor_whose_number_no_variable_takes_is_closed() {
    for redirect in ["{r}>out", "{r}<&0", "{a[z]}>out"] {
        let script = format!(
            "exec 2>/dev/null; readonly r=1; z=1/0; before=(/proc/$$/fd/*)
            eval 'exec {redirect}'
            eval 'true {redirect}'
            after=(/proc/$$/fd/*); echo \"${{before[*]##*/}}\"; echo \"${{after[*]##*/}}\""
        );
        let output = output(&script);
        let (before, after) = output.trim_end().split_once('\n').expect("two lines");
        assert_eq!(before, after, "{redirect}");
    }
}

/// What the shell has open after `command` ran with only `limit` descriptors, and what it
/// had open before.
fn left_open(limit: u32, command: &str) -> (String, String) {
    let script = format!(
        "exec 2>/dev/null; before=(/proc/$$/fd/*); ulimit -Sn {limit}; {command}; ulimit -Sn 64
        after=(/proc/$$/fd/*); echo \"${{before[*]##*/}}\"; echo \"${{after[*]##*/}}\""
    );
    let output = output(&script);
    let (before, after) = output.trim_end().split_once('\n').expect("two lines");
    (before.to_owned(), after.to_owned())
}

#[test]
fn a_redirection_that_cannot_be_undone_later_leaves_nothing_open() {
    // There is a number for the file, but none for the copy of what it takes the place of.
    for command in [
        "echo a >out",
        "echo a >out >out",
        "echo a &>out",
        "read -r x <<<a",
        "true 99999999999>out",
    ] {
        let (before, after) = left_open(10, command);
        assert_eq!(before, after, "{command}");
    }
}

#[test]
fn a_pipeline_whose_end_the_shell_cannot_run_leaves_the_input_alone() {
    let script = "shopt -s lastpipe; exec </dev/null 2>/dev/null; ulimit -Sn 10
        echo a | read -r x; status=$?; ulimit -Sn 64
        [ /proc/$$/fd/0 -ef /dev/null ] && echo \"kept $status\"";
    assert_eq!(output(script), "kept 1\n");
}
