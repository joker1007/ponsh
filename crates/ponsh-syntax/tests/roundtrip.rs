//! Checks that printing a tree and parsing the result gives the same tree again.

use std::fs;
use std::path::{Path, PathBuf};

use ponsh_syntax::{dump, parse, print};
use proptest::prelude::*;
use proptest::sample::select;

/// Checks the round trip for a source that parses. A source that does not parse passes.
fn check_round_trip(source: &str) -> Result<(), TestCaseError> {
    let Ok(script) = parse(source) else {
        return Ok(());
    };
    let tree = dump(&script, source);
    let printed = print(&script, source);
    let reparsed = match parse(&printed) {
        Ok(reparsed) => reparsed,
        Err(error) => {
            return Err(TestCaseError::fail(format!(
                "printed form {printed:?} does not parse: {error}"
            )));
        }
    };
    prop_assert_eq!(
        &tree,
        &dump(&reparsed, &printed),
        "printed form {:?}",
        printed
    );
    prop_assert_eq!(
        &print(&reparsed, &printed),
        &printed,
        "printing is not idempotent"
    );
    Ok(())
}

/// Pieces of shell syntax. Strung together at random they mostly make invalid scripts, and
/// the valid ones among them use the grammar in ways nobody would write by hand.
const FRAGMENTS: &[&str] = &[
    " ",
    " ",
    " ",
    "\n",
    "\n",
    ";",
    "&",
    "&&",
    "||",
    "|",
    "|&",
    "(",
    ")",
    "{ ",
    " }",
    "!",
    "if ",
    "then ",
    "else ",
    "elif ",
    "fi",
    "while ",
    "until ",
    "do ",
    "done",
    "for ",
    "in ",
    "select ",
    "case ",
    "esac",
    ";;",
    ";&",
    ";;&",
    "function ",
    "coproc ",
    "time ",
    "-p ",
    "[[ ",
    " ]]",
    "((",
    "))",
    "a",
    "b",
    "x",
    "1",
    "echo",
    "foo=",
    "a[1]=",
    "+=",
    "=",
    "==",
    "!=",
    "=~",
    "-f",
    "-eq",
    "<",
    ">",
    ">>",
    "<<",
    "<<-",
    "<<<",
    "<&",
    ">&",
    "&>",
    "&>>",
    ">|",
    "<>",
    "2",
    "{fd}",
    "EOF",
    "\nEOF\n",
    "<<EOF\n",
    "<<'EOF'\n",
    "'",
    "\"",
    "$'",
    "$\"",
    "`",
    "\\",
    "\\\n",
    "$",
    "$x",
    "$1",
    "$@",
    "${",
    "}",
    "${x",
    "${#",
    "${!",
    ":-",
    "#",
    "%",
    "/",
    ":",
    "^",
    ",",
    "@",
    "*",
    "?",
    "[",
    "]",
    "$(",
    "$((",
    "<(",
    ">(",
    "$[",
    "~",
    "-",
    " #c",
    "\u{65e5}",
    "\t",
    "declare ",
    "(a|b)",
    "'q'",
    "\"d q\"",
    "!(",
    "@(",
    "()",
    "f() ",
    "{ :; }",
    "esac)",
    "in\n",
];

fn fragment_soup() -> impl Strategy<Value = String> {
    prop::collection::vec(select(FRAGMENTS), 0..40).prop_map(|fragments| fragments.concat())
}

fn word() -> impl Strategy<Value = &'static str> {
    select(
        &[
            "a",
            "foo",
            "-x",
            "\"b $x\"",
            "'c d'",
            "$y",
            "${z:-w}",
            "$(echo q)",
            "$((1+2))",
            "*.txt",
            "\\e",
            "k=v",
            "${a[@]}",
            "~/x",
            "$'t\\n'",
            "`ls`",
            "<(sort f)",
            "\"$(echo \"n\")\"",
            "{a,b}",
            "${v//x/y}",
            "${#v}",
            "a\\ b",
            "$\"m\"",
            "2",
            "if",
            "}",
            "${(z)bad}",
        ][..],
    )
}

fn simple_command() -> impl Strategy<Value = String> {
    let assignment = select(&["v=1", "w+=\"a b\"", "arr[2]=x", "e=", "p=$(pwd)"][..]);
    let redirect = select(
        &[
            "> out",
            "2>&1",
            "< in",
            ">> log",
            "<<< \"str\"",
            "&> all",
            "{fd}> f",
            "3<&-",
            ">| c",
            "< <(gen)",
        ][..],
    );
    let plain = (
        prop::collection::vec(assignment, 0..2),
        select(&["echo", "cmd", "true", ":", "printf", "\"quoted\"", "$run"][..]),
        prop::collection::vec(word(), 0..4),
        prop::collection::vec(redirect, 0..2),
    )
        .prop_map(|(assignments, name, words, redirects)| {
            let mut parts = assignments;
            parts.push(name);
            parts.extend(words);
            parts.extend(redirects);
            parts.join(" ")
        });
    prop_oneof![
        8 => plain,
        1 => select(&[
            "declare -a arr=(1 2 [5]=x)", "x=(a \"b c\") y+=1", "local v=$1 w", "export P=a:b",
            "v=1", "> only", "(( i += 1 ))", "[[ -f $f && $a == b* ]]", "[[ $s =~ ^(a|b)+$ || ! -d d ]]",
            "[[ ( $a < $b ) ]]", "readonly r=(x)", "arr+=([k]=v)",
        ][..])
        .prop_map(str::to_owned),
    ]
}

