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
