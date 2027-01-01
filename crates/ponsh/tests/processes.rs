//! How many processes the shell makes for what it runs, and how many calls it takes to read a
//! line, counted with strace. A fast path that stops being taken gives the same output as before,
//! so only a count shows it.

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
fn a_line_of_a_pipe_is_read_with_a_few_calls_however_long_it_is() {
    let home = home();
    let script = "x=; while [ ${#x} -lt 1000 ]; do x=${x}xxxxxxxxxx; done; \
                  while [ ${#n} -lt 100 ]; do echo \"$x\"; n=${n}n; done | \
                  { while read -r y; do [ \"$x\" = \"$y\" ] && n=${n}n; done; [ ${#n} = 100 ]; } && \
                  read -rd '' y < <(echo \"$x\"; echo \"$x\"); [ ${#y} = 2001 ]";
    let Some(log) = traced(home.path(), "read,preadv2", script) else {
        return;
    };
    // The looks into the pipe are among them, and the bytes that are read before the first. Read one
    // at a time, there would be more than 100000.
    let reads = log.lines().count();
    assert!(reads < 2000, "{reads} calls for 102 lines");
}

#[test]
fn a_script_from_the_standard_input_is_read_with_few_calls() {
    let home = home();
    let lines = "n=0; while [ $((n += 1)) -le 1000 ]; do echo \": a line of a script, $n\"; done";
    let calls = "read,preadv2,tee,lseek,fstat,fcntl";
    // The position of a file is put right only for what may see it.
    let script = format!("{lines} >script; /proc/$$/exe <script");
    let Some(log) = traced(home.path(), calls, &script) else {
        return;
    };
    let count = log.lines().count();
    assert!(count < 300, "{count} calls for 1000 lines of a file");
    // Read one at a time, the bytes would take about 28000.
    let script = format!("{{ {lines}; }} | /proc/$$/exe");
    let Some(log) = traced(home.path(), calls, &script) else {
        return;
    };
    let count = log.lines().count();
    assert!(count < 7000, "{count} calls for 1000 lines of a pipe");
}

/// The time between a look into a pipe and the read is made long, so that others come first.
const SLOW_LOOKS: &[&str] = &["-e", "trace=tee", "-e", "inject=tee:delay_exit=3000"];

#[test]
fn processes_that_share_a_pipe_lose_no_line_of_it() {
    let home = home();
    // Each is a shell of its own, which cannot know of the others.
    let worker = "n=0; while read -r x; do n=$((n + 1)); done; echo $n >>out";
    std::fs::write(home.path().join("worker"), worker).expect("the directory is writable");
    let script = "{ n=0; while [ $((n += 1)) -le 1000 ]; do echo job; echo 'a longer job name'; \
                  done; } | { for w in 1 2 3 4; do /proc/$$/exe worker & done; wait; }; \
                  t=0; while read -r n; do t=$((t + n)); done <out; echo $t";
    let Some((output, log)) = meddled(home.path(), SLOW_LOOKS, script) else {
        return;
    };
    assert!(log.contains("tee("), "nothing was looked into");
    assert_eq!(output, "2000\n");
}

/// Feeds the shell a pipe of which a program takes a line that the shell has seen, so that the
/// shell gets several short ones in its place. `body` reads them. Whoever is first, and wherever
/// that cuts the lines, each byte is there once. The program is in a process
/// substitution, of which the shell does not expect that.
fn raced(home: &Path, body: &str) {
    let script = format!(
        r#"{{ printf '%0600d\n' 0; echo 'the second line is the long one'
        n=10; while [ $((n += 1)) -le 99 ]; do echo "l $n"; done; }} >in
        bytes() {{ od -An -v -tx1 -w1 | sort; }}
        cat in | {{
            exec 5< <(while ! [ -e go ]; do sleep 0.01; done; sleep 0.1; head -c 32 >taken)
            for once in 1; do
                read -r a; echo "$a"; : >go
                {body}
            done
            mapfile a; printf '%s' "${{a[@]}}"
            read -r a <&5
        }} >seen
        cat seen taken | bytes >all; bytes <in | cmp - all && echo same"#
    );
    let slow = ["-e", "trace=tee", "-e", "inject=tee:delay_exit=400000"];
    let Some((output, log)) = meddled(home, &slow, &script) else {
        return;
    };
    assert_eq!(output, "same\n", "{log}");
    assert!(log.contains("tee("), "nothing was looked into");
}

