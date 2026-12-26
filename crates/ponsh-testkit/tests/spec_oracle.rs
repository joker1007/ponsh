//! Checks the spec files against bash, the reference for ponsh's language.
//!
//! A case that fails here is a wrong test, not a wrong shell.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ponsh_testkit::runner::{Outcome, Output, Shell, run_case};
use ponsh_testkit::spec::SpecFile;

const TIMEOUT: Duration = Duration::from_secs(10);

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

#[test]
fn every_spec_case_passes_in_bash() {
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
        for case in &file.cases {
            cases += 1;
            let detail = match run_case(&bash, case, TIMEOUT).expect("bash starts") {
                Outcome::Pass => continue,
                Outcome::TimedOut => "timed out".to_owned(),
                Outcome::Fail(Output { stdout, status, .. }) => {
                    format!(
                        "stdout {:?}, status {status:?}",
                        String::from_utf8_lossy(&stdout)
                    )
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
    assert!(
        failures.is_empty(),
        "{} of {cases} cases fail in bash:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
