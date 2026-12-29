//! Runs a script in two shells and tells how what they do differs.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;
use std::{fmt, fs, io};

use crate::runner::{Output, Shell, run_script, work_dir};

/// What a script did that can be seen from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// What it wrote, and how it ended, or `None` if it did not end in time.
    pub output: Option<Output>,
    /// The files it left in its directory and below, but for the hidden ones. There are none
    /// if it did not end in time, as it was stopped anywhere.
    pub files: BTreeMap<String, Vec<u8>>,
}

/// `$0` in every script, which would otherwise tell the shells apart.
const NAME: &str = "sh";

/// Runs `script` in `shell`, in an empty directory, for `timeout` at most.
///
/// # Errors
///
/// Fails when the directory cannot be set up or the shell cannot be started.
pub fn observe(shell: &Shell, script: &str, timeout: Duration) -> io::Result<Observation> {
    let scratch = tempfile::tempdir()?;
    let output = run_script(shell, &[script, NAME], timeout, scratch.path())?;
    let mut files = BTreeMap::new();
    if output.is_some() {
        add_files(&work_dir(scratch.path()), "", &mut files)?;
    }
    Ok(Observation { output, files })
}

/// Adds the files in `directory` to `files`, with `prefix` in front of their names.
fn add_files(
    directory: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            add_files(&entry.path(), &format!("{path}/"), files)?;
        } else if kind.is_file() {
            // A pipe would keep the reader waiting.
            files.insert(path, fs::read(entry.path())?);
        }
    }
    Ok(())
}

/// The first thing in which two observations differ, the worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    /// The shell under test panicked.
    Panic,
    /// Only one of the shells came to an end.
    Hang,
    /// The exit status, or the signal.
    Status,
    /// The standard output.
    Stdout,
    /// The files that are left.
    Files,
    /// Whether there was an error message. What it says is each shell's own affair.
    Message,
}

impl Difference {
    const ALL: [Difference; 6] = [
        Difference::Panic,
        Difference::Hang,
        Difference::Status,
        Difference::Stdout,
        Difference::Files,
        Difference::Message,
    ];
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Difference::Panic => "panic",
            Difference::Hang => "hang",
            Difference::Status => "status",
            Difference::Stdout => "stdout",
            Difference::Files => "files",
            Difference::Message => "message",
        })
    }
}

/// How `tested` differs from `reference`, if it does.
#[must_use]
pub fn difference(reference: &Observation, tested: &Observation) -> Option<Difference> {
    let (expected, actual) = match (&reference.output, &tested.output) {
        (Some(expected), Some(actual)) => (expected, actual),
        (None, None) => return None,
        _ => return Some(Difference::Hang),
    };
    let panicked = |output: &Output| memchr::memmem::find(&output.stderr, b"panicked at").is_some();
    if panicked(actual) && !panicked(expected) {
        Some(Difference::Panic)
    } else if (expected.status, expected.signal) != (actual.status, actual.signal) {
        Some(Difference::Status)
    } else if expected.stdout != actual.stdout {
        Some(Difference::Stdout)
    } else if reference.files != tested.files {
        Some(Difference::Files)
    } else if expected.stderr.is_empty() != actual.stderr.is_empty() {
        Some(Difference::Message)
    } else {
        None
    }
}

/// What stands between two pieces of a script in a pattern of [`Known`].
const GAP: &str = " ... ";

/// The differences that are known, each with the reason why it stays.
///
/// A line that starts with `#` gives the reason for the patterns on the lines after it. A
/// pattern is a piece of a script that was cut down, with line breaks written as `\n`, or
/// several that come in that order with ` ... ` between them. With `^` in front, the first
/// piece is what the script starts with. With the name of a difference and `: ` in front of
/// all that, as in `status: set -u`, it is only for differences of that kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    patterns: Vec<Pattern>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pattern {
    /// The line as it is written.
    line: String,
    difference: Option<Difference>,
    at_start: bool,
    pieces: Vec<String>,
}

impl Pattern {
    fn new(line: &str) -> Pattern {
        let named = line.split_once(": ").and_then(|(name, rest)| {
            let mut kinds = Difference::ALL.into_iter();
            let kind = kinds.find(|kind| kind.to_string() == name)?;
            Some((kind, rest))
        });
        let (difference, rest) = match named {
            Some((kind, rest)) => (Some(kind), rest),
            None => (None, line),
        };
        let pieces = rest.strip_prefix('^');
        Pattern {
            line: line.to_owned(),
            difference,
            at_start: pieces.is_some(),
            pieces: pieces
                .unwrap_or(rest)
                .split(GAP)
                .map(str::to_owned)
                .collect(),
        }
    }

