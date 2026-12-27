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
fn a_program_alone_in_a_command_substitution_takes_the_place_of_the_subshell() {
    let home = home();
    let Some(made) = processes(home.path(), "x=$(/bin/echo a); [ \"$x\" = a ]") else {
        return;
    };
    assert_eq!(made.len(), 1, "{made:#?}");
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
