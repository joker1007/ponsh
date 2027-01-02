//! The line editor of ponsh: it reads one command from a terminal. Keys run widgets, which
//! move in the text, change it, or walk through the history of earlier commands; the text
//! is drawn with colors and with a suggestion from the history after it.
//!
//! [`Editor::read_line`] does the reading. What it has to ask of the shell, it asks through
//! a [`Context`].

pub mod buffer;
pub mod keymap;
pub mod layout;
mod plain;
pub mod widgets;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::error::Error;
use std::fmt::Write as _;
use std::io;
use std::time::{Duration, Instant};

use ponsh_complete::menu::{Menu, MenuStyles, drawn_width};
use ponsh_complete::{Candidate, Completion, End, common_prefix};
use ponsh_sys::{Fd, TerminalModes};

use buffer::Buffer;
use keymap::{Binding, Keymap, Lookup};
use layout::{Position, Prompt, Prompts};
pub use plain::Plain;

/// A stretch of the text that is drawn in a style of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// The byte offset it starts at.
    pub start: usize,
    /// The byte offset it ends before.
    pub end: usize,
    /// The parameters of the control sequence that selects the style, such as `1;32`.
    pub style: Cow<'static, str>,
}

/// Something a widget of the shell asks the editor to do when it has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Run a widget of the editor.
    Widget(String),
    /// Show a message below the text.
    Message(String),
    /// End the line and the shell: the widget ran `exit`.
    Exit,
}

/// What became of a widget that the editor does not have itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Custom {
    /// The shell has no such widget either.
    Unknown,
    /// It ran, and asks for these.
    Done(Vec<Request>),
}

/// A line to step back to through those that ran before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recalled<'a> {
    /// A command of the history.
    Kept(&'a str),
    /// A line that is not in the history. It is shown when it is stepped to, and never found
    /// by what it holds: it may be a secret.
    Unsaved(&'a str),
}

impl<'a> Recalled<'a> {
    /// What was typed.
    #[must_use]
    pub fn text(self) -> &'a str {
        match self {
            Recalled::Kept(text) | Recalled::Unsaved(text) => text,
        }
    }
}

/// What the editor asks of the shell it reads for.
pub trait Context {
    /// How many commands the history holds.
    fn history_len(&self) -> usize;

    /// The command at `index` of the history, oldest first.
    fn history(&self, index: usize) -> Option<&str>;

    /// How many lines there are to step back through: the commands of the history and, where
    /// the shell remembers such, lines that are not in it.
    fn recall_len(&self) -> usize {
        self.history_len()
    }

    /// The line at `index` of those to step back through, oldest first.
    fn recall(&self, index: usize) -> Option<Recalled<'_>> {
        self.history(index).map(Recalled::Kept)
    }

    /// The keys and what they do.
    fn keymap(&self) -> &Keymap;

    /// The characters that are part of a word besides letters and digits.
    fn word_chars(&self) -> String {
        "*?_-.[]~=/&;!#$%^(){}<>".to_owned()
    }

    /// Whether `text` is a whole command. Return makes a new line in one that is not.
    fn is_complete(&self, text: &str) -> bool {
        let _ = text;
        true
    }

    /// Replaces the references to the history in `text`, such as `!!`. Returns `None` if
    /// there is none.
    ///
    /// # Errors
    ///
    /// Returns what to show for a reference that names nothing.
    fn expand(&self, text: &str) -> Result<Option<String>, Box<dyn Error + Send + Sync>> {
        let _ = text;
        Ok(None)
    }

    /// The styles of what the editor draws itself. They are asked for once for each line.
    fn styles(&self) -> Styles {
        Styles::default()
    }

    /// The styles to draw `text` in, in the order of the text and without overlap.
    fn highlight(&mut self, text: &str) -> Vec<Span> {
        let _ = text;
        Vec::new()
    }

    /// The abbreviation that `before`, the text before the cursor, ends with: the offset
    /// it starts at and what it stands for.
    fn abbreviation(&mut self, before: &str) -> Option<(usize, String)> {
        let _ = before;
        None
    }

    /// Whether a line that names earlier commands is shown with them in their place before
    /// it runs, for the user to look at. Otherwise it runs at once.
    fn verifies_history(&self) -> bool {
        true
    }

    /// Whether the cursor goes to the end of a word that was completed within it.
    fn completes_to_end(&self) -> bool {
        false
    }

    /// Whether the shell has a widget `name`, which then is run in the place of one of the
    /// editor with that name.
    fn has_widget(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// What the word that ends `before`, the text before the cursor, can become. The
    /// terminal is in the modes that programs expect while this runs, so that a key can
    /// interrupt it.
    ///
    /// An answer that has to be waited for is not waited for here: [`Asked::Waiting`]
    /// says what to wait on, and the question is then put again with the same text.
    fn complete(&mut self, before: &str) -> Asked {
        let _ = before;
        Asked::Answered(None)
    }

    /// Drops a completion that is being waited for, as its answer is not wanted any more.
    fn forget_completion(&mut self) {}

    /// Runs the widget `name`, which the editor does not have itself or which takes the
    /// place of its own, on `buffer`; `keys` are the keys that led to it. The terminal is
    /// in the modes that programs expect while it runs.
    fn widget(&mut self, name: &str, keys: &[u8], buffer: &mut Buffer) -> Custom {
        let _ = (name, keys, buffer);
        Custom::Unknown
    }

    /// The prompt, made anew, for a widget that asks for that.
    fn prompt(&mut self) -> Option<Prompts> {
        None
    }

    /// The prompt before the further lines of a command. It is asked for when a line first
    /// has more than one.
    fn continuation(&mut self) -> String {
        String::new()
    }

    /// A descriptor to wait on besides the keys: when it can be read,
    /// [`Context::ready`] is called.
    fn watch(&self) -> Option<Fd> {
        None
    }

    /// Reads what [`Context::watch`] waited for. Returns the prompts to show from now on,
    /// if they have arrived and are others than the ones shown.
    fn ready(&mut self) -> Option<Prompts> {
        None
    }

    /// Collects the children that have ended and that nothing waits for, so that none stays
    /// around as a zombie while a key is waited for. Returns whether others still run, for
    /// which this is called again when one of them ends.
    fn collect_children(&mut self) -> bool {
        false
    }

    /// Whether there is work that was put off for when no key is waiting.
    fn has_idle_work(&self) -> bool {
        false
    }

    /// Does one piece of the work that was put off. The terminal is in the modes that
    /// programs expect while it runs, and the line is drawn again after it.
    fn idle(&mut self) {}
}

/// What came of asking what a word can become.
#[derive(Debug)]
#[non_exhaustive]
pub enum Asked {
    /// The answer; `None` if nothing is known about the word.
    Answered(Option<Completion>),
    /// No answer yet: the question is to be put again once `fd` can be read or `until`
    /// has come.
    Waiting {
        /// What can be read when there is more of the answer.
        fd: Fd,
        /// When the one that is asked is given up.
        until: Instant,
    },
}

