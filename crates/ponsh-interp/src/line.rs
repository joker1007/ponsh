//! What the shell keeps for the line editor: the keys, the widgets that are functions, the
//! abbreviations and the functions to call at certain moments.

use std::collections::{BTreeMap, VecDeque};
use std::ops::ControlFlow;

use ponsh_line::buffer::Buffer;
use ponsh_line::keymap::Keymap;
use ponsh_line::{Custom, Request};
use ponsh_pattern::Charset;

use crate::exec::Extent;
use crate::shell::{Exec, Flow, Shell};
use crate::util::{Bytes, char_count, lossy};

/// A moment at which the shell calls functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Hook {
    /// Before a prompt.
    Precmd,
    /// Before a command line that was typed runs. The line is the argument.
    Preexec,
    /// After the working directory changed.
    Chpwd,
    /// Before a command line goes into the history, which a status other than zero keeps
    /// it out of.
    AddHistory,
}

impl Hook {
    /// The hook named `name`, by the name of ponsh or the one zsh has for it.
    pub(crate) fn named(name: &[u8]) -> Option<Hook> {
        Some(match name {
            b"precmd" => Hook::Precmd,
            b"preexec" => Hook::Preexec,
            b"chpwd" => Hook::Chpwd,
            b"addhistory" | b"zshaddhistory" => Hook::AddHistory,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Hook::Precmd => "precmd",
            Hook::Preexec => "preexec",
            Hook::Chpwd => "chpwd",
            Hook::AddHistory => "addhistory",
        }
    }
}

/// What a widget of the shell runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// A function, which sees the line in `BUFFER` and `CURSOR`.
    Function(Bytes),
    /// A command, which sees the line in `READLINE_LINE` and `READLINE_POINT`.
    Command(String),
}

/// Short names for longer text, put in their place as they are typed.
#[derive(Debug, Default)]
pub(crate) struct Abbreviations {
    /// Those that stand for a command.
    pub(crate) regular: BTreeMap<String, String>,
    /// Those that are replaced anywhere in a line.
    pub(crate) global: BTreeMap<String, String>,
}

/// Whether a command can start after `before`.
fn starts_command(before: &str) -> bool {
    let before = before.trim_end_matches([' ', '\t']);
    let Some(last) = before.chars().next_back() else {
        return true;
    };
    if matches!(last, ';' | '|' | '&' | '(' | '{' | '\n') {
        return true;
    }
    let word = before.rsplit([' ', '\t', ';', '\n']).next().unwrap_or("");
    matches!(
        word,
        "then" | "do" | "else" | "elif" | "if" | "while" | "until" | "!" | "time" | "sudo"
    )
}

impl Abbreviations {
    /// The abbreviation that `before` ends with, as a word of its own: where it starts and
    /// what it stands for. The longest one wins.
    pub(crate) fn find(&self, before: &str) -> Option<(usize, String)> {
        let fits = |name: &str| -> Option<usize> {
            // What the text ends with starts at a character, so the cut is a safe one.
            let start = before.strip_suffix(name)?.len();
            let alone = before[..start]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            (!name.is_empty() && alone).then_some(start)
        };
        let global = self
            .global
            .iter()
            .filter_map(|(name, expansion)| fits(name).map(|start| (start, expansion)));
        let regular = self.regular.iter().filter_map(|(name, expansion)| {
            let start = fits(name)?;
            starts_command(&before[..start]).then_some((start, expansion))
        });
        let (start, expansion) = regular.chain(global).min_by_key(|(start, _)| *start)?;
        Some((start, expansion.clone()))
    }
}

/// The line that a widget is running on, and what it asks of the editor.
#[derive(Debug)]
pub(crate) struct Session {
    pub(crate) buffer: Buffer,
    pub(crate) requests: Vec<Request>,
    /// The keys that led to the widget.
    pub(crate) keys: Vec<u8>,
    /// The widgets of the shell that are running, the innermost last. One that asks for
    /// its own name gets the editor's widget of that name, not itself again.
    pub(crate) running: Vec<String>,
    /// The values the variables of the line were given, to tell which of them changed.
    seen: [Bytes; 4],
}

