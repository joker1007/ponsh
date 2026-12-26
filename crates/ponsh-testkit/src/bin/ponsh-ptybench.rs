//! Measures the interactive latency of a shell by driving it through a pseudoterminal.
//!
//! Each run starts the shell twice. The first session times startup and then the steady state:
//! typing, running a command, and completing a word. The second session types a command before
//! the shell is ready, which times how long startup takes including any deferred loading.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use ponsh_testkit::pty::PtySession;
use ponsh_testkit::summary::{Summary, micros};
use serde::Serialize;

/// The limit for the shell to start.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
/// The limit for the shell to react to input.
const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the output must stay silent before startup counts as finished.
const STARTUP_QUIET: Duration = Duration::from_millis(300);
/// How long the output must stay silent before a redraw counts as finished.
const REDRAW_QUIET: Duration = Duration::from_millis(30);
/// How long the output must stay silent before completion counts as finished.
const COMPLETION_QUIET: Duration = Duration::from_millis(500);
/// The text typed to measure per-key latency.
const TYPED_TEXT: &[u8] = b"echo hello";
/// How many times a command is run per session to measure the round trip to the next prompt.
const ROUNDTRIPS: usize = 5;
/// Typed during startup. The arithmetic keeps the echo of the typing from matching the result.
///
/// Like every command the benchmark runs, it starts with a space so that shells configured to
/// skip such lines keep it out of the user's history.
const READY_COMMAND: &[u8] = b" echo __PONSH_READY_$((40+2))__\n";
/// Run to measure the round trip to the next prompt.
const NOOP_COMMAND: &[u8] = b" true\n";
const READY_OUTPUT: &[u8] = b"__PONSH_READY_42__";
const CTRL_C: &[u8] = b"\x03";
const CTRL_U: &[u8] = b"\x15";

#[derive(Debug, Parser)]
#[command(about)]
struct Args {
    /// Name of this configuration in the report.
    #[arg(long)]
    label: String,
    /// Number of times to start the shell.
    #[arg(long, default_value_t = 20)]
    runs: usize,
    /// Text that ends the prompt. Enables the first-prompt and command round-trip metrics.
    #[arg(long)]
    prompt_marker: Option<String>,
    /// Text to type before pressing Tab. Enables the completion metric.
    #[arg(long)]
    completion_input: Option<String>,
    /// Environment variable to set for the shell, as NAME=VALUE. Repeatable.
    #[arg(long = "env", value_name = "NAME=VALUE", value_parser = parse_assignment)]
    env: Vec<(String, String)>,
    /// Environment variable to remove from the shell's environment. Repeatable.
    #[arg(long = "unset-env", value_name = "NAME")]
    unset_env: Vec<String>,
    /// Write the JSON report to this file instead of standard output.
    #[arg(long)]
    output: Option<PathBuf>,
    /// Write the raw terminal output of a session that fails to this file.
    #[arg(long)]
    transcript: Option<PathBuf>,
    /// The shell command line, after "--".
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

/// Samples by metric name.
type Samples = BTreeMap<&'static str, Vec<Duration>>;

#[derive(Debug, Serialize)]
struct Report<'a> {
    label: &'a str,
    command: &'a [String],
    runs: usize,
    metrics: BTreeMap<&'static str, Metric>,
}

#[derive(Debug, Serialize)]
struct Metric {
    #[serde(flatten)]
    summary: Summary,
    samples_us: Vec<u64>,
}

fn parse_assignment(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((name, value)) if !name.is_empty() => Ok((name.to_owned(), value.to_owned())),
        _ => Err("expected NAME=VALUE".to_owned()),
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut samples = Samples::new();
    for run in 1..=args.runs {
        steady_state(&args, &mut samples)
            .with_context(|| format!("run {run}, steady-state session"))?;
        typeahead(&args, &mut samples).with_context(|| format!("run {run}, type-ahead session"))?;
    }

    let metrics = samples
        .into_iter()
        .filter_map(|(name, samples)| {
            let summary = Summary::from_samples(&samples)?;
            let samples_us = samples.into_iter().map(micros).collect();
            Some((
                name,
                Metric {
                    summary,
                    samples_us,
                },
            ))
        })
        .collect();
    let report = Report {
        label: &args.label,
        command: &args.command,
        runs: args.runs,
        metrics,
    };
    let json = serde_json::to_string_pretty(&report).context("serializing the report")?;
    match &args.output {
        Some(path) => {
            fs::write(path, json + "\n").with_context(|| format!("writing {}", path.display()))?;
        }
        None => println!("{json}"),
    }
    Ok(())
}

