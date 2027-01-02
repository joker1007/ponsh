//! What the text of a subscript may do that a builtin is given.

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