    fn matches(&self, script: &str) -> bool {
        let mut rest = script;
        self.pieces.iter().enumerate().all(|(at, piece)| {
            let after = if at == 0 && self.at_start {
                rest.strip_prefix(piece.as_str())
            } else {
                rest.split_once(piece).map(|(_, after)| after)
            };
            rest = after.unwrap_or_default();
            after.is_some()
        })
    }
}

impl FromStr for Known {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let lines = text.lines().map(str::trim);
        let patterns = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
        Ok(Known {
            patterns: patterns.map(Pattern::new).collect(),
        })
    }
}

impl Known {
    /// The first pattern for `difference` in `script`, as it is written. A panic and a hang
    /// are never known.
    #[must_use]
    pub fn cover(&self, script: &str, difference: Difference) -> Option<&str> {
        if matches!(difference, Difference::Panic | Difference::Hang) {
            return None;
        }
        let script = on_one_line(script);
        let mut patterns = self.patterns.iter();
        let found = patterns.find(|pattern| {
            pattern.difference.is_none_or(|kind| kind == difference) && pattern.matches(&script)
        })?;
        Some(&found.line)
    }
}

/// The script with its line breaks written as `\n`, as the patterns of [`Known`] have them.
#[must_use]
pub fn on_one_line(script: &str) -> String {
    script.replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);

    fn compare(script: &str, other: &str) -> Option<Difference> {
        let bash = Shell::new("bash");
        let see = |script| observe(&bash, script, TIMEOUT).expect("bash starts");
        difference(&see(script), &see(other))
    }

    #[test]
    fn the_worst_difference_is_told() {
        assert_eq!(compare("echo a > f", "echo a > f"), None);
        assert_eq!(compare("exit 1", "echo a"), Some(Difference::Status));
        assert_eq!(compare("echo a", "echo b > f"), Some(Difference::Stdout));
        assert_eq!(compare("echo a > f", "echo b > f"), Some(Difference::Files));
        assert_eq!(compare(":", "echo a >&2"), Some(Difference::Message));
        assert_eq!(compare("echo a >&2", "echo b >&2"), None);
        assert_eq!(
            compare(":", "echo x panicked at >&2"),
            Some(Difference::Panic)
        );
    }

    #[test]
    fn a_script_without_an_end_is_a_hang_whatever_it_wrote() {
        let bash = Shell::new("bash");
        let short = Duration::from_millis(300);
        let see = |script| observe(&bash, script, short).expect("bash starts");
        let endless = see("while :; do echo x >> out; done");
        assert_eq!(
            endless,
            Observation {
                output: None,
                files: BTreeMap::new()
            }
        );
        assert_eq!(difference(&see(":"), &endless), Some(Difference::Hang));
    }

    #[test]
    fn files_in_directories_count_and_signals_are_told_apart() {
        assert_eq!(
            compare("mkdir d; echo a > d/f", "mkdir d; echo b > d/f"),
            Some(Difference::Files)
        );
        assert_eq!(
            compare("kill -TERM $$", "kill -USR1 $$"),
            Some(Difference::Status)
        );
    }

    #[test]
    fn patterns_match_pieces_in_their_order() {
        let known: Known = "# why\nset -e ... exec\n\ntrap\\nx\nstatus: ^set -u\n"
            .parse()
            .expect("any text is a list");
        let covers = |script, kind| known.cover(script, kind).is_some();
        assert!(covers("set -e\ntrue\nexec nosuch", Difference::Stdout));
        assert!(!covers("exec nosuch\nset -e", Difference::Stdout));
        assert!(covers("trap\nx", Difference::Files));
        assert!(!covers("trap x", Difference::Files));
        assert!(covers("set -u\n:", Difference::Status));
        assert!(!covers("set -u\n:", Difference::Stdout));
        assert!(!covers(":\nset -u", Difference::Status));
        assert!(!covers("trap\nx", Difference::Hang));
        assert_eq!(Known::default().cover("anything", Difference::Status), None);
    }
}
