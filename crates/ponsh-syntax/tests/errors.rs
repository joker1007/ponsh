//! Checks what the parser rejects, and what it reports as merely unfinished.

use ponsh_syntax::{ParseErrorKind, ParseOptions, parse, parse_with};

/// Sources that end too early: an interactive shell asks for another line.
const INCOMPLETE: &[(&str, &str)] = &[
    (
        "if true; then",
        "unexpected end of input, expected a command",
    ),
    ("if true; then :;", "unexpected end of input, expected `fi`"),
    ("while a; do", "unexpected end of input, expected a command"),
    (
        "for x in a b",
        "unexpected end of input, expected `;` or a newline",
    ),
    ("case x in", "unexpected end of input, expected a pattern"),
    ("{ echo", "unexpected end of input, expected `}`"),
    ("( echo", "unterminated subshell starting at byte 0"),
    ("x() {", "unexpected end of input, expected a command"),
    ("a |", "unexpected end of input, expected a command"),
    ("a &&", "unexpected end of input, expected a command"),
    (
        "echo >",
        "unexpected end of input, expected a redirection target",
    ),
    (
        "cat <<",
        "unexpected end of input, expected a here-document delimiter",
    ),
    ("echo \"abc", "unterminated double quote starting at byte 5"),
    ("echo 'abc", "unterminated single quote starting at byte 5"),
    (
        "echo abc\\",
        "unterminated backslash escape starting at byte 8",
    ),
    ("echo $'abc", "unterminated single quote starting at byte 5"),
    ("echo `x", "unterminated backquote starting at byte 5"),
    (
        "echo $(",
        "unterminated command substitution starting at byte 5",
    ),
    (
        "echo <(a",
        "unterminated process substitution starting at byte 5",
    ),
    (
        "echo ${x",
        "unterminated parameter expansion starting at byte 5",
    ),
    (
        "echo ${x:-",
        "unterminated parameter expansion starting at byte 5",
    ),
    (
        "echo ${(k)x",
        "unterminated parameter expansion starting at byte 5",
    ),
    (
        "echo $[1+",
        "unterminated arithmetic expansion starting at byte 5",
    ),
    ("a=(1 2", "unterminated array starting at byte 2"),
    ("a[1; b", "unterminated subscript starting at byte 1"),
    ("((1+", "unterminated arithmetic command starting at byte 0"),
    (
        "echo $((1+",
        "unterminated arithmetic expansion starting at byte 5",
    ),
    ("((a) | (b", "unterminated subshell starting at byte 7"),
    ("[[ a", "unexpected end of input, expected `]]`"),
    (
        "cat <<EOF\nabc",
        "unterminated here-document starting at byte 6",
    ),
    ("cat <<EOF", "unterminated here-document starting at byte 6"),
    (
        "echo $(cat <<EOF\n)",
        "unterminated here-document starting at byte 13",
    ),
    (
        "for ((i=0;",
        "unterminated arithmetic expression starting at byte 4",
    ),
];

/// Sources that no further input can repair.
const INVALID: &[(&str, &str)] = &[
    (")", "syntax error at byte 0, expected a command"),
    ("fi", "syntax error at byte 0, expected a command"),
    ("}", "syntax error at byte 0, expected a command"),
    (";;", "syntax error at byte 0, expected a command"),
    ("a; ;", "syntax error at byte 3, expected a command"),
    ("a | | b", "syntax error at byte 4, expected a command"),
    ("a | ! b", "syntax error at byte 4, expected a command"),
    ("! }", "syntax error at byte 2, expected a command"),
    ("(time)", "syntax error at byte 5, expected a command"),
    ("time | a", "syntax error at byte 5, expected a command"),
    ("! && a", "syntax error at byte 2, expected a command"),
    ("time;;", "syntax error at byte 4, expected a command"),
    ("a | fi", "syntax error at byte 4, expected a command"),
    ("a && done", "syntax error at byte 5, expected a command"),
    (
        "if; then :; fi",
        "syntax error at byte 2, expected a command",
    ),
    ("{ }", "syntax error at byte 2, expected a command"),
    ("( )", "syntax error at byte 2, expected a command"),
    (
        "for 1x in a; do :; done",
        "syntax error at byte 4, expected a variable name",
    ),
    (
        "for ((i=0; i<3)); do :; done",
        "syntax error at byte 14, expected `;`",
    ),
    (
        "f() echo",
        "syntax error at byte 4, expected a compound command",
    ),
    ("echo a=(1)", "syntax error at byte 7, expected a command"),
    ("case x in a) ;; b", "unexpected end of input, expected `)`"),
    (
        "echo 2>&1 >",
        "unexpected end of input, expected a redirection target",
    ),
];

#[test]
fn unfinished_sources_are_reported_as_incomplete() {
    for &(source, message) in INCOMPLETE {
        let error = parse(source).expect_err(source);
        assert_eq!(error.to_string(), message, "source {source:?}");
        assert!(error.is_incomplete(), "source {source:?}");
    }
}

#[test]
fn invalid_sources_are_rejected_with_a_position() {
    for &(source, message) in INVALID {
        let error = parse(source).expect_err(source);
        assert_eq!(error.to_string(), message, "source {source:?}");
    }
}

