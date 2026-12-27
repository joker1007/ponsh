//! The matcher against the model of it that is proved correct in Lean (`formal/`).
//!
//! The proof is about the model, so these tests are what ties it to this crate: both are
//! asked about the same patterns and texts, and must agree. They need the program that
//! `lake build` makes in `formal/`, and are skipped where it has not been built.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ponsh_pattern::{MatchOptions, Pattern};
use proptest::prelude::*;
use proptest::strategy::ValueTree as _;
use proptest::test_runner::TestRunner;

/// What the model says about each pattern and text. `None` if the model is not built.
fn model(cases: &[(String, String)]) -> Option<Vec<bool>> {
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
    let answers: Vec<bool> = output
        .stdout
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| line == b"1")
        .collect();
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
        let actual = Pattern::new(pattern.as_bytes(), MatchOptions::default());
        assert_eq!(
            actual.matches(text.as_bytes()),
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
    let patterns = strings(&["a", "b", "*", "?", "[ab]", "[!a]"], 4);
    let texts = strings(&["a", "b", "c"], 5);
    let mut cases = Vec::with_capacity(patterns.len() * texts.len());
    for pattern in &patterns {
        cases.extend(texts.iter().map(|text| (pattern.clone(), text.clone())));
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
