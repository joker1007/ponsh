//! Runs spec test files against one or more shells and reports the cases that fail.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Parser;
use ponsh_testkit::runner::{Outcome, Output, Shell, run_case};
use ponsh_testkit::spec::{Dialect, SpecCase, SpecFile};

#[derive(Debug, Parser)]
#[command(about)]
struct Args {
    /// Shell command line to test, split on whitespace, for example "bash --norc". Repeatable.
    #[arg(long = "shell", value_name = "COMMAND", required = true)]
    shells: Vec<String>,
    /// Dialect the shells speak. Files that need more are skipped.
    #[arg(long, default_value_t = Dialect::Bash)]
    dialect: Dialect,
    /// Time limit for one case, in milliseconds.
    #[arg(long, default_value_t = 10_000)]
    timeout_ms: u64,
    /// Spec files to run.
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

#[derive(Debug, Default)]
struct Tally {
    passed: usize,
    failed: usize,
}

fn main() -> Result<ExitCode> {
    let args = Args::parse();
    let timeout = Duration::from_millis(args.timeout_ms);

    let mut files = Vec::new();
    let mut skipped = 0;
    for path in &args.files {
        let file = load(path)?;
        if args.dialect.supports(file.dialect) {
            files.push((path.as_path(), file));
        } else {
            skipped += file.cases.len();
        }
    }

    let mut all_passed = true;
    for line in &args.shells {
        let Some(shell) = Shell::from_command_line(line) else {
            bail!("--shell needs a command");
        };
        let mut tally = Tally::default();
        for (path, file) in &files {
            for case in &file.cases {
                let outcome =
                    run_case(&shell, case, timeout).with_context(|| format!("running {shell}"))?;
                if outcome.is_pass() {
                    tally.passed += 1;
                } else {
                    tally.failed += 1;
                    report(path, case, &outcome);
                }
            }
        }
        println!(
            "{shell}: {} passed, {} failed, {skipped} skipped",
            tally.passed, tally.failed
        );
        all_passed &= tally.failed == 0;
    }
    Ok(if all_passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn load(path: &Path) -> Result<SpecFile> {
    let source = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    source
        .parse()
        .with_context(|| format!("parsing {}", path.display()))
}

fn report(path: &Path, case: &SpecCase, outcome: &Outcome) {
    println!("FAIL {}:{} {}", path.display(), case.line, case.name);
    match outcome {
        Outcome::Pass => {}
        Outcome::TimedOut => println!("  timed out"),
        Outcome::Fail(Output {
            stdout,
            stderr,
            status,
            ..
        }) => {
            if let Some(expected) = &case.expected.stdout {
                println!("  expected stdout: {expected:?}");
            }
            println!("  actual stdout:   {:?}", String::from_utf8_lossy(stdout));
            let actual = status.map_or_else(|| "a signal".to_owned(), |code| code.to_string());
            println!(
                "  expected status {}, actual {actual}",
                case.expected.status
            );
            if !stderr.is_empty() {
                println!("  stderr: {:?}", String::from_utf8_lossy(stderr));
            }
        }
    }
}
