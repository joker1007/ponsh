//! What the Tab key makes of the word before the cursor. The words come from the shell
//! itself for what it knows best, from the program carapace, from what `complete` has
//! set up as in bash, and at last from the names of files.

use std::collections::HashSet;
use std::io;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use ponsh_complete::colors::{FileKind, LsColors};
use ponsh_complete::parse::{self, Role};
use ponsh_complete::{Candidate, Completion, End, Quoting, carapace, matcher};
use ponsh_interp::{CommandWord, Origin, Shell, Source};

/// How long carapace is waited for, in milliseconds, unless `PONSH_COMPLETE_WAIT` says
/// otherwise.
const DEFAULT_WAIT: u64 = 3000;

/// How many aliases and commands that take a command are looked through to find the
/// command whose argument is completed.
const MAX_DEPTH: usize = 8;

/// Commands whose arguments are a command with its arguments.
const TAKES_COMMAND: &[&str] = &["command", "builtin", "exec", "nohup", "noglob", "nocorrect"];

/// Which files are wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Any,
    Directories,
}

/// A word that is completed, as far as it is typed.
#[derive(Debug, Clone, Copy)]
struct Typed<'a> {
    /// The word without its quoting.
    text: &'a str,
    /// Where in the line the text starts that a candidate takes the place of.
    start: usize,
    /// How much of the text is a reference to a variable that the word starts with.
    reference: usize,
}

impl<'a> Typed<'a> {
    fn of(line: &'a parse::Line) -> Self {
        Typed {
            text: &line.current,
            start: line.start,
            reference: line.reference,
        }
    }

    /// The value of the variable that the word starts with a reference to, if a path
    /// follows the reference and the variable holds something.
    fn referred(self, shell: &Shell) -> Option<String> {
        let (reference, rest) = self.text.split_at_checked(self.reference)?;
        let name = reference.strip_prefix('$')?;
        let braced = name
            .strip_prefix('{')
            .and_then(|name| name.strip_suffix('}'));
        let value = text_of(shell, braced.unwrap_or(name))?;
        (rest.starts_with('/') && !value.is_empty()).then_some(value)
    }
}

/// Where the words for a command are looked for, in turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// What the shell knows itself.
    Shell,
    Carapace,
    /// What `complete` has set up.
    Programmed,
    Files,
}

/// Makes completions, and keeps what it has found out between them.
#[derive(Debug, Default)]
pub(crate) struct Completer {
    /// The commands carapace has words for, once it was asked.
    known: Option<HashSet<String>>,
    /// The value of `LS_COLORS` that was read last, with what it says.
    colors: Option<(Vec<u8>, LsColors)>,
}

fn text_of(shell: &Shell, name: &str) -> Option<String> {
    let value = shell.variable(name)?;
    Some(String::from_utf8_lossy(&value).into_owned())
}