#[test]
fn what_was_read_after_a_line_is_for_the_next_reader_and_not_for_copies_of_the_shell() {
    let home = home();
    raced(
        home.path(),
        r#"read -rn 40 a; echo "$a"
        read -t 0 && ready=y
        (read -r a; echo "$a")
        read -rd 2 a; printf '%s2' "$a"; read -r a; echo "$a"
        mapfile -n 2 a; printf '%s' "${a[@]}"
        read -rN 3 a; printf '%s' "$a""#,
    );
}

#[test]
fn a_function_that_reads_for_a_substitution_gets_what_was_read_after_a_line() {
    let home = home();
    // It runs in the shell itself, and what it leaves is for the shell and for the next.
    raced(
        home.path(),
        r#"take() { local l; read -r l; echo "$l"; }
        for i in 1 2 3 4; do a=$(take); b=$(take); read -r c; printf '%s\n' "$a" "$b" "$c"; done >some
        cat some; grep '^l [0-9][0-9]$' some | sort -c || echo 'out of order'"#,
    );
}

#[test]
fn a_pipe_that_is_open_for_writing_too_is_not_looked_into() {
    let home = home();
    let script = "mkfifo f; exec 9<>f; \
                  for i in 1 2 3 4; do printf '%0300d\\n' $i >&9; read -ru 9 x; done; echo ${#x}";
    let Some((output, log)) = meddled(home.path(), &["-e", "trace=tee"], script) else {
        return;
    };
    assert_eq!(output, "300\n");
    assert!(!log.contains("tee("), "{log}");
}

#[test]
fn the_pipe_that_the_shell_looks_through_is_not_open_for_a_script() {
    let home = home();
    let script = "for i in 1 2 3 4; do printf '%0600d\\n' $i; done | while read -r x; do \
                  for fd in 50 51; do [ -e /proc/self/fd/$fd ] && n=$((n + 1)); \
                  read -t 0 -u $fd || read -ru $fd y || mapfile -u $fd || echo \"$n closed\"; done; \
                  done 2>/dev/null | tail -n 1";
    let Some((output, _)) = meddled(home.path(), &["-e", "trace=tee"], script) else {
        return;
    };
    // Both are there each time, and none of the three takes them.
    assert_eq!(output, "8 closed\n");
}

