//! How many processes the shell makes for what it runs, counted with strace. A fast path
//! that stops being taken gives the same output as before, so only a count shows it.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Runs `script` with strace, which gets `options` too, and returns the output of the script and
/// what strace wrote. `None` if strace cannot be used here.
fn meddled(home: &Path, options: &[&str], script: &str) -> Option<(String, String)> {
    let strace = |log: &Path, program: &[&str]| {
        Command::new("strace")
            .args(["-f", "-qq", "-e", "signal=none"])
            .args(options)
            .arg("-o")
            .arg(log)
            .args(program)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .current_dir(home)
            .output()
    };
    let works = strace(Path::new("/dev/null"), &["true"]);
    if !works.is_ok_and(|output| output.status.success()) {
        eprintln!("skipped: strace cannot trace the shell here");
        return None;
    }
    let log = home.join("strace.log");
    let output = strace(&log, &[env!("CARGO_BIN_EXE_ponsh"), "-c", script]).expect("it ran before");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let written = std::fs::read_to_string(&log).expect("strace wrote its log");
    let output = String::from_utf8(output.stdout).expect("the output is text");
    Some((output, written))
}

/// What strace writes of `calls` while the shell runs `script`, which must succeed. `None` if
/// strace cannot be used here.
fn traced(home: &Path, calls: &str, script: &str) -> Option<String> {
    let (_, log) = meddled(home, &["-e", &format!("trace={calls}")], script)?;
    Some(log)
}

