//! The line editor of ponsh: it reads one command from a terminal, with the keys of emacs
//! for moving and changing the text, and with the history of earlier commands.
//!
//! [`Editor::read_line`] does the reading. What it has to ask of the shell, it asks through
//! a [`Context`].

pub mod buffer;
pub mod keys;
pub mod layout;

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;

use ponsh_sys::{Fd, TerminalModes};

use buffer::Buffer;
use keys::{Decoder, Key};
use layout::{Position, Prompt};

/// What the editor asks of the shell it reads for.
pub trait Context {
    /// How many commands the history holds.
    fn history_len(&self) -> usize;

    /// The command at `index` of the history, oldest first.
    fn history(&self, index: usize) -> Option<&str>;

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
    /// Returns the message to show for a reference that names nothing.
    fn expand(&self, text: &str) -> Result<Option<String>, String> {
        let _ = text;
        Ok(None)
    }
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
struct Restore<'a> {
    input: Fd,
    output: Fd,
    modes: &'a TerminalModes,
    /// Whether the terminal still marks pasted text, which it does until the line is left.
    paste_marked: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.paste_marked {
            let _ = ponsh_sys::write_all(self.output, PASTE_OFF);
        }
        let _ = ponsh_sys::set_terminal_modes(self.input, self.modes);
    }
}

/// Asks the terminal to mark pasted text, so that a line break in it is not a Return.
const PASTE_ON: &[u8] = b"\x1b[?2004h";
const PASTE_OFF: &[u8] = b"\x1b[?2004l";

/// The width assumed for a terminal that does not tell its size.
const DEFAULT_COLUMNS: usize = 80;

/// A line editor on a terminal.
#[derive(Debug)]
pub struct Editor {
    input: Fd,
    output: Fd,
    decoder: Decoder,
    keys: VecDeque<Key>,
    buffer: Buffer,
    /// The place in the history that is shown; its length while the new line is.
    index: usize,
    /// The new line, kept while the history is shown.
    stash: String,
    /// The row the cursor was left in, counted from the start of the prompt.
    cursor_row: usize,
    /// The row the text ends in.
    end_row: usize,
}

/// What the editor waits for.
enum Event {
    Key(Key),
    /// A signal arrived before a key.
    Signal,
    /// The input has ended.
    End,
}

enum Step {
    Continue,
    Done(Outcome),
}

impl Editor {
    /// An editor that reads keys from `input` and draws on `output`, both the same
    /// terminal.
    #[must_use]
    pub fn new(input: Fd, output: Fd) -> Self {
        Editor {
            input,
            output,
            decoder: Decoder::default(),
            keys: VecDeque::new(),
            buffer: Buffer::default(),
            index: 0,
            stash: String::new(),
            cursor_row: 0,
            end_row: 0,
        }
    }

    /// Shows `prompt` and reads a line.
    ///
    /// # Errors
    ///
    /// Returns the system's error if the input is not a terminal or cannot be read.
    pub fn read_line(&mut self, prompt: &str, context: &dyn Context) -> io::Result<Outcome> {
        let modes = ponsh_sys::terminal_modes(self.input)?;
        ponsh_sys::set_terminal_modes(self.input, &modes.for_editing())?;
        let mut restore = Restore {
            input: self.input,
            output: self.output,
            modes: &modes,
            paste_marked: true,
        };
        // If what ran before left the cursor in the middle of a row, the mark stays at the
        // end of its output and the prompt starts on the next row; if not, the blanks end
        // in the last column without moving on, and the prompt is drawn over the mark.
        let blanks = " ".repeat(self.columns().saturating_sub(1));
        let start = format!("\x1b[7m%\x1b[27m{blanks}\r");
        ponsh_sys::write_all(self.output, start.as_bytes())?;
        ponsh_sys::write_all(self.output, PASTE_ON)?;
        let prompt = Prompt::new(prompt);
        self.buffer.set("");
        self.index = context.history_len();
        self.stash.clear();
        self.cursor_row = 0;
        self.end_row = 0;
        let outcome = loop {
            self.draw(&prompt)?;
            let key = match self.next_event()? {
                Event::Key(key) => key,
                // The terminal may have changed size: the line is drawn again.
                Event::Signal => continue,
                Event::End => break Outcome::Eof,
            };
            if let Step::Done(outcome) = self.apply(key, context)? {
                break outcome;
            }
        };
        // The line is left with the terminal as programs expect it, before the line break
        // that their output follows.
        let mark: &[u8] = if outcome == Outcome::Interrupted {
            b"^C"
        } else {
            b""
        };
        restore.paste_marked = false;
        self.leave(&[mark, PASTE_OFF].concat())?;
        Ok(outcome)
    }