/// How reading a line ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// With a command to run.
    Line(String),
    /// With the interrupt key: the line is abandoned.
    Interrupted,
    /// With the end of the input, or the end-of-file key on an empty line.
    Eof,
}

/// Puts the terminal back into the modes it was in, whichever way reading ends.
struct Restore {
    input: Fd,
    output: Fd,
    modes: TerminalModes,
    /// Whether the terminal still marks pasted text, which it does until the line is left.
    paste_marked: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.paste_marked {
            let _ = ponsh_sys::write_all(self.output, PASTE_OFF);
        }
        let _ = ponsh_sys::set_terminal_modes(self.input, &self.modes);
    }
}

/// Asks the terminal to mark pasted text, so that a line break in it is not a Return.
const PASTE_ON: &[u8] = b"\x1b[?2004h";
const PASTE_OFF: &[u8] = b"\x1b[?2004l";

/// What the terminal sends after pasted text.
const PASTE_END: &[u8] = b"\x1b[201~";

/// How long nothing of a paste has to come before the interrupt key ends it.
const PASTE_PAUSE: Duration = Duration::from_millis(500);

/// The byte of the interrupt key, Control-C.
const INTERRUPT: u8 = 0x03;

/// The byte of the escape key, with which the sequences of the keys without a letter start.
const ESCAPE: u8 = 0x1b;

/// The width assumed for a terminal that does not tell its size.
const DEFAULT_COLUMNS: usize = 80;

/// How long a key that is also the start of a longer sequence waits for the rest.
const KEY_TIMEOUT: Duration = Duration::from_millis(400);

/// The same while a menu is open, where the key that leaves it is, unless it is bound
/// anew, the one that the sequences of other keys start with: long enough for the rest of
/// a sequence that a terminal sends, too short to be seen.
const MENU_KEY_TIMEOUT: Duration = Duration::from_millis(50);

/// The styles of what the editor draws itself, each as the parameters of the control
/// sequence for it; an empty one leaves the text as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Styles {
    /// How an earlier command goes on, after the text.
    pub suggestion: String,
    /// The mark after output that did not end its line.
    pub mark: String,
    /// The menu of a completion.
    pub menu: MenuStyles,
}

impl Default for Styles {
    fn default() -> Self {
        Styles {
            suggestion: "90".to_owned(),
            mark: "7".to_owned(),
            menu: MenuStyles::default(),
        }
    }
}

/// A line editor on a terminal.
#[derive(Debug)]
pub struct Editor {
    input: Fd,
    output: Fd,
    /// The bytes of a key sequence that is not whole yet.
    pending: Vec<u8>,
    /// Bytes to read before those of the terminal.
    pushed: VecDeque<u8>,
    buffer: Buffer,
    prompt: Prompt,
    /// The prompt at the right end of the row the text starts in.
    right: Prompt,
    /// The prompt before the further lines of the text, once there has been such a line.
    continuation: Option<Prompt>,
    /// The modes of the terminal while a line is read.
    editing: Option<TerminalModes>,
    /// Which of the lines to step back through is shown; their number while the new line is.
    index: usize,
    /// The new line, kept while the history is shown.
    stash: String,
    /// The row the cursor was left in, counted from the start of the prompt.
    cursor_row: usize,
    /// The row the text ends in.
    end_row: usize,
    /// Earlier states of the text, to go back to.
    undo: Vec<(String, usize)>,
    /// States that were gone back from.
    redo: Vec<(String, usize)>,
    /// The widget that ran last.
    last: String,
    /// What the commands of a search through the history start with, while one goes on.
    prefix: Option<String>,
    /// A line shown below the text.
    message: Option<String>,
    /// How an earlier command goes on after the text.
    suggestion: String,
    /// How many commands back the last word was taken from, and how long it was.
    last_word: (usize, usize),
    /// Whether the prompt is on the screen as it is to be, so that only the text after it
    /// is drawn again.
    prompt_drawn: bool,
    /// How many texts bound to keys were read without a key from the terminal between
    /// them.
    hops: usize,
    /// How many widgets of the shell are running inside each other.
    depth: usize,
    /// The lines of the menu of a completion, while one is open.
    menu: Vec<String>,
    /// How long the rest of a key sequence is waited for when what has come of it is
    /// bound by itself too.
    key_timeout: Duration,
    /// Whether a completion leaves the cursor at the end of the word it was made in.
    to_end: bool,
    /// The styles of the line that is being read.
    styles: Styles,
    /// The keys that led to the widget that runs.
    keys: Vec<u8>,
}

/// What is being drawn, and where on the screen the drawing has got to.
struct Canvas {
    out: String,
    position: Position,
    columns: usize,
}

impl Canvas {
    /// Draws a character.
    fn put(&mut self, character: char) {
        self.position.advance(character, self.columns);
        match character {
            '\n' => self.out.push_str("\x1b[K\r\n"),
            // Shown the way a terminal echoes it: control-A as ^A.
            _ if character.is_control() => {
                self.out.push('^');
                let shown = char::from_u32(u32::from(character) ^ 0x40);
                self.out.push(shown.unwrap_or('?'));
            }
            _ => self.out.push(character),
        }
    }

    /// Draws a character of the text that is typed: a further line of it starts with
    /// `continuation`, the prompt for such lines.
    fn typed(&mut self, character: char, continuation: Option<&Prompt>) {
        self.put(character);
        if character == '\n'
            && let Some(continuation) = continuation
        {
            self.out.push_str(&continuation.written);
            for shown in continuation.shown.chars() {
                self.position.advance(shown, self.columns);
            }
        }
    }
}

/// How a menu was left.
enum Chosen {
    /// With a candidate or without one; the line goes on.
    Closed,
    /// With a directory, whose files are to be completed next.
    Into,
    /// By a key that does something else.
    Widget(String),
    /// The input has ended.
    End,
}

/// How long the answer to a completion is waited for before a key is looked at. An answer
/// that comes within it is used as if it had been there at once, so that keys typed right
/// after the one that completes find the word completed; after it, a key is not held up
/// and drops the completion.
const COMPLETION_HOLD: Duration = Duration::from_millis(100);

/// How many directories a menu can be followed into before it is opened by a key again.
const MAX_FOLLOWS: usize = 64;

/// The most lines a menu takes, and the least.
const MENU_LINES: (usize, usize) = (3, 16);

/// How many texts bound to keys may lead to each other before they are taken for a circle.
const MAX_HOPS: usize = 20;

/// How deep widgets of the shell may ask for each other.
const MAX_DEPTH: usize = 16;

/// What the editor waits for.
enum Input {
    /// A key sequence that runs a widget.
    Widget(String),
    /// A character to insert.
    Insert(char),
    /// A signal arrived before a key.
    Signal,
    /// The input has ended.
    End,
}