/// The processes `script` made, as the lines of strace for the calls that make one. The
/// thread the shell starts with is left out. `None` if strace cannot be used here.
fn processes(home: &Path, script: &str) -> Option<Vec<String>> {
    let log = traced(home, "clone,clone3,fork,vfork", script)?;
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
                  z=$(ls /nonexistent 2>&1 >/dev/null); [ \"$x $y $?\" = 'a b a 2' ] && [ -n \"$z\" ]";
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

#[test]
fn the_output_of_a_builtin_that_only_tells_is_taken_without_a_process() {
    let home = home();
    let script = "f() { :; }; n=sh; for i in 1 2; do a=$(pwd) b=$(pwd -P) c=$(command -v sh) \
                  d=$(command -V f) e=$(type -t \"$n\") g=$(type -p sh) h=$(type -a sh) \
                  j=$(type cd) k=$(command -p -v -- \"$n\") l=$(type -P sh); done; \
                  x=$(command -v nothing) || [ \"$a $e $?\" = \"$HOME file 1\" ]";
    let Some(made) = processes(home.path(), script) else {
        return;
    };
    assert!(made.is_empty(), "{made:#?}");
}

#[test]
fn a_builtin_that_may_do_more_than_tell_takes_a_subshell() {
    let home = home();
    for command in [
        "command echo x",
        "command $v x",
        "command -- echo x",
        "type \"${n:=x}\" 2>/dev/null",
        "pwd $((n = 1))",
        "command -v \"$((n = 1))\"",
    ] {
        let script = format!("v=-v; x=$({command}); [ -z \"$n\" ]");
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        assert_eq!(made.len(), 1, "{command}: {made:#?}");
    }
}

#[test]
fn a_trap_for_the_end_of_children_makes_a_builtin_take_a_subshell() {
    let home = home();
    for (command, traps, count) in [
        ("pwd", "trap : CHLD", 1),
        ("type cd", "trap : CHLD", 1),
        ("command -v cd", "trap : CHLD", 1),
        ("echo a", "trap : CHLD", 1),
        ("printf a", "trap : CHLD", 1),
        // These tell of nothing that the shell would do otherwise.
        ("echo a", "trap '' CHLD", 0),
        ("pwd", "trap : EXIT INT TERM USR1 ERR", 0),
    ] {
        let script = format!("{traps}; x=$({command}); [ -n \"$x\" ]");
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        assert_eq!(made.len(), count, "{traps}; {command}: {made:#?}");
    }
}

#[test]
fn a_function_without_redirections_writes_to_no_file() {
    let home = home();
    let script = "inner() { printf '%s' \"$1\"; }; f() { local v; v=$(inner \"$1\"); echo \"[$v]\"; \
                  inner b; [ -t 1 ] || pwd; }; for i in 1 2 3; do x=$(f a); done; \
                  [ \"$x\" = \"[a]\nb$HOME\" ]";
    let Some(log) = traced(home.path(), "memfd_create,pipe2,dup2,clone,clone3", script) else {
        return;
    };
    let calls = |name: &str| log.lines().filter(|line| line.contains(name)).count();
    let counts = ["memfd_create", "pipe2", "dup2"].map(calls);
    assert_eq!(counts, [0, 0, 0], "{log}");
}

#[test]
fn a_function_with_a_redirection_writes_to_a_file_in_memory() {
    let home = home();
    for body in [
        "echo a >&2; echo x",
        "echo x 2>/dev/null",
        "local v; read -r v <<< x; echo \"$v\"",
        "g",
    ] {
        let script = format!(
            "exec 2>/dev/null; g() {{ echo x; }} 2>&1; f() {{ {body}; }}; x=$(f); [ \"$x\" = x ]"
        );
        let Some(log) = traced(home.path(), "memfd_create,clone,clone3", &script) else {
            return;
        };
        assert_eq!(log.matches("memfd_create").count(), 1, "{body}: {log}");
    }
}

#[test]
fn a_substitution_makes_no_pipe_that_it_does_not_use() {
    let home = home();
    for (command, pipes) in [
        ("echo a; echo a", 1),
        ("{ echo a; }", 1),
        ("eval echo a", 1),
        ("/bin/echo a", 1),
        ("echo a", 0),
    ] {
        let script = format!("x=$({command}); [ -n \"$x\" ]");
        let Some(log) = traced(home.path(), "pipe2", &script) else {
            return;
        };
        assert_eq!(log.matches("pipe2").count(), pipes, "{command}: {log}");
    }
}

#[test]
fn a_function_that_looks_at_its_descriptors_by_their_names_is_called_in_a_copy_of_the_shell() {
    let home = home();
    for test in [
        "[ -p /dev/stdout ]",
        "test -p /dev/fd/1",
        "[[ -p /proc/self/fd/1 ]]",
        "[[ ! -f \"/dev/fd/$one\" ]]",
        "! [ /dev/stdout -ef /dev/null ]",
        // The same file under other names, and a name that is not all there to see.
        "[ -p //dev//stdout ]",
        "[ -p /dev/./stdout ]",
        "[ -p /dev/../dev/stdout ]",
        "[ -p /dev/shm/../stdout ]",
        "[ -p /dev/std\"out\" ]",
        "[ -p '/dev'/stdout ]",
        "[ -p /d'e'v/stdout ]",
        "[[ -p /d'e'v/stdout ]]",
        "[ -p /dev/std\\out ]",
        "[[ -p $'/dev/std\\x6fut' ]]",
        "[ -p \"/dev/$out\" ]",
        "[ -p \"/proc/$me/fd/1\" ]",
        "[[ -p /proc/self/$fd ]]",
        "[ -p /proc/self/root/dev/stdout ]",
    ] {
        let script = format!(
            "one=1 out=stdout me=self fd=fd/1; f() {{ {test} && echo pipe; }}; [ \"$(f)\" = pipe ]"
        );
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        assert_eq!(made.len(), 1, "{test}: {made:#?}");
    }
}

#[test]
fn a_function_that_looks_at_other_files_is_called_without_a_copy_of_the_shell() {
    let home = home();
    for test in [
        "[ \"$1\" = /dev/tty ] && [[ $1 == /dev/* ]]",
        "[ -e /dev/null ]",
        "[[ -c /dev/tty && -c '/dev/zero' ]]",
        "[ -d /dev ]",
        "[ -r /proc/cpuinfo ]",
        "[ -d /proc/self ]",
        "[ -e /proc/self/status ]",
        "[ /dev/null -ef /dev/./null ]",
        "[ -z \"$2\" ] || [ -e \"$2/dev/project\" ] || [ -e \"$2/stdout\" ] || true",
    ] {
        let script = format!("f() {{ {test} && echo x; }}; [ \"$(f /dev/tty /no)\" = x ]");
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        assert!(made.is_empty(), "{test}: {made:#?}");
    }
}