/// Everything `child` writes, if it ends within `limit`.
fn output_within(child: &mut Child, limit: Duration) -> Option<Vec<u8>> {
    let fd = child.stdout.as_ref()?.as_raw_fd();
    let end = Instant::now() + limit;
    let mut output = Vec::new();
    let mut bytes = [0_u8; 8192];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        match ponsh_sys::wait_readable(&[fd], Some(left)) {
            Ok(ready) if ready[0] => match ponsh_sys::read_once(fd, &mut bytes) {
                Ok(0) => return Some(output),
                Ok(count) => output.extend_from_slice(&bytes[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            },
            // A signal, such as the one for a child that ended, or nothing yet.
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// What came of asking carapace.
enum Asked {
    /// What it wrote.
    Answered(String),
    /// It could not be started.
    Missing,
    /// It did not end in time.
    Late,
}

impl Completer {
    /// Runs carapace with `args`.
    fn carapace(shell: &Shell, args: &[&str]) -> Asked {
        let wait = text_of(shell, "PONSH_COMPLETE_WAIT").and_then(|wait| wait.parse().ok());
        let mut command = Command::new("carapace");
        command
            .args(args)
            .env_clear()
            .envs(shell.exported())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let Ok(mut child) = ponsh_sys::with_default_signals(&mut command).spawn() else {
            return Asked::Missing;
        };
        let limit = Duration::from_millis(wait.unwrap_or(DEFAULT_WAIT));
        let output = output_within(&mut child, limit);
        if output.is_none() {
            let _ = child.kill();
        }
        // The shell may have collected it with its own children already.
        let _ = child.wait();
        match output {
            Some(output) => Asked::Answered(String::from_utf8_lossy(&output).into_owned()),
            None => Asked::Late,
        }
    }

    /// Whether carapace has words for the command `name`. What it lists is asked for
    /// once; an answer that did not come in time is asked for again the next time.
    fn knows(&mut self, shell: &Shell, name: &str) -> bool {
        if self.known.is_none() {
            let listing = match Self::carapace(shell, &["--list"]) {
                Asked::Answered(listing) => listing,
                Asked::Missing => String::new(),
                Asked::Late => return false,
            };
            self.known = Some(carapace::commands(&listing).into_iter().collect());
        }
        self.known
            .as_ref()
            .is_some_and(|known| known.contains(name))
    }

    fn colors(&mut self, shell: &Shell) -> &LsColors {
        let value = shell.variable("LS_COLORS").unwrap_or_default();
        if self.colors.as_ref().is_none_or(|(read, _)| *read != value) {
            let colors = LsColors::parse(&String::from_utf8_lossy(&value));
            self.colors = Some((value, colors));
        }
        &self.colors.get_or_insert_default().1
    }

    /// The directory that `typed` names, which is the part of a word up to its last slash.
    fn directory(shell: &Shell, typed: &str) -> PathBuf {
        match typed.strip_prefix("~/") {
            Some(rest) => Path::new(&text_of(shell, "HOME").unwrap_or_default()).join(rest),
            None if typed.is_empty() => PathBuf::from("."),
            None => PathBuf::from(typed),
        }
    }

    /// A candidate for the file `name` in `directory`, written after `typed`.
    fn file(&mut self, shell: &Shell, directory: &Path, typed: &str, name: &str) -> Candidate {
        let path = directory.join(name);
        let linked = path.symlink_metadata().is_ok_and(|file| file.is_symlink());
        let kind = match path.metadata() {
            Ok(file) if file.is_dir() => FileKind::Directory,
            _ if linked => FileKind::Link,
            Ok(file) => {
                use std::os::unix::fs::PermissionsExt as _;
                if file.permissions().mode() & 0o111 == 0 {
                    FileKind::Plain
                } else {
                    FileKind::Executable
                }
            }
            Err(_) => FileKind::Plain,
        };
        let slash = if kind == FileKind::Directory { "/" } else { "" };
        Candidate {
            value: format!("{typed}{name}{slash}"),
            display: format!("{name}{slash}"),
            style: self.colors(shell).style(name, kind).to_owned(),
            end: if kind == FileKind::Directory {
                End::Open
            } else {
                End::Space
            },
            ..Candidate::default()
        }
    }

    /// The files that `word` can become. A variable that it starts with a reference to is
    /// looked into, and stays a reference in what is written.
    fn files(&mut self, shell: &Shell, word: Typed, wanted: Wanted) -> Completion {
        let Typed {
            text: current,
            start,
            reference,
        } = word;
        let cut = current.rfind('/').map_or(0, |slash| slash + 1);
        let (typed, prefix) = current.split_at(cut);
        let referred = word.referred(shell);
        let directory = match &referred {
            Some(value) => PathBuf::from(format!("{value}{}", &typed[reference..])),
            None => Self::directory(shell, typed),
        };
        let mut names: Vec<String> = std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| prefix.starts_with('.') || !name.starts_with('.'))
            .collect();
        names.sort_unstable();
        let fitting = matcher::best(names.iter().map(String::as_str), prefix);
        let candidates = fitting
            .into_iter()
            .map(|index| self.file(shell, &directory, typed, &names[index]));
        let candidates =
            candidates.filter(|candidate| wanted == Wanted::Any || candidate.end == End::Open);
        Completion {
            start,
            quoting: if referred.is_some() {
                Quoting::ShellAfterReference(reference)
            } else if typed.starts_with('~') {
                Quoting::ShellAfterTilde
            } else {
                Quoting::Shell
            },
            candidates: candidates.collect(),
        }
    }

    /// The names in `names` that `current` can become. Each comes with what it is.
    fn names(names: &[(String, String)], current: &str, start: usize, tag: &str) -> Completion {
        let fitting = matcher::best(names.iter().map(|(name, _)| name.as_str()), current);
        let candidates = fitting.into_iter().map(|index| {
            let (name, description) = &names[index];
            Candidate::new(name.clone())
                .described(description.clone())
                .tagged(tag)
        });
        Completion {
            start,
            quoting: Quoting::Shell,
            candidates: candidates.collect(),
        }
    }

    /// The commands that `current` can become.
    fn commands(&mut self, shell: &mut Shell, word: Typed) -> Completion {
        let Typed {
            text: current,
            start,
            ..
        } = word;
        if current.contains('/') {
            return self.files(shell, word, Wanted::Any);
        }
        let names = shell.command_names();
        let fitting = matcher::best(names.iter().map(|(name, _)| name.as_str()), current);
        let candidates = fitting.into_iter().map(|index| {
            let (name, kind) = &names[index];
            let (tag, description) = match kind {
                CommandWord::Alias => ("alias", shell.alias(name).unwrap_or_default()),
                CommandWord::Function => ("function", String::new()),
                CommandWord::Builtin => ("builtin", String::new()),
                CommandWord::Keyword => ("keyword", String::new()),
                CommandWord::Program => ("command", String::new()),
            };
            Candidate::new(name.clone())
                .described(description)
                .tagged(tag)
        });
        Completion {
            start,
            quoting: Quoting::Shell,
            candidates: candidates.collect(),
        }
    }

    fn variables(shell: &Shell, current: &str, start: usize) -> Completion {
        let names = shell.variable_names();
        let fitting = matcher::best(names.iter().map(String::as_str), current);
        let candidates = fitting.into_iter().map(|index| {
            let value = text_of(shell, &names[index]).unwrap_or_default();
            let shown: String = value.chars().take(60).collect();
            let mut candidate = Candidate::new(names[index].clone()).described(shown);
            candidate.end = End::Open;
            candidate
        });
        Completion {
            start,
            quoting: Quoting::Plain,
            candidates: candidates.collect(),
        }
    }

    /// What the shell knows itself about the arguments of the command `name`.
    fn of_shell(&mut self, shell: &mut Shell, name: &str, word: Typed) -> Option<Completion> {
        let Typed {
            text: current,
            start,
            ..
        } = word;
        Some(match name {
            "cd" | "pushd" | "rmdir" => self.files(shell, word, Wanted::Directories),
            "." | "source" => self.files(shell, word, Wanted::Any),
            "fg" | "bg" | "disown" | "wait" => {
                let jobs = shell.job_names().into_iter();
                let jobs: Vec<(String, String)> = jobs
                    .map(|(id, command)| (format!("%{id}"), command))
                    .collect();
                Self::names(&jobs, current, start, "job")
            }
            "unset" | "export" | "readonly" | "declare" | "typeset" | "local"
                if !current.contains('=') && !current.starts_with('-') =>
            {
                let mut completion = Self::variables(shell, current, start);
                completion.quoting = Quoting::Shell;
                completion
            }
            "unalias" => {
                let aliases = shell.command_names().into_iter();
                let aliases = aliases.filter(|(_, kind)| *kind == CommandWord::Alias);
                let aliases = aliases.map(|(name, _)| {
                    let value = shell.alias(&name).unwrap_or_default();
                    (name, value)
                });
                let aliases: Vec<(String, String)> = aliases.collect();
                Self::names(&aliases, current, start, "alias")
            }
            "type" | "which" | "hash" => self.commands(shell, word),
            _ => return None,
        })
    }

    /// What carapace says the arguments of the command `words` can be.
    fn of_carapace(
        &mut self,
        shell: &Shell,
        words: &[String],
        current: &str,
        start: usize,
    ) -> Option<Completion> {
        let name = words[0].rsplit('/').next().unwrap_or(&words[0]);
        // With bridges set up, carapace can ask the completions of other shells for
        // commands it has no words of its own for.
        let bridged = shell.variable("CARAPACE_BRIDGES").is_some();
        if !self.knows(shell, name) && !bridged {
            return None;
        }
        let mut args = vec![name, "export"];
        args.push(name);
        args.extend(words[1..].iter().map(String::as_str));
        args.push(current);
        let Asked::Answered(answer) = Self::carapace(shell, &args) else {
            return None;
        };
        let mut candidates = carapace::candidates(&answer).ok()?;
        if candidates.is_empty() && !self.knows(shell, name) {
            return None;
        }
        // Carapace leaves out what does not fit the word; an answer that does not is
        // narrowed here, unless nothing in it fits at all.
        let values = candidates.iter().map(|candidate| candidate.value.as_str());
        let fitting: HashSet<usize> = matcher::best(values, current).into_iter().collect();
        if !fitting.is_empty() {
            let mut index = 0;
            candidates.retain(|_| {
                index += 1;
                fitting.contains(&(index - 1))
            });
        }
        Some(Completion {
            start,
            quoting: if current.starts_with('~') {
                Quoting::ShellAfterTilde
            } else {
                Quoting::Shell
            },
            candidates,
        })
    }

    /// What `complete` has set up for the command that `command` is, up to the cursor.
    /// Its offsets are those of `command`.
    fn of_programmed(
        &mut self,
        shell: &mut Shell,
        command: &str,
        line: &parse::Line,
    ) -> Option<Completion> {
        let made = shell.complete_programmed(command)?;
        let behavior = made.behavior;
        if made.replies.is_empty() {
            let word = Typed {
                start: line.start.saturating_sub(line.words_start),
                ..Typed::of(line)
            };
            return Some(if behavior.default || behavior.bashdefault {
                self.files(shell, word, Wanted::Any)
            } else if behavior.dirnames {
                self.files(shell, word, Wanted::Directories)
            } else {
                Completion::default()
            });
        }
        let mut replies = made.replies;
        if !behavior.nosort {
            replies.sort_unstable();
        }
        let after_tilde = command[made.start..].starts_with('~');
        let candidates = replies.into_iter().map(|reply| {
            if !behavior.filenames {
                let mut candidate = Candidate::new(reply);
                if behavior.nospace {
                    candidate.end = End::Open;
                }
                return candidate;
            }
            // A name of a file is shown without its directory, and a directory goes on.
            let cut = reply
                .trim_end_matches('/')
                .rfind('/')
                .map_or(0, |slash| slash + 1);
            let (typed, name) = reply.split_at(cut);
            let name = name.trim_end_matches('/');
            let mut candidate = self.file(shell, &Self::directory(shell, typed), typed, name);
            if behavior.nospace {
                candidate.end = End::Open;
            }
            candidate
        });
        let quoting = match (behavior.filenames && !behavior.noquote, after_tilde) {
            (true, true) => Quoting::ShellAfterTilde,
            (true, false) => Quoting::Shell,
            (false, _) => Quoting::Plain,
        };
        Some(Completion {
            start: made.start,
            quoting,
            candidates: candidates.collect(),
        })
    }

    /// The completion of the argument of a command. `text` is the line up to the cursor
    /// and `line` what it was taken apart into.
    fn argument(
        &mut self,
        shell: &mut Shell,
        text: &str,
        line: &parse::Line,
        depth: usize,
    ) -> Option<Completion> {
        let name = line.words[0].as_str();
        if TAKES_COMMAND.contains(&name) && depth < MAX_DEPTH {
            // What follows the name is a command of its own.
            let rest = text[line.words_start..].strip_prefix(name)?;
            let cut = text.len() - rest.len();
            let mut completion = self.at(shell, rest, depth + 1)?;
            completion.start += cut;
            return Some(completion);
        }
        let word = Typed::of(line);
        let origin = shell.completion_origin(name);
        let sources: &[From] = match (shell.completion_source(name), origin) {
            // Only the shell can look into a variable.
            _ if word.referred(shell).is_some() => &[From::Shell, From::Files],
            (Some(Source::Carapace), _) => &[From::Carapace, From::Files],
            (Some(Source::Bash), _) | (None, Some(Origin::User)) => {
                &[From::Programmed, From::Files]
            }
            (Some(Source::Files), _) => &[From::Files],
            (None, _) => &[From::Shell, From::Carapace, From::Programmed, From::Files],
        };
        for source in sources {
            let found = match source {
                From::Shell => self.of_shell(shell, name, word),
                From::Carapace => self.of_carapace(shell, &line.words, &line.current, line.start),
                From::Programmed => {
                    let found = self.of_programmed(shell, &text[line.words_start..], line);
                    found.map(|mut completion| {
                        completion.start += line.words_start;
                        completion
                    })
                }
                From::Files => Some(self.files(shell, word, Wanted::Any)),
            };
            // Whoever knows the command has the last word on it, even if that is none.
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// The completion of the word that ends `text`. Its offsets are those of `text`.
    fn at(&mut self, shell: &mut Shell, text: &str, depth: usize) -> Option<Completion> {
        let line = parse::parse(text);
        match line.role {
            Role::Variable => Some(Self::variables(shell, &line.current, line.start)),
            Role::Redirect => Some(self.files(shell, Typed::of(&line), Wanted::Any)),
            Role::Command if line.current.is_empty() && depth == 0 => None,
            Role::Command => Some(self.commands(shell, Typed::of(&line))),
            Role::Argument => {
                // An alias is completed as the command it stands for.
                let name = &line.words[0];
                let typed_plainly = text[line.words_start..].starts_with(name.as_str());
                match shell
                    .alias(name)
                    .filter(|_| typed_plainly && depth < MAX_DEPTH)
                {
                    Some(value) if value.split_whitespace().next() != Some(name.as_str()) => {
                        let rest = &text[line.words_start + name.len()..];
                        let expanded = format!("{value}{rest}");
                        let mut completion = self.at(shell, &expanded, depth + 1)?;
                        // The word being completed is in what follows the alias.
                        let moved = completion.start.checked_sub(value.len())?;
                        completion.start = line.words_start + name.len() + moved;
                        Some(completion)
                    }
                    _ => self.argument(shell, text, &line, depth),
                }
            }
        }
    }

    /// What the word that ends `before`, the text before the cursor, can become.
    pub(crate) fn complete(&mut self, shell: &mut Shell, before: &str) -> Option<Completion> {
        let mut completion = self.at(shell, before, 0)?;
        let mut seen = HashSet::new();
        completion
            .candidates
            .retain(|candidate| seen.insert(candidate.value.clone()));
        Some(completion)
    }
}
