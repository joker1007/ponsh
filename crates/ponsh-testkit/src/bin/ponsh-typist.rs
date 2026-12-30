//! Types made-up sessions at a shell, and reports those after which it is not well, cut down
//! to what it takes.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Parser;
use ponsh_testkit::runner::Shell;
use ponsh_testkit::terminal::{Failure, Outcome, Trouble, play};
use ponsh_testkit::typing::Typing;
use rustix::process::{Resource, Rlimit, setrlimit};

/// How long sessions are still cut down when the time is over.
const GRACE: Duration = Duration::from_secs(30);

/// The exit status when the search itself failed, to tell it from one that found something.
const FAILED: u8 = 2;

/// How often a session that failed is typed again to see it fail [`ENOUGH`] times more. What
/// goes wrong may depend on which of two things comes first.
const AGAIN: usize = 20;
const ENOUGH: usize = 3;

/// How long the shell may take for anything when a session that failed is typed again. All
/// of that would be waited for in most of the tries.
const TIMEOUT_AGAIN: Duration = Duration::from_millis(1_500);

#[derive(Debug, Parser)]
#[command(about)]
struct Args {
    /// Shell command line to test, split on whitespace.
    #[arg(long, value_name = "COMMAND")]
    shell: String,
    /// How long to go on, in seconds.
    #[arg(long, default_value_t = 60)]
    seconds: u64,
    /// How many sessions to type at the same time.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u16).range(1..))]
    jobs: u16,
    /// Number of the first session. Without it the clock picks one.
    #[arg(long)]
    seed: Option<u64>,
    /// How many sessions to make up at most.
    #[arg(long, default_value_t = u64::MAX)]
    count: u64,
    /// How long the shell may take for anything it has to do, in milliseconds.
    #[arg(long, default_value_t = 5_000)]
    timeout_ms: u64,
}

struct Finding {
    seed: u64,
    failure: Failure,
    /// How often it failed, and how often it was typed again, before it was cut down.
    again: (usize, usize),
    times: usize,
}

struct Search {
    shell: Shell,
    timeout: Duration,
    /// When to stop cutting down.
    end: Instant,
}

impl Search {
    fn play(&self, typing: &Typing, timeout: Duration) -> Result<Outcome> {
        play(&self.shell, typing, timeout).with_context(|| format!("running {}", self.shell))
    }

    fn play_again(&self, typing: &Typing) -> Result<Option<Failure>> {
        let outcome = self.play(typing, self.timeout.min(TIMEOUT_AGAIN))?;
        Ok(outcome.failure)
    }

    /// Types `typing`, the session of `seed`, again after `failure`. Returns what is left of it
    /// and the failure.
    fn cut_down(&self, seed: u64, typing: Typing, failure: Failure) -> Result<(Typing, Finding)> {
        let (mut failed, mut played) = (0, 0);
        while failed < ENOUGH && played < AGAIN && Instant::now() < self.end {
            let same = |now: Failure| now.trouble == failure.trouble;
            failed += usize::from(self.play_again(&typing)?.is_some_and(same));
            played += 1;
        }
        // One that fails now and then has to be tried more often to be seen.
        let tries = if failed == played {
            failed.min(1)
        } else {
            (3 * played).checked_div(failed).unwrap_or(0).min(AGAIN)
        };
        let mut last = failure;
        let mut error = None;
        let small = if tries == 0 {
            typing
        } else {
            typing.shrink(|typing| {
                (0..tries).any(|_| {
                    if error.is_some() || Instant::now() > self.end {
                        return false;
                    }
                    match self.play_again(typing) {
                        Ok(Some(now)) if now.trouble == last.trouble => {
                            last = now;
                            true
                        }
                        Ok(_) => false,
                        Err(now) => {
                            error = Some(now);
                            false
                        }
                    }
                })
            })
        };
        if let Some(error) = error {
            return Err(error);
        }
        let finding = Finding {
            seed,
            failure: last,
            again: (failed, played),
            times: 1,
        };
        Ok((small, finding))
    }
}

