//! Checks the tree and the canonical form of every case in `tests/data/cases.txt`.

use ponsh_syntax::{dump, parse, print};

const CASES: &str = include_str!("data/cases.txt");

struct Case<'a> {
    source: &'a str,
    tree: &'a str,
    printed: &'a str,
}

fn cases() -> Vec<Case<'static>> {
    let (_, body) = CASES
        .split_once("=====\n")
        .expect("the file has at least one case");
    body.split("=====\n")
        .map(|case| {
            let (source, rest) = case
                .split_once("\n--- tree\n")
                .expect("a case has a tree part");
            let (tree, printed) = rest
                .split_once("--- printed\n")
                .expect("a case has a printed part");
            Case {
                source,
                tree,
                printed,
            }
        })
        .collect()
}

#[test]
fn sources_parse_to_the_expected_trees() {
    for case in cases() {
        let script =
            parse(case.source).unwrap_or_else(|error| panic!("{:?}: {error}", case.source));
        assert_eq!(
            dump(&script, case.source),
            case.tree,
            "source {:?}",
            case.source
        );
    }
}

#[test]
fn trees_print_in_the_canonical_form() {
    for case in cases() {
        let script =
            parse(case.source).unwrap_or_else(|error| panic!("{:?}: {error}", case.source));
        assert_eq!(
            print(&script, case.source),
            case.printed,
            "source {:?}",
            case.source
        );
    }
}

#[test]
fn canonical_forms_parse_to_the_same_trees_and_print_unchanged() {
    for case in cases() {
        let script =
            parse(case.printed).unwrap_or_else(|error| panic!("{:?}: {error}", case.printed));
        assert_eq!(
            dump(&script, case.printed),
            case.tree,
            "printed {:?}",
            case.printed
        );
        assert_eq!(
            print(&script, case.printed),
            case.printed,
            "printed {:?}",
            case.printed
        );
    }
}

#[test]
fn the_file_holds_the_cases_it_seems_to() {
    let cases = cases();
    assert!(cases.len() >= 40, "found only {} cases", cases.len());
    assert_eq!(cases[0].source, "echo hello world");
    assert_eq!(
        cases[0].tree,
        "(simple (w \"echo\") (w \"hello\") (w \"world\"))\n"
    );
    assert_eq!(cases[0].printed, "echo hello world\n");
}