    /// Waits for the next thing to act on.
    fn next_event(&mut self) -> io::Result<Event> {
        loop {
            if let Some(key) = self.keys.pop_front() {
                return Ok(Event::Key(key));
            }
            // One byte at a time: what is typed after Return is for the command that then
            // runs, and must stay in the terminal for it.
            let mut bytes = [0_u8; 1];
            match ponsh_sys::read_once(self.input, &mut bytes) {
                Ok(0) => return Ok(Event::End),
                Ok(count) => self.keys.extend(self.decoder.feed(&bytes[..count])),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    return Ok(Event::Signal);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn apply(&mut self, key: Key, context: &dyn Context) -> io::Result<Step> {
        let buffer = &mut self.buffer;
        match key {
            Key::Char(' ') => {
                // A blank shows what the references to the history stand for.
                if let Ok(Some(expanded)) = context.expand(buffer.text()) {
                    buffer.set(&expanded);
                }
                buffer.insert(" ");
            }
            Key::Char(character) => buffer.insert(character.encode_utf8(&mut [0; 4])),
            Key::Paste(text) => buffer.insert(&text),
            Key::Enter => return self.accept(context),
            Key::Ctrl('c') => return Ok(Step::Done(Outcome::Interrupted)),
            Key::Ctrl('d') if buffer.text().is_empty() => return Ok(Step::Done(Outcome::Eof)),
            Key::Ctrl('d') | Key::Delete => buffer.delete_forward(),
            Key::Backspace | Key::Ctrl('h') => buffer.delete_back(),
            Key::Left | Key::Ctrl('b') => {
                buffer.left();
            }
            Key::Right | Key::Ctrl('f') => {
                buffer.right();
            }
            Key::Home | Key::Ctrl('a') => buffer.home(),
            Key::End | Key::Ctrl('e') => buffer.end(),
            Key::WordLeft | Key::Alt('b') => buffer.word_left(),
            Key::WordRight | Key::Alt('f') => buffer.word_right(),
            Key::Ctrl('k') => buffer.kill_to_end(),
            Key::Ctrl('u') => buffer.kill_to_start(),
            Key::Ctrl('w') => buffer.kill_blank_word_back(),
            Key::AltBackspace => buffer.kill_word_back(),
            Key::Alt('d') => buffer.kill_word_forward(),
            Key::Ctrl('y') => buffer.yank(),
            Key::Ctrl('t') => buffer.transpose(),
            Key::Ctrl('l') => {
                ponsh_sys::write_all(self.output, b"\x1b[H\x1b[2J")?;
                self.cursor_row = 0;
            }
            Key::Up | Key::Ctrl('p') => {
                if !buffer.line_up() {
                    self.older(context);
                }
            }
            Key::Down | Key::Ctrl('n') => {
                if !buffer.line_down() {
                    self.newer(context);
                }
            }
            _ => {}
        }
        Ok(Step::Continue)
    }

    /// Return: runs the line, unless it is not a whole command yet or names earlier
    /// commands, which are then put in their place for the user to look at first.
    fn accept(&mut self, context: &dyn Context) -> io::Result<Step> {
        match context.expand(self.buffer.text()) {
            Ok(Some(expanded)) => {
                self.buffer.set(&expanded);
                return Ok(Step::Continue);
            }
            Ok(None) => {}
            Err(message) => {
                self.leave(b"")?;
                ponsh_sys::write_all(self.output, format!("{message}\r\n").as_bytes())?;
                return Ok(Step::Continue);
            }
        }
        if !context.is_complete(self.buffer.text()) {
            self.buffer.finish();
            self.buffer.insert("\n");
            return Ok(Step::Continue);
        }
        Ok(Step::Done(Outcome::Line(self.buffer.text().to_owned())))
    }

    fn older(&mut self, context: &dyn Context) {
        let Some(index) = self.index.checked_sub(1) else {
            return;
        };
        let Some(command) = context.history(index) else {
            return;
        };
        if self.index == context.history_len() {
            self.buffer.text().clone_into(&mut self.stash);
        }
        self.index = index;
        self.buffer.set(command);
    }

    fn newer(&mut self, context: &dyn Context) {
        if self.index >= context.history_len() {
            return;
        }
        self.index += 1;
        match context.history(self.index) {
            Some(command) => self.buffer.set(command),
            None => self.buffer.set(&self.stash),
        }
    }

    fn columns(&self) -> usize {
        let columns =
            ponsh_sys::terminal_size(self.output).map(|(columns, _)| usize::from(columns));
        columns.unwrap_or(DEFAULT_COLUMNS)
    }

    /// Draws the prompt and the text again and puts the cursor in its place.
    fn draw(&mut self, prompt: &Prompt) -> io::Result<()> {
        let columns = self.columns();
        let mut out = String::new();
        if self.cursor_row > 0 {
            let _ = write!(out, "\x1b[{}A", self.cursor_row);
        }
        out.push_str("\r\x1b[J");
        out.push_str(&prompt.written);
        let mut position = Position::default();
        for character in prompt.shown.chars() {
            position.advance(character, columns);
        }
        let mut cursor = None;
        for (offset, character) in self.buffer.text().char_indices() {
            if offset == self.buffer.cursor() {
                cursor = Some(position.settled(columns));
            }
            position.advance(character, columns);
            match character {
                '\n' => out.push_str("\r\n"),
                // Shown the way a terminal echoes it: control-A as ^A.
                _ if character.is_control() => {
                    out.push('^');
                    out.push(char::from_u32(u32::from(character) ^ 0x40).unwrap_or('?'));
                }
                _ => out.push(character),
            }
        }
        if position.col >= columns {
            // The terminal has not moved on from the full row yet.
            out.push_str("\r\n");
        }
        let end = position.settled(columns);
        let cursor = cursor.unwrap_or(end);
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
