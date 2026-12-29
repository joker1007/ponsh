//! The `fc` builtin: lists commands of the history, or runs them again.

use std::fmt::Write as _;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use ponsh_history::History;

use super::{print, usage};
use crate::escape;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy, os_str};

const USAGE: &str = "usage: fc [-e ename] [-lnr] [first] [last] or fc -s [pat=rep] [command]";

/// How many commands `fc -l` lists when it is not told where to start.
const LISTED: usize = 16;

/// The order commands are taken in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    /// From the first that was named to the last.
    Asked,
    /// `-r`: the other way around.
    Turned,
}

/// What `fc` does with the commands it was pointed at.
enum Action {
    /// `-l`: writes them, with their numbers unless `bare`.
    List { bare: bool },
    /// `-s`: runs one of them again.
    Again,
    /// Hands them to an editor and runs what it leaves.
    Edit { editor: Option<Bytes> },
}

/// Reads the options of `args`: what to do, whether in the other order, and the operands.
/// `None` if the options are not ones `fc` has.
fn options(args: &[Bytes]) -> Option<(Action, Order, &[Bytes])> {
    let mut operands = &args[1..];
    let mut editor = None;
    let (mut listing, mut bare, mut again) = (false, false, false);
    let mut order = Order::Asked;
    while let Some((first, rest)) = operands.split_first() {
        // `-3` is a command of the history, not an option.
        let Some(letters) = first
            .strip_prefix(b"-")
            .filter(|letters| letters.first().is_some_and(|byte| !byte.is_ascii_digit()))
        else {
            break;
        };
        operands = rest;
        if letters == b"-" {
            break;
        }
        for (at, letter) in letters.iter().enumerate() {
            match letter {
                b'l' => listing = true,
                b'n' => bare = true,
                b'r' => order = Order::Turned,
                b's' => again = true,
                b'e' => {
                    // The name of the editor is the rest of the word, or the next word.
                    let name = match (&letters[at + 1..], operands.split_first()) {
                        ([], Some((name, rest))) => {
                            operands = rest;
                            name.as_slice()
                        }
                        ([], None) => return None,
                        (name, _) => name,
                    };
                    editor = Some(name.to_vec());
                    break;
                }
                _ => return None,
            }
        }
    }
    // An editor called `-` is the old way to ask for `-s`, which wins over `-l`.
    let action = if again || editor.as_deref() == Some(b"-") {
        Action::Again
    } else if listing {
        Action::List { bare }
    } else {
        Action::Edit { editor }
    };
    Some((action, order, operands))
}

pub(super) fn fc(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let Some((action, order, operands)) = options(args) else {
        return usage(shell, args, USAGE);
    };
    if let Err(error) = shell.history() {
        shell.report(format_args!("fc: {}", describe(&error)));
        return Ok(1);
    }
    let Some(history) = shell.history.as_ref().filter(|history| !history.is_empty()) else {
        // There is nothing to list, which is no failure, and nothing to run, which is one.
        if matches!(action, Action::List { .. }) {
            return Ok(0);
        }
        shell.report(format_args!("fc: no command found"));
        return Ok(1);
    };
    match action {
        Action::List { bare } => {
            let newest = history.len() - 1;
            let ends = match operands {
                [] => Some((newest.saturating_sub(LISTED - 1), newest)),
                [first] => position(history, first).map(|first| (first, newest)),
                [first, end, ..] => position(history, first).zip(position(history, end)),
            };
            let Some((first, end)) = ends else {
                shell.report(format_args!("fc: no command found"));
                return Ok(1);
            };
            let mut text = String::new();
            for at in span(first, end, order) {
                if !bare {
                    let _ = write!(text, "{}", at + 1);
                }
                let _ = writeln!(text, "\t {}", history.entries()[at].command);
            }
            Ok(print(shell, text.as_bytes()))
        }
        Action::Again => {
            // Every `old=new` in front is a change to make; what follows names the command.
            let changes = operands.iter().take_while(|word| word.contains(&b'='));
            let changes: Vec<_> = changes.map(|word| lossy(word)).collect();
            let found = match operands.get(changes.len()) {
                Some(name) => position(history, name),
                None => Some(history.len() - 1),
            };
            let Some(found) = found else {
                shell.report(format_args!("fc: no command found"));
                return Ok(1);
            };
            let mut command = history.entries()[found].command.clone();
            for change in &changes {
                if let Some((old, new)) = change.split_once('=').filter(|(old, _)| !old.is_empty())
                {
                    command = command.replace(old, new);
                }
            }
            run_again(shell, command)
        }
        Action::Edit { editor } => {
            let ends = match operands {
                [] => Some((history.len() - 1, history.len() - 1)),
                [first] => position(history, first).map(|first| (first, first)),
                [first, end, ..] => position(history, first).zip(position(history, end)),
            };
            let Some((first, end)) = ends else {
                shell.report(format_args!("fc: no command found"));
                return Ok(1);
            };
            let mut text = String::new();
            for at in span(first, end, order) {
                let _ = writeln!(text, "{}", history.entries()[at].command);
            }
            edit(shell, editor, &text)
        }
    }
}