#[test]
fn a_mistake_in_the_middle_is_not_incomplete() {
    for source in [")", "a; ;", "{ }", "for 1x in a; do :; done", "f() echo"] {
        let error = parse(source).expect_err(source);
        assert!(!error.is_incomplete(), "source {source:?}");
    }
}

#[test]
fn the_span_of_an_error_covers_the_offending_token() {
    let source = "echo hi; fi; echo";
    let error = parse(source).expect_err(source);
    assert_eq!(error.span().text(source), "fi");
    assert_eq!(error.kind(), ParseErrorKind::Unexpected("a command"));
}

/// Sources that nest one construct `levels` deep, one source per kind of construct.
fn nested_sources(levels: usize) -> Vec<String> {
    [
        ("echo ", "$(echo ", "x", ")"),
        ("echo ", "\"$(echo ", "x", ")\""),
        ("echo ", "${x:-", "x", "}"),
        ("echo ", "<(echo ", "x", ")"),
        ("", "( ", "x", " )"),
        ("", "{ ", "x", "; }"),
        ("", "if a; then ", "x", "; fi"),
        ("", "while a; do ", "x", "; done"),
        ("", "case x in a) ", "x", ";; esac"),
        ("", "f() { ", "x", "; }"),
        ("[[ ", "! ( ", "x", " )"),
    ]
    .iter()
    .map(|(prefix, open, middle, close)| {
        let suffix = if *prefix == "[[ " { " ]]" } else { "" };
        format!(
            "{prefix}{}{middle}{}{suffix}",
            open.repeat(levels),
            close.repeat(levels)
        )
    })
    .collect()
}

#[test]
fn deep_nesting_is_an_error_and_not_a_stack_overflow() {
    for source in nested_sources(100_000) {
        let error = parse(&source).expect_err("deeply nested source");
        let start: String = source.chars().take(30).collect();
        assert_eq!(
            error.kind(),
            ParseErrorKind::NestingTooDeep,
            "source {start:?}..."
        );
        assert!(!error.is_incomplete(), "source {start:?}...");
    }
}

/// A word that starts like `a[...]=` and is not an assignment is lexed twice. Nested, that
/// must not double the work at each level: this source would take 2^40 steps.
#[test]
fn words_that_only_look_like_assignments_do_not_multiply_the_work() {
    let nested = |open: &str, close: &str| format!("{}x{}", open.repeat(40), close.repeat(40));
    for source in [nested("y a[$(", ") b"), nested("a[$(", ") b]c")] {
        // Whether this depth is accepted depends on the stack the build uses per level.
        if let Err(error) = parse(&source) {
            assert_eq!(error.kind(), ParseErrorKind::NestingTooDeep, "{error}");
        }
    }
}

#[test]
fn nesting_deeper_than_any_real_script_is_accepted() {
    for source in nested_sources(12) {
        if let Err(error) = parse(&source) {
            panic!("{source:?}: {error}");
        }
    }
}

#[test]
fn messages_in_messages_do_not_take_exponential_time() {
    // A message is read again where the quotes in it turn out to be apostrophes. If each level
    // did that for all levels in it, this would not end.
    for (open, close) in [
        (r#""${x:?"#, r#"}" it's"#),
        (r#"'a' "${x:?"#, r#"}" b'"#),
        (r#""${x:?"#, r#"}'""#),
        (r"${x:?", "}'"),
        (r#"${x:-"${x:?"#, r#"}" it's}"#),
    ] {
        let source = format!(
            "echo \"${{x:?{}it's{}}}\"\n",
            open.repeat(60),
            close.repeat(60)
        );
        // Only the time matters here, so an error is fine too.
        let _ = parse(&source);
    }
}

#[test]
fn a_long_script_is_not_deep() {
    let source = "if a; then b | c; fi\n".repeat(20_000);
    parse(&source).expect("many commands in a row");
    let source = format!("echo {}", "\"$(a)\" ".repeat(20_000));
    parse(&source).expect("many substitutions in a row");
    let source = format!("a {}", "| b && c ".repeat(20_000));
    parse(&source).expect("a long pipeline");
}

/// Looking for the end of a subscript that has none must not go through the rest of the script
/// each time: this would take minutes.
#[test]
fn open_subscripts_are_read_in_linear_time() {
    let source = format!("echo \"{}\"", "${a[x} ".repeat(50_000));
    parse(&source).expect("each is a bad substitution");
    for unit in ["${a[", "${a[1", "${a['"] {
        let source = format!("echo \"{}\"", unit.repeat(50_000));
        parse(&source).expect_err("nothing closes the expansions");
    }
}

#[test]
fn pattern_groups_outside_conditions_need_the_extglob_option() {
    let source = "echo !(a|b) @(x) +(y z)";
    assert!(parse(source).is_err());

    let mut options = ParseOptions::default();
    options.extglob = true;
    let script = parse_with(source, options).expect("extglob patterns");
    assert_eq!(
        ponsh_syntax::dump(&script, source),
        "(simple (w \"echo\") (w \"!(a|b)\") (w \"@(x)\") (w \"+(y z)\"))\n"
    );
}