/// The state of the line editor that commands can change.
#[derive(Debug)]
pub(crate) struct Line {
    pub(crate) keymap: Keymap,
    pub(crate) widgets: BTreeMap<String, Action>,
    pub(crate) abbreviations: Abbreviations,
    pub(crate) hooks: BTreeMap<Hook, Vec<Bytes>>,
    /// The hooks whose functions are running, which are not called from themselves.
    running: Vec<Hook>,
    pub(crate) session: Option<Session>,
    /// Commands put off until no key is waiting, oldest first.
    pub(crate) deferred: VecDeque<Bytes>,
    /// Commands that were put off by one that had been put off itself. They wait for the
    /// next prompt: one that puts itself off again would else run without end.
    pub(crate) deferred_again: VecDeque<Bytes>,
    /// Whether a command that was put off is running.
    pub(crate) running_deferred: bool,
    /// The commands that `fc` ran, which the history takes in the place of the line that
    /// asked for them.
    pub(crate) reran: Vec<String>,
    /// Whether a command that `fc` runs is running.
    pub(crate) rerunning: bool,
}

impl Default for Line {
    fn default() -> Self {
        Line {
            keymap: Keymap::emacs(),
            widgets: BTreeMap::new(),
            abbreviations: Abbreviations::default(),
            hooks: BTreeMap::new(),
            running: Vec::new(),
            session: None,
            deferred: VecDeque::new(),
            deferred_again: VecDeque::new(),
            running_deferred: false,
            reran: Vec::new(),
            rerunning: false,
        }
    }
}

/// The byte offset of the character with the index `count` in `text`. `from` is the offset
/// that the cursor had in the same text, if it had one.
fn offset_of(text: &str, count: usize, charset: Charset, from: Option<usize>) -> usize {
    match charset {
        Charset::Utf8 => text
            .char_indices()
            .nth(count)
            .map_or(text.len(), |(offset, _)| offset),
        // The cursor of the editor is never inside a character. It goes on the way it went,
        // or one that is moved on by a byte would never get past a longer character.
        Charset::Bytes if from.is_some_and(|from| count > from) => text.ceil_char_boundary(count),
        Charset::Bytes => text.floor_char_boundary(count),
    }
}

const LINE_VARIABLES: [&str; 4] = ["BUFFER", "LBUFFER", "RBUFFER", "CURSOR"];

impl Shell {
    /// The keys of the line editor and what they do.
    #[must_use]
    pub fn keymap(&self) -> &Keymap {
        &self.line.keymap
    }

    /// Whether a function or a command was made into the widget `name`. A function that is
    /// gone since does not count: the editor's own widget of that name is back then.
    #[must_use]
    pub fn has_widget(&self, name: &str) -> bool {
        match self.line.widgets.get(name) {
            Some(Action::Function(function)) => self.functions.contains_key(function),
            Some(Action::Command(_)) => true,
            None => false,
        }
    }

    /// The abbreviation that `before` ends with: where it starts and what it stands for.
    #[must_use]
    pub fn abbreviation(&self, before: &str) -> Option<(usize, String)> {
        self.line.abbreviations.find(before)
    }

    /// Calls the function `name` and returns its status; 127 if there is none.
    pub(crate) fn call_named(&mut self, name: &[u8], args: Vec<Bytes>) -> Exec<i32> {
        let Some(function) = self.functions.get(name).cloned() else {
            self.report(format_args!("{}: no such function", lossy(name)));
            return Ok(127);
        };
        self.interruptible(|shell| shell.call_function(&function, args))?;
        Ok(self.status)
    }

    /// Whether commands are put off that have not run yet.
    #[must_use]
    pub fn has_deferred(&self) -> bool {
        !self.line.deferred.is_empty()
    }

    /// Puts the command `source` off until no key is waiting.
    pub(crate) fn defer(&mut self, source: Bytes) {
        if self.line.running_deferred {
            self.line.deferred_again.push_back(source);
        } else {
            self.line.deferred.push_back(source);
        }
    }

    /// Runs the oldest of the commands that were put off. Returns whether the next one can
    /// follow: there is none to follow, and after an interrupt none does.
    fn run_one_deferred(&mut self) -> bool {
        let Some(source) = self.line.deferred.pop_front() else {
            return false;
        };
        let outcome = self.outcome();
        self.line.running_deferred = true;
        let ended = self.run_lines(&source, Extent::Nested);
        self.line.running_deferred = false;
        self.restore_outcome(outcome);
        // A command that ends the shell does not end it from here.
        !matches!(ended, Err(Flow::Interrupt))
    }