/// One byte of input, or why there is none.
enum Byte {
    Read(u8),
    /// The time to wait passed.
    Late,
    Signal,
    End,
}

enum Step {
    Continue,
    Done(Outcome),
}

/// Which way a walk through the history goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toward {
    Older,
    Newer,
}

/// Where the cursor is left in a command found by what it starts with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leave {
    /// After what was typed.
    AfterPrefix,
    AtEnd,
}

/// How many bytes the character that starts with `first` has in UTF-8.
fn utf8_len(first: u8) -> usize {
    match first {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    }
}

impl Editor {
    /// An editor that reads keys from `input` and draws on `output`, both the same
    /// terminal.
    #[must_use]
    pub fn new(input: Fd, output: Fd) -> Self {
        Editor {
            input,
            output,
            pending: Vec::new(),
            pushed: VecDeque::new(),
            buffer: Buffer::default(),
            continuation: None,
            editing: None,
            prompt: Prompt::default(),
            right: Prompt::default(),
            index: 0,
            stash: String::new(),
            cursor_row: 0,
            end_row: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            last: String::new(),
            prefix: None,
            message: None,
            suggestion: String::new(),
            last_word: (0, 0),
            prompt_drawn: false,
            hops: 0,
            depth: 0,
            menu: Vec::new(),
            key_timeout: KEY_TIMEOUT,
            to_end: false,
            styles: Styles::default(),
            keys: Vec::new(),
        }
    }

    /// Shows `prompts` and reads a line.
    ///
    /// # Errors
    ///
    /// Returns the system's error if the input is not a terminal or cannot be read.
    pub fn read_line(
        &mut self,
        prompts: &Prompts,
        context: &mut dyn Context,
    ) -> io::Result<Outcome> {
        let modes = ponsh_sys::terminal_modes(self.input)?;
        let editing = modes.for_editing();
        ponsh_sys::set_terminal_modes(self.input, &editing)?;
        self.editing = Some(editing);
        let mut restore = Restore {
            input: self.input,
            output: self.output,
            modes,
            paste_marked: true,
        };
        // If what ran before left the cursor in the middle of a row, the mark stays at the
        // end of its output and the prompt starts on the next row; if not, the blanks end
        // in the last column without moving on, and the prompt is drawn over the mark.
        self.styles = context.styles();
        let blanks = " ".repeat(self.columns().saturating_sub(1));
        let start = match self.styles.mark.as_str() {
            "" => format!("%{blanks}\r"),
            mark => format!("\x1b[{mark}m%\x1b[0m{blanks}\r"),
        };
        ponsh_sys::write_all(self.output, start.as_bytes())?;
        ponsh_sys::write_all(self.output, PASTE_ON)?;
        self.set_prompts(prompts);
        self.continuation = None;
        self.buffer.set("");
        self.buffer.set_word_chars(&context.word_chars());
        self.index = context.recall_len();
        self.stash.clear();
        self.cursor_row = 0;
        self.end_row = 0;
        self.undo.clear();
        self.redo.clear();
        self.last.clear();
        self.prefix = None;
        self.message = None;
        self.prompt_drawn = false;
        let outcome = loop {
            self.suggest(context);
            self.draw(context)?;
            // What was put off is done between keys, once the line is on the screen and
            // while nobody types: a key that waits is read before the next piece of work.
            // The terminal is as programs expect it meanwhile, so that the interrupt key
            // stops a piece of work that does not end.
            let between_keys = self.pushed.is_empty() && self.pending.is_empty();
            let mut worked = false;
            while between_keys
                && context.watch().is_none()
                && context.has_idle_work()
                && !self.key_waits()
            {
                ponsh_sys::set_terminal_modes(self.input, &restore.modes)?;
                context.idle();
                ponsh_sys::set_terminal_modes(self.input, &editing)?;
                worked = true;
            }
            if worked {
                // The work may have written, and may have changed what the line shows.
                self.prompt_drawn = false;
                continue;
            }
            let step = match self.next_input(context)? {
                Input::Widget(name) => {
                    self.message = None;
                    self.run(&name, None, context, (&restore.modes, &editing))?
                }
                Input::Insert(character) => {
                    self.message = None;
                    self.run(
                        "self-insert",
                        Some(character),
                        context,
                        (&restore.modes, &editing),
                    )?
                }
                // The terminal may have changed size, or the prompt: the line is drawn
                // again.
                Input::Signal => {
                    self.prompt_drawn = false;
                    Step::Continue
                }
                Input::End => Step::Done(Outcome::Eof),
            };
            if let Step::Done(outcome) = step {
                break outcome;
            }
        };
        // The line is left as it is to stay on the screen, with the terminal as programs
        // expect it, before the line break that their output follows.
        self.suggestion.clear();
        self.message = None;
        self.draw(context)?;
        let mark: &[u8] = if outcome == Outcome::Interrupted {
            b"^C"
        } else {
            b""
        };
        restore.paste_marked = false;
        self.leave(&[mark, PASTE_OFF].concat())?;
        Ok(outcome)
    }

    /// Whether a key can be read without waiting. An error counts as one, for the read
    /// that follows to report.
    fn key_waits(&self) -> bool {
        ponsh_sys::wait_readable(&[self.input], Some(Duration::ZERO)).map_or(true, |ready| ready[0])
    }

