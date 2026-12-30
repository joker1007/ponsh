//! `bench/compare.sh` on made-up results.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

/// Seconds and instructions of one shell in one workload.
struct Timing {
    shell: &'static str,
    median: f64,
    stddev: f64,
    instructions: f64,
}

fn timing(shell: &'static str, median: f64, stddev: f64, instructions: f64) -> Timing {
    Timing {
        shell,
        median,
        stddev,
        instructions,
    }
}

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("the file is in a directory")).expect("mkdir");
    fs::write(path, value.to_string()).expect("write");
}

fn write_meta(results: &Path, label: &str, cpu: &str) {
    write_json(
        &results.join(label).join("meta.json"),
        &json!({"date": "2026-01-01T00:00:00Z", "commit": label, "cpu": cpu,
                "kernel": "k", "zsh": "z", "bash": "b", "hyperfine": "h"}),
    );
}

fn write_script(results: &Path, label: &str, workload: &str, timings: &[Timing]) {
    let entries: Vec<Value> = timings
        .iter()
        .map(|t| {
            json!({"name": t.shell, "summary": {
                "time_wall_clock": {"median": t.median, "mean": t.median, "stddev": t.stddev},
                "instructions": {"mean": t.instructions},
            }})
        })
        .collect();
    write_json(
        &results.join(format!("{label}/scripts/{workload}.json")),
        &json!({"results": entries}),
    );
}

fn write_interactive(results: &Path, label: &str, metric: &str, samples: &[u32]) {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    write_json(
        &results.join(format!("{label}/interactive/ponsh.json")),
        &json!({"label": "ponsh", "metrics": {metric: {
            "median_us": sorted[sorted.len() / 2], "samples_us": samples}}}),
    );
}

/// What the script prints, and whether it succeeded.
fn compare(results: &Path, arguments: &[&str]) -> (String, bool) {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/compare.sh");
    let output = Command::new("bash")
        .arg(script)
        .args(arguments)
        .env("BENCH_RESULTS", results)
        .output()
        .expect("bash starts");
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (text, output.status.success())
}

/// The words of the only line that starts with `start`.
fn row<'a>(text: &'a str, start: &[&str]) -> Vec<&'a str> {
    let mut rows = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.starts_with(start));
    let found = rows
        .next()
        .unwrap_or_else(|| panic!("no {start:?} in:\n{text}"));
    assert!(rows.next().is_none(), "two {start:?} in:\n{text}");
    found
}

fn two_labels() -> TempDir {
    let results = tempfile::tempdir().expect("a temporary directory");
    write_meta(results.path(), "old", "one");
    write_meta(results.path(), "new", "one");
    results
}

#[test]
fn marks_what_is_slower_or_faster_beyond_the_spread() {
    let results = two_labels();
    let at = results.path();
    for (workload, old, new) in [
        ("slower", (0.100, 0.002), (0.130, 0.002)),
        ("faster", (0.100, 0.002), (0.080, 0.002)),
        // Within what two runs of the same build differ by.
        ("close", (0.100, 0.001), (0.107, 0.001)),
        // Far apart, but so are the runs of each.
        ("shaky", (0.100, 0.020), (0.130, 0.020)),
    ] {
        write_script(at, "old", workload, &[timing("ponsh", old.0, old.1, 2e8)]);
        write_script(
            at,
            "new",
            workload,
            &[timing("ponsh", new.0, new.1, 2.02e8)],
        );
    }
    let (text, success) = compare(at, &["old", "new"]);
    assert!(success, "{text}");
    assert_eq!(
        row(&text, &["slower", "ponsh"]),
        [
            "slower", "ponsh", "100", "130", "+30%", "-", "+1%", "SLOWER"
        ]
    );
    assert_eq!(row(&text, &["faster", "ponsh"]).last(), Some(&"faster"));
    assert_eq!(row(&text, &["close", "ponsh"]).last(), Some(&"+1%"));
    assert_eq!(row(&text, &["shaky", "ponsh"]).last(), Some(&"+1%"));
    assert!(text.contains("4 compared: 1 slower, 1 faster"), "{text}");
}

#[test]
fn shows_how_the_other_shells_moved() {
    let results = two_labels();
    let at = results.path();
    let shells = |factor: f64| {
        [
            timing("zsh", 0.2 * factor, 0.001, 1e8),
            timing("bash", 0.1 * factor, 0.001, 1e8),
            timing("ponsh", 0.05 * factor, 0.0001, 1e8),
        ]
    };
    write_script(at, "old", "loop", &shells(1.0));
    write_script(at, "new", "loop", &shells(1.2));
    let (text, _) = compare(at, &["old", "new"]);
    assert_eq!(row(&text, &["loop", "ponsh"])[4..6], ["+20%", "+20%"]);
    assert!(!text.contains("zsh "), "the others have no rows:\n{text}");
}

#[test]
fn compares_the_interactive_times() {
    let results = two_labels();
    let at = results.path();
    write_interactive(at, "old", "ready", &[1000, 1010, 1020, 1030, 9000]);
    write_interactive(at, "new", "ready", &[1500, 1510, 1520, 1530, 1540]);
    let (text, _) = compare(at, &["old", "new"]);
    let words = row(&text, &["ready", "ponsh"]);
    assert_eq!(words[2..5], ["1.02", "1.52", "+49%"]);
    assert_eq!(words.last(), Some(&"SLOWER"));
}

