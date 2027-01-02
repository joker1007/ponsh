//! What the text of a subscript may do that a builtin is given.

use std::path::PathBuf;

use ponsh_interp::Shell;

/// Unlike in bash, `unset` runs no commands for an indexed array, not even those that the value
/// of a variable brings in. It fails, and no element goes.
#[test]
fn the_subscript_that_unset_gets_runs_no_commands() {
    let subscripts = [
        "$(echo 1)",
        "`echo 1`",
        "\"$(echo 1)\"",
        "$((1 + $(echo 0)))",
        "${none:-$(echo 1)}",
        "${none:-\"${none-`echo 1`}\"}",
        "${a[$(echo 0)]}",
        "${text:$(echo 0):1}",
        "${text/x/$(echo 1)}",
        "${prompt@P}",
        "${!name}",
        "$prompt",
        "$element",
        "<(echo 1)",
    ];
    for subscript in subscripts {
        let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
        let setup =
            "a=(1 1 1) text=1 prompt='$(echo 1)' name='a[$(echo 0)]' element='a[$(echo 0)]'";
        assert_eq!(shell.run(setup.as_bytes()), 0);
        let unset = format!("unset 'a[{subscript}]'");
        assert_eq!(shell.run(unset.as_bytes()), 1, "{unset}");
        assert_eq!(shell.run(b"[[ ${#a[@]} == 3 ]]"), 0, "{unset}");
    }
}

/// What makes `r` a reference that reads an element, with the command `cmd` in its subscript.
const REFERENCES: [&str; 12] = [
    "declare -n r='b[$(cmd)]'",
    "declare -n r='b[`cmd`]'",
    "declare -n r='b[\"$(cmd)\"]'",
    "declare -n r='b[$((1 + $(cmd)))]'",
    "declare -n r='b[${b[$(cmd)]}]'",
    "declare -n r='b[${none:-$(cmd)}]'",
    "text='$(cmd)'; declare -n r='b[${text@P}]'",
    "text='b[$(cmd)]'; declare -n r='b[${!text}]'",
    "declare -n q='b[$(cmd)]'; declare -n r=q",
    "declare -n q='b[$(cmd)]'; declare -n r='b[$q]'",
    "declare -n q='b[$(cmd)]'; declare -n r='b[q]'",
    "declare -A h=([1]=1); declare -n r='h[$(cmd)]'",
];

/// Runs `unset` after `setup`, and returns whether that ran the command `cmd`. In a shell of its
/// own there are the arrays `a` and `b`, the string `s`, and `i` and `j`, whose values lead to
/// `r`. `log` is a file that the command writes.
fn runs_command(log: &PathBuf, setup: &str, unset: &str) -> bool {
    let _ = std::fs::remove_file(log);
    let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
    let setup = format!(
        "cmd() {{ echo ran >>'{}'; echo 1; }}
         a=(0 1 2 3) b=(0 1 2) s=1 digits=12345 i=r j=i element='b[r]' assign='r=1'
         declare -A keys=([1]=1); set -- 1 2 3
         {setup}",
        log.display()
    );
    assert_eq!(shell.run(setup.as_bytes()), 0, "{setup}");
    // The commands after it on the line run: it is an error like any other.
    let line = format!("{unset}; status=$?");
    shell.run(line.as_bytes());
    let ran = std::fs::remove_file(log).is_ok();
    if !ran {
        let unchanged = b"[[ $status == 1 && ${#a[@]} == 4 && $s == 1 ]]";
        assert_eq!(shell.run(unchanged), 0, "{setup}\n{unset}");
    }
    ran
}

fn log_file(test: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-{}", std::process::id()))
}

/// Nor does it run those in the subscript of a reference, to which an expansion leads.
#[test]
fn unset_runs_no_commands_of_a_reference_in_an_expansion() {
    let log = log_file("unset-reference");
    let subscripts = [
        "$r",
        "\"$r\"",
        "${r}",
        "${#r}",
        "${r:-1}",
        "${r+1}",
        "${r:=1}",
        "${r?}",
        "${r:0:1}",
        "${r^^}",
        "${r#x}",
        "${r/0/1}",
        "${r@a}",
        "${r@A}",
        "${r@Q}",
        "${r@K}",
        "${!r*}$r",
        "${none:-$r}",
        "${digits#$r}",
        "${digits/$r/1}",
        "${digits/1/$r}",
        "${digits:r:1}",
        "${digits:0:r}",
        "${@:r}",
        "${b[@]:r:1}",
        "${b[r]}",
        "${b[$r]}",
        "${b[b[r]]}",
        "${keys[$r]}",
        "$((r))",
        "$((r + 1))",
        "$((r = 1))",
        "$((r++))",
        "$((1 ? r : 0))",
        // The value of a variable leads there.
        "$i",
        "${i}+1",
        "$i,1",
        "$((i))",
        "${b[i]}",
        "$j",
        "$((j))",
        "$element",
        "$((element))",
        "$assign",
        "$((assign))",
    ];
    for setup in REFERENCES {
        for subscript in subscripts {
            for name in ["a", "s"] {
                let unset = format!("unset '{name}[{subscript}]'");
                assert!(!runs_command(&log, setup, &unset), "{setup}\n{unset}");
            }
        }
    }
}

/// A subscript without expansions is evaluated as any other expression, and so are those of the
/// commands that come later.
#[test]
fn a_reference_in_a_plain_subscript_runs_its_commands() {
    let log = log_file("plain-reference");
    let setup = "declare -n r='b[$(cmd)]'";
    for unset in [
        "unset 'a[r]'",
        "unset 'a[i]'",
        "unset 's[r]'",
        "unset 'a[$r]'; : $r",
        "unset 'a[$i]' 'a[i]'",
        "unset 'a[$((1 + 1))]'; : $r",
        "unset 'a[$((1 / 0))]'\n: $r",
    ] {
        assert!(runs_command(&log, setup, unset), "{unset}");
    }
}