    /// Waits for the answer to a completion: until `fd` can be read or `until` has come.
    /// Returns whether a key came first, which it can only once `hold` has passed. The
    /// interrupt key is taken: it is meant for what is waited for, not for the line.
    fn key_comes_before(&mut self, fd: Fd, until: Instant, hold: Instant) -> io::Result<bool> {
        let now = Instant::now();
        let keys_wait = now < hold;
        if !keys_wait && !self.pushed.is_empty() {
            return Ok(true);
        }
        let (fds, end): (&[Fd], Instant) = if keys_wait {
            (&[fd], hold.min(until))
        } else {
            (&[fd, self.input], until)
        };
        let ready = match ponsh_sys::wait_readable(fds, Some(end.saturating_duration_since(now))) {
            Ok(ready) => ready,
            // A signal, such as the one for a child that ended: there may be an answer.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(false),
            Err(error) => return Err(error),
        };
        // An answer that came together with a key is looked at first.
        if ready[0] || ready.get(1) != Some(&true) {
            return Ok(false);
        }
        let mut bytes = [0_u8; 1];
        match ponsh_sys::read_once(self.input, &mut bytes) {
            Ok(1) if bytes[0] != INTERRUPT => self.pushed.push_back(bytes[0]),
            // The end of the input is found again by the read that follows.
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        Ok(true)
    }

    /// Reads one byte, from what was pushed back or from the terminal, for which it waits
    /// no longer than `wait`.
    fn next_byte(&mut self, context: &mut dyn Context, wait: Option<Duration>) -> io::Result<Byte> {
        if let Some(byte) = self.pushed.pop_front() {
            return Ok(Byte::Read(byte));
        }
        loop {
            let watched = context.watch();
            let fds = [Some(self.input), watched];
            let fds: Vec<Fd> = fds.into_iter().flatten().collect();
            let ready = match ponsh_sys::wait_readable_collecting(&fds, wait, &mut || {
                context.collect_children()
            }) {
                Ok(ready) => ready,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    return Ok(Byte::Signal);
                }
                Err(error) => return Err(error),
            };
            if ready.get(1) == Some(&true) {
                if let Some(prompts) = context.ready() {
                    self.set_prompts(&prompts);
                    self.prompt_drawn = false;
                    return Ok(Byte::Signal);
                }
                if !ready[0] {
                    continue;
                }
            }
            if !ready[0] {
                return Ok(Byte::Late);
            }
            // One byte at a time: what is typed after Return is for the command that then
            // runs, and must stay in the terminal for it.
            let mut bytes = [0_u8; 1];
            return match ponsh_sys::read_once(self.input, &mut bytes) {
                Ok(0) => Ok(Byte::End),
                Ok(_) => {
                    self.hops = 0;
                    Ok(Byte::Read(bytes[0]))
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(Byte::Signal),
                Err(error) => Err(error),
            };
        }
    }

    /// Takes the binding `binding` of the bytes read so far: a widget is returned, text is
    /// put before the input.
    fn take(&mut self, binding: Binding, unread: &[u8]) -> Option<Input> {
        let used = self.pending.len().saturating_sub(unread.len());
        self.keys.clear();
        self.keys.extend_from_slice(&self.pending[..used]);
        self.pending.clear();
        for &byte in unread.iter().rev() {
            self.pushed.push_front(byte);
        }
        match binding {
            Binding::Widget(name) => Some(Input::Widget(name)),
            Binding::Text(text) => {
                self.hops += 1;
                if self.hops > MAX_HOPS {
                    // Texts that lead to each other in a circle would be read for ever.
                    self.pushed.clear();
                    self.message = Some("ponsh: a key's text leads back to itself".to_owned());
                    return Some(Input::Signal);
                }
                for &byte in text.iter().rev() {
                    self.pushed.push_front(byte);
                }
                None
            }
        }
    }

    /// Waits for the next thing to act on.
    fn next_input(&mut self, context: &mut dyn Context) -> io::Result<Input> {
        loop {
            let ambiguous = matches!(context.keymap().lookup(&self.pending), Lookup::Ambiguous(_));
            let wait = (ambiguous && !self.pending.is_empty()).then_some(self.key_timeout);
            match self.next_byte(context, wait)? {
                Byte::Read(byte) => self.pending.push(byte),
                Byte::Late => {
                    // Nothing more came: the keys so far are the whole sequence.
                    if let Some(binding) = context.keymap().get(&self.pending).cloned()
                        && let Some(input) = self.take(binding, &[])
                    {
                        return Ok(input);
                    }
                    self.pending.clear();
                    continue;
                }
                Byte::Signal => return Ok(Input::Signal),
                Byte::End => return Ok(Input::End),
            }
            let found = match context.keymap().lookup(&self.pending) {
                Lookup::Bound(binding) => Some((binding.clone(), None)),
                Lookup::Prefix | Lookup::Ambiguous(_) => continue,
                // The longest start of the keys that is a sequence of its own is taken,
                // and what follows it is read again. An escape is not such a start: what
                // came right after it is the rest of one key, not a key of its own.
                Lookup::Unbound => (1..self.pending.len())
                    .rev()
                    .filter(|&cut| self.pending[..cut] != [ESCAPE])
                    .find_map(|cut| {
                        let binding = context.keymap().get(&self.pending[..cut])?.clone();
                        Some((binding, Some(self.pending[cut..].to_vec())))
                    }),
            };
            let input = match found {
                Some((binding, unread)) => self.take(binding, &unread.unwrap_or_default()),
                None => self.unbound(),
            };
            if let Some(input) = input {
                return Ok(input);
            }
        }
    }

    /// Makes what it can of bytes that no key sequence starts with: a character to insert,
    /// or nothing, for a key that does nothing.
    fn unbound(&mut self) -> Option<Input> {
        let first = *self.pending.first()?;
        match first {
            // No sequence goes on with an escape: one starts another key, such as a paste,
            // and what came before it is dropped alone.
            ESCAPE if self.pending.len() > 1 && self.pending.ends_with(&[ESCAPE]) => {
                self.pending.clear();
                self.pushed.push_front(ESCAPE);
                None
            }
            ESCAPE => {
                // A sequence for a key that is not bound is read to its end and dropped.
                let whole = match self.pending.get(1) {
                    Some(b'[') => {
                        let last = self.pending.last().copied().unwrap_or(0);
                        self.pending.len() > 2 && (0x40..=0x7e).contains(&last)
                    }
                    Some(b'O') => self.pending.len() > 2,
                    _ => true,
                };
                if whole {
                    self.pending.clear();
                }
                None
            }
            0..=0x1f | 0x7f => {
                self.pending.remove(0);
                self.unread_pending();
                None
            }
            _ => {
                let length = utf8_len(first);
                if self.pending.len() < length {
                    return None;
                }
                let character = std::str::from_utf8(&self.pending[..length])
                    .ok()
                    .and_then(|text| text.chars().next());
                self.pending.drain(..length);
                self.unread_pending();
                character.map(Input::Insert)
            }
        }
    }

    /// Puts the bytes of a sequence that came to nothing back before the input.
    fn unread_pending(&mut self) {
        for byte in self.pending.drain(..).rev() {
            self.pushed.push_front(byte);
        }
    }

    /// Runs a widget and keeps what is needed to undo it and to tell what came before the
    /// next one.
    fn run(
        &mut self,
        name: &str,
        inserted: Option<char>,
        context: &mut dyn Context,
        modes: (&TerminalModes, &TerminalModes),
    ) -> io::Result<Step> {
        // Outside a menu the key that leaves one does nothing at all: it ends neither a
        // search nor a row of kills, as any other widget would.
        if name == "cancel-completion" && !context.has_widget(name) {
            return Ok(Step::Continue);
        }
        let before = (self.buffer.text().to_owned(), self.buffer.cursor());
        let searching = self.prefix.take();
        if name.contains("-search") || name.ends_with("-history") {
            self.prefix = searching;
        }
        if name != "insert-last-word" {
            self.last_word = (0, 0);
        }
        if !matches!(name, "yank" | "yank-pop") {
            self.buffer.end_yank();
        }
        if !widgets::is_kill(name.trim_start_matches('.')) {
            self.buffer.end_kill();
        }
        if let Some(character) = inserted {
            self.keys.clear();
            self.keys
                .extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        }
        let step = self.widget(name, context, modes)?;
        let typing = name == "self-insert" && self.last == "self-insert";
        if self.buffer.text() != before.0 && !matches!(name, "undo" | "redo") {
            if !typing {
                self.undo.push(before);
            }
            self.redo.clear();
        }
        name.clone_into(&mut self.last);
        Ok(step)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each widget, most of them a line"
    )]
    fn widget(
        &mut self,
        name: &str,
        context: &mut dyn Context,
        modes: (&TerminalModes, &TerminalModes),
    ) -> io::Result<Step> {
        // A function made into a widget takes the place of the editor's own of that name,
        // which a dot before the name still reaches.
        if !name.starts_with('.') && context.has_widget(name) {
            return self.custom(name, context, modes);
        }
        let name = name.trim_start_matches('.');
        let at_end = self.buffer.cursor() == self.buffer.text().len();
        match name {
            "self-insert" => {
                if let Some(typed) = widgets::typed(&self.keys) {
                    self.buffer.insert(typed.encode_utf8(&mut [0; 4]));
                }
            }
            "accept-line" => return Ok(self.accept(context)),
            "send-break" => return Ok(Step::Done(Outcome::Interrupted)),
            "delete-char-or-list" if self.buffer.text().is_empty() => {
                return Ok(Step::Done(Outcome::Eof));
            }
            "delete-char-or-list" => self.buffer.delete_forward(),
            "clear-screen" => {
                ponsh_sys::write_all(self.output, b"\x1b[H\x1b[2J")?;
                self.cursor_row = 0;
                self.prompt_drawn = false;
            }
            "reset-prompt" => {
                if let Some(prompts) = context.prompt() {
                    self.set_prompts(&prompts);
                }
                self.prompt_drawn = false;
            }
            "magic-space" => {
                self.abbreviate(context);
                // A blank shows what the references to the history stand for.
                if let Ok(Some(expanded)) = context.expand(self.buffer.text()) {
                    self.buffer.set(&expanded);
                }
                self.buffer.insert(" ");
            }
            "expand-abbreviation" => {
                self.abbreviate(context);
            }
            "forward-char" | "end-of-line" | "autosuggest-accept"
                if at_end && !self.suggestion.is_empty() =>
            {
                let suggestion = std::mem::take(&mut self.suggestion);
                self.buffer.insert(&suggestion);
            }
            "forward-word" | "emacs-forward-word" if at_end && !self.suggestion.is_empty() => {
                // The next word of the suggestion is taken into the text.
                let mut word = Buffer::default();
                word.set_with_cursor(&self.suggestion, 0);
                word.set_word_chars(&context.word_chars());
                word.next_word();
                let taken = self.suggestion[..word.cursor()].to_owned();
                self.buffer.insert(&taken);
            }
            // There is nothing to leave: a menu takes the key itself.
            "redisplay" | "autosuggest-accept" | "cancel-completion" => {}
            "up-line-or-history" | "up-history" => {
                if name == "up-history" || !self.buffer.line_up() {
                    self.step_history(Toward::Older, context);
                }
            }
            "down-line-or-history" | "down-history" => {
                if name == "down-history" || !self.buffer.line_down() {
                    self.step_history(Toward::Newer, context);
                }
            }
            "history-beginning-search-backward" | "history-search-backward" => {
                self.search_prefix(Toward::Older, Leave::AfterPrefix, context);
            }
            "history-beginning-search-forward" | "history-search-forward" => {
                self.search_prefix(Toward::Newer, Leave::AfterPrefix, context);
            }
            "up-line-or-beginning-search" | "up-line-or-search" => {
                if !self.buffer.line_up() {
                    self.search_prefix(Toward::Older, Leave::AtEnd, context);
                }
            }
            "down-line-or-beginning-search" | "down-line-or-search" => {
                if !self.buffer.line_down() {
                    self.search_prefix(Toward::Newer, Leave::AtEnd, context);
                }
            }
            "beginning-of-buffer-or-history" => self.buffer.start(),
            "end-of-buffer-or-history" => self.buffer.finish(),
            "history-incremental-search-backward" | "history-incremental-search-forward" => {
                return self.search_within(context, modes);
            }
            "undo" => {
                if let Some((text, cursor)) = self.undo.pop() {
                    let now = (self.buffer.text().to_owned(), self.buffer.cursor());
                    self.redo.push(now);
                    self.buffer.set_with_cursor(&text, cursor);
                }
            }
            "redo" => {
                if let Some((text, cursor)) = self.redo.pop() {
                    let now = (self.buffer.text().to_owned(), self.buffer.cursor());
                    self.undo.push(now);
                    self.buffer.set_with_cursor(&text, cursor);
                }
            }
            "quoted-insert" => {
                if let Byte::Read(byte) = self.next_byte(context, None)? {
                    let mut bytes = vec![byte];
                    while bytes.len() < utf8_len(byte) {
                        let Byte::Read(more) = self.next_byte(context, None)? else {
                            break;
                        };
                        bytes.push(more);
                    }
                    self.buffer.insert(&String::from_utf8_lossy(&bytes));
                }
            }
            "bracketed-paste" => {
                let pasted = self.read_paste(context)?;
                let text = String::from_utf8_lossy(&pasted);
                self.buffer
                    .insert(&text.replace("\r\n", "\n").replace('\r', "\n"));
            }
            "insert-last-word" => self.insert_last_word(context),
            "expand-or-complete"
            | "complete-word"
            | "menu-complete"
            | "menu-expand-or-complete"
            | "reverse-menu-complete"
            | "list-choices" => return self.complete(context, modes),
            _ => {
                if !widgets::edit(&mut self.buffer, name) {
                    return self.custom(name, context, modes);
                }
            }
        }
        Ok(Step::Continue)
    }