#[test]
fn compares_the_counts_of_system_calls() {
    let results = two_labels();
    let at = results.path();
    for (label, calls) in [("old", 121), ("new", 125)] {
        let summary = format!("case\tsyscalls\texecve\tforks\nponsh-startup\t{calls}\t1\t1\n");
        fs::create_dir_all(at.join(label).join("syscalls")).expect("mkdir");
        fs::write(at.join(label).join("syscalls/summary.tsv"), summary).expect("write");
    }
    let (text, _) = compare(at, &["old", "new"]);
    assert_eq!(
        row(&text, &["ponsh-startup"]),
        ["ponsh-startup", "121", "125", "+4"]
    );
    fs::remove_dir_all(at.join("new/syscalls")).expect("rmdir");
    let (text, _) = compare(at, &["old", "new"]);
    assert!(text.contains("only in old: ponsh-startup"), "{text}");
}

#[test]
fn says_what_cannot_be_compared() {
    let results = two_labels();
    let at = results.path();
    write_meta(at, "new", "another");
    write_script(at, "old", "gone", &[timing("ponsh", 0.1, 0.001, 1e8)]);
    write_script(at, "new", "added", &[timing("ponsh", 0.1, 0.001, 1e8)]);
    let (text, success) = compare(at, &["old", "new"]);
    assert!(success, "{text}");
    assert!(text.contains("cpu differs: one, another"), "{text}");
    assert!(text.contains("only in old: gone ponsh"), "{text}");
    assert!(text.contains("only in new: added ponsh"), "{text}");
}

#[test]
fn fails_on_a_result_that_cannot_be_read() {
    let results = two_labels();
    let at = results.path();
    write_script(at, "old", "loop", &[timing("ponsh", 0.1, 0.001, 1e8)]);
    write_script(at, "new", "loop", &[timing("ponsh", 0.1, 0.001, 1e8)]);
    write_script(at, "new", "string", &[timing("ponsh", 0.1, 0.001, 1e8)]);
    fs::write(at.join("new/scripts/loop.json"), "{\"results\": [").expect("write");
    let (text, success) = compare(at, &["old", "new"]);
    assert!(!success, "{text}");
    assert!(text.contains("new/scripts/loop.json"), "{text}");
}

#[test]
fn takes_a_time_of_nothing() {
    let results = two_labels();
    let at = results.path();
    write_script(at, "old", "loop", &[timing("ponsh", 0.0, 0.0, 0.0)]);
    write_script(at, "new", "loop", &[timing("ponsh", 0.1, 0.0, 1e8)]);
    let (text, success) = compare(at, &["old", "new"]);
    assert!(success, "{text}");
    assert_eq!(row(&text, &["loop", "ponsh"])[4..], ["-", "-", "-"]);
}

#[test]
fn finds_the_results_from_another_directory() {
    let script = format!(
        "cd /; BENCH_RESULTS=tmp; source '{}/../../bench/lib.sh'; echo \"$results\"",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = Command::new("bash")
        .args(["-c", &script])
        .output()
        .expect("bash starts");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "//tmp\n");
}

#[test]
fn measures_other_shells_only_when_asked() {
    let shells = |setting: &str| {
        let script = format!(
            "{setting}; source '{}/../../bench/lib.sh'; echo \"${{shell_names[*]}}\"",
            env!("CARGO_MANIFEST_DIR")
        );
        let output = Command::new("bash")
            .args(["-c", &script])
            .env_remove("BENCH_SHELLS")
            .output()
            .expect("bash starts");
        let names = String::from_utf8_lossy(&output.stdout).into_owned();
        (names, output.status.success())
    };
    // Which builds of ponsh there are depends on what was built.
    let (alone, success) = shells(":");
    assert!(success);
    assert!(
        alone
            .split_whitespace()
            .all(|name| name.starts_with("ponsh")),
        "{alone}"
    );
    let (all, success) = shells("BENCH_SHELLS=all");
    assert!(success);
    let names: Vec<_> = all.split_whitespace().collect();
    assert!(names.starts_with(&["zsh", "bash"]), "{all}");
    let (_, success) = shells("BENCH_SHELLS=zsh");
    assert!(!success);
}

#[test]
fn shows_no_negative_zero() {
    let results = two_labels();
    let at = results.path();
    write_script(
        at,
        "old",
        "loop",
        &[timing("ponsh", 0.1000, 0.001, 1.000e8)],
    );
    write_script(
        at,
        "new",
        "loop",
        &[timing("ponsh", 0.0999, 0.001, 0.999e8)],
    );
    let (text, _) = compare(at, &["old", "new"]);
    assert_eq!(row(&text, &["loop", "ponsh"])[4..], ["0%", "-", "0%"]);
}

#[test]
fn refuses_a_label_without_results() {
    let results = two_labels();
    let (text, success) = compare(results.path(), &["old", "nosuch"]);
    assert!(!success);
    assert!(text.contains("no results are kept as nosuch"), "{text}");
}
