//! Programmable completion as bash has it: what `complete` sets up, and how the words for
//! a command are made from it.

use std::collections::BTreeMap;

use ponsh_complete::bash;
use ponsh_pattern::{GlobOptions, Pattern};
use ponsh_syntax::ast::{Arg, CommandKind};

use crate::builtins;
use crate::interactive::CommandWord;
use crate::jobs::State;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, int_bytes, lossy, os_str};
use crate::vars::Value;

/// The characters that part the words of `COMP_WORDS` when `COMP_WORDBREAKS` is not set.
const WORD_BREAKS: &str = " \t\n\"'><=;|&(:";

/// How often a completion function may ask to be called again, by returning 124 after it
/// has set up another one.
const MAX_RETRIES: usize = 8;

/// A kind of name that `complete -A` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Alias,
    ArrayVar,
    Binding,
    Builtin,
    Command,
    Directory,
    Disabled,
    Enabled,
    Export,
    File,
    Function,
    Group,
    HelpTopic,
    Hostname,
    Job,
    Keyword,
    Running,
    Service,
    SetOpt,
    ShOpt,
    Signal,
    Stopped,
    User,
    Variable,
}

/// The actions by name, with the letter of the option that stands for each that has one.
const ACTIONS: &[(&str, Option<u8>, Action)] = &[
    ("alias", Some(b'a'), Action::Alias),
    ("arrayvar", None, Action::ArrayVar),
    ("binding", None, Action::Binding),
    ("builtin", Some(b'b'), Action::Builtin),
    ("command", Some(b'c'), Action::Command),
    ("directory", Some(b'd'), Action::Directory),
    ("disabled", None, Action::Disabled),
    ("enabled", None, Action::Enabled),
    ("export", Some(b'e'), Action::Export),
    ("file", Some(b'f'), Action::File),
    ("function", None, Action::Function),
    ("group", Some(b'g'), Action::Group),
    ("helptopic", None, Action::HelpTopic),
    ("hostname", None, Action::Hostname),
    ("job", Some(b'j'), Action::Job),
    ("keyword", Some(b'k'), Action::Keyword),
    ("running", None, Action::Running),
    ("service", Some(b's'), Action::Service),
    ("setopt", None, Action::SetOpt),
    ("shopt", None, Action::ShOpt),
    ("signal", None, Action::Signal),
    ("stopped", None, Action::Stopped),
    ("user", Some(b'u'), Action::User),
    ("variable", Some(b'v'), Action::Variable),
];

impl Action {
    pub(crate) fn named(name: &[u8]) -> Option<Action> {
        let found = ACTIONS
            .iter()
            .find(|(known, _, _)| known.as_bytes() == name);
        found.map(|&(_, _, action)| action)
    }

    pub(crate) fn by_letter(letter: u8) -> Option<Action> {
        let found = ACTIONS.iter().find(|(_, known, _)| *known == Some(letter));
        found.map(|&(_, _, action)| action)
    }

    /// Where `complete -p` prints the action: those with a letter come first.
    fn rank(self) -> (bool, usize) {
        let at = ACTIONS.iter().position(|(_, _, action)| *action == self);
        let lettered = at.is_some_and(|at| ACTIONS[at].1.is_some());
        (!lettered, at.unwrap_or(usize::MAX))
    }

    /// The option that asks for the action, as `complete -p` prints it.
    pub(crate) fn option(self) -> String {
        let found = ACTIONS.iter().find(|(_, _, action)| *action == self);
        match found {
            Some((_, Some(letter), _)) => format!("-{}", char::from(*letter)),
            Some((name, None, _)) => format!("-A {name}"),
            None => String::new(),
        }
    }
}

/// What `complete -o` and `compopt` set: how the words of a completion are treated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is an independent option of complete -o"
)]
pub struct Behavior {
    /// With no words, the rest of what bash completes is tried.
    pub bashdefault: bool,
    /// With no words, files are completed.
    pub default: bool,
    /// With no words, directories are completed.
    pub dirnames: bool,
    /// The words are names of files: they are quoted, and directories get a slash.
    pub filenames: bool,
    /// The words are not quoted even if they are names of files.
    pub noquote: bool,
    /// The words stay in the order they were made in.
    pub nosort: bool,
    /// No blank follows the word.
    pub nospace: bool,
    /// Directories are completed besides the words.
    pub plusdirs: bool,
}

