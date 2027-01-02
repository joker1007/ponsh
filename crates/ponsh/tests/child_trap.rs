//! The trap for `CHLD` where bash loses children, or what runs depends on the moment at which
//! children end. What bash does in the same way each time is in `spec/bash/child-trap.test.sh`.

use std::process::Command;

/// How many seconds a script may take before it counts as one that never ends.
const LIMIT: &str = "20";

/// What `script` writes, which starts with `n` at 0 and the function `t` to count with.
#[track_caller]
fn output(script: &str) -> String {
    // The count has an end, or a shell that runs the trap within itself leaves no room for
    // others.
    let script =
        format!("n=0; t() {{ n=$((n + 1)); if [ $n -gt 300 ]; then trap - CHLD; fi; }}\n{script}");
    let output = Command::new("timeout")
        .args(["-k", "1", LIMIT, env!("CARGO_BIN_EXE_ponsh"), "-c", &script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("timeout runs");
    assert!(
        output.status.success(),
        "{:?} from {script}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_wait_loses_no_child() {
    let count = |round: u32, sleep: &str| {
        let script = format!(
            "RANDOM={round}
            trap 't; x=$(/bin/echo); /bin/sleep 0.00$((RANDOM % 9))' CHLD
            for i in 1 2 3 4 5 6 7 8; do /bin/sleep {sleep}$((RANDOM % 5)) & done
            wait; echo $n"
        );
        let count = output(&script);
        count.trim_end().parse::<u32>().expect("a number")
    };
    // They end at any moment: while the trap runs, several at once, before the wait. Where one
    // ends before the wait, the trap runs for its own children too, as in bash, so how often it
    // runs depends on how fast the machine is.
    for round in 0..20 {
        let count = count(round, "0.0");
        assert!(count >= 8, "round {round}: {count}");
    }
    // Here all end during the wait, which leaves out those of the trap.
    for round in 0..5 {
        assert_eq!(count(round, "0.3"), 8, "round {round}");
    }
}

#[test]
fn the_last_child_that_a_wait_is_for_may_end_while_the_trap_runs() {
    let ends = "while kill -0 $b 2>/dev/null; do /bin/sleep 0.01; done";
    assert_eq!(
        output(&format!(
            "trap 't; {ends}' CHLD; /bin/sleep 0.1 & b=$!; /bin/true & wait; echo $n"
        )),
        "2\n"
    );
    // It is collected there, and the wait is not to sleep until the other child ends.
    for wait in ["wait $b", "wait -n; wait -n"] {
        let script = format!(
            "trap 't; {ends}' CHLD; /bin/sleep 60 & a=$!; /bin/sleep 0.1 & b=$!; /bin/true &
            {wait}; kill $a; echo $((n >= 2))"
        );
        assert_eq!(output(&script), "1\n", "{wait}");
    }
}

#[test]
fn it_runs_for_a_pipeline_whose_last_command_waits_in_the_shell() {
    // Bash loses count now and then, where several end at once.
    for waits in ["/bin/sleep 0.3", "/bin/sleep 0.3 & wait"] {
        let script = format!(
            "shopt -s lastpipe; trap t CHLD
            (exit 3) | (exit 4) | {{ {waits}; echo $n; }}; echo ${{PIPESTATUS[*]}} $n"
        );
        assert_eq!(output(&script), "3\n3 4 0 3\n", "{waits}");
    }
}

#[test]
fn a_shell_that_outlives_an_exec_learns_how_its_children_end() {
    // The signal is ignored for the program that was to take its place, and not for the shell.
    let script = "shopt -s execfail; trap '' CHLD; cd \"$(mktemp -d)\"
        printf '#!/nowhere/at/all\\n' > lost; chmod +x lost
        exec ./lost 2>/dev/null; echo $?; /bin/false; echo $?; rm lost; rmdir \"$PWD\"";
    assert_eq!(output(script), "126\n1\n");
}

#[test]
fn a_wait_is_for_what_the_trap_starts_too() {
    // Each child that ends makes room for the next, which outlives the trap that starts it: one
    // that ends while the trap runs may count as one with others.
    let script =
        "left=5; next() { if [ $left -gt 0 ]; then left=$((left - 1)); /bin/sleep 0.2 & fi; }
        trap 't; next' CHLD; next; next; wait; echo $n $left";
    assert_eq!(output(script), "5 0\n");
}
