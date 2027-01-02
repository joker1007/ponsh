//! What a prompt makes of the names of directories. In bash some of these run as commands, so
//! they are not among the cases that both shells pass.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::process::Command;

/// Prompts that show the last part of the directory and nothing else.
const SHOWN: &[&str] = &[
    "\\W",
    "$(printf %s \\W)",
    "$(printf %s \"\\W\")",
    "`printf %s \\W`",
    "`printf %s \"\\W\"`",
    "$(printf %s \"$(printf %s \\W)\")",
    "$(printf %s \"`printf %s \\W`\")",
    "$(printf %s \"`printf %s \\\"\\W\\\"`\")",
    "`printf %s \"\\`printf %s \\W\\`\"`",
    "${none-\\W}",
    "${none-\"\\W\"}",
    "${PS1+${none-\\W}}",
    "$(cat <<E\n\\W\nE\n)",
    "$(cat <<v\n\\W\nv\n)",
    "$(v=\\W; printf %s \"$v\")",
    "$(a=(\\W); printf %s \"${a[*]}\")",
    "$(case \\W in \\W) printf %s \\W;; esac)",
    "$([[ \\W == \"\\W\" ]] && printf %s \\W)",
    "$(f() { printf %s \\W; }; f) ",
    "$(declare -A a; a[\\W]=1; printf %s \"${!a[@]}\")",
    "$(declare -A a=([\"\\W\"]=\"\\W\"); printf %s \"${a[\\W]-none}\")",
];

/// Prompts that show it with the backslashes of a text in double quotes, as in bash: what has
/// it there may be a program for another command.
const SHOWN_QUOTED: &[&str] = &[
    "$(cat <<'E'\n\\W\nE\n)",
    "`cat <<'v'\n\\W\nv\n`",
    "$(printf %s '\\W')",
    "`printf %s '\\W'`",
];

/// Prompts that are to run nothing, whatever they show.
const ODD: &[&str] = &[
    "$((\\W))",
    "$[\\W]",
    "${PS1:\\W}",
    "${PS1#\\W}",
    "${PS1/\\W/\\W}",
    "${\\W}",
    "$\\W",
    "$(echo $\\W)",
    "$(echo x\\\\\\W)",
    "$(echo \"\\\\\\W\")",
    "\\\\\\W",
    "$(: # \\W\n)",
    "$(echo \\W",
    "`echo (; echo \\W`",
    "`echo \\\\\\\\\\W`",
    "$(a[\\W]=1)",
    "$(cat <<\\W\nx\n\\W\n)",
    // A value must not be taken for the end of a here-document.
    "$(cat <<v\n\\W\n\\W\nv\n)",
    "$(cat <<_v\n_\\W\n\\W\n_v\n)",
    "$(cat <<A\n\\W\n\\W\nA\n) ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "$(cat <<A\n\\W\n\\W\nA\n) ABCDEFGHIJKLMNOPQRSTUVWXYZ_bgjkqvz",
    "$(cat <<\"E;ran\"\n\\W\n\\w\nE;ran\n)",
    "`cat <<v\n\\W\n\\W\nv\n`",
    // These read what they are given as a program.
    "$(sh -c 'printf %s \"\\W\"')",
    "$(sh -c 'printf %s '\\''\\W'\\''')",
    "$(eval 'echo \"\\W\"')",
    "$(echo 'echo \"\\W\"' | sh)",
    "$(sh <<'E'\nprintf %s \"\\W\"\nE\n)",
    "`sh <<'E'\nprintf %s \"\\W\"\nE\n`",
    "$(awk 'BEGIN{printf \"[%s]\",\"\\W\"}')",
    "$(awk -f - <<'E'\nBEGIN{printf \"[%s]\",\"\\W\"}\nE\n)",
    "$(awk -f - <<E\nBEGIN{printf \"[%s]\",\"\\W\"}\nE\n)",
    // These take it for a number.
    "$(a=(1 2); printf %s \"${a[\\W]-none}\")",
    "$(a=(1 2); a[\\W]=3)",
];

const NAMES: &[&str] = &[
    "a  b",
    "a\nran",
    "a;ran",
    ";ran;",
    "a&ran",
    "a|ran",
    "a&&ran",
    "a>ran",
    "(ran)",
    ")ran(",
    ");ran;(",
    "$(ran)",
    "a$(ran)b",
    "\\$(ran)",
    "\\\\$(ran)",
    "`ran`",
    "\\`ran\\`",
    "`;ran;`",
    "${x:-$(ran)}",
    "x[$(ran)]",
    "}$(ran)",
    "'",
    "\"",
    "\\",
    "`",
    "$",
    "#",
    "*",
    "{a,b}",
    "';ran;'",
    "\\';ran;\\'",
    "\";ran;\"",
    "'$(ran)'",
    "\"$(ran)\"",
    "é $(ran)",
    "';ran;#",
    "]$(ran)",
    "E;ran",
    "a$5",
    "it's",
    "\";system(\"ran\");\"",
];

#[test]
fn the_name_of_a_directory_never_runs_as_a_part_of_a_prompt() {
    let home = tempfile::tempdir().expect("a scratch directory can be made");
    let ran = home.path().join("it-ran");
    // The programs that a prompt starts can run it too.
    let program = home.path().join("ran");
    fs::write(&program, "#!/bin/sh\n: > \"$HOME/it-ran\"\n").expect("the directory is writable");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("the file is ours");
    let path = format!("{}:/usr/bin:/bin", home.path().display());
    for name in NAMES {
        let directory = home.path().join("at").join(name);
        fs::create_dir_all(&directory).expect("the scratch directory is writable");
        for prompt in SHOWN.iter().chain(SHOWN_QUOTED).chain(ODD) {
            let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
                .arg0("ponsh")
                .args(["-c", "printf %s \"${PS1@P}\""])
                .env_clear()
                .env("PATH", &path)
                .env("HOME", home.path())
                .env("PS1", prompt)
                .current_dir(&directory)
                .output()
                .expect("the shell starts");
            assert!(!ran.exists(), "{prompt:?} ran the name {name:?}");
            let name = name.replace('\n', "^J");
            let shown = if SHOWN.contains(prompt) && prompt.contains("<<") {
                // As in bash, the backslash that is there for double quotes stays.
                name.replace('"', "\\\"")
            } else if SHOWN.contains(prompt) {
                name
            } else if SHOWN_QUOTED.contains(prompt) {
                let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
                let quoted = quoted.replace('$', "\\$").replace('`', "\\`");
                // Nothing keeps a single quote from being the end of others.
                if prompt.contains("'\\W'") {
                    quoted.replace('\'', "_")
                } else {
                    quoted
                }
            } else {
                continue;
            };
            let text = String::from_utf8_lossy(&output.stdout);
            assert_eq!(
                text.trim_end(),
                shown,
                "{prompt:?} in {directory:?}: {output:?}"
            );
        }
    }
}

#[test]
fn a_tilde_in_the_commands_of_a_prompt_is_the_home_directory() {
    let home = tempfile::tempdir().expect("a scratch directory can be made");
    let directory = home.path().join("a b;c");
    fs::create_dir(&directory).expect("the scratch directory is writable");
    fs::write(directory.join("here"), "").expect("the scratch directory is writable");
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", "p='$(ls \\w)'; echo \"${p@P}\""])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .current_dir(&directory)
        .output()
        .expect("the shell starts");
    assert_eq!(output.stdout, b"here\n", "{output:?}");
}
