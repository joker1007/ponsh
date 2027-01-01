//! Scripts made at random, for the tests of what reads them and writes them.

#![allow(
    dead_code,
    reason = "each test that shares this takes the strategies it needs"
)]

use proptest::prelude::*;
use proptest::sample::select;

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

pub fn fragment_soup() -> impl Strategy<Value = String> {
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
pub fn script() -> impl Strategy<Value = String> {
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
    let bare = select(
        &[
            "time",
            "time -p; a",
            "time -- a",
            "! & b",
            "! !",
            "time ! !",
            "a && time ! & b || !",
            "{ time; ! !; }",
            "if ! !; then !; fi",
            "f() { time & }",
        ][..],
    )
    .prop_map(str::to_owned);
    prop::collection::vec(prop_oneof![8 => command(), 2 => heredoc, 1 => bare], 0..5)
        .prop_map(|statements| statements.join("\n"))
}

/// Words in which line breaks are, and commands made of them: what the lexer reads as one goes on
/// over several lines, and holds others that do. Some of the commands are not valid.
pub fn many_lines() -> impl Strategy<Value = String> {
    let leaf = select(
        &[
            "a",
            "'q\nr'",
            "'#'",
            "\"d\ne\"",
            "$'f\n\\'g'",
            "$\"l\nm\"",
            "x\\\ny",
            "\\\n",
            "$v",
            "1",
            "it\\'s",
            "`k\nl`",
            "{\n",
            "b[c",
            "$",
            "(",
            "\"",
            "'",
            "#",
        ][..],
    )
    .prop_map(str::to_owned);
    let word = leaf.prop_recursive(3, 24, 2, |inner| {
        let form = select(
            &[
                "$((1 +\nW))",
                "$((\n(W) * 2\n))",
                "$[1\n+W]",
                "${x:-\nW}",
                "\"${x:-\nW}\"",
                "${x#W\n}",
                "\"${x[1\n]#\nW}\"",
                "\"${x[W\n]:-'}\"",
                "${x/W\n/\nW}",
                "${x:\nW:1\n}",
                "\"W\nW\"",
                "@(W|\nW)",
                "!(\nW)",
                "(W|\nW)",
                "$(echo W\necho W\n)",
                "<(echo\nW\n)",
                "WW",
                "W'\n'W",
                "W\\\nW",
                "$( (W\n) )",
                "$((W\n) )",
            ][..],
        );
        (form, inner.clone(), inner).prop_map(|(form, first, second)| fill(form, &first, &second))
    });
    let form = select(
        &[
            "echo W W",
            "[[ x =~ W ]]",
            "[[ x =~ ^(W|\nW)$ ]]",
            "[[ x =~ W &&\nW =~ (W\n) ]]",
            "[[ x == @(W|\nW) ||\n! -n W\n]]",
            "[[ W < W ]]",
            "((1 +\nW))",
            "((\nW * (2\n)))",
            "((W\n); W)",
            "v=(W\n[W\n]=W #c'\n W)",
            "a[1 +\nW]=W",
            "declare a[W]=W",
            "declare b[ W ]=W",
            "declare b[ #'\nW",
            "echo a[W]=W",
            "echo $(cat <<E\nW\nE\n)",
            "{ echo W; } >W",
            "case W in\n(W|\nW) W;;\n*) W\nesac",
            "cat <<E W\nW $((1\n+1)) W\nE",
            "cat <<'E' - <<F; W\nW\nE\n${x:-\nW}\nF",
            "for ((i = W;\ni < W;\ni++\n)); do W; done",
            "for w in W W\ndo\nW\ndone",
            "if W\nthen W\nfi",
            "f() {\nW; W\n}",
            "W",
            "# W",
        ][..],
    );
    let command =
        (form, word.clone(), word).prop_map(|(form, first, second)| fill(form, &first, &second));
    prop::collection::vec(command, 1..4).prop_map(|commands| commands.join("\n") + "\n")
}

/// `form` with `first` and `second` in turn in the place of each `W`.
fn fill(form: &str, first: &str, second: &str) -> String {
    let mut words = [first, second].into_iter().cycle();
    let mut text = String::new();
    for (index, part) in form.split('W').enumerate() {
        if index > 0 {
            text.push_str(words.next().unwrap_or_default());
        }
        text.push_str(part);
    }
    text
}