/// Joins commands into a list with random separators.
fn list(command: impl Strategy<Value = String>) -> impl Strategy<Value = String> {
    let separator = select(
        &[
            "; ", "\n", " && ", " || ", " | ", " |& ", " & ", "\n\n", " &&\n",
        ][..],
    );
    prop::collection::vec((command, separator), 1..4).prop_map(|items| {
        let mut text = String::new();
        let mut pending = None;
        for (command, separator) in items {
            if let Some(separator) = pending {
                // `!` and `time` apply to a whole pipeline and cannot follow a pipe.
                let prefixed = command.starts_with("! ") || command.starts_with("time ");
                text.push_str(if prefixed && str::contains(separator, '|') {
                    " && "
                } else {
                    separator
                });
            }
            text.push_str(&command);
            pending = Some(separator);
        }
        text
    })
}

/// Any command, made of the grammar's productions, so that it always parses.
fn command() -> impl Strategy<Value = String> {
    simple_command().prop_recursive(4, 48, 3, |inner| {
        let body = list(inner.clone()).boxed();
        prop_oneof![
            body.clone().prop_map(|body| format!("{{ {body}\n}}")),
            body.clone().prop_map(|body| format!("( {body} )")),
            (body.clone(), body.clone()).prop_map(|(a, b)| format!("if {a}\nthen {b}\nfi")),
            (body.clone(), body.clone(), body.clone(), body.clone()).prop_map(
                |(a, b, c, d)| format!("if {a}; then {b}\nelif {c}; then\n{d}; else {a}; fi")
            ),
            (body.clone(), body.clone()).prop_map(|(a, b)| format!("while {a}; do {b}; done")),
            (body.clone(), body.clone())
                .prop_map(|(a, b)| format!("until {a}\ndo\n{b}\ndone < in")),
            (word(), word(), body.clone())
                .prop_map(|(a, b, body)| format!("for v in {a} {b}; do {body}; done")),
            body.clone()
                .prop_map(|body| format!("for v\ndo {body}\ndone")),
            body.clone()
                .prop_map(|body| format!("for ((i = 0; i < (3); i++)); do {body}; done")),
            body.clone()
                .prop_map(|body| format!("select s in a b; do {body}; done")),
            (word(), word(), body.clone(), body.clone()).prop_map(|(subject, pattern, a, b)| {
                format!("case {subject} in\n{pattern}|x) {a} ;;\n(y) {b}\n;&\n*) ;;& esac")
            }),
            body.clone().prop_map(|body| format!("f() {{ {body}; }}")),
            body.clone()
                .prop_map(|body| format!("function g {{\n{body}\n}} 2> err")),
            body.clone().prop_map(|body| format!("h() ( {body} )")),
            inner.clone().prop_map(|command| format!("! {command}")),
            inner
                .clone()
                .prop_map(|command| format!("time -p {command}")),
            body.clone()
                .prop_map(|body| format!("coproc NAME {{ {body}; }}")),
            body.clone()
                .prop_map(|body| format!("{{ {body}; }} > out 2>&1")),
            body.prop_map(|body| format!("echo \"$({body})\" <({body})")),
        ]
    })
}

/// A whole script. Here-documents appear only as statements of their own, since their bodies
/// have to follow the line they are on.
fn script() -> impl Strategy<Value = String> {
    let heredoc = select(
        &[
            "cat <<EOF | tr a b\nbody $x $(echo y)\nEOF",
            "cat <<-'E' > out\n\traw $x\n\tE",
            "if cat <<A; then\na\nA\n  :\nfi",
            "cat <<A <<\"B\"\nfirst\nA\nsecond $x\nB",
            "while read -r l; do echo \"$l\"; done <<EOF\n1\n2\nEOF",
            "x=$(cat <<EOF\ninner\nEOF\n)",
            "{ cat; } <<EOF && echo ok\n\nEOF",
            "cat <<EOF\nEOF",
        ][..],
    )
    .prop_map(str::to_owned);
    prop::collection::vec(prop_oneof![4 => command(), 1 => heredoc], 0..5)
        .prop_map(|statements| statements.join("\n"))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn generated_scripts_parse_and_survive_the_round_trip(source in script()) {
        if let Err(error) = parse(&source) {
            return Err(TestCaseError::fail(format!("{source:?} does not parse: {error}")));
        }
        check_round_trip(&source)?;
    }

    #[test]
    fn fragment_soup_survives_the_round_trip_when_it_parses(source in fragment_soup()) {
        check_round_trip(&source)?;
    }

    #[test]
    fn arbitrary_text_never_panics(source in any::<String>()) {
        check_round_trip(&source)?;
    }

    #[test]
    fn arbitrary_printable_text_never_panics(source in "[ -~\n\t]{0,60}") {
        check_round_trip(&source)?;
    }

    #[test]
    fn every_prefix_of_a_script_is_handled(source in script(), cut in any::<prop::sample::Index>()) {
        let mut end = cut.index(source.len() + 1);
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        check_round_trip(&source[..end])?;
    }
}

fn shell_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(directory).unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    for entry in entries {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            shell_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "sh") {
            files.push(path);
        }
    }
}

#[test]
fn the_scripts_in_the_repository_parse_and_survive_the_round_trip() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    // The spec files are checked case by case in ponsh-testkit, which can read their format.
    shell_files(&root.join("bench"), &mut files);
    assert!(files.len() >= 10, "found only {} scripts", files.len());
    for file in files {
        let source =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        if let Err(error) = parse(&source) {
            panic!("{}: {error}", file.display());
        }
        if let Err(error) = check_round_trip(&source) {
            panic!("{}: {error}", file.display());
        }
    }
}