    /// Runs the oldest of the commands that were put off, if there is one. The status of
    /// the last command stays what it was.
    pub fn run_deferred(&mut self) {
        self.run_one_deferred();
    }

    /// Runs all the commands that were put off, for what comes next to find their work
    /// done. The interrupt key stops the one that runs and leaves the rest for later.
    pub fn run_all_deferred(&mut self) {
        while self.run_one_deferred() {}
    }

    /// Calls the functions of `hook`. Returns the last status that was not zero. The status
    /// of the last command stays what it was.
    pub(crate) fn run_hook(&mut self, hook: Hook, args: &[Bytes]) -> Exec<i32> {
        if self.line.running.contains(&hook) {
            return Ok(0);
        }
        let Some(functions) = self.line.hooks.get(&hook).cloned() else {
            return Ok(0);
        };
        let outcome = self.outcome();
        let typed = std::mem::take(&mut self.typed_line);
        self.line.running.push(hook);
        let mut worst = Ok(0);
        for function in functions {
            match self.call_named(&function, args.to_vec()) {
                Ok(0) => {}
                Ok(failed) => worst = Ok(failed),
                Err(flow) => {
                    worst = Err(flow);
                    break;
                }
            }
        }
        self.line.running.retain(|running| *running != hook);
        self.typed_line = typed;
        self.restore_outcome(outcome);
        worst
    }

    fn hooks_from_outside(&mut self, hook: Hook, args: &[Bytes]) -> ControlFlow<(), i32> {
        match self.run_hook(hook, args) {
            Ok(status) => ControlFlow::Continue(status),
            Err(Flow::Exit | Flow::Refused) => ControlFlow::Break(()),
            Err(_) => ControlFlow::Continue(1),
        }
    }

    /// What is done before each prompt: the commands of `PROMPT_COMMAND` and the functions
    /// for that moment. Returns whether the shell goes on.
    pub fn before_prompt(&mut self) -> ControlFlow<()> {
        let again = std::mem::take(&mut self.line.deferred_again);
        self.line.deferred.extend(again);
        let outcome = self.outcome();
        for command in self.elements("PROMPT_COMMAND") {
            self.run_untyped(&command)?;
            self.restore_outcome(outcome.clone());
        }
        self.hooks_from_outside(Hook::Precmd, &[])?;
        ControlFlow::Continue(())
    }

    /// Calls the functions that want to know of the command line `line` before it runs.
    /// Returns whether the shell goes on.
    pub fn before_command(&mut self, line: &str) -> ControlFlow<()> {
        let line = line.as_bytes().to_vec();
        self.hooks_from_outside(Hook::Preexec, &[line.clone(), line.clone(), line])?;
        ControlFlow::Continue(())
    }

    /// Whether references to the history are expanded in what is typed: `set +H` turns that
    /// off, and so does `set +o history`.
    #[must_use]
    pub fn expands_history(&self) -> bool {
        self.options.histexpand && self.options.history
    }

    /// Whether `line` goes into the history: `set +o history` and `HISTCONTROL` can keep it
    /// out, and so can a function that is asked about it. This is asked before the line runs,
    /// so that a line that changes one of them is judged by what it was.
    pub fn wants_in_history(&mut self, line: &str) -> bool {
        if !self.options.history || self.hides_from_history(line) {
            return false;
        }
        let asked = self.hooks_from_outside(Hook::AddHistory, &[line.as_bytes().to_vec()]);
        matches!(asked, ControlFlow::Continue(0))
    }

    /// Gives the variables of the line the values of the line being edited.
    pub(crate) fn publish_line(&mut self) {
        let Some(session) = &self.line.session else {
            return;
        };
        let text = session.buffer.text();
        let (before, after) = text.split_at(session.buffer.cursor());
        let seen = [
            text.as_bytes().to_vec(),
            before.as_bytes().to_vec(),
            after.as_bytes().to_vec(),
            char_count(before.as_bytes(), self.vars.charset())
                .to_string()
                .into_bytes(),
        ];
        for (name, value) in LINE_VARIABLES.iter().zip(&seen) {
            self.set(name, value.clone());
        }
        if let Some(session) = &mut self.line.session {
            session.seen = seen;
        }
    }

