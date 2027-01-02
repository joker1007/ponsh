//! What the Tab key makes of the word before the cursor. The words come from the shell
//! itself for what it knows best, from the program carapace unless it is turned off, from
//! what `complete` has set up as in bash, and at last from the names of files.

use std::collections::{HashMap, HashSet};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use ponsh_complete::colors::{FileKind, LsColors};
use ponsh_complete::parse::{self, Role};
use ponsh_complete::{Candidate, Completion, End, Quoting, carapace, matcher};
use ponsh_interp::{CommandWord, Engine, Origin, Shell, Source};
use ponsh_line::Asked;

/// How long carapace is waited for, in milliseconds, unless `PONSH_COMPLETE_WAIT` says
/// otherwise.
const DEFAULT_WAIT: u64 = 3000;

/// How many aliases and commands that take a command are looked through to find the
/// command whose argument is completed.
const MAX_DEPTH: usize = 8;

/// The characters that make the value of a variable more than one word, or a pattern,
/// when it is referred to outside of quotes.
const UNSAFE_UNQUOTED: [char; 6] = [' ', '\t', '\n', '*', '?', '['];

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
    /// Where in the text the tildes are that were typed for a home directory.
    tildes: &'a [usize],
}

impl<'a> Typed<'a> {
    fn of(line: &'a parse::Line) -> Self {
        Typed {
            text: &line.current,
            start: line.start,
            reference: line.reference,
            tildes: &line.tildes,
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
    /// The commands carapace has words for, once it was asked, each with the arguments
    /// that it is asked about the command with.
    known: Option<HashMap<String, Vec<String>>>,
    /// What carapace listed them from.
    listed_from: ListedFrom,
    /// The value of `LS_COLORS` that was read last, with what it says.
    colors: Option<(Vec<u8>, LsColors)>,
    /// The run of carapace whose answer is waited for.
    asking: Option<Asking>,
    /// Whether the completion that is being made came to a run of carapace that has not
    /// ended, and so has no answer yet.
    waiting: bool,
    /// Whether what carapace lists was given up for the completion that is being made.
    /// It is asked for again for the next one.
    unlisted: bool,
}

/// What the list of carapace depends on, to find out when it has to be made again.
#[derive(Debug, Default, PartialEq, Eq)]
struct ListedFrom {
    /// When something was last added to or taken from the directories that the user
    /// configures carapace with.
    modified: [Option<SystemTime>; 3],
    variables: [Option<String>; 2],
}

impl ListedFrom {
    fn now(shell: &Shell) -> Self {
        let configured = text_of(shell, "XDG_CONFIG_HOME").filter(|home| !home.is_empty());
        let config = configured.map_or_else(
            || Path::new(&text_of(shell, "HOME").unwrap_or_default()).join(".config"),
            PathBuf::from,
        );
        let modified = |name: &str| {
            let directory = config.join("carapace").join(name).metadata();
            directory.and_then(|directory| directory.modified()).ok()
        };
        ListedFrom {
            modified: ["specs", "overlays", "choices"].map(modified),
            variables: ["CARAPACE_EXCLUDES", "CARAPACE_BRIDGES"].map(|name| text_of(shell, name)),
        }
    }
}

/// A run of carapace that has not ended. It is stopped when it is dropped.
#[derive(Debug)]
struct Asking {
    /// What it was started with.
    args: Vec<String>,
    child: Child,
    /// What it has written so far.
    output: Vec<u8>,
    /// When it is given up.
    until: Instant,
}

impl Asking {
    /// Takes what the program has written since. Returns whether that was all of it.
    fn read(&mut self) -> bool {
        let Some(fd) = self.child.stdout.as_ref().map(AsRawFd::as_raw_fd) else {
            return true;
        };
        let mut bytes = [0_u8; 8192];
        loop {
            match ponsh_sys::wait_readable(&[fd], Some(Duration::ZERO)) {
                Ok(ready) if ready[0] => match ponsh_sys::read_once(fd, &mut bytes) {
                    Ok(0) => return true,
                    Ok(count) => self.output.extend_from_slice(&bytes[..count]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return true,
                },
                Ok(_) => return false,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return true,
            }
        }
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        // Nothing is sent to a program that has ended and was collected, here or by the
        // shell with its own children: its number may be another program's by now.
        if let Ok(None) = self.child.try_wait() {
            // It runs in a group of its own, with whatever it started.
            if let Ok(group) = ponsh_sys::Pid::try_from(self.child.id()) {
                let _ = ponsh_sys::kill(-group, ponsh_sys::SIGKILL);
            }
            let _ = self.child.wait();
        }
    }
}

fn text_of(shell: &Shell, name: &str) -> Option<String> {
    let value = shell.variable(name)?;
    Some(String::from_utf8_lossy(&value).into_owned())
}

/// What came of asking carapace.
enum Said {
    /// What it wrote.
    Answered(String),
    /// It could not be started.
    Missing,
    /// It did not end in time.
    Late,
    /// It has not ended yet.
    Pending,
}

impl Completer {
    /// What carapace says when it is run with `args`. It is started and not waited for:
    /// while it runs the answer is [`Said::Pending`], and asking again with the same
    /// arguments looks at how far it has come.
    fn carapace(&mut self, shell: &Shell, args: &[&str]) -> Said {
        let same = |asking: &Asking| {
            asking
                .args
                .iter()
                .map(String::as_str)
                .eq(args.iter().copied())
        };
        if !self.asking.as_ref().is_some_and(same) {
            let wait = text_of(shell, "PONSH_COMPLETE_WAIT").and_then(|wait| wait.parse().ok());
            let mut command = Command::new("carapace");
            command
                .args(args)
                .env_clear()
                .envs(shell.exported())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                // A group of its own, so that it can be stopped with what it starts.
                .process_group(0);
            let Ok(child) = ponsh_sys::with_default_signals(&mut command).spawn() else {
                self.asking = None;
                return Said::Missing;
            };
            self.asking = Some(Asking {
                args: args.iter().map(|&arg| arg.to_owned()).collect(),
                child,
                output: Vec::new(),
                until: Instant::now() + Duration::from_millis(wait.unwrap_or(DEFAULT_WAIT)),
            });
        }
        let Some(asking) = &mut self.asking else {
            return Said::Missing;
        };
        if asking.read() {
            let output = std::mem::take(&mut asking.output);
            self.asking = None;
            return Said::Answered(String::from_utf8_lossy(&output).into_owned());
        }
        if Instant::now() < asking.until {
            self.waiting = true;
            return Said::Pending;
        }
        self.asking = None;
        Said::Late
    }

    /// Whether carapace has words for the command `name`. What it lists is asked for
    /// once, and again when the user has changed what it is made from; an answer that did
    /// not come in time is asked for again the next time.
    fn knows(&mut self, shell: &Shell, name: &str) -> bool {
        // Not while an answer is waited for, which the same question is put again for.
        if self.asking.is_none() {
            let now = ListedFrom::now(shell);
            if self.listed_from != now {
                self.known = None;
                self.listed_from = now;
            }
        }
        if self.known.is_none() {
            if self.unlisted {
                return false;
            }
            let commands = match self.carapace(shell, &["--list"]) {
                Said::Answered(listing) => carapace::commands(&listing),
                Said::Missing => {
                    self.known = Some(HashMap::new());
                    return false;
                }
                Said::Pending => return false,
                Said::Late => Vec::new(),
            };
            if commands.is_empty() {
                // It was late, or it failed, as it does while a spec is half written.
                self.unlisted = true;
                return false;
            }
            self.known = Some(commands.into_iter().collect());
        }
        self.known
            .as_ref()
            .is_some_and(|known| known.contains_key(name))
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
    /// `tildes` are where the word has tildes for a home directory; only one at its start is
    /// looked into.
    fn directory(shell: &Shell, typed: &str, tildes: &[usize]) -> PathBuf {
        let in_home = typed
            .strip_prefix("~/")
            .filter(|_| tildes.first() == Some(&0));
        match in_home {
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
            tildes,
        } = word;
        let cut = current.rfind('/').map_or(0, |slash| slash + 1);
        let (typed, prefix) = current.split_at(cut);
        let referred = word.referred(shell);
        let directory = match &referred {
            Some(value) => PathBuf::from(format!("{value}{}", &typed[reference..])),
            None => Self::directory(shell, typed, tildes),
        };
        let mut names: Vec<String> = std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| prefix.starts_with('.') || !name.starts_with('.'))
            .collect();
        names.sort_unstable();
        // A value that the shell would split or take for a pattern is referred to between
        // double quotes.
        let quoted = referred
            .as_ref()
            .is_some_and(|value| value.contains(UNSAFE_UNQUOTED));
        let written = if quoted {
            format!("\"{}\"{}", &typed[..reference], &typed[reference..])
        } else {
            typed.to_owned()
        };
        let fitting = matcher::best(names.iter().map(String::as_str), prefix);
        let candidates = fitting
            .into_iter()
            .map(|index| self.file(shell, &directory, &written, &names[index]));
        let candidates =
            candidates.filter(|candidate| wanted == Wanted::Any || candidate.end == End::Open);
        Completion {
            start,
            quoting: if referred.is_some() {
                Quoting::ShellAfterReference(reference + if quoted { 2 } else { 0 })
            } else if !typed.is_empty() && tildes.first() == Some(&0) {
                // The others were taken for characters of a name.
                Quoting::ShellWithTildes(vec![0])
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
    fn of_carapace(&mut self, shell: &Shell, words: &[String], word: Typed) -> Option<Completion> {
        let current = word.text;
        if !shell.completes_with(Engine::Carapace) {
            return None;
        }
        let name = words[0].rsplit('/').next().unwrap_or(&words[0]);
        // With bridges set up, carapace can ask the completions of other shells for
        // commands it has no words of its own for.
        let bridged = shell.variable("CARAPACE_BRIDGES").is_some();
        let known = self.knows(shell, name);
        // Not known may mean that what carapace lists is still waited for.
        if self.waiting || !(known || bridged) {
            return None;
        }
        let asked_with = self.known.as_ref().and_then(|known| known.get(name));
        let asked_with = asked_with.cloned().unwrap_or_else(|| vec![name.to_owned()]);
        let mut args: Vec<&str> = asked_with.iter().map(String::as_str).collect();
        args.extend(["export", name]);
        args.extend(words[1..].iter().map(String::as_str));
        args.push(current);
        let Said::Answered(answer) = self.carapace(shell, &args) else {
            return None;
        };
        let answered = carapace::candidates(&answer).ok();
        if answered.is_none()
            && let Some(known) = &mut self.known
            && asked_with != [name]
        {
            // Its words are not where they were when carapace listed them, so it is left
            // to carapace to find them, from now on.
            known.insert(name.to_owned(), vec![name.to_owned()]);
            return self.of_carapace(shell, words, word);
        }
        let mut candidates = answered?;
        if candidates.is_empty() && !known {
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
            start: word.start,
            quoting: Quoting::ShellWithTildes(word.tildes.to_vec()),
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
        Some(self.replies(shell, made, command))
    }

    /// What `complete -I` has set up for the name of a command, of which `typed` is what
    /// there is before the cursor, or `complete -E` for a line with nothing on it.
    /// `None` if that is not set up, or makes no words.
    fn of_command_word(&mut self, shell: &mut Shell, typed: &str) -> Option<Completion> {
        let made = shell.complete_command_word(typed)?;
        (!made.replies.is_empty()).then(|| self.replies(shell, made, typed))
    }

    /// The candidates that the words `made` for `command` are.
    fn replies(
        &mut self,
        shell: &mut Shell,
        made: ponsh_interp::Programmed,
        command: &str,
    ) -> Completion {
        let behavior = made.behavior;
        let mut replies = made.replies;
        if !behavior.nosort {
            replies.sort_unstable();
        }
        let tildes = parse::typed_tildes(&command[made.start..]);
        let described = (!behavior.filenames).then(|| described(&replies)).flatten();
        let candidates = replies.iter().enumerate().map(|(index, reply)| {
            let reply = reply.clone();
            if !behavior.filenames {
                let mut candidate = match &described {
                    Some(described) => {
                        let (word, description) = &described[index];
                        Candidate::new(word.clone()).described(description.clone())
                    }
                    None => Candidate::new(reply),
                };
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
            let mut candidate =
                self.file(shell, &Self::directory(shell, typed, &tildes), typed, name);
            if behavior.nospace {
                candidate.end = End::Open;
            }
            candidate
        });
        let candidates = candidates.collect();
        Completion {
            start: made.start,
            quoting: if behavior.filenames && !behavior.noquote {
                Quoting::ShellWithTildes(tildes)
            } else {
                Quoting::Plain
            },
            candidates,
        }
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
        // A command that was given to a program that is turned off is completed as if it
        // had not been.
        let said = shell
            .completion_source(name)
            .filter(|&source| source != Source::Carapace || shell.completes_with(Engine::Carapace));
        let sources: &[From] = match (said, origin) {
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
                From::Carapace => self.of_carapace(shell, &line.words, word),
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
            // While carapace is waited for, nobody after it is asked.
            if found.is_some() || self.waiting {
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
            Role::Command => {
                // What the user set up for the names of commands comes first.
                let set_up = self.of_command_word(shell, &text[line.start..]);
                let set_up = set_up.map(|mut completion| {
                    completion.start += line.start;
                    completion
                });
                let nothing_typed = line.current.is_empty() && depth == 0;
                match set_up {
                    Some(completion) => Some(completion),
                    None if nothing_typed => None,
                    None => Some(self.commands(shell, Typed::of(&line))),
                }
            }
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

    /// What the word that ends `before`, the text before the cursor, can become. Carapace
    /// is not waited for: while it runs, the answer says what to wait on, and the same
    /// question put again goes on from there.
    pub(crate) fn complete(&mut self, shell: &mut Shell, before: &str) -> Asked {
        self.waiting = false;
        let completion = self.at(shell, before, 0);
        if !self.waiting {
            // Nothing is left running that no question will look at again.
            self.asking = None;
            self.unlisted = false;
        }
        if let Some(asking) = &self.asking
            && let Some(output) = &asking.child.stdout
        {
            return Asked::Waiting {
                fd: output.as_raw_fd(),
                until: asking.until,
            };
        }
        Asked::Answered(completion.map(|mut completion| {
            let mut seen = HashSet::new();
            completion
                .candidates
                .retain(|candidate| seen.insert(candidate.value.clone()));
            completion
        }))
    }

    /// Stops what is being waited for.
    pub(crate) fn forget(&mut self) {
        self.asking = None;
        self.waiting = false;
        self.unlisted = false;
    }
}

/// The words and their descriptions, if `replies` are words with descriptions the way
/// the completion scripts of cobra write them for bash: the word, blanks, and the
/// description in parentheses. They are taken for that only if every reply with a blank
/// in it is of that form and at least one is, as a script may also mean what it says.
fn described(replies: &[String]) -> Option<Vec<(String, String)>> {
    let mut any = false;
    let mut parts = Vec::with_capacity(replies.len());
    for reply in replies {
        let Some((word, rest)) = reply.split_once(' ') else {
            parts.push((reply.clone(), String::new()));
            continue;
        };
        let description = rest.trim_start().strip_prefix('(')?.strip_suffix(')')?;
        if word.is_empty() {
            return None;
        }
        any = true;
        parts.push((word.to_owned(), description.to_owned()));
    }
    any.then_some(parts)
}
