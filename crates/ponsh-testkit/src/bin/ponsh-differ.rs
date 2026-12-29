//! Runs made-up scripts in bash and in another shell, and reports those that differ, cut down
//! to what makes the difference.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Parser;
use ponsh_testkit::differ::{Difference, Known, Observation, difference, observe, on_one_line};
use ponsh_testkit::runner::Shell;
use ponsh_testkit::script::Script;

/// How long scripts are still cut down when the time is over.
const GRACE: Duration = Duration::from_secs(15);

/// The exit status when the search itself failed, to tell it from one that found something.
const FAILED: u8 = 2;

/// How much of an output the report shows.
const SHOWN: usize = 300;

/// How often a difference has to show again before it counts.
const CONFIRMATIONS: usize = 2;

#[derive(Debug, Parser)]
#[command(about)]
struct Args {
    /// Shell command line to test, split on whitespace.
    #[arg(long, value_name = "COMMAND")]
    shell: String,
    /// Shell command line that shows what is right.
    #[arg(long, value_name = "COMMAND", default_value = "bash")]
    reference: String,
    /// How long to go on, in seconds.
    #[arg(long, default_value_t = 60)]
    seconds: u64,
    /// How many scripts to run at the same time.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
    /// Number of the first script. Without it the clock picks one.
    #[arg(long)]
    seed: Option<u64>,
    /// How many scripts to make up at most.
    #[arg(long, default_value_t = u64::MAX)]
    count: u64,
    /// Time limit for one script, in milliseconds.
    #[arg(long, default_value_t = 2_000)]
    timeout_ms: u64,
    /// File with the differences that are known.
    #[arg(long)]
    known: Option<PathBuf>,
}

struct Finding {
    difference: Difference,
    seed: u64,
    times: usize,
}

struct Search {
    reference: Shell,
    tested: Shell,
    timeout: Duration,
    known: Known,
    /// When to stop cutting down.
    end: Instant,
}

/// What came of one script.
enum Trial {
    Same,
    /// The shells differ in a way that is known; the pattern that says so.
    Known(String),
    /// They differ in this way on the script that is left.
    New(String, Difference),
}

impl Search {
    /// What the reference and the tested shell do.
    fn observations(&self, script: &str) -> Result<(Observation, Observation)> {
        let run = |shell: &Shell| {
            observe(shell, script, self.timeout).with_context(|| format!("running {shell}"))
        };
        Ok((run(&self.reference)?, run(&self.tested)?))
    }

    /// How the shells differ on `script`, if they do so every time.
    fn compare(&self, script: &str) -> Result<Option<Difference>> {
        let first = self.observations(script)?;
        if first.0.output.is_none() {
            // Nothing is to be learned from a script that has no end.
            return Ok(None);
        }
        let found = difference(&first.0, &first.1);
        if found.is_some() {
            for _ in 0..CONFIRMATIONS {
                // Neither may depend on which of its processes comes first.
                let again = self.observations(script)?;
                let same = |one, other| difference(one, other).is_none();
                if !same(&first.0, &again.0) || !same(&first.1, &again.1) {
                    return Ok(None);
                }
            }
        }
        Ok(found)
    }