fn spawn(args: &Args) -> Result<(PtySession, Instant)> {
    let mut command = Command::new(&args.command[0]);
    command.args(&args.command[1..]);
    for name in &args.unset_env {
        command.env_remove(name);
    }
    for (name, value) in &args.env {
        command.env(name, value);
    }
    let started = Instant::now();
    let session =
        PtySession::spawn(command).with_context(|| format!("starting {}", args.command[0]))?;
    Ok((session, started))
}

/// Runs the steady-state measurements in a new session, keeping a transcript if they fail.
fn steady_state(args: &Args, samples: &mut Samples) -> Result<()> {
    let (mut session, started) = spawn(args)?;
    let result = measure_steady_state(args, &mut session, started, samples);
    if let (Err(_), Some(path)) = (&result, &args.transcript) {
        fs::write(path, session.output()).with_context(|| format!("writing {}", path.display()))?;
    }
    result
}

/// Times startup, then typing, command round trips and completion once the shell has settled.
fn measure_steady_state(
    args: &Args,
    session: &mut PtySession,
    started: Instant,
    samples: &mut Samples,
) -> Result<()> {
    let marker = args.prompt_marker.as_deref().map(str::as_bytes);
    let mut record = |name, duration| samples.entry(name).or_default().push(duration);

    let first_output = session
        .wait_for_output_past(0, STARTUP_TIMEOUT)
        .context("waiting for the first output")?;
    record(
        "first_output",
        first_output.saturating_duration_since(started),
    );
    if let Some(marker) = marker {
        let prompt = session
            .wait_for(marker, 0, STARTUP_TIMEOUT)
            .context("waiting for the first prompt")?;
        record("first_prompt", prompt.saturating_duration_since(started));
    }
    session
        .wait_until_quiet(STARTUP_QUIET, STARTUP_TIMEOUT)
        .context("waiting for startup to settle")?;

    for key in TYPED_TEXT {
        let len = session.output().len();
        let sent = Instant::now();
        session.send(&[*key])?;
        let first_byte = session
            .wait_for_output_past(len, STEP_TIMEOUT)
            .context("waiting for a key to echo")?;
        session
            .wait_until_quiet(REDRAW_QUIET, STEP_TIMEOUT)
            .context("waiting for a redraw to settle")?;
        record(
            "keystroke_first_byte",
            first_byte.saturating_duration_since(sent),
        );
        let settled = session.last_output_at().unwrap_or(first_byte);
        record("keystroke_settled", settled.saturating_duration_since(sent));
    }
    session.send(CTRL_U)?;
    session
        .wait_until_quiet(REDRAW_QUIET, STEP_TIMEOUT)
        .context("waiting for the line to clear")?;

    if let Some(marker) = marker {
        for _ in 0..ROUNDTRIPS {
            let len = session.output().len();
            let sent = Instant::now();
            session.send(NOOP_COMMAND)?;
            let prompt = session
                .wait_for(marker, len, STEP_TIMEOUT)
                .context("waiting for the next prompt")?;
            record("command_roundtrip", prompt.saturating_duration_since(sent));
            session
                .wait_until_quiet(REDRAW_QUIET, STEP_TIMEOUT)
                .context("waiting for the prompt to settle")?;
        }
    }

    if let Some(input) = &args.completion_input {
        session.send(input.as_bytes())?;
        session
            .wait_until_quiet(REDRAW_QUIET, STEP_TIMEOUT)
            .context("waiting for the completion input to echo")?;
        let len = session.output().len();
        let sent = Instant::now();
        session.send(b"\t")?;
        let first_byte = session
            .wait_for_output_past(len, STEP_TIMEOUT)
            .context("waiting for completion")?;
        // The shell redraws at once and again when the candidates arrive, so the answer is the
        // last output before a pause much longer than a completer takes to start.
        session
            .wait_until_quiet(COMPLETION_QUIET, STEP_TIMEOUT)
            .context("waiting for completion to settle")?;
        let settled = session.last_output_at().unwrap_or(first_byte);
        record("completion", settled.saturating_duration_since(sent));
        session.send(CTRL_C)?;
    }
    Ok(())
}

/// Times startup as a user experiences it: from launch until a command typed at once has run.
fn typeahead(args: &Args, samples: &mut Samples) -> Result<()> {
    let (mut session, started) = spawn(args)?;
    session.send(READY_COMMAND)?;
    let ready = session
        .wait_for(READY_OUTPUT, 0, STARTUP_TIMEOUT)
        .context("waiting for the typed-ahead command")?;
    samples
        .entry("ready")
        .or_default()
        .push(ready.saturating_duration_since(started));
    Ok(())
}