/// The steps that took the interrupt key more than once, by their kind: how many there were,
/// and one of them.
type PressedAgain = BTreeMap<String, (usize, String)>;

/// By what is left of the session and what went wrong.
type Findings = BTreeMap<(Trouble, String), Finding>;

/// Keeps the system from collecting the cores of what the quit key ends, thousands of them.
fn keep_no_cores() -> Result<()> {
    // A limit of one byte, not of none, turns off a collector that the system pipes them to.
    let limit = Rlimit {
        current: Some(1),
        maximum: Some(1),
    };
    setrlimit(Resource::Core, limit).context("limiting the size of cores")
}

fn main() -> ExitCode {
    let done = keep_no_cores().and_then(|()| search(&Args::parse()));
    done.unwrap_or_else(|error| {
        eprintln!("ponsh-typist: {error:#}");
        ExitCode::from(FAILED)
    })
}

fn search(args: &Args) -> Result<ExitCode> {
    let deadline = Instant::now() + Duration::from_secs(args.seconds);
    let search = Search {
        shell: Shell::from_command_line(&args.shell).context("a shell needs a command")?,
        timeout: Duration::from_millis(args.timeout_ms),
        end: deadline + GRACE,
    };
    let first = match args.seed {
        Some(seed) => seed,
        None => SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() << 32,
    };
    let made = AtomicU64::new(0);
    let stopped = AtomicBool::new(false);
    let findings: Mutex<Findings> = Mutex::default();
    let pressed: Mutex<PressedAgain> = Mutex::default();
    let try_seed = |seed: u64| -> Result<()> {
        let typing = Typing::random(seed);
        let outcome = search.play(&typing, search.timeout)?;
        for step in outcome.pressed_again {
            let kind = step.split(':').next().unwrap_or_default().to_owned();
            let mut pressed = pressed.lock().expect("no worker panics");
            let one = || (0, format!("{step} (seed {seed})"));
            pressed.entry(kind).or_insert_with(one).0 += 1;
        }
        if let Some(failure) = outcome.failure {
            let (typing, finding) = search.cut_down(seed, typing, failure)?;
            let key = (finding.failure.trouble, typing.to_string());
            let mut findings = findings.lock().expect("no worker panics");
            findings
                .entry(key)
                .and_modify(|known| known.times += 1)
                .or_insert(finding);
        }
        Ok(())
    };
    let work = || -> Result<()> {
        while Instant::now() < deadline && !stopped.load(Ordering::Relaxed) {
            let number = made.fetch_add(1, Ordering::Relaxed);
            if number >= args.count {
                made.fetch_sub(1, Ordering::Relaxed);
                break;
            }
            let seed = first.wrapping_add(number);
            try_seed(seed)
                .with_context(|| format!("in the session of seed {seed}"))
                .inspect_err(|_| stopped.store(true, Ordering::Relaxed))?;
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

    let findings = findings.into_inner().expect("no worker panics");
    report(&findings);
    let pressed = pressed.into_inner().expect("no worker panics");
    for (kind, (times, one)) in &pressed {
        println!("{kind}: {times} steps took the interrupt key more than once, such as {one}");
    }
    println!(
        "{} sessions from seed {first}: {} failures",
        made.into_inner(),
        findings.len()
    );
    outcome?;
    Ok(if findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Shows the findings, the worst and shortest first.
fn report(findings: &Findings) {
    let mut findings: Vec<_> = findings.iter().collect();
    findings.sort_by_key(|((trouble, steps), _)| (*trouble, steps.len()));
    for ((trouble, steps), finding) in findings {
        println!(
            "#### {trouble} (seed {}, {} times, seen again in {} of {})",
            finding.seed, finding.times, finding.again.0, finding.again.1
        );
        print!("{steps}");
        println!(
            "  at step {}: {}",
            finding.failure.step + 1,
            finding.failure.detail
        );
        println!("  output: {:?}", finding.failure.output);
    }
}
