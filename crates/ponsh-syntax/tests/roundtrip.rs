//! Checks that printing a tree and parsing the result gives the same tree again.

use std::fs;
use std::path::{Path, PathBuf};

use ponsh_syntax::{dump, parse, print};
use proptest::prelude::*;

mod common;
use common::{fragment_soup, script};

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