    /// Puts `candidate` in the place of the word that `completion` is for.
    fn put(&mut self, completion: &Completion, candidate: &Candidate) {
        let written = completion.written(&candidate.value);
        self.buffer
            .replace_before_cursor(completion.start, &written);
        if self.to_end {
            // What follows the cursor up to the next blank is the rest of the word.
            let cursor = self.buffer.cursor();
            let rest = &self.buffer.text()[cursor..];
            let word = rest.find([' ', '\t', '\n']).unwrap_or(rest.len());
            self.buffer.set_cursor(cursor + word);
        }
        let cursor = self.buffer.cursor();
        let spaced = self.buffer.text()[cursor..].starts_with([' ', '\t']);
        if candidate.end == End::Space && !spaced {
            self.buffer.insert(" ");
        }
    }

    /// Completes the word before the cursor: with the one candidate if there is just one,
    /// else as far as all candidates agree, and with the one chosen from a menu.
    fn complete(
        &mut self,
        context: &mut dyn Context,
        (cooked, editing): (&TerminalModes, &TerminalModes),
    ) -> io::Result<Step> {
        self.to_end = context.completes_to_end();
        for _ in 0..MAX_FOLLOWS {
            let before = self.buffer.text()[..self.buffer.cursor()].to_owned();
            let hold = Instant::now() + COMPLETION_HOLD;
            let completion = loop {
                ponsh_sys::set_terminal_modes(self.input, cooked)?;
                let asked = context.complete(&before);
                ponsh_sys::set_terminal_modes(self.input, editing)?;
                match asked {
                    Asked::Answered(completion) => break completion,
                    Asked::Waiting { fd, until } => {
                        if self.key_comes_before(fd, until, hold)? {
                            // What is typed is not held up, and makes the answer stale.
                            context.forget_completion();
                            return Ok(Step::Continue);
                        }
                    }
                }
            };
            let Some(completion) = completion else {
                break;
            };
            if completion.start > before.len() || !before.is_char_boundary(completion.start) {
                break;
            }
            match completion.candidates.as_slice() {
                [] => break,
                [only] => {
                    self.put(&completion, only);
                    break;
                }
                _ => {}
            }
            let typed = &before[completion.start..];
            let values = completion
                .candidates
                .iter()
                .map(|candidate| candidate.value.as_str());
            let common = completion.written(common_prefix(values));
            // What was typed is only made longer, never into something else.
            let grows = common.len() > typed.len()
                && common.is_char_boundary(typed.len())
                && common[..typed.len()].eq_ignore_ascii_case(typed);
            if grows {
                self.buffer.replace_before_cursor(completion.start, &common);
            }
            self.key_timeout = MENU_KEY_TIMEOUT;
            let chosen = self.choose(&completion, context);
            self.key_timeout = KEY_TIMEOUT;
            self.menu.clear();
            let chosen = chosen?;
            match chosen {
                Chosen::Closed => break,
                Chosen::Into => {}
                Chosen::Widget(name) => return self.widget(&name, context, (cooked, editing)),
                Chosen::End => return Ok(Step::Done(Outcome::Eof)),
            }
        }
        Ok(Step::Continue)
    }

