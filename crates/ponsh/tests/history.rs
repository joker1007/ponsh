//! The builtins that work on the history, run as scripts with a history of their own.

use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Runs `script` with `home` as the home, which is where the history is kept.
fn shell(home: &Path, script: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TMPDIR", home)
        .current_dir(home)
        .output()
        .expect("ponsh starts")
}

/// What `script` writes to its output.
#[track_caller]
fn output(home: &Path, script: &str) -> String {
    let output = shell(home, script);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{script:?} failed: {errors}");
    String::from_utf8(output.stdout).expect("the output is text")
}

fn home() -> TempDir {
    tempfile::tempdir().expect("a scratch directory")
}

/// Three commands to work on.
const THREE: &str = "history -s echo a; history -s echo b; history -s echo c";

#[test]
fn fc_lists_commands_with_their_numbers() {
    let home = home();
    let listed = output(home.path(), &format!("{THREE}; fc -l"));
    assert_eq!(listed, "1\t echo a\n2\t echo b\n3\t echo c\n");
    assert_eq!(output(home.path(), "fc -ln -2"), "\t echo b\n\t echo c\n");
    assert_eq!(
        output(home.path(), "fc -lr 1 2"),
        "2\t echo b\n1\t echo a\n"
    );
    assert_eq!(output(home.path(), "fc -l 3 2"), "3\t echo c\n2\t echo b\n");
    assert_eq!(output(home.path(), "fc -l echo"), "3\t echo c\n");
    // A number beyond the history is its nearest end.
    assert_eq!(output(home.path(), "fc -l 7 9"), "3\t echo c\n");
    assert_eq!(output(home.path(), "fc -l -9 1"), "1\t echo a\n");
}

#[test]
fn fc_runs_a_command_again_and_has_it_remembered() {
    let home = home();
    let again = shell(
        home.path(),
        &format!("{THREE}; fc -s; fc -s b=z 'echo b'; fc -s 1"),
    );
    assert_eq!(String::from_utf8_lossy(&again.stdout), "c\nz\na\n");
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "echo c\necho z\necho a\n"
    );
    assert_eq!(
        output(home.path(), "history"),
        "    1  echo b\n    2  echo c\n    3  echo z\n    4  echo a\n"
    );
}

#[test]
fn fc_runs_what_an_editor_leaves() {
    let home = home();
    let edited = shell(
        home.path(),
        &format!("{THREE}; fc -e 'sed -i s/echo/printf/' 1 2"),
    );
    assert_eq!(String::from_utf8_lossy(&edited.stdout), "ab", "{edited:?}");
    assert_eq!(
        String::from_utf8_lossy(&edited.stderr),
        "printf a\nprintf b\n"
    );
    // The editor of `FCEDIT` is used when none is named, and one that fails runs nothing.
    let other = output(
        home.path(),
        "FCEDIT='sed -i s/c$/d/'; fc 3; fc -e false 1; echo $?",
    );
    assert_eq!(other, "d\n1\n");
    let left: Vec<_> = std::fs::read_dir(home.path())
        .expect("the home is read")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("ponsh-fc"))
        .collect();
    assert!(left.is_empty(), "scratch files are left: {left:?}");
}

#[test]
fn fc_takes_the_old_ways_to_ask_for_a_command_again() {
    let home = home();
    let again = shell(
        home.path(),
        &format!("{THREE}; fc -e - 1; fc -ls a=A A=Z 'echo a'; fc -s 99999999999999999999"),
    );
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        "a\nZ\nZ\n",
        "{again:?}"
    );
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "echo a\necho Z\necho Z\n",
        "{again:?}"
    );
}

#[test]
fn what_fc_runs_in_a_script_is_remembered_with_its_time() {
    let home = home();
    output(home.path(), &format!("{THREE}; fc -s 1"));
    // A command without a time would be the oldest of all in the next shell.
    assert_eq!(output(home.path(), "fc -ln -1"), "\t echo a\n");
}

#[test]
fn fc_fails_without_a_command_to_work_on() {
    let home = home();
    let nothing = shell(home.path(), "fc -l");
    assert_eq!(nothing.status.code(), Some(0));
    assert_eq!(shell(home.path(), "fc -s").status.code(), Some(1));
    let unknown = shell(home.path(), &format!("{THREE}; fc -s nosuch"));
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("fc: no command found"),
        "{unknown:?}"
    );
}