impl Behavior {
    /// The names of the options, in the order `complete -p` prints them.
    pub(crate) const NAMES: &[&str] = &[
        "bashdefault",
        "default",
        "dirnames",
        "filenames",
        "noquote",
        "nosort",
        "nospace",
        "plusdirs",
    ];

    pub(crate) fn by_name(&mut self, name: &[u8]) -> Option<&mut bool> {
        Some(match name {
            b"bashdefault" => &mut self.bashdefault,
            b"default" => &mut self.default,
            b"dirnames" => &mut self.dirnames,
            b"filenames" => &mut self.filenames,
            b"noquote" => &mut self.noquote,
            b"nosort" => &mut self.nosort,
            b"nospace" => &mut self.nospace,
            b"plusdirs" => &mut self.plusdirs,
            _ => return None,
        })
    }
}

/// How the words for a command are made: what one `complete` sets up.
#[derive(Debug, Clone, Default)]
pub(crate) struct Spec {
    pub(crate) actions: Vec<Action>,
    pub(crate) behavior: Behavior,
    /// `-W`: words, which are split and expanded.
    pub(crate) words: Option<Bytes>,
    /// `-F`: a function that puts the words into `COMPREPLY`.
    pub(crate) function: Option<Bytes>,
    /// `-C`: a command that prints the words.
    pub(crate) command: Option<Bytes>,
    /// `-G`: a pattern for names of files.
    pub(crate) glob: Option<Bytes>,
    /// `-X`: a pattern for the words to leave out.
    pub(crate) filter: Option<Bytes>,
    /// `-P`.
    pub(crate) prefix: Option<Bytes>,
    /// `-S`.
    pub(crate) suffix: Option<Bytes>,
    /// Whether it was set up by a file of the bash-completion package and not by the user.
    pub(crate) packaged: bool,
}

impl Spec {
    /// Adds an action, once, in the order `complete -p` prints them.
    pub(crate) fn add(&mut self, action: Action) {
        if !self.actions.contains(&action) {
            self.actions.push(action);
            self.actions.sort_by_key(|action| action.rank());
        }
    }
}

/// Who set up the completion of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The user, in a startup file or at the prompt.
    User,
    /// The bash-completion package: one of its files, or its loader for the commands that
    /// have none yet.
    Packaged,
}

/// Where the words for a command come from, when the user has said so with `completer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The program carapace.
    Carapace,
    /// What `complete` has set up.
    Bash,
    /// The names of files.
    Files,
}

impl Source {
    pub(crate) fn named(name: &[u8]) -> Option<Source> {
        Some(match name {
            b"carapace" => Source::Carapace,
            b"bash" => Source::Bash,
            b"files" => Source::Files,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Source::Carapace => "carapace",
            Source::Bash => "bash",
            Source::Files => "files",
        }
    }
}

/// A program that completion asks for the words of a command. Each has its own way of
/// being asked, and can be turned off with `completer -d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// The program carapace.
    Carapace,
}

impl Engine {
    /// Every program there is, in the order they are listed.
    pub(crate) const ALL: [Engine; 1] = [Engine::Carapace];

    pub(crate) fn named(name: &[u8]) -> Option<Engine> {
        Some(match name {
            b"carapace" => Engine::Carapace,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Engine::Carapace => "carapace",
        }
    }
}

/// Everything `complete` and `completer` have set up.
#[derive(Debug, Default)]
pub(crate) struct Completions {
    pub(crate) specs: BTreeMap<Bytes, Spec>,
    /// `-D`: for commands that have nothing else.
    pub(crate) default: Option<Spec>,
    /// `-E`: for an empty line.
    pub(crate) empty: Option<Spec>,
    /// `-I`: for the name of a command.
    pub(crate) initial: Option<Spec>,
    /// The options of the completion that is being made, which `compopt` changes.
    pub(crate) running: Option<Behavior>,
    pub(crate) sources: BTreeMap<String, Source>,
    /// The programs that `completer -d` turned off.
    pub(crate) disabled: Vec<Engine>,
}

impl Completions {
    /// The spec for the command `name`: its own, or that of its last path component.
    fn named(&self, name: &[u8]) -> Option<&Spec> {
        let base = name.rsplit(|&byte| byte == b'/').next().unwrap_or(name);
        self.specs.get(name).or_else(|| self.specs.get(base))
    }
}

/// The line a completion is asked for.
#[derive(Debug)]
pub(crate) struct Call {
    /// What the function is told the command is: its name, or what stands for a line
    /// without one.
    command: Bytes,
    /// `COMP_WORDS`.
    words: Vec<Bytes>,
    /// `COMP_LINE`.
    line: Bytes,
    /// The word being completed, without its quoting.
    current: Bytes,
}

/// The words a spec makes.
#[derive(Debug, Default)]
pub(crate) struct Reply {
    pub(crate) words: Vec<Bytes>,
    /// Whether the function asked to be looked up and called again.
    retry: bool,
}

/// What programmable completion makes of a line.
#[derive(Debug, Clone, Default)]
pub struct Programmed {
    /// The words the one being completed can become.
    pub replies: Vec<String>,
    /// How they are to be treated.
    pub behavior: Behavior,
    /// Where in the line the text starts that a reply takes the place of.
    pub start: usize,
}

/// The names in the first field of the lines of `path`, whose fields `separator` parts.
fn first_fields(path: &str, separator: char) -> Vec<Bytes> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    let names = lines.filter_map(|line| line.split(separator).next());
    let names = names.filter(|name| !name.trim().is_empty());
    names.map(|name| name.trim().as_bytes().to_vec()).collect()
}