    /// Shows the candidates of `completion` in a menu until one is taken or the menu is
    /// left. What is typed narrows the menu.
    fn choose(&mut self, completion: &Completion, context: &mut dyn Context) -> io::Result<Chosen> {
        let mut menu = Menu::new(completion.candidates.clone());
        menu.set_styles(self.styles.menu.clone());
        let mut filter = String::new();
        loop {
            let (columns, rows) = ponsh_sys::terminal_size(self.output)
                .map_or((DEFAULT_COLUMNS, 24), |(columns, rows)| {
                    (usize::from(columns), usize::from(rows))
                });
            self.menu = menu.render(columns, (rows / 2).clamp(MENU_LINES.0, MENU_LINES.1));
            self.suggestion.clear();
            self.draw(context)?;
            let name = match self.next_input(context)? {
                Input::Insert('/')
                    if menu
                        .chosen()
                        .is_some_and(|chosen| chosen.value.ends_with('/')) =>
                {
                    if let Some(chosen) = menu.chosen() {
                        self.put(completion, chosen);
                    }
                    return Ok(Chosen::Into);
                }
                Input::Insert(character) => {
                    filter.push(character);
                    menu.set_filter(&filter);
                    continue;
                }
                Input::Widget(name) => name,
                Input::Signal => {
                    self.prompt_drawn = false;
                    continue;
                }
                Input::End => return Ok(Chosen::End),
            };
            match name.as_str() {
                "expand-or-complete" | "complete-word" | "menu-complete" | "forward-char" => {
                    menu.next();
                }
                "reverse-menu-complete" | "backward-char" => menu.previous(),
                "down-line-or-beginning-search" | "down-line-or-history" | "down-history" => {
                    menu.move_lines(1);
                }
                "up-line-or-beginning-search" | "up-line-or-history" | "up-history" => {
                    menu.move_lines(-1);
                }
                "backward-delete-char" if !filter.is_empty() => {
                    filter.pop();
                    menu.set_filter(&filter);
                }
                "accept-line" | "magic-space" => {
                    if let Some(chosen) = menu.chosen() {
                        self.put(completion, chosen);
                    }
                    return Ok(Chosen::Closed);
                }
                "cancel-completion" | "send-break" | "backward-delete-char" => {
                    return Ok(Chosen::Closed);
                }
                _ => return Ok(Chosen::Widget(name)),
            }
        }
    }

    /// Reads pasted text up to the mark that ends it.
    ///
    /// A paste whose mark never comes, from a terminal that was cut off in the middle of
    /// one, would take every key from then on. It is not taken to have ended by itself
    /// after a while, as the rest of a paste that was only held up would then be read as
    /// keys, and its line breaks would run commands. But once it has paused, the interrupt
    /// key ends it, with what has come of it.
    fn read_paste(&mut self, context: &mut dyn Context) -> io::Result<Vec<u8>> {
        let mut pasted = Vec::new();
        let mut last = Instant::now();
        while !pasted.ends_with(PASTE_END) {
            // The wait ends now and then for the pause to be seen however the key comes.
            match self.next_byte(context, Some(PASTE_PAUSE))? {
                Byte::Read(INTERRUPT) if last.elapsed() >= PASTE_PAUSE => return Ok(pasted),
                Byte::Read(byte) => {
                    last = Instant::now();
                    pasted.push(byte);
                }
                Byte::Late | Byte::Signal => {}
                Byte::End => return Ok(pasted),
            }
        }
        pasted.truncate(pasted.len() - PASTE_END.len());
        Ok(pasted)
    }

    /// Runs a widget of the shell, with the terminal as programs expect it.
    fn custom(
        &mut self,
        name: &str,
        context: &mut dyn Context,
        (cooked, editing): (&TerminalModes, &TerminalModes),
    ) -> io::Result<Step> {
        if self.depth >= MAX_DEPTH {
            self.message = Some(format!("ponsh: {name}: widgets call each other too deeply"));
            return Ok(Step::Continue);
        }
        // A function that stands for typing a character runs at every key, between keys
        // that are still to be read: the terminal stays as the editor has it, so that it
        // neither echoes those keys nor takes the ones that edit a line for itself. Only
        // the keys that send signals do so, to stop a function that does not end.
        let typing = name == "self-insert";
        if typing {
            ponsh_sys::set_terminal_modes(self.input, &editing.with_signals())?;
        } else {
            ponsh_sys::write_all(self.output, PASTE_OFF)?;
            ponsh_sys::set_terminal_modes(self.input, cooked)?;
        }
        let custom = context.widget(name, &self.keys, &mut self.buffer);
        self.prompt_drawn = false;
        ponsh_sys::set_terminal_modes(self.input, editing)?;
        if !typing {
            ponsh_sys::write_all(self.output, PASTE_ON)?;
        }
        let Custom::Done(requests) = custom else {
            return Ok(Step::Continue);
        };
        self.depth += 1;
        let mut step = Step::Continue;
        for request in requests {
            match request {
                Request::Message(message) => self.message = Some(message),
                Request::Exit => step = Step::Done(Outcome::Eof),
                Request::Widget(asked) => match self.widget(&asked, context, (cooked, editing)) {
                    Ok(Step::Continue) => {}
                    ended => {
                        self.depth -= 1;
                        return ended;
                    }
                },
            }
        }
        self.depth -= 1;
        Ok(step)
    }