#[test]
fn a_pipe_that_others_may_read_at_the_same_time_is_not_looked_into() {
    let home = home();
    let input = "for i in 1 2 3 4 5 6 7 8; do printf '%0300d\\n' $i; done";
    // It is over before the end of the input or after it, whoever is first.
    let read = "for i in 1 2 3; do read -r x || :; done";
    let shared = [
        format!("{input} | {{ {{ {read}; }} & {read}; wait; cat; }}"),
        format!("{input} | {{ while read -r x; do :; done & wait; }}"),
        format!("{input} | {{ exec 3<&0 </dev/null; ({read} <&3) & {read} <&3; wait; }}"),
        format!(
            "{input} | {{ exec {{n}}<&0; coproc {{ {read} <&\"$n\"; }}; {read} <&\"$n\"; wait; }}"
        ),
        format!("{input} | {{ sleep 0 & {read}; {read}; wait; }}"),
        format!("exec 30< <({input}); {{ {read}; }} <&30 & wait"),
        format!(": & exec 30< <({input}); {{ {read}; }} <&30 & wait"),
        format!(": & f() {{ {{ {read}; }} <$1 & wait; }}; f <({input})"),
        format!("/proc/$$/exe -c '{{ {{ {read}; }} <&30; }} & wait' 30< <({input})"),
        // The commands of a pipeline run at the same time.
        format!("exec 4< <({input}); {{ {read}; }} <&4 | {{ {read}; }} <&4 | {{ {read}; }} <&4"),
        format!("shopt -s lastpipe; exec 4< <({input}); {{ {read}; }} <&4 | {{ {read}; }} <&4"),
        // A pipe with a name is for others to open.
        format!("mkfifo p; {{ {input}; }} >p & while read -r x; do :; done <p; rm p"),
        format!("mkfifo p; {{ {input}; }} >p & {{ {read}; {read}; cat; }} <p & wait; rm p"),
    ];
    for script in shared {
        let Some((_, log)) = meddled(home.path(), &["-e", "trace=tee"], &script) else {
            return;
        };
        assert!(!log.contains("tee("), "{script}: {log}");
    }
    // Nobody else has these at that time.
    let own = [
        format!("{{ {input} | {{ {read}; }}; }} & wait"),
        format!("{input} | while read -r x; do :; done & wait"),
        format!("{{ {read} < <({input}); while read -r x; do :; done < <({input}); }} & wait"),
        format!("sleep 0 & {input} | while read -r x; do :; done; wait"),
        format!("coproc {{ {input}; }}; while read -r x; do :; done <&\"${{COPROC[0]}}\""),
        format!("{input} | while read -r x; do :; done"),
        // The shell waits for a pipeline, a subshell and a substitution.
        format!("{input} | {{ while read -r x; do :; done | cat; }}"),
        format!("shopt -s lastpipe; {input} | while read -r x; do :; done"),
        format!("exec 4< <({input}); : <&4 | :; while read -r x; do :; done <&4"),
        format!(
            "{input} | {{ (read -r x); y=$(read -r x; cat </dev/null); while read -r x; do :; done; }}"
        ),
        format!("exec 4< <({input}); while read -r x; do :; done </dev/fd/4"),
        format!("exec 4< <({input}); while read -r x; do :; done </proc/self/fd/4"),
    ];
    for script in own {
        let Some((_, log)) = meddled(home.path(), &["-e", "trace=tee"], &script) else {
            return;
        };
        assert!(log.contains("tee("), "{script}");
    }
}

#[test]
fn commands_in_the_background_that_read_a_line_each_leave_the_others() {
    let home = home();
    let script = "mkfifo go; for i in 1 2 3 4 5 6 7 8 9 10; do \
                  for i in 1 2 3 4 5; do echo ok; printf '%0300d\\n' 0; done; done >in; \
                  cat in | { for w in 1 2 3 4 5 6 7 8 9 10; do \
                  { : <go; for i in 1 2 3 4 5; do read -r x; done; } & done; \
                  sleep 0.1; : >go; wait; wc -l; }";
    let Some((output, _)) = meddled(home.path(), SLOW_LOOKS, script) else {
        return;
    };
    assert_eq!(output.trim(), "50");
}

#[test]
fn a_pipe_is_looked_into_after_the_first_512_bytes() {
    let home = home();
    // Lines of 64 bytes, of which the first eight are what is read one byte at a time.
    let input = "while [ ${#n} -lt 40 ]; do n=${n}n; printf '%063d\\n' 0; done";
    let few = "for i in 1 2 3 4 5 6 7 8; do read -r x; done";
    let scripts = [
        (false, format!("{input} | {{ {few}; }}")),
        (
            true,
            format!("{input} | {{ {few}; read -r x; }}").replace("7 8", "7 8 9"),
        ),
        // A `read` outside of loops starts anew, also in a function that runs in the shell.
        (
            false,
            format!("{input} | {{ {}}}", "read -r x; ".repeat(20)),
        ),
        (
            false,
            format!(
                "f() {{ local l; read -r l; echo; }}; {input} | {{ {}}}",
                "x=$(f); ".repeat(20)
            ),
        ),
        (true, format!("{input} | {{ read -rd '' x; :; }}")),
        (
            false,
            format!("{input} | {{ mapfile -n 8 x; mapfile -n 8 x; }}"),
        ),
        (true, format!("{input} | {{ mapfile -n 9 x; }}")),
        // Each pipe counts for itself, and also a loop within another one goes on counting.
        (
            false,
            format!(
                "{few_of} < <({input}) 3< <({input})",
                few_of = "for i in 1 2 3 4 5 6 7 8; do \
                     read -r x; read -ru 3 x; done"
            ),
        ),
        (
            true,
            format!("{input} | for j in 1 2 3; do for i in 1 2 3; do read -r x; done; done"),
        ),
        (false, format!("{input} | {{ {few}; {few}; }}")),
        (
            false,
            format!("for j in 1 2 3; do {few} < <({input}); done"),
        ),
        (
            true,
            format!(
                "{input} | {{ select x in a; do [ $REPLY = 1 ] && break; done 2>/dev/null; :; }}"
            ),
        ),
    ];
    for (looks, script) in scripts {
        let Some((_, log)) = meddled(home.path(), &["-e", "trace=tee"], &script) else {
            return;
        };
        assert_eq!(log.contains("tee("), looks, "{script}");
    }
}

