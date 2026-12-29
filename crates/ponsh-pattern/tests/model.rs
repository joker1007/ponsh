//! The matcher against the model of it that is proved correct in Lean (`formal/`).
//!
//! The proofs are about the model: that its matcher decides what matching means, and that
//! its shortcuts, for literal text and for finding prefixes in one reading, give what the
//! matcher gives. These tests are what ties the model to this crate: both are asked about
//! the same patterns and texts, and must agree. They need the program that `lake build`
//! makes in `formal/`, and are skipped where it has not been built.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ponsh_pattern::{MatchOptions, Pattern};
use proptest::prelude::*;
use proptest::strategy::ValueTree as _;
use proptest::test_runner::TestRunner;

/// The answers to what a pattern is asked about a text, with offsets counted in characters.
#[derive(Debug, PartialEq, Eq)]
struct Answers {
    matches: bool,
    shortest_prefix: Option<usize>,
    longest_prefix: Option<usize>,
    shortest_suffix: Option<usize>,
    longest_suffix: Option<usize>,
    find: Option<(usize, usize)>,
}

impl Answers {
    /// Reads a line of the model: `1 3 5 - 0 2,4`, with `-` for none.
    fn of_model(line: &str) -> Self {
        let offset =
            |field: &str| (field != "-").then(|| field.parse().expect("an offset is a number"));
        let fields: Vec<&str> = line.split(' ').collect();
        let [
            matches,
            shortest_prefix,
            longest_prefix,
            shortest_suffix,
            longest_suffix,
            find,
        ] = fields.as_slice()
        else {
            panic!("the model wrote {line:?}");
        };
        Answers {
            matches: *matches == "1",
            shortest_prefix: offset(shortest_prefix),
            longest_prefix: offset(longest_prefix),
            shortest_suffix: offset(shortest_suffix),
            longest_suffix: offset(longest_suffix),
            find: find.split_once(',').map(|(start, end)| {
                (
                    offset(start).expect("a start"),
                    offset(end).expect("an end"),
                )
            }),
        }
    }

    /// Asks the crate.
    fn of_crate(pattern: &str, text: &str) -> Self {
        // The crate counts bytes.
        let characters = |offset: usize| text[..offset].chars().count();
        let pattern = Pattern::new(pattern.as_bytes(), MatchOptions::default());
        let text = text.as_bytes();
        Answers {
            matches: pattern.matches(text),
            shortest_prefix: pattern.shortest_prefix(text).map(characters),
            longest_prefix: pattern.longest_prefix(text).map(characters),
            shortest_suffix: pattern.shortest_suffix(text).map(characters),
            longest_suffix: pattern.longest_suffix(text).map(characters),
            find: pattern
                .find(text)
                .map(|(start, end)| (characters(start), characters(end))),
        }
    }
}

/// What the model says about each pattern and text. `None` if the model is not built.
fn model(cases: &[(String, String)]) -> Option<Vec<Answers>> {
    let program = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../formal/.lake/build/bin/pattern-model");
    if !program.exists() {
        eprintln!("skipped: {} is not built", program.display());
        return None;
    }
    let mut input = String::new();
    for (pattern, text) in cases {
        input.push_str(pattern);
        input.push('\t');
        input.push_str(text);
        input.push('\n');
    }
    let mut child = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the model starts");
    let mut stdin = child.stdin.take().expect("the input is a pipe");
    // Written from a thread of its own: the model answers while it reads.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().expect("the model runs");
    writer
        .join()
        .expect("the writer does not panic")
        .expect("the model reads its input");
    assert!(output.status.success(), "{output:?}");
    let output = String::from_utf8(output.stdout).expect("the model writes text");
    let answers: Vec<Answers> = output.lines().map(Answers::of_model).collect();
    assert_eq!(answers.len(), cases.len(), "one answer for each case");
    Some(answers)
}

/// Asks the model and the crate about `cases`, and fails on the first they differ on.
#[track_caller]
fn agree(cases: &[(String, String)]) {
    let Some(expected) = model(cases) else {
        return;
    };
    for ((pattern, text), expected) in cases.iter().zip(expected) {
        assert_eq!(
            Answers::of_crate(pattern, text),
            expected,
            "pattern {pattern:?}, text {text:?}"
        );
    }
}

/// Every string of up to `longest` of the `pieces`.
fn strings(pieces: &[&str], longest: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut last = all.clone();
    for _ in 0..longest {
        let mut next = Vec::with_capacity(last.len() * pieces.len());
        for start in &last {
            next.extend(pieces.iter().map(|piece| format!("{start}{piece}")));
        }
        all.extend_from_slice(&next);
        last = next;
    }
    all
}

#[test]
fn the_matcher_agrees_with_the_model_on_every_small_case() {
    // Most of the patterns of only `a`, `b` and `*` have a shortcut.
    let mut patterns = strings(&["a", "b", "*", "?", "[ab]", "[!a]"], 4);
    patterns.extend(strings(&["a", "b", "*"], 5));
    let texts = strings(&["a", "b", "c"], 5);
    let mut cases = Vec::with_capacity(patterns.len() * texts.len());
    for pattern in &patterns {
        cases.extend(texts.iter().map(|text| (pattern.clone(), text.clone())));
    }
    agree(&cases);
}

#[test]
fn the_matcher_agrees_with_the_model_where_the_places_stop_fitting_their_set() {
    // Up to 127 parts the prefixes are found in one reading, beyond that by trying each.
    let mut cases = Vec::new();
    for parts in 124..=130 {
        let texts: Vec<String> = (parts - 3..=parts + 2)
            .map(|length| format!("{}a", "b".repeat(length)))
            .collect();
        for pattern in [
            format!("{}*a", "?".repeat(parts - 2)),
            format!("{}*", "?".repeat(parts - 1)),
            // Several `*` in a row would be read as one.
            ["*?".repeat(parts / 2), "?".repeat(parts % 2)].concat(),
            ["b*".repeat(parts / 2), "?".repeat(parts % 2)].concat(),
        ] {
            cases.extend(texts.iter().map(|text| (pattern.clone(), text.clone())));
        }
    }
    agree(&cases);
}

#[test]
fn the_matcher_agrees_with_the_model_on_longer_cases() {
    let piece = prop_oneof![
        6 => "[abcé日]".prop_map(String::from),
        4 => Just("*".to_owned()),
        2 => Just("?".to_owned()),
        1 => Just("[a-c]".to_owned()),
        1 => Just("[!b-é]".to_owned()),
        1 => Just("[日ab-]".to_owned()),
        1 => Just("\\*".to_owned()),
        1 => Just("\\?".to_owned()),
    ];
    let pattern = prop::collection::vec(piece, 0..12).prop_map(|pieces| pieces.concat());
    let case = (pattern, "[abcdé日*?-]{0,20}");
    let mut runner = TestRunner::deterministic();
    let cases: Vec<(String, String)> = (0..10_000)
        .map(|_| {
            case.new_tree(&mut runner)
                .expect("the strategy makes a value")
                .current()
        })
        .collect();
    agree(&cases);
}