    /// Puts what the abbreviation before the cursor stands for in its place. Returns
    /// whether there was one.
    fn abbreviate(&mut self, context: &mut dyn Context) -> bool {
        let before = &self.buffer.text()[..self.buffer.cursor()];
        let Some((start, expansion)) = context.abbreviation(before) else {
            return false;
        };
        if start > self.buffer.cursor() || !self.buffer.text().is_char_boundary(start) {
            return false;
        }
        self.buffer.replace_before_cursor(start, &expansion);
        true
    }

    /// Return: runs the line, unless it is not a whole command yet or names earlier
    /// commands, which are then put in their place for the user to look at first.
    fn accept(&mut self, context: &mut dyn Context) -> Step {
        self.abbreviate(context);
        match context.expand(self.buffer.text()) {
            Ok(Some(expanded)) => {
                self.buffer.set(&expanded);
                if context.verifies_history() {
                    return Step::Continue;
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.message = Some(error.to_string());
                return Step::Continue;
            }
        }
        if !context.is_complete(self.buffer.text()) {
            self.buffer.finish();
            self.buffer.insert("\n");
            return Step::Continue;
        }
        Step::Done(Outcome::Line(self.buffer.text().to_owned()))
    }

    /// Shows the line at `index` of those to step back through, or the new line for the
    /// index after the last.
    fn show(&mut self, index: usize, context: &dyn Context) {
        if self.index == context.recall_len() {
            self.buffer.text().clone_into(&mut self.stash);
        }
        self.index = index;
        match context.recall(index) {
            Some(line) => self.buffer.set(line.text()),
            None => self.buffer.set(&self.stash),
        }
    }

    fn step_history(&mut self, toward: Toward, context: &dyn Context) {
        let index = match toward {
            Toward::Older => self.index.checked_sub(1),
            Toward::Newer => (self.index < context.recall_len()).then_some(self.index + 1),
        };
        if let Some(index) = index {
            self.show(index, context);
        }
    }

    /// Goes to the nearest command that starts with what stood before the cursor when the
    /// search began.
    fn search_prefix(&mut self, toward: Toward, leave: Leave, context: &dyn Context) {
        let typed = &self.buffer.text()[..self.buffer.cursor()];
        let prefix = self.prefix.get_or_insert_with(|| typed.to_owned()).clone();
        let length = context.recall_len();
        let mut index = self.index;
        let found = loop {
            index = match toward {
                Toward::Older => match index.checked_sub(1) {
                    Some(index) => index,
                    None => return,
                },
                Toward::Newer if index >= length => return,
                Toward::Newer => index + 1,
            };
            match context.recall(index).map(Recalled::text) {
                Some(command) if !command.starts_with(&prefix) => {}
                Some(command) if command == self.buffer.text() => {}
                _ => break index,
            }
        };
        self.show(found, context);
        if leave == Leave::AfterPrefix {
            self.buffer.set_cursor(prefix.len());
        }
    }

    /// Reads what to look for and shows the newest command that holds it; the key of the
    /// search goes on to older ones. Any other key ends the search and does what it does.
    fn search_within(
        &mut self,
        context: &mut dyn Context,
        modes: (&TerminalModes, &TerminalModes),
    ) -> io::Result<Step> {
        let saved = (
            self.buffer.text().to_owned(),
            self.buffer.cursor(),
            self.index,
        );
        let mut query = String::new();
        let mut failing = false;
        let mut toward = Toward::Older;
        loop {
            let state = if failing { "failing " } else { "" };
            let way = if toward == Toward::Older {
                "bck"
            } else {
                "fwd"
            };
            self.message = Some(format!("{state}{way}-i-search: {query}_"));
            self.suggestion.clear();
            self.draw(context)?;
            let (from, widget) = match self.next_input(context)? {
                Input::Insert(character) => {
                    query.push(character);
                    (self.index, None)
                }
                Input::Widget(name) => match name.as_str() {
                    "magic-space" => {
                        query.push(' ');
                        (self.index, None)
                    }
                    "history-incremental-search-backward" => {
                        toward = Toward::Older;
                        (self.index.saturating_sub(1), None)
                    }
                    "history-incremental-search-forward" => {
                        toward = Toward::Newer;
                        (self.index + 1, None)
                    }
                    "backward-delete-char" => {
                        query.pop();
                        self.index = saved.2;
                        (context.recall_len().saturating_sub(1), None)
                    }
                    _ => (0, Some(name)),
                },
                Input::Signal => {
                    self.prompt_drawn = false;
                    continue;
                }
                Input::End => return Ok(Step::Done(Outcome::Eof)),
            };
            if let Some(name) = widget {
                self.message = None;
                if name == "send-break" {
                    self.buffer.set_with_cursor(&saved.0, saved.1);
                    self.index = saved.2;
                    return Ok(Step::Continue);
                }
                return self.widget(&name, context, modes);
            }
            let last = context.recall_len().saturating_sub(1);
            let holds = |index: &usize| matches!(context.recall(*index), Some(Recalled::Kept(command)) if command.contains(&query));
            let found = match toward {
                Toward::Older => (0..=from.min(last)).rev().find(holds),
                Toward::Newer => (from..=last).find(holds),
            };
            failing = found.is_none() && !query.is_empty();
            match found {
                Some(index) if !query.is_empty() => self.show(index, context),
                _ => {}
            }
        }
    }

    /// Inserts the last word of the command before; pressed again, of the one before that.
    fn insert_last_word(&mut self, context: &dyn Context) {
        let (back, inserted) = self.last_word;
        let Some(index) = context.history_len().checked_sub(back + 1) else {
            return;
        };
        let Some(command) = context.history(index) else {
            return;
        };
        let Some(word) = widgets::shell_words(command).pop() else {
            return;
        };
        let word = &command[word];
        let start = self.buffer.cursor().saturating_sub(inserted);
        if self.buffer.text().is_char_boundary(start) {
            self.buffer.replace_before_cursor(start, word);
        }
        self.last_word = (back + 1, word.len());
    }

    /// Looks for the newest command that starts with the text, to show how it goes on.
    fn suggest(&mut self, context: &dyn Context) {
        self.suggestion.clear();
        let text = self.buffer.text();
        if text.is_empty() || self.buffer.cursor() != text.len() || self.message.is_some() {
            return;
        }
        let rest = (0..context.history_len()).rev().find_map(|index| {
            let rest = context.history(index)?.strip_prefix(text)?;
            (!rest.is_empty()).then_some(rest)
        });
        if let Some(rest) = rest {
            rest.clone_into(&mut self.suggestion);
        }
    }

    fn set_prompts(&mut self, prompts: &Prompts) {
        self.prompt = Prompt::new(&prompts.left);
        self.right = Prompt::new(&prompts.right);
    }

    fn columns(&self) -> usize {
        let columns =
            ponsh_sys::terminal_size(self.output).map(|(columns, _)| usize::from(columns));
        columns.unwrap_or(DEFAULT_COLUMNS)
    }

    /// Draws the prompt at the right end after the text, which ends at `position`, if the
    /// text ends in `row`, where it started, and leaves a column between itself and the
    /// prompt. The last column stays empty, so that the terminal does not move on to the
    /// next row.
    fn draw_right(&self, out: &mut String, position: &mut Position, row: usize, columns: usize) {
        let Some(width) = self.right.width().filter(|&width| width > 0) else {
            return;
        };
        let start = position.settled(columns);
        if start.row != row || start.col + width + 2 > columns {
            return;
        }
        if position.col >= columns {
            // The prompt before the line filled its last row.
            out.push_str("\r\n");
        }
        let _ = write!(out, "\x1b[K\x1b[{}G", columns - width);
        out.push_str(&self.right.written);
        *position = Position {
            row,
            col: columns - 1,
        };
    }

    /// Draws the prompt, the text and what goes with it again, over what was there, and
    /// puts the cursor in its place.
    fn draw(&mut self, context: &mut dyn Context) -> io::Result<()> {
        let columns = self.columns();
        self.fetch_continuation(context)?;
        let spans = context.highlight(self.buffer.text());
        let mut canvas = Canvas {
            out: String::new(),
            position: Position::default(),
            columns,
        };
        for character in self.prompt.shown.chars() {
            canvas.position.advance(character, columns);
        }
        // The prompt is drawn once; after that, only what follows it.
        let kept = std::mem::replace(&mut self.prompt_drawn, true) && canvas.position.col < columns;
        let up = if kept {
            self.cursor_row.saturating_sub(canvas.position.row)
        } else {
            self.cursor_row
        };
        if up > 0 {
            let _ = write!(canvas.out, "\x1b[{up}A");
        }
        canvas.out.push('\r');
        if !kept {
            canvas.out.push_str(&self.prompt.written);
        } else if canvas.position.col > 0 {
            let _ = write!(canvas.out, "\x1b[{}C", canvas.position.col);
        }
        let first_row = canvas.position.settled(columns).row;
        let cursor = self.draw_text(&mut canvas, &spans);
        self.draw_right(&mut canvas.out, &mut canvas.position, first_row, columns);
        if let Some(message) = &self.message {
            canvas.put('\n');
            for character in message.chars() {
                canvas.put(character);
            }
        }
        for line in &self.menu {
            // Each line is narrower than the screen and carries its own colors.
            canvas.put('\n');
            canvas.out.push_str(line);
            canvas.position.col = drawn_width(line).min(columns.saturating_sub(1));
        }
        let Canvas {
            mut out, position, ..
        } = canvas;
        if position.col >= columns {
            // The terminal has not moved on from the full row yet.
            out.push_str("\r\n");
        }
        // What an earlier, longer text left behind goes.
        out.push_str("\x1b[J");
        let end = position.settled(columns);
        if end.row > cursor.row {
            let _ = write!(out, "\x1b[{}A", end.row - cursor.row);
        }
        out.push('\r');
        if cursor.col > 0 {
            let _ = write!(out, "\x1b[{}C", cursor.col);
        }
        self.cursor_row = cursor.row;
        self.end_row = end.row;
        ponsh_sys::write_all(self.output, out.as_bytes())
    }

    /// Asks for the prompt before the further lines of the text, the first time there is
    /// such a line. Making it may run commands of the user: the keys that send signals do
    /// so meanwhile, to stop one that does not end, and the line is drawn from its start
    /// afterwards, as the commands may have written.
    fn fetch_continuation(&mut self, context: &mut dyn Context) -> io::Result<()> {
        let lines = self.buffer.text().contains('\n') || self.suggestion.contains('\n');
        if !lines || self.continuation.is_some() {
            return Ok(());
        }
        let Some(editing) = self.editing else {
            return Ok(());
        };
        ponsh_sys::set_terminal_modes(self.input, &editing.with_signals())?;
        self.continuation = Some(Prompt::new(&context.continuation()));
        self.prompt_drawn = false;
        ponsh_sys::set_terminal_modes(self.input, &editing)
    }

    /// Draws the text in the styles of `spans`, and the suggestion after it. Returns where
    /// the cursor belongs.
    fn draw_text(&self, canvas: &mut Canvas, spans: &[Span]) -> Position {
        let columns = canvas.columns;
        let continuation = self.continuation.as_ref();
        let mut spans = spans.iter().peekable();
        let mut cursor = None;
        let mut styled = None;
        for (offset, character) in self.buffer.text().char_indices() {
            if offset == self.buffer.cursor() {
                cursor = Some(canvas.position.settled(columns));
            }
            if styled.is_some_and(|end| end <= offset) {
                canvas.out.push_str("\x1b[0m");
                styled = None;
            }
            while spans.peek().is_some_and(|span| span.end <= offset) {
                spans.next();
            }
            // The prompt of a further line is not drawn in the style of the text: a style
            // ends before the line does, and starts again after the prompt.
            if character == '\n' && styled.take().is_some() {
                canvas.out.push_str("\x1b[0m");
            }
            if styled.is_none()
                && character != '\n'
                && let Some(span) = spans.peek()
                && span.start <= offset
            {
                let _ = write!(canvas.out, "\x1b[{}m", span.style);
                styled = Some(span.end);
            }
            canvas.typed(character, continuation);
        }
        if styled.is_some() {
            canvas.out.push_str("\x1b[0m");
        }
        let cursor = cursor.unwrap_or(canvas.position.settled(columns));
        let style = &self.styles.suggestion;
        for line in self.suggestion.split_inclusive('\n') {
            let (text, ended) = match line.strip_suffix('\n') {
                Some(text) => (text, true),
                None => (line, false),
            };
            if !style.is_empty() && !text.is_empty() {
                let _ = write!(canvas.out, "\x1b[{style}m");
            }
            for character in text.chars() {
                canvas.put(character);
            }
            if !style.is_empty() && !text.is_empty() {
                canvas.out.push_str("\x1b[0m");
            }
            if ended {
                canvas.typed('\n', continuation);
            }
        }
        cursor
    }

    /// Moves below the text, after writing `mark` at its end, so that what comes next
    /// starts on a line of its own.
    fn leave(&mut self, mark: &[u8]) -> io::Result<()> {
        let mut out = Vec::new();
        if self.end_row > self.cursor_row {
            out.extend_from_slice(format!("\x1b[{}B", self.end_row - self.cursor_row).as_bytes());
        }
        out.extend_from_slice(mark);
        out.extend_from_slice(b"\r\n");
        self.cursor_row = 0;
        self.end_row = 0;
        ponsh_sys::write_all(self.output, &out)
    }
}
