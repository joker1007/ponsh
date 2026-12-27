//! The `history` builtin.

use std::fmt::Write as _;
use std::io::Write as _;

use ponsh_history::{Entry, History};

use super::{print, usage};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy, os_str, parse_int};

const USAGE: &str = "usage: history [-cw] [-d offset|start-end] [n] | history -p arg ... | \
                     history -s arg ... | history import --zsh file | \
                     history export --bash [file]";

pub(super) fn history(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let operands = &args[1..];
    if let Err(error) = shell.history() {
        shell.report(format_args!("history: {}", describe(&error)));
        return Ok(1);
    }
    let words = |operands: &[Bytes]| -> Vec<String> {
        operands
            .iter()
            .map(|word| lossy(word).into_owned())
            .collect()
    };
    match operands.first().map(Vec::as_slice) {
        None => list(shell, usize::MAX),
        Some(b"-c") => {
            if let Some(history) = &mut shell.history {
                history.clear();
            }
            Ok(0)
        }
        Some(b"-d") => match &operands[1..] {
            [positions] => delete(shell, positions),
            _ => usage(shell, args, USAGE),
        },
        // The file is appended to as commands run: there is nothing to read or append.
        Some(b"-a" | b"-n" | b"-r") => Ok(0),
        Some(b"-w") => {
            let written = shell.history().and_then(History::write);
            if let Err(error) = written {
                shell.report(format_args!(
                    "history: cannot write the file anew: {}",
                    describe(&error)
                ));
                return Ok(1);
            }
            Ok(0)
        }
        Some(b"-s") => {
            // Without a time the command would be the oldest of all in the next shell.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let command = words(&operands[1..]).join(" ");
            // What a typed line would be kept out for keeps this command out as well.
            if shell.hides_from_history(&command) {
                return Ok(0);
            }
            let entry = Entry {
                started: now.map_or(0, |now| i64::try_from(now.as_secs()).unwrap_or(i64::MAX)),
                ..Entry::new(command)
            };
            let added = shell.history().and_then(|history| history.add(entry));
            Ok(i32::from(added.is_err()))
        }
        Some(b"-p") => {
            let mut text = String::new();
            for line in words(&operands[1..]) {
                let expanded = shell.history.as_ref().map(|history| history.expand(&line));
                match expanded {
                    Some(Ok(Some(expansion))) => {
                        let _ = writeln!(text, "{}", expansion.line);
                    }
                    Some(Err(error)) => {
                        shell.report(format_args!("history: {error}"));
                        return Ok(1);
                    }
                    _ => {
                        let _ = writeln!(text, "{line}");
                    }
                }
            }
            Ok(print(shell, text.as_bytes()))
        }
        Some(b"import") => match &operands[1..] {
            [flag, path] if flag == b"--zsh" => import_zsh(shell, path),
            _ => usage(shell, args, USAGE),
        },
        Some(b"export") => match &operands[1..] {
            [flag, rest @ ..] if flag == b"--bash" && rest.len() <= 1 => {
                export_bash(shell, rest.first().map(Vec::as_slice))
            }
            _ => usage(shell, args, USAGE),
        },
        Some(count) => match parse_int(count).and_then(|count| usize::try_from(count).ok()) {
            Some(count) if operands.len() == 1 => list(shell, count),
            _ => usage(shell, args, USAGE),
        },
    }
}

/// `history -d`: forgets the command at a position, or those from one position to
/// another. A position counts from the oldest command, a negative one back from the newest.
fn delete(shell: &mut Shell, positions: &[u8]) -> Exec<i32> {
    let Some(history) = &mut shell.history else {
        return Ok(0);
    };
    let length = history.len();
    let position = |word: &[u8]| -> Option<usize> {
        let number = parse_int(word)?;
        let back = usize::try_from(number.unsigned_abs()).ok()?;
        match number {
            1.. => Some(back - 1).filter(|&at| at < length),
            0 => None,
            _ => length.checked_sub(back),
        }
    };
    // In `3-5` and `-3--1` the dash that parts the two is the first that leaves a number
    // on either side of it.
    let parted = || {
        let mut dashes = (1..positions.len()).filter(|&at| positions[at] == b'-');
        dashes.find_map(|at| {
            let (first, last) = (&positions[..at], &positions[at + 1..]);
            parse_int(first)?;
            parse_int(last)?;
            Some((position(first)?, position(last)?))
        })
    };
    let range = match parse_int(positions) {
        Some(_) => position(positions).map(|at| at..at + 1),
        None => parted()
            .filter(|(first, last)| first <= last)
            .map(|(first, last)| first..last + 1),
    };
    let Some(range) = range else {
        let positions = lossy(positions);
        shell.report(format_args!(
            "history: {positions}: history position out of range"
        ));
        return Ok(1);
    };
    if let Err(error) = history.delete(range) {
        shell.report(format_args!(
            "history: cannot write the file anew: {}",
            describe(&error)
        ));
        return Ok(1);
    }
    Ok(0)
}

/// Prints the last `count` commands with their numbers.
fn list(shell: &Shell, count: usize) -> Exec<i32> {
    let Some(history) = &shell.history else {
        return Ok(0);
    };
    let mut text = String::new();
    let skipped = history.len().saturating_sub(count);
    for (index, entry) in history.entries().iter().enumerate().skip(skipped) {
        let _ = writeln!(text, "{:>5}  {}", index + 1, entry.command);
    }
    Ok(print(shell, text.as_bytes()))
}

fn import_zsh(shell: &mut Shell, path: &[u8]) -> Exec<i32> {
    let imported = std::fs::read(os_str(path)).and_then(|bytes| {
        let entries = ponsh_history::zsh::parse(&bytes);
        let added = shell.history()?.import(&entries)?;
        Ok((entries.len(), added))
    });
    match imported {
        Ok((read, added)) => {
            let text = format!("{read} commands read, {added} added\n");
            Ok(print(shell, text.as_bytes()))
        }
        Err(error) => {
            shell.report(format_args!(
                "history: {}: {}",
                lossy(path),
                describe(&error)
            ));
            Ok(1)
        }
    }
}

fn export_bash(shell: &mut Shell, path: Option<&[u8]>) -> Exec<i32> {
    let mut text = Vec::new();
    if let Some(history) = &shell.history {
        // Writing to memory does not fail.
        let _ = history.write_bash(&mut text);
    }
    let Some(path) = path else {
        return Ok(print(shell, &text));
    };
    let written = std::fs::File::create(os_str(path)).and_then(|mut file| file.write_all(&text));
    if let Err(error) = written {
        shell.report(format_args!(
            "history: {}: {}",
            lossy(path),
            describe(&error)
        ));
        return Ok(1);
    }
    Ok(0)
}
