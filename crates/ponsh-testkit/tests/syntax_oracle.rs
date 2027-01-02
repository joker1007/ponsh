//! Checks ponsh's parser and printer against the spec cases, with bash as the judge.
//!
//! Every spec script must parse, and its canonical form must behave in bash exactly as the
//! case expects of the original. A printer that changed the meaning of a script would fail
//! here even if its output parsed back to the same tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ponsh_syntax::{ParseOptions, dump, parse_with, print};
use ponsh_testkit::runner::{Outcome, Output, Shell, run_case};
use ponsh_testkit::spec::{SpecCase, SpecFile};

const TIMEOUT: Duration = Duration::from_secs(10);

/// The spec file whose cases mean something else once every command has its own line. Their
/// canonical form is still checked against the parser, but not run.
const LINE_SENSITIVE: &str = "line-sensitive.test.sh";

fn spec_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()));
    for entry in entries {
        let path = entry.expect("the directory entry is readable").path();
        if path.is_dir() {
            spec_files(&path, found);
        } else if path.to_string_lossy().ends_with(".test.sh") {
            found.push(path);
        }
    }
}

/// Prints `script` in its canonical form, after checking that the form parses to the same tree.
fn canonical(script: &str) -> Result<String, String> {
    // A shell reads the lines after `shopt -s extglob` with the option on. The cases that
    // use it turn it on first thing, so reading the whole script with it on is the same.
    let mut options = ParseOptions::default();
    options.extglob = script.contains("shopt -s extglob");
    options.posix = script.contains("set -o posix");
    let tree = parse_with(script, options).map_err(|error| format!("does not parse: {error}"))?;
    let printed = print(&tree, script);
    let reparsed = parse_with(&printed, options)
        .map_err(|error| format!("printed form does not parse: {error}"))?;
    if dump(&tree, script) != dump(&reparsed, &printed) {
        return Err(format!("printed form has another tree: {printed:?}"));
    }
    Ok(printed)
}

#[test]
fn the_canonical_form_of_every_spec_case_behaves_the_same_in_bash() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec");
    let mut files = Vec::new();
    spec_files(&root, &mut files);
    files.sort();
    assert!(!files.is_empty(), "no spec files under {}", root.display());

    let bash = Shell::new("bash").with_args(["--norc", "--noprofile"]);
    let mut failures = Vec::new();
    let mut cases = 0;
    for path in &files {
        let source = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
        let file: SpecFile = source
            .parse()
            .unwrap_or_else(|error| panic!("parsing {}: {error}", path.display()));
        let line_sensitive = path.file_name().is_some_and(|name| name == LINE_SENSITIVE);
        for case in &file.cases {
            cases += 1;
            let detail = match canonical(&case.script) {
                Err(detail) => detail,
                Ok(_) if line_sensitive => continue,
                Ok(script) => {
                    let printed = SpecCase {
                        script,
                        ..case.clone()
                    };
                    match run_case(&bash, &printed, TIMEOUT).expect("bash starts") {
                        Outcome::Pass => continue,
                        Outcome::TimedOut => format!("timed out: {:?}", printed.script),
                        Outcome::Fail(Output { stdout, status, .. }) => format!(
                            "stdout {:?}, status {status:?} from {:?}",
                            String::from_utf8_lossy(&stdout),
                            printed.script
                        ),
                    }
                }
            };
            failures.push(format!(
                "{}:{} {}: {detail}",
                path.display(),
                case.line,
                case.name
            ));
        }
    }
    assert!(cases >= 100, "found only {cases} cases");
    assert!(
        failures.is_empty(),
        "{} of {cases} cases fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