#[test]
fn shells_that_were_started_apart_and_read_a_few_lines_leave_the_others() {
    let home = home();
    let worker = ": <go; for i in 1 2 3 4 5 6; do read -r x; done";
    std::fs::write(home.path().join("worker"), worker).expect("the directory is writable");
    let script = "mkfifo go; n=; while [ ${#n} -lt 100 ]; do n=${n}n; echo ok; \
                  echo 'failed with a message'; done >in; \
                  cat in | { for w in 1 2 3 4 5 6 7 8 9 10; do /proc/$$/exe worker & done; \
                  sleep 0.2; : >go; wait; wc -l; }";
    let Some((output, _)) = meddled(home.path(), SLOW_LOOKS, script) else {
        return;
    };
    assert_eq!(output.trim(), "140");
}

#[test]
fn a_system_that_refuses_looks_into_pipes_is_asked_once() {
    let home = home();
    let script = "for i in 1 2 3 4 5; do printf '%0300d\\n' $i; done | \
                  while read -r x; do echo ${#x}; done | tail -n 1";
    for error in ["EINVAL", "ENOSYS", "EPERM"] {
        let refuse = format!("inject=tee:error={error}");
        let options = ["-e", "trace=tee", "-e", &refuse];
        let Some((output, log)) = meddled(home.path(), &options, script) else {
            return;
        };
        assert_eq!(output, "300\n");
        assert_eq!(log.matches("tee(").count(), 1, "{log}");
    }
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
        assert!(line.contains("CLONE_VM"), "{line}");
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
        made.iter().filter(|line| line.contains("CLONE_VM")).count(),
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
        made.iter().filter(|line| line.contains("CLONE_VM")).count(),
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
        assert!(line.contains("CLONE_VM"), "{line}");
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
    assert!(!made[0].contains("CLONE_VM"), "{made:#?}");
}

#[test]
fn a_subshell_that_has_a_process_already_makes_no_other() {
    let home = home();
    for (script, count) in [
        ("(x=1; :) & wait", 1),
        ("(x=1; :) > file & wait", 1),
        ("(x=1; :) | (read y; :)", 2),
        ("(x=1; :) & (x=1; :); wait", 2),
    ] {
        let Some(made) = processes(home.path(), script) else {
            return;
        };
        assert_eq!(made.len(), count, "{script}: {made:?}");
    }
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

#[test]
fn a_substitution_is_run_without_a_copy_of_the_shell_where_there_are_aliases() {
    let home = home();
    for (test, expected) in [
        ("f() { echo hi; }; [ \"$(f)\" = hi ]", 0),
        ("[ \"$(printf hi)\" = hi ]", 0),
        ("[ \"$(e hi)\" = hi ]", 0),
        ("[ \"$(true; e hi)\" = hi ]", 1),
    ] {
        let script = format!("shopt -s expand_aliases; alias e=echo\n{test} && : >done");
        let Some(made) = processes(home.path(), &script) else {
            return;
        };
        assert_eq!(made.len(), expected, "{test}: {made:#?}");
        std::fs::remove_file(home.path().join("done")).expect("the output was right");
    }
}
