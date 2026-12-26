//! Reads a zsh history file and prints how many commands it holds, for comparison with what
//! zsh itself counts after `fc -R FILE`. With `--dump` the commands are written out, each
//! followed by a NUL byte, to compare them with what zsh read.

use std::io::Write as _;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let dump = args.first().is_some_and(|arg| arg == "--dump");
    if dump {
        args.remove(0);
    }
    let Some(path) = args.first() else {
        eprintln!("usage: zsh_import_check [--dump] FILE");
        return ExitCode::from(2);
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let entries = ponsh_history::zsh::parse(&bytes);
    if dump {
        let mut out = std::io::stdout().lock();
        for entry in &entries {
            let written = out
                .write_all(entry.command.as_bytes())
                .and_then(|()| out.write_all(&[0]));
            if written.is_err() {
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let replaced = entries
        .iter()
        .filter(|entry| entry.command.contains('\u{fffd}'))
        .count();
    let multiline = entries
        .iter()
        .filter(|entry| entry.command.contains('\n'))
        .count();
    let timed = entries.iter().filter(|entry| entry.started > 0).count();
    println!(
        "commands {} with-time {timed} multi-line {multiline} not-utf8 {replaced}",
        entries.len()
    );
    ExitCode::SUCCESS
}
