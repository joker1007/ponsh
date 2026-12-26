//! History expansion, by example and against bash.

use std::fmt::Write as _;
use std::process::Command;

use ponsh_history::expand::expand;

const HISTORY: &[&str] = &[
    "echo one two three",
    "ls -l /usr/local/lib/libfoo.so.1",
    "git commit -m 'a message' --amend",
    "cat a.txt | grep -v x > out.log",
    "echo sum:$((1 + 2)) $(echo a b) end",
    "make test",
];

/// References that bash's `history -p` expands the same way; see the test below.
const SHARED: &[&str] = &[
    "!!",
    "sudo !!",
    "!-2",
    "!1",
    "!2:0",
    "!git",
    "!?usr?",
    "!?grep",
    "echo !$",
    "echo !^",
    "echo !*",
    "echo !!:1",
    "echo !1:1-2",
    "echo !1:2-",
    "echo !1:-2",
    "echo !1:2*",
    "echo !1:*",
    "echo !1:$",
    "echo !3:3",
    "echo !4:1-$",
    "echo !4:2 !4:5",
    "echo !2:$:h",
    "echo !2:$:t",
    "echo !2:$:r",
    "echo !2:$:e",
    "echo !2:$:h:h",
    "echo !2:$:t:r:r",
    "!!:s/test/build/",
    "!1:s/o/0/",
    "!1:gs/o/0/",
    "!1:s/one/[&]/",
    "!1:s/one/\\&/",
    "!1:s/e/E/:&",
    "!1:s/e/E/:g&",
    "echo !1:1:q",
    "echo !1:1-2:x",
    "echo !ls:1",
    "echo !!:0 !-1:0",
    "echo no reference here",
    "echo a! b",
    "echo x != y",
    "echo 'in !! single quotes'",
    "echo \\!!",
    "echo !1:1!1:2",
    "!5",
    "echo !#",
    "echo a b !#:1",
    "echo !5:1",
    "echo !5:2",
    "echo !5:2-$",
    "echo !-2:$ !echo:1",
];

fn ours(line: &str) -> Result<String, String> {
    match expand(line, HISTORY) {
        Ok(Some(expansion)) => Ok(expansion.line),
        Ok(None) => Ok(line.to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn references_expand_as_in_bash() {
    let mut script = String::new();
    for command in HISTORY {
        let _ = writeln!(script, "history -s {}", shell_quote(command));
    }
    for line in SHARED {
        let _ = writeln!(
            script,
            "history -p {} 2>&1 || echo failed\necho ---",
            shell_quote(line)
        );
    }
    let output = Command::new("bash")
        .args(["--norc", "--noprofile", "-c", &script])
        .output()
        .expect("bash runs");
    let output = String::from_utf8_lossy(&output.stdout);
    let theirs: Vec<&str> = output.split("---\n").collect();
    assert_eq!(theirs.len(), SHARED.len() + 1, "bash printed: {output}");
    let mut differences = Vec::new();
    for (line, theirs) in SHARED.iter().zip(theirs) {
        let theirs = theirs.trim_end_matches('\n');
        let ours = ours(line).unwrap_or_else(|error| format!("error: {error}"));
        if ours != theirs {
            differences.push(format!("{line:?}: bash {theirs:?}, ponsh {ours:?}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[test]
fn a_caret_at_the_start_replaces_in_the_last_command() {
    assert_eq!(ours("^test^install"), Ok("make install".to_owned()));
    assert_eq!(
        ours("^test^install^ -j4"),
        Ok("make install -j4".to_owned())
    );
    assert!(ours("^absent^x").is_err());
}

#[test]
fn parameters_and_patterns_with_an_exclamation_mark_are_left_alone() {
    for line in [
        "kill $!; wait $!",
        "echo ${!name} ${!prefix*}",
        "ls [!a]* x[!0-9]",
    ] {
        assert_eq!(ours(line), Ok(line.to_owned()));
    }
    // A bracket that is never closed is no pattern.
    assert!(ours("echo [!nothing").is_err());
}

#[test]
fn the_print_modifier_is_reported() {
    let expansion = expand("!!:p", HISTORY)
        .expect("the reference is good")
        .expect("a change");
    assert_eq!(expansion.line, "make test");
    assert!(expansion.print_only);
}

#[test]
fn bad_references_are_errors_and_not_panics() {
    for line in [
        "!nothing",
        "!99",
        "!-99",
        "!?absent?",
        "!!:9",
        "!!:3-1",
        "!!:s/absent/x/",
        "!1:%",
    ] {
        assert!(ours(line).is_err(), "{line}");
    }
    let empty: &[&str] = &[];
    assert!(expand("!!", empty).is_err());
    assert!(expand("!$", empty).is_err());
}

proptest::proptest! {
    #[test]
    fn no_line_makes_expansion_panic(line in "[!^:$*%?a-c0-9 /.'\"\\\\&-]{0,12}") {
        let _ = expand(&line, HISTORY);
    }
}