    /// Cuts `script` down while it shows `found` and `wanted` holds for its text.
    fn shrink(
        &self,
        script: Script,
        found: Difference,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<String> {
        let mut failure = None;
        let small = script.shrink(|text| {
            if failure.is_some() || Instant::now() > self.end || !wanted(text) {
                return false;
            }
            match self.compare(text) {
                Ok(now) => now == Some(found),
                Err(error) => {
                    failure = Some(error);
                    false
                }
            }
        });
        match failure {
            Some(error) => Err(error),
            None => Ok(small.text()),
        }
    }

    fn try_seed(&self, seed: u64) -> Result<Trial> {
        let script = Script::random(seed);
        let Some(found) = self.compare(&script.text())? else {
            return Ok(Trial::Same);
        };
        let small = self.shrink(script.clone(), found, |_| true)?;
        let Some(pattern) = self.known.cover(&small, found) else {
            return Ok(Trial::New(small, found));
        };
        // The script may show something else as well, which the known one got in front of.
        let is_new = |text: &str| self.known.cover(text, found).is_none();
        if is_new(&script.text()) {
            let other = self.shrink(script, found, is_new)?;
            return Ok(Trial::New(other, found));
        }
        Ok(Trial::Known(pattern.to_owned()))
    }
}

/// What the workers found so far.
#[derive(Default)]
struct Results {
    /// By the script that is left.
    findings: BTreeMap<String, Finding>,
    /// How often each pattern matched.
    known: BTreeMap<String, usize>,
}

fn main() -> ExitCode {
    search(&Args::parse()).unwrap_or_else(|error| {
        eprintln!("ponsh-differ: {error:#}");
        ExitCode::from(FAILED)
    })
}

fn search(args: &Args) -> Result<ExitCode> {
    let shell = |line: &str| Shell::from_command_line(line).context("a shell needs a command");
    let known = match &args.known {
        Some(path) => fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?
            .parse()?,
        None => Known::default(),
    };
    let deadline = Instant::now() + Duration::from_secs(args.seconds);
    let search = Search {
        reference: shell(&args.reference)?,
        tested: shell(&args.shell)?,
        timeout: Duration::from_millis(args.timeout_ms),
        known,
        end: deadline + GRACE,
    };
    let first = match args.seed {
        Some(seed) => seed,
        None => SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() << 32,
    };
    let made = AtomicU64::new(0);
    let stopped = AtomicBool::new(false);
    let results: Mutex<Results> = Mutex::default();
    let work = || -> Result<()> {
        while Instant::now() < deadline && !stopped.load(Ordering::Relaxed) {
            let number = made.fetch_add(1, Ordering::Relaxed);
            if number >= args.count {
                made.fetch_sub(1, Ordering::Relaxed);
                break;
            }
            let seed = first.wrapping_add(number);
            let trial = search
                .try_seed(seed)
                .inspect_err(|_| stopped.store(true, Ordering::Relaxed))?;
            let mut results = results.lock().expect("no worker panics");
            match trial {
                Trial::Same => {}
                Trial::Known(pattern) => *results.known.entry(pattern).or_default() += 1,
                Trial::New(script, difference) => {
                    let finding = results.findings.entry(script).or_insert(Finding {
                        difference,
                        seed,
                        times: 0,
                    });
                    finding.times += 1;
                    finding.seed = finding.seed.min(seed);
                }
            }
        }
        Ok(())
    };
    let outcome = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..args.jobs).map(|_| scope.spawn(work)).collect();
        // Every worker is waited for, and the first error is kept.
        let ends = workers.into_iter().map(|worker| match worker.join() {
            Ok(result) => result,
            Err(_) => bail!("a worker panicked"),
        });
        ends.fold(Ok(()), Result::and)
    });

    let results = results.into_inner().expect("no worker panics");
    let reported = report(&search, &results);
    println!(
        "{} scripts from seed {first}: {} differences, and {} that are known",
        made.into_inner(),
        results.findings.len(),
        results.known.values().sum::<usize>()
    );
    outcome.and(reported)?;
    Ok(if results.findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Shows how often each pattern matched, and the findings, the worst and shortest first.
fn report(search: &Search, results: &Results) -> Result<()> {
    for (pattern, times) in &results.known {
        println!("known, {times} times: {pattern}");
    }
    let mut findings: Vec<_> = results.findings.iter().collect();
    findings.sort_by_key(|(script, finding)| (finding.difference, script.len()));
    for (script, finding) in findings {
        println!(
            "#### {} (seed {}, {} times)",
            finding.difference, finding.seed, finding.times
        );
        println!("{}", on_one_line(script));
        let (expected, actual) = search.observations(script)?;
        println!("  {}: {}", search.reference, Shown(&expected));
        println!("  {}: {}", search.tested, Shown(&actual));
    }
    Ok(())
}

/// An observation on one line.
struct Shown<'a>(&'a Observation);

impl std::fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(output) = &self.0.output else {
            return f.write_str("did not end");
        };
        match output.status {
            Some(status) => write!(f, "{status}")?,
            None => f.write_str("signal")?,
        }
        write!(f, " {:?}", cut(&output.stdout))?;
        if !output.stderr.is_empty() {
            write!(f, " 2>{:?}", cut(&output.stderr))?;
        }
        for (name, text) in &self.0.files {
            write!(f, " {name}={:?}", cut(text))?;
        }
        Ok(())
    }
}

/// The start of `text`, with a mark if there is more.
fn cut(text: &[u8]) -> String {
    let start = &text[..text.len().min(SHOWN)];
    let mut shown = String::from_utf8_lossy(start).into_owned();
    if start.len() < text.len() {
        shown.push('…');
    }
    shown
}