#[test]
fn history_forgets_the_commands_at_a_position() {
    let home = home();
    let five = "for n in 1 2 3 4 5; do history -s echo $n; done";
    let listed = |script: &str| output(home.path(), script);
    listed(five);
    assert_eq!(
        listed("history -d 2; history"),
        "    1  echo 1\n    2  echo 3\n    3  echo 4\n    4  echo 5\n"
    );
    // The next shell does not have it either.
    assert_eq!(listed("history -d -1; history | wc -l"), "3\n");
    assert_eq!(listed("history -d 1-2; history"), "    1  echo 4\n");
    listed(five);
    assert_eq!(
        listed("history -d -3--2; history"),
        "    1  echo 1\n    2  echo 2\n    3  echo 5\n"
    );
    for wrong in ["0", "9", "-9", "2-1", "x", "1-9"] {
        let refused = shell(home.path(), &format!("history -d {wrong}"));
        assert_eq!(refused.status.code(), Some(1), "{wrong}: {refused:?}");
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains("history position out of range"),
            "{wrong}: {refused:?}"
        );
    }
    assert_eq!(listed("history | wc -l"), "3\n");
}

#[test]
fn the_variables_of_bash_say_what_the_history_keeps() {
    let run = "for c in a a b a; do history -s $c; done; history";
    let listed = |script: &str| output(home().path(), &format!("{script}; {run}"));
    // Left alone, the shell keeps each command once.
    assert_eq!(listed(":"), "    1  b\n    2  a\n");
    assert_eq!(
        listed("HISTCONTROL="),
        "    1  a\n    2  a\n    3  b\n    4  a\n"
    );
    assert_eq!(
        listed("HISTCONTROL=ignoredups"),
        "    1  a\n    2  b\n    3  a\n"
    );
    assert_eq!(
        listed("HISTCONTROL=ignoreboth"),
        "    1  a\n    2  b\n    3  a\n"
    );
    assert_eq!(
        listed("HISTCONTROL=ignorespace:erasedups"),
        "    1  b\n    2  a\n"
    );
    assert_eq!(listed("HISTCONTROL=; HISTSIZE=2"), "    1  b\n    2  a\n");
    assert_eq!(
        listed("HISTCONTROL=; HISTSIZE=-1"),
        "    1  a\n    2  a\n    3  b\n    4  a\n"
    );
    assert_eq!(listed("HISTSIZE=0"), "");
    // A command that starts with a blank is kept out where a typed line would be.
    let blank = "history -s ' hidden'; history | wc -l";
    assert_eq!(output(home().path(), blank), "0\n");
    assert_eq!(
        output(home().path(), &format!("HISTCONTROL=; {blank}")),
        "1\n"
    );
    // The next shell reads the file as its own variables say.
    let home = home();
    output(home.path(), &format!("HISTCONTROL=; {run}"));
    assert_eq!(output(home.path(), "history"), "    1  b\n    2  a\n");
    assert_eq!(output(home.path(), "HISTCONTROL=; history | wc -l"), "4\n");
    assert_eq!(output(home.path(), "HISTSIZE=1; history"), "    1  a\n");
    // A limit that changes while the shell runs is followed.
    assert_eq!(
        output(home.path(), "history | wc -l; HISTSIZE=1; history"),
        "2\n    1  a\n"
    );
}

#[test]
fn history_w_writes_what_is_remembered_to_the_file() {
    let home = home();
    output(home.path(), "history -s echo a; history -s echo b");
    // Cleared and written, the history is gone for the next shell too.
    assert_eq!(
        output(
            home.path(),
            "history -c; history -s echo c; history -w; history"
        ),
        "    1  echo c\n"
    );
    assert_eq!(output(home.path(), "history"), "    1  echo c\n");
    // The file keeps no more than it is told to when it is written.
    output(home.path(), "HISTFILESIZE=1; history -s echo d; history -w");
    assert_eq!(output(home.path(), "history"), "    1  echo d\n");
}