/// The positions from `first` to `end` in the order they are asked for, or the other way
/// around.
fn span(first: usize, end: usize, order: Order) -> Vec<usize> {
    let mut positions: Vec<usize> = (first.min(end)..=first.max(end)).collect();
    if (first > end) != (order == Order::Turned) {
        positions.reverse();
    }
    positions
}

/// Where the command is that `word` names: a number counts from the oldest command, a
/// negative one back from the newest, and anything else is how the command starts. A number
/// beyond the history names its nearest end, as it does for bash.
fn position(history: &History, word: &[u8]) -> Option<usize> {
    let newest = history.len().checked_sub(1)?;
    let (back, digits) = match word.strip_prefix(b"-") {
        Some(digits) => (true, digits),
        None => (false, word),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return history.search_backward(&lossy(word), history.len());
    }
    // A number too large to read is beyond the history all the same.
    let number = std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<usize>().ok());
    let number = number.unwrap_or(usize::MAX);
    Some(match (back, number) {
        (_, 0) => newest,
        (false, number) => (number - 1).min(newest),
        (true, number) => newest.saturating_sub(number - 1),
    })
}

/// Shows `command`, runs it and has it remembered in the place of the `fc` that ran it.
fn run_again(shell: &mut Shell, command: String) -> Exec<i32> {
    if shell.line.rerunning {
        shell.report(format_args!("fc: a command that fc runs cannot run fc"));
        return Ok(1);
    }
    let shown = format!("{}\n", command.trim_end_matches('\n'));
    let _ = ponsh_sys::write_all(ponsh_sys::STDERR, shown.as_bytes());
    shell.line.rerunning = true;
    shell.status = 0;
    let started = std::time::SystemTime::now();
    let result = shell.run_text(command.as_bytes());
    shell.line.rerunning = false;
    shell.line.reran.push(command);
    if !shell.is_interactive() || shell.command_string || !shell.options.history {
        // Nobody adds the lines of a script or of `-c`, or those typed after
        // `set +o history`: the command is added here.
        let _ = shell.remember("", started);
    }
    result?;
    Ok(shell.status)
}

/// Has `text` edited in a file, and runs what the editor leaves there.
fn edit(shell: &mut Shell, editor: Option<Bytes>, text: &str) -> Exec<i32> {
    let editor = editor
        .or_else(|| shell.variable("FCEDIT").filter(|name| !name.is_empty()))
        .or_else(|| shell.variable("EDITOR").filter(|name| !name.is_empty()))
        .unwrap_or_else(|| b"vi".to_vec());
    let path = match scratch_file(shell, text) {
        Ok(path) => path,
        Err(error) => {
            shell.report(format_args!("fc: {}", describe(&error)));
            return Ok(1);
        }
    };
    // The editor is a command line of its own, as in `fc -e 'vim -u NONE'`.
    let quoted = escape::quote_single(path.as_os_str().as_encoded_bytes());
    shell.status = 0;
    let edited = shell.run_text(&[editor.as_slice(), b" ", &quoted].concat());
    let text = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    edited?;
    if shell.status != 0 {
        return Ok(1);
    }
    match text {
        Ok(text) if text.iter().all(u8::is_ascii_whitespace) => Ok(0),
        Ok(text) => run_again(shell, lossy(&text).into_owned()),
        Err(error) => {
            shell.report(format_args!("fc: {}", describe(&error)));
            Ok(1)
        }
    }
}

/// Writes `text` to a new file that only the user can read, and returns where it is.
fn scratch_file(shell: &Shell, text: &str) -> std::io::Result<PathBuf> {
    // A directory that is not there is not used, as it is not by bash.
    let directory = shell
        .variable("TMPDIR")
        .map(|name| PathBuf::from(os_str(&name)))
        .filter(|directory| directory.is_dir())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    for attempt in 0_u32.. {
        let path = directory.join(format!("ponsh-fc-{}-{attempt}", std::process::id()));
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match created {
            Ok(mut file) => {
                if let Err(error) = file.write_all(text.as_bytes()) {
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other("no name is free for a scratch file"))
}
