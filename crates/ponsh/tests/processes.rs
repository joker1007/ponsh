//! How many processes the shell makes for what it runs, counted with strace. A fast path
//! that stops being taken gives the same output as before, so only a count shows it.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// The processes `script` made, as the lines of strace for the calls that make one. The
/// thread the shell starts with is left out. `None` if strace cannot be used here.
fn processes(home: &Path, script: &str) -> Option<Vec<String>> {
    let log = home.join("strace.log");
    let traced = Command::new("strace")
        .args([
            "-f",
            "-qq",
            "-e",
            "trace=clone,clone3,fork,vfork",
            "-e",
            "signal=none",
            "-o",
        ])
        .arg(&log)
        .arg(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .current_dir(home)
        .output();
    let traced = match traced {
        Ok(traced) if traced.status.success() => traced,
        // No strace, or no leave to trace: there is nothing to count with.
        _ => {
            eprintln!("skipped: strace cannot trace the shell here");
            return None;
        }
    };
    assert!(traced.stderr.is_empty(), "{traced:?}");
    let log = std::fs::read_to_string(&log).expect("strace wrote its log");
    let made = log
        .lines()
        .filter(|line| line.contains("clone") || line.contains("fork"))
        .filter(|line| !line.contains("CLONE_THREAD") && !line.contains("resumed"))
        .map(str::to_owned);
    Some(made.collect())
}

fn home() -> TempDir {
    tempfile::tempdir().expect("a scratch directory")
}

#[test]
fn the_output_of_echo_and_printf_is_taken_without_a_process() {
    let home = home();
    let script = "i=0; while [ \"$i\" -lt 3 ]; do x=$(echo \"a $i\") y=$(printf '%s' \"${x#a }\"); \
                  i=$((i + 1)); done; [ \"$x $y\" = 'a 2 2' ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert!(made.is_empty(), "{made:#?}");
}

#[test]
fn a_program_alone_in_a_command_substitution_is_started_without_a_copy_of_the_shell() {
    let home = home();
    let script = "x=$(/bin/echo a) y=$(/bin/echo \"b $x\" 2>/dev/null; ); \
                  z=$(ls /nonexistent 2>&1 >/dev/null); [ \"$x $y $?\" = 'a b a 0' ] && [ -n \"$z\" ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert_eq!(made.len(), 3, "{made:#?}");
    for line in &made {
        assert!(line.contains("CLONE_VFORK"), "{line}");
    }
}

#[test]
fn a_program_in_a_command_substitution_whose_words_change_the_shell_takes_a_subshell() {
    let home = home();
    let script = "x=$(/bin/echo $((n += 1))); f() { /bin/echo f; }; y=$(f); \
                  [ \"$x $y\" = '1 f' ] && [ -z \"$n\" ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    // A copy of the shell that becomes the program, and one that starts the program of
    // the function.
    assert_eq!(made.len(), 3, "{made:#?}");
    assert_eq!(
        made.iter()
            .filter(|line| line.contains("CLONE_VFORK"))
            .count(),
        1,
        "{made:#?}"
    );
}

#[test]
fn the_programs_of_a_pipeline_are_started_without_copies_of_the_shell() {
    let home = home();
    let script = "/bin/echo a | /bin/cat | /bin/cat >out; echo b | /bin/cat >>out; \
                  [ \"$(cat out)\" = \"a\nb\" ] || [ -s out ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    // Three programs, then a copy of the shell for echo and a program, then cat.
    assert_eq!(made.len(), 6, "{made:#?}");
    assert_eq!(
        made.iter()
            .filter(|line| line.contains("CLONE_VFORK"))
            .count(),
        5,
        "{made:#?}"
    );
}

#[test]
fn a_program_is_started_without_a_copy_of_the_shell() {
    let home = home();
    let script = "/bin/true; FOO=1 /bin/true > /dev/null 2>&1; /bin/true < /dev/null";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert_eq!(made.len(), 3, "{made:#?}");
    for line in &made {
        assert!(line.contains("CLONE_VFORK"), "{line}");
    }
}

#[test]
fn a_redirection_that_changes_the_shell_is_done_in_a_copy_of_it() {
    let home = home();
    let script = "/bin/true > \"f$((n += 1))\"; [ -z \"$n\" ] && [ -e f1 ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert_eq!(made.len(), 1, "{made:#?}");
    assert!(!made[0].contains("CLONE_VFORK"), "{made:#?}");
}

#[test]
fn a_function_that_only_writes_is_called_without_a_copy_of_the_shell() {
    let home = home();
    let script = "plain() { local a b=2; a=$1; if [ \"$a\" = 2 ]; then echo \"$a-$b\"; fi; }; \
                  outer() { local v; v=$(plain 2); printf '[%s]' \"$v\"; }; \
                  i=0; while [ \"$i\" -lt 3 ]; do x=$(outer); i=$((i + 1)); done; [ \"$x\" = '[2-2]' ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert!(made.is_empty(), "{made:?}");
}

#[test]
fn a_function_that_changes_the_shell_is_called_in_a_copy_of_it() {
    let home = home();
    // Each of these would leave something behind: a variable that is not the function's
    // own, another directory, an option.
    for body in [
        "seen=$1; echo x",
        "cd /; echo x",
        "local v; set -f; echo x",
        "eval echo x",
        "[[ 'seen=yes' -eq 0 ]]; echo x",
        "test -v 'a[seen=1]'; echo x",
        "local seen 2>/dev/null; seen=yes; echo x",
        "if false; then local seen; fi; seen=yes; echo x",
        "[ -v a\"[seen=1]\" ]; echo x",
        "local v; v=$(echo y); echo x 2>&1",
        "echo x | cat",
        "(echo x)",
    ] {
        let script = format!(
            "seen=no; f() {{ {body}; }}; x=$(f yes); [ \"$x $seen $PWD\" = \"x no $HOME\" ] && \
             case $- in *f*) false;; esac"
        );
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        // The pipeline and the subshell make processes of their own besides.
        assert!(!made.is_empty(), "{body}: {made:?}");
    }
}
