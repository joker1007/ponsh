//! Checks parsing a script one line at a time, the way a shell runs it.

use ponsh_syntax::{ParseError, ParseOptions, dump, parse, parse_line};
use proptest::prelude::*;

/// Parses `source` line by line and returns the tree of each line with the text it covers.
fn lines(source: &str) -> Result<Vec<(String, &str)>, ParseError> {
    let mut found = Vec::new();
    let mut position = 0;
    loop {
        let (script, next) = parse_line(source, position, ParseOptions::default())?;
        if script.items.is_empty() {
            assert_eq!(
                next,
                source.len(),
                "an empty line is only reported at the end"
            );
            return Ok(found);
        }
        assert!(
            next > position,
            "parsing a line at {position} made no progress"
        );
        found.push((dump(&script, source), &source[position..next]));
        position = next;
    }
}

#[test]
fn a_line_ends_at_the_first_unquoted_line_break() {
    let source = "a; b &\n\n# comment\nif c\nthen d\nfi; e\necho \"x\ny\"\nlast";
    let lines = lines(source).expect("valid source");
    let texts: Vec<&str> = lines.iter().map(|(_, text)| *text).collect();
    assert_eq!(
        texts,
        [
            "a; b &\n",
            "\n# comment\nif c\nthen d\nfi; e\n",
            "echo \"x\ny\"\n",
            "last"
        ]
    );
    assert_eq!(
        lines[0].0,
        "(simple (w \"a\"))\n(background (simple (w \"b\")))\n"
    );
}

#[test]
fn an_apostrophe_in_a_default_is_no_quote() {
    // Bash looks for the other quote in what follows, and fails if there is none.
    for word in [
        r#""${x:-it's}""#,
        r#""${x:-it's} can't ${y:-}.""#,
        r#""${x:-it's}"b"#,
        r#""${x:-'a}""#,
        r#"${x:-"${y:-it's}"}"#,
        r#""${x:-${y:-it's}}""#,
        r#""${x:-$(echo "${y:-it's}")}""#,
    ] {
        let alone = lines(word).unwrap_or_else(|error| panic!("{word}: {error}"));
        for behind in ["", "; echo 'a }'", " \"${x:-it's}\"", "\necho 'a }'\n}'\""] {
            let source = format!("{word}\n{behind}");
            let (script, _) = parse_line(&source, 0, ParseOptions::default())
                .unwrap_or_else(|error| panic!("{source}: {error}"));
            assert_eq!(dump(&script, &source), alone[0].0, "{source}");
        }
    }
    let tree = |source: &str| dump(&parse(source).expect("valid source"), source);
    assert_eq!(
        tree(r#""${x:-it's}" "${x:-it's}""#),
        r#"(simple (w (double-quoted (param "x" (test :- (w "it's"))))) (w (double-quoted (param "x" (test :- (w "it's"))))))
"#
    );
}

#[test]
fn here_document_bodies_belong_to_their_line() {
    let source = "cat <<A; cat <<B\none\nA\ntwo\nB\nnext\n";
    let lines = lines(source).expect("valid source");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].1, "cat <<A; cat <<B\none\nA\ntwo\nB\n");
    assert_eq!(lines[1].1, "next\n");
}

#[test]
fn a_later_line_does_not_spoil_an_earlier_one() {
    let source = "echo ok\necho )\n";
    let (script, next) =
        parse_line(source, 0, ParseOptions::default()).expect("the first line is valid");
    assert_eq!(dump(&script, source), "(simple (w \"echo\") (w \"ok\"))\n");
    assert_eq!(&source[next..], "echo )\n");
    assert!(parse_line(source, next, ParseOptions::default()).is_err());
    assert!(parse(source).is_err());
}

#[test]
fn options_can_change_between_lines() {
    let source = "shopt -s extglob\necho !(a|b)\n";
    let (_, next) = parse_line(source, 0, ParseOptions::default()).expect("the first line");
    let mut options = ParseOptions::default();
    options.extglob = true;
    let (script, end) = parse_line(source, next, options).expect("the second line, with extglob");
    assert_eq!(
        dump(&script, source),
        "(simple (w \"echo\") (w \"!(a|b)\"))\n"
    );
    assert_eq!(end, source.len());
}

#[test]
fn an_unfinished_line_is_incomplete() {
    for source in [
        "if a\nthen b\n",
        "cat <<EOF\nbody\n",
        "echo \"x\n",
        "a &&\n",
    ] {
        let error = parse_line(source, 0, ParseOptions::default()).expect_err(source);
        assert!(error.is_incomplete(), "source {source:?}: {error}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn lines_add_up_to_the_whole_script(
        fragments in prop::collection::vec(prop::sample::select(FRAGMENTS), 0..30)
    ) {
        let source = fragments.concat();
        match (parse(&source), lines(&source)) {
            (Ok(script), Ok(lines)) => {
                let joined: String = lines.iter().map(|(tree, _)| tree.as_str()).collect();
                prop_assert_eq!(dump(&script, &source), joined);
            }
            (Err(_), Err(_)) => {}
            (whole, lines) => {
                return Err(TestCaseError::fail(format!(
                    "whole parse and line parse disagree on {source:?}: {:?} against {:?}",
                    whole.map(|script| dump(&script, &source)),
                    lines.map(|lines| lines.len()),
                )));
            }
        }
    }
}

const FRAGMENTS: &[&str] = &[
    " ", " ", "\n", "\n", "\n", ";", "&", "&&", "||", "|", "(", ")", "{ ", " }", "if ", "then ",
    "else ", "fi", "while ", "do ", "done", "for ", "in ", "case ", "esac", ";;", "a", "b", "x",
    "echo", "foo=", "<<EOF\n", "<<EOF", "\nEOF\n", "EOF", "'", "\"", "$(", "${", "}", "\\\n",
    " #c", "[[ ", " ]]", "((", "))", ">", "f() ", "=(",
];