/// `text` cut at the characters of `separators`, outside quotes. The quoting stays.
fn split_quoted(text: &str, separators: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if separators.contains(character) {
            if std::mem::take(&mut started) {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        started = true;
        word.push(character);
        match character {
            '\\' => word.extend(characters.next()),
            '\'' | '"' | '`' => {
                while let Some(inner) = characters.next() {
                    word.push(inner);
                    if inner == character {
                        break;
                    }
                    if inner == '\\' && character != '\'' {
                        word.extend(characters.next());
                    }
                }
            }
            // A substitution is one word up to the bracket that closes it.
            '$' => {
                let close = match characters.clone().next() {
                    Some('(') => ')',
                    Some('{') => '}',
                    _ => continue,
                };
                let mut depth = 0_usize;
                for inner in characters.by_ref() {
                    word.push(inner);
                    match inner {
                        '(' | '{' => depth += 1,
                        inner if inner == close => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if started {
        words.push(word);
    }
    words
}

impl Shell {
    /// The files whose names start with `word`, which may be quoted: the names come back
    /// with the directory quoted the way it was typed.
    fn typed_file_names(&self, word: &[u8], only: Option<Action>) -> Vec<Bytes> {
        let plain = ponsh_complete::bash::dequote(&lossy(word)).into_bytes();
        if plain == word {
            return self.file_names(word, only);
        }
        let after_slash = |text: &[u8]| {
            let slash = text.iter().rposition(|&byte| byte == b'/');
            slash.map_or(0, |slash| slash + 1)
        };
        let typed = &word[..after_slash(word)];
        let cut = after_slash(&plain);
        let names = self.file_names(&plain, only).into_iter();
        names.map(|name| [typed, &name[cut..]].concat()).collect()
    }

    /// The files whose names start with `word`, written the way `word` is: with the
    /// directory it names, and a tilde left as it is.
    pub(crate) fn file_names(&self, word: &[u8], only: Option<Action>) -> Vec<Bytes> {
        let cut = word
            .iter()
            .rposition(|&byte| byte == b'/')
            .map_or(0, |slash| slash + 1);
        let (typed, prefix) = word.split_at(cut);
        let mut directory = typed.to_vec();
        if directory.starts_with(b"~/") {
            let home = self
                .lookup("HOME")
                .map_or_default(std::borrow::Cow::into_owned);
            directory.splice(..1, home);
        }
        if directory.is_empty() {
            directory.push(b'.');
        }
        let Ok(entries) = std::fs::read_dir(os_str(&directory)) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            use std::os::unix::ffi::OsStrExt as _;
            let name = entry.file_name();
            let name = name.as_bytes();
            if !name.starts_with(prefix) {
                continue;
            }
            // A link to a directory is one.
            let is_directory = || std::fs::metadata(entry.path()).is_ok_and(|file| file.is_dir());
            if only == Some(Action::Directory) && !is_directory() {
                continue;
            }
            names.push([typed, name].concat());
        }
        names.sort();
        names
    }

    /// Every name that can start a command, with what it is. A name that is several
    /// things is listed as what the shell would run.
    pub fn command_names(&mut self) -> Vec<(String, CommandWord)> {
        let mut names: BTreeMap<String, CommandWord> = BTreeMap::new();
        let path = self
            .lookup("PATH")
            .map_or_default(std::borrow::Cow::into_owned);
        for directory in path.split(|&byte| byte == b':') {
            let directory = if directory.is_empty() {
                b"."
            } else {
                directory
            };
            let Ok(entries) = std::fs::read_dir(os_str(directory)) else {
                continue;
            };
            for entry in entries.flatten() {
                use std::os::unix::ffi::OsStrExt as _;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if !names.contains_key(&name)
                    && crate::test::is_executable_file(entry.path().as_os_str().as_bytes())
                {
                    names.insert(name, CommandWord::Program);
                }
            }
        }
        for name in builtins::NAMES {
            names.insert((*name).to_owned(), CommandWord::Builtin);
        }
        for name in self.functions.keys() {
            names.insert(lossy(name).into_owned(), CommandWord::Function);
        }
        for name in builtins::KEYWORDS {
            names.insert((*name).to_owned(), CommandWord::Keyword);
        }
        for name in self.aliases.names() {
            names.insert(lossy(name).into_owned(), CommandWord::Alias);
        }
        names.into_iter().collect()
    }

    /// Every name that can start a command, as `compgen -c` lists them: the aliases, the
    /// reserved words, the functions, the builtins, and then what each directory of
    /// `PATH` has, a name once for each directory it is in.
    fn every_command_name(&self) -> Vec<Bytes> {
        let mut names: Vec<Bytes> = self.aliases.names().cloned().collect();
        names.extend(
            builtins::KEYWORDS
                .iter()
                .map(|name| name.as_bytes().to_vec()),
        );
        let mut functions: Vec<Bytes> = self.functions.keys().cloned().collect();
        functions.sort();
        names.extend(functions);
        names.extend(builtins::NAMES.iter().map(|name| name.as_bytes().to_vec()));
        let path = self
            .lookup("PATH")
            .map_or_default(std::borrow::Cow::into_owned);
        for directory in path.split(|&byte| byte == b':') {
            let directory = if directory.is_empty() {
                b"."
            } else {
                directory
            };
            let Ok(entries) = std::fs::read_dir(os_str(directory)) else {
                continue;
            };
            for entry in entries.flatten() {
                use std::os::unix::ffi::OsStrExt as _;
                if crate::test::is_executable_file(entry.path().as_os_str().as_bytes()) {
                    names.push(entry.file_name().as_bytes().to_vec());
                }
            }
        }
        names
    }

    /// The names of the variables that are set.
    #[must_use]
    pub fn variable_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.vars.iter().map(|(name, _)| name.to_owned()).collect();
        names.sort_unstable();
        names
    }

    /// What the alias `name` stands for.
    #[must_use]
    pub fn alias(&self, name: &str) -> Option<String> {
        self.aliases
            .get(name.as_bytes())
            .map(|value| lossy(value).into_owned())
    }

    /// The jobs: what follows the percent sign for each, and its command.
    #[must_use]
    pub fn job_names(&self) -> Vec<(String, String)> {
        let jobs = self.jobs.iter();
        jobs.map(|job| (job.id.to_string(), job.command.clone()))
            .collect()
    }

    /// The names an action lists. Those that are not names of files are all listed,
    /// whatever the word is.
    fn action_names(&mut self, action: Action, word: &[u8]) -> Vec<Bytes> {
        let owned = |names: &[&str]| names.iter().map(|name| name.as_bytes().to_vec()).collect();
        let variables = |shell: &Shell, wanted: fn(&crate::vars::Var) -> bool| -> Vec<Bytes> {
            let mut names: Vec<Bytes> = shell
                .vars
                .iter()
                .filter(|(_, var)| wanted(var))
                .map(|(name, _)| name.as_bytes().to_vec())
                .collect();
            names.sort();
            names
        };
        let jobs = |shell: &Shell, wanted: fn(State) -> bool| -> Vec<Bytes> {
            let jobs = shell.jobs.iter().filter(|job| wanted(job.state()));
            let names = jobs.filter_map(|job| job.command.split_whitespace().next());
            names.map(|name| name.as_bytes().to_vec()).collect()
        };
        match action {
            Action::Alias => self.aliases.names().cloned().collect(),
            Action::ArrayVar => variables(self, |var| match &var.value {
                Some(Value::Indexed(elements)) => !elements.is_empty(),
                Some(Value::Assoc(elements)) => !elements.is_empty(),
                _ => false,
            }),
            Action::Binding => Vec::new(),
            Action::Builtin | Action::HelpTopic => owned(builtins::NAMES),
            Action::Enabled | Action::Disabled => {
                let mut names = owned(builtins::NAMES);
                let disabled = matches!(action, Action::Disabled);
                names.retain(|name| self.disabled_builtins.contains(name) == disabled);
                names
            }
            Action::Command => self.every_command_name(),
            Action::Directory | Action::File => self.file_names(word, Some(action)),
            Action::Export => variables(self, |var| var.exported),
            Action::Function => {
                let mut names: Vec<Bytes> = self.functions.keys().cloned().collect();
                names.sort();
                names
            }
            Action::Group => first_fields("/etc/group", ':'),
            Action::Hostname => {
                let Ok(text) = std::fs::read_to_string("/etc/hosts") else {
                    return Vec::new();
                };
                let lines = text
                    .lines()
                    .map(|line| line.split('#').next().unwrap_or(""));
                let names = lines.flat_map(|line| line.split_whitespace().skip(1));
                names.map(|name| name.as_bytes().to_vec()).collect()
            }
            Action::Job => jobs(self, |_| true),
            Action::Running => jobs(self, |state| state == State::Running),
            Action::Stopped => jobs(self, |state| matches!(state, State::Stopped(_))),
            Action::Keyword => owned(builtins::KEYWORDS),
            Action::Service => first_fields("/etc/services", ' '),
            Action::SetOpt => owned(&builtins::set_option_names()),
            Action::ShOpt => owned(&builtins::shopt_names()),
            Action::Signal => {
                // A number that has no name, between the last signal with one and the
                // first that programs may use for themselves, is listed as bash lists it.
                let mut names = vec!["EXIT".to_owned()];
                let mut next = 1;
                for (name, number) in ponsh_sys::signals() {
                    names.extend((next..number).map(|unnamed| format!("SIGJUNK({unnamed})")));
                    names.push(format!("SIG{name}"));
                    next = number + 1;
                }
                names.extend(["DEBUG", "ERR", "RETURN"].map(str::to_owned));
                names.into_iter().map(String::into_bytes).collect()
            }
            Action::User => first_fields("/etc/passwd", ':'),
            Action::Variable => variables(self, |_| true),
        }
    }

    /// The words of `-W`: the list is split, and each word of it is expanded the way an
    /// argument is, but for the names of files.
    fn word_list(&mut self, list: &[u8]) -> Exec<Vec<Bytes>> {
        let separators = match self.lookup("IFS") {
            Some(ifs) => lossy(&ifs).into_owned(),
            None => " \t\n".to_owned(),
        };
        let mut words = Vec::new();
        for word in split_quoted(&lossy(list), &separators) {
            if !word.contains(['$', '`', '\'', '"', '\\', '~']) {
                words.push(word.into_bytes());
                continue;
            }
            // A quoted name is no alias.
            let parsed = self.parse(format!("\\: {word}").as_bytes());
            let argument = parsed.as_ref().and_then(|(chunk, script)| {
                let CommandKind::Simple(simple) = &script.items.first()?.list.first.first.kind
                else {
                    return None;
                };
                match simple.args.get(1)? {
                    Arg::Word(argument) => Some((chunk, argument)),
                    Arg::Assignment(_) => None,
                }
            });
            let Some((chunk, argument)) = argument else {
                words.push(word.into_bytes());
                continue;
            };
            let noglob = std::mem::replace(&mut self.options.noglob, true);
            // As in the list of an array, nothing in it looks like an assignment to bash.
            let expanded = self.expand_element_into(chunk, argument, &mut words);
            self.options.noglob = noglob;
            expanded?;
        }
        Ok(words)
    }

    /// Calls the function of a spec for `call` and returns what it left in `COMPREPLY`.
    fn function_words(&mut self, function: &[u8], call: &Call) -> Exec<Reply> {
        let count = i64::try_from(call.words.len()).unwrap_or(i64::MAX);
        self.set("COMP_LINE", call.line.clone());
        self.set(
            "COMP_POINT",
            int_bytes(i64::try_from(call.line.len()).unwrap_or(0)),
        );
        self.set("COMP_KEY", b"9".to_vec());
        self.set("COMP_TYPE", b"9".to_vec());
        self.set_array("COMP_WORDS", call.words.iter().cloned())?;
        self.set("COMP_CWORD", int_bytes(count - 1));
        let _ = self.unset("COMPREPLY", None);
        let previous = call.words.iter().rev().nth(1).cloned().unwrap_or_default();
        let args = vec![call.command.clone(), call.current.clone(), previous];
        let status = self.call_named(function, args);
        let words = self.elements("COMPREPLY");
        // As in bash, what the function was told and what it answered are gone after it.
        let told = ["COMP_LINE", "COMP_POINT", "COMP_KEY", "COMP_TYPE"];
        for name in told
            .into_iter()
            .chain(["COMP_WORDS", "COMP_CWORD", "COMPREPLY"])
        {
            let _ = self.unset(name, None);
        }
        Ok(Reply {
            words,
            retry: status? == 124,
        })
    }

    /// The words that `spec` makes for `word`. Only a completion that is made for a line,
    /// which `call` then is, can call a function.
    pub(crate) fn completion_words(
        &mut self,
        spec: &Spec,
        word: &[u8],
        call: Option<&Call>,
    ) -> Exec<Reply> {
        // The word may be quoted the way it was typed: a script hands it over like that.
        let plain = ponsh_complete::bash::dequote(&lossy(word)).into_bytes();
        let plain = plain.as_slice();
        let mut words = Vec::new();
        for &action in &spec.actions {
            if matches!(action, Action::Directory | Action::File) {
                words.extend(self.typed_file_names(word, Some(action)));
                continue;
            }
            let names = self.action_names(action, plain);
            words.extend(names.into_iter().filter(|name| name.starts_with(plain)));
        }
        if let Some(pattern) = &spec.glob {
            let mut options = GlobOptions::default();
            options.matching.charset = self.vars.charset();
            words.extend(ponsh_pattern::glob(pattern, options));
        }
        if let Some(list) = &spec.words {
            let listed = self.word_list(list)?;
            words.extend(
                listed
                    .into_iter()
                    .filter(|listed| listed.starts_with(plain)),
            );
        }
        if let Some(function) = &spec.function {
            match call {
                Some(call) => {
                    let reply = self.function_words(function, call)?;
                    if reply.retry {
                        return Ok(reply);
                    }
                    words.extend(reply.words);
                }
                None => self.report(format_args!(
                    "compgen: warning: -F option may not work as you expect"
                )),
            }
        }
        if let Some(command) = &spec.command {
            let quoted = |text: &[u8]| lossy(&crate::escape::quote_single(text)).into_owned();
            let (name, line, previous) = match call {
                Some(call) => (
                    quoted(&call.command),
                    quoted(&call.line),
                    quoted(call.words.iter().rev().nth(1).map_or(b"", Vec::as_slice)),
                ),
                None => (quoted(b"compgen"), quoted(b""), quoted(b"")),
            };
            let source = format!(
                "COMP_LINE={line} COMP_POINT={} COMP_KEY=9 COMP_TYPE=9 {} {name} {} {previous}",
                call.map_or(0, |call| call.line.len()),
                lossy(command),
                quoted(word),
            );
            let output = self.capture(source.as_bytes())?;
            let lines = output.split(|&byte| byte == b'\n');
            words.extend(lines.filter(|line| !line.is_empty()).map(<[u8]>::to_vec));
        }
        if let Some(filter) = &spec.filter {
            let (negated, filter) = match filter.strip_prefix(b"!") {
                Some(rest) => (true, rest),
                None => (false, filter.as_slice()),
            };
            // An ampersand stands for the word being completed.
            let mut pattern = Bytes::new();
            let mut bytes = filter.iter().copied().peekable();
            while let Some(byte) = bytes.next() {
                match byte {
                    b'\\' if bytes.peek() == Some(&b'&') => pattern.extend(bytes.next()),
                    b'&' => ponsh_pattern::escape(word, &mut pattern),
                    _ => pattern.push(byte),
                }
            }
            let pattern = Pattern::new(&pattern, self.match_options());
            words.retain(|candidate| pattern.matches(candidate) == negated);
        }
        if spec.behavior.dirnames && words.is_empty() || spec.behavior.plusdirs {
            words.extend(self.typed_file_names(word, Some(Action::Directory)));
        }
        if spec.prefix.is_some() || spec.suffix.is_some() {
            let prefix = spec.prefix.as_deref().unwrap_or_default();
            let suffix = spec.suffix.as_deref().unwrap_or_default();
            for candidate in &mut words {
                *candidate = [prefix, candidate, suffix].concat();
            }
        }
        Ok(Reply {
            words,
            retry: false,
        })
    }

    /// Who set up the completion for the command `name`, if anyone did.
    #[must_use]
    pub fn completion_origin(&self, name: &str) -> Option<Origin> {
        let completions = &self.completions;
        let spec = completions
            .named(name.as_bytes())
            .or(completions.default.as_ref())?;
        let is_loader = completions.named(name.as_bytes()).is_none();
        Some(if spec.packaged || is_loader {
            Origin::Packaged
        } else {
            Origin::User
        })
    }

    /// Whether the program `engine` is asked for words: it is, unless `completer -d` said
    /// otherwise.
    #[must_use]
    pub fn completes_with(&self, engine: Engine) -> bool {
        !self.completions.disabled.contains(&engine)
    }

    /// Where the user has said the words for the command `name` come from.
    #[must_use]
    pub fn completion_source(&self, name: &str) -> Option<Source> {
        self.completions.sources.get(name).copied()
    }

    /// Makes the words for `line`, a command up to the cursor, from what `complete` has
    /// set up for it. Returns `None` if nothing is set up for the command.
    pub fn complete_programmed(&mut self, line: &str) -> Option<Programmed> {
        let breaks = match self.lookup("COMP_WORDBREAKS") {
            Some(breaks) => lossy(&breaks).into_owned(),
            None => WORD_BREAKS.to_owned(),
        };
        let words = bash::split(line, &breaks);
        if words.words.len() < 2 || self.completions.running.is_some() {
            return None;
        }
        let name = bash::dequote(&words.words[0]).into_bytes();
        let call = Call {
            command: name.clone(),
            words: words
                .words
                .iter()
                .map(|word| word.clone().into_bytes())
                .collect(),
            line: line.as_bytes().to_vec(),
            current: bash::dequote(&line[words.start..]).into_bytes(),
        };
        let spec = |completions: &Completions| {
            let named = completions.named(&name);
            named.or(completions.default.as_ref()).cloned()
        };
        self.programmed(spec, &call, words.start)
    }

    /// Makes the words for `line`, which is the name of a command as far as it is typed,
    /// from what `complete -I` has set up, or from what `complete -E` has when nothing
    /// is typed. Returns `None` if that is not set up.
    pub fn complete_command_word(&mut self, line: &str) -> Option<Programmed> {
        if self.completions.running.is_some() {
            return None;
        }
        let typed = line.trim_start();
        let start = line.len() - typed.len();
        // What bash tells the function in the place of the name of a command.
        let nothing = typed.is_empty();
        let command: &[u8] = if nothing {
            b"_EmptycmD_"
        } else {
            b"_InitialWorD_"
        };
        let spec = |completions: &Completions| {
            let spec = if nothing {
                &completions.empty
            } else {
                &completions.initial
            };
            spec.clone()
        };
        let call = Call {
            command: command.to_vec(),
            words: vec![typed.as_bytes().to_vec()],
            line: line.as_bytes().to_vec(),
            current: bash::dequote(typed).into_bytes(),
        };
        self.programmed(spec, &call, start)
    }

    /// Has the spec that `spec` picks make the words for `call`, again for as long as its
    /// function asks to be looked up anew. `start` is where in the line the word starts.
    fn programmed(
        &mut self,
        spec: impl Fn(&Completions) -> Option<Spec>,
        call: &Call,
        start: usize,
    ) -> Option<Programmed> {
        let outcome = self.outcome();
        let mut made = None;
        for _ in 0..MAX_RETRIES {
            let Some(spec) = spec(&self.completions) else {
                break;
            };
            self.completions.running = Some(spec.behavior);
            let reply = self.completion_words(&spec, &call.current, Some(call));
            let behavior = self.completions.running.take().unwrap_or_default();
            match reply {
                Ok(reply) if reply.retry => {}
                Ok(reply) => {
                    made = Some((reply.words, behavior));
                    break;
                }
                // A function that was interrupted, or that ends the shell, makes nothing.
                Err(_) => break,
            }
        }
        self.restore_outcome(outcome);
        let (replies, behavior) = made?;
        Some(Programmed {
            replies: replies
                .iter()
                .map(|reply| lossy(reply).into_owned())
                .collect(),
            behavior,
            start,
        })
    }
}