    /// Takes what was assigned to the variables of the line into the line being edited.
    pub(crate) fn absorb_line(&mut self) {
        let charset = self.vars.charset();
        let now = LINE_VARIABLES.map(|name| self.lookup(name).map(std::borrow::Cow::into_owned));
        let Some(session) = &mut self.line.session else {
            return;
        };
        let changed = |index: usize| -> Option<String> {
            let value = now[index].as_ref()?;
            (*value != session.seen[index]).then(|| lossy(value).into_owned())
        };
        let cursor = changed(3).and_then(|cursor| cursor.trim().parse::<usize>().ok());
        let mut from = Some(session.buffer.cursor());
        if let Some(text) = changed(0) {
            from = None;
            let at = session.buffer.cursor().min(text.len());
            session.buffer.set_with_cursor(&text, at);
        } else if changed(1).is_some() || changed(2).is_some() {
            from = None;
            let before = now[1].as_deref().map_or_default(lossy);
            let after = now[2].as_deref().map_or_default(lossy);
            session
                .buffer
                .set_with_cursor(&format!("{before}{after}"), before.len());
        }
        if let Some(cursor) = cursor {
            let offset = offset_of(session.buffer.text(), cursor, charset, from);
            session.buffer.set_cursor(offset);
        }
    }

    /// Runs what the widget `name` stands for on the line of the session.
    pub(crate) fn run_action(
        &mut self,
        name: &str,
        action: &Action,
        args: Vec<Bytes>,
    ) -> Exec<i32> {
        match action {
            Action::Function(function) => {
                self.set("WIDGET", name.as_bytes().to_vec());
                self.publish_line();
                let status = self.call_named(function, args);
                self.absorb_line();
                status
            }
            Action::Command(command) => {
                let (text, cursor) = match &self.line.session {
                    Some(session) => (session.buffer.text().to_owned(), session.buffer.cursor()),
                    None => return Ok(1),
                };
                self.set("READLINE_LINE", text.clone().into_bytes());
                self.set("READLINE_POINT", cursor.to_string().into_bytes());
                let result = self.run_lines(command.as_bytes(), Extent::TopLevel);
                let line = self
                    .lookup("READLINE_LINE")
                    .map(|line| lossy(&line).into_owned());
                let point = self.lookup("READLINE_POINT");
                let point = point.and_then(|point| lossy(&point).trim().parse::<usize>().ok());
                if let Some(session) = &mut self.line.session {
                    let line = line.unwrap_or(text);
                    session
                        .buffer
                        .set_with_cursor(&line, point.unwrap_or(cursor));
                }
                result.map(|()| self.status)
            }
        }
    }

    /// Runs the widget `name`, if it is one that was made of a function or a command, on
    /// `buffer`. It sees the keys that led to it, `keys`, in the variable `KEYS`.
    pub fn run_widget(&mut self, name: &str, keys: &[u8], buffer: &mut Buffer) -> Custom {
        let Some(action) = self.line.widgets.get(name).cloned() else {
            return Custom::Unknown;
        };
        // The variable is the widget's: what it was before is what it is afterwards.
        let outside = self.lookup("KEYS").map(std::borrow::Cow::into_owned);
        self.set("KEYS", keys.to_vec());
        let outcome = self.outcome();
        self.line.session = Some(Session {
            buffer: std::mem::take(buffer),
            requests: Vec::new(),
            keys: keys.to_vec(),
            running: vec![name.to_owned()],
            seen: Default::default(),
        });
        // A widget that fails has done what it could. One that ends the shell ends the
        // line, and the shell with it.
        let ended = matches!(
            self.run_action(name, &action, Vec::new()),
            Err(Flow::Exit | Flow::Refused)
        );
        if !ended {
            self.restore_outcome(outcome);
        }
        match outside {
            Some(value) => self.set("KEYS", value),
            None => {
                let _ = self.unset("KEYS", None);
            }
        }
        let Some(mut session) = self.line.session.take() else {
            return Custom::Done(Vec::new());
        };
        *buffer = session.buffer;
        if ended {
            session.requests.push(Request::Exit);
        }
        Custom::Done(session.requests)
    }
}
