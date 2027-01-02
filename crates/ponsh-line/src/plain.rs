//! Reading a line on a terminal that can only print: one whose `TERM` is `dumb`, such as
//! a shell buffer of an editor or the terminal of a test. Nothing is colored, suggested or
//! drawn again: what is typed is written once, the cursor moves with backspaces, and the
//! words a completion offers are listed below the line, which is then written anew, the
//! way readline shows them.

use std::io;
use std::time::{Duration, Instant};

use ponsh_complete::{Completion, End, common_prefix};
use ponsh_sys::{Fd, TerminalModes};
use unicode_width::UnicodeWidthStr as _;

use crate::layout::Prompts;
use crate::{Asked, Context, Outcome, Recalled};

/// How long the rest of the sequence of a key without a letter is waited for.
const SEQUENCE_WAIT: Duration = Duration::from_millis(50);

/// What moves the cursor of the terminal one column back. A character is taken to fill
/// as many columns as it is wide.
const BACK: &str = "\u{8}";

/// Which way a key goes through the history.
#[derive(Debug, Clone, Copy)]
enum Recall {
    Older,
    Newer,
}

/// Puts the terminal back into the modes it was in, whichever way reading ends.
struct Restore {
    input: Fd,
    modes: TerminalModes,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = ponsh_sys::set_terminal_modes(self.input, &self.modes);
    }
}

/// A line editor for a terminal that can only print. The terminal makes a line feed a
/// new line itself, as it does for the output of programs.
#[derive(Debug)]
pub struct Plain {
    input: Fd,
    output: Fd,
    /// What is written before the row the cursor is in.
    prompt: String,
    text: String,
    /// The byte offset of the cursor in the text.
    cursor: usize,
    /// Which of the lines to step back through is shown; their number for the new line.
    index: usize,
    /// The new line, while a command of the history is shown.
    stash: String,
    /// The bytes of a character that is not whole yet.
    partial: Vec<u8>,
}

impl Plain {
    /// An editor that reads keys from `input` and writes to `output`, both the same
    /// terminal.
    #[must_use]
    pub fn new(input: Fd, output: Fd) -> Self {
        Plain {
            input,
            output,
            prompt: String::new(),
            text: String::new(),
            cursor: 0,
            index: 0,
            stash: String::new(),
            partial: Vec::new(),
        }
    }

    fn write(&self, text: &str) -> io::Result<()> {
        ponsh_sys::write_all(self.output, text.as_bytes())
    }

    /// Waits until there is something to read, and collects the children that end meanwhile.
    fn wait(&self, context: &mut dyn Context) -> io::Result<()> {
        let mut collect = || context.collect_children();
        loop {
            match ponsh_sys::wait_readable_collecting(&[self.input], None, &mut collect) {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// The next byte that is typed; `None` at the end of the input.
    fn byte(&self) -> io::Result<Option<u8>> {
        let mut byte = [0_u8; 1];
        loop {
            match ponsh_sys::read_once(self.input, &mut byte) {
                Ok(0) => return Ok(None),
                Ok(_) => return Ok(Some(byte[0])),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// Writes what follows the cursor, and `blanks` over what was there before and is
    /// not any more, and moves back to the cursor.
    fn write_rest(&self, blanks: usize) -> io::Result<()> {
        let rest = &self.text[self.cursor..];
        let back = rest.width() + blanks;
        if back == 0 {
            return Ok(());
        }
        self.write(&format!(
            "{rest}{}{}",
            " ".repeat(blanks),
            BACK.repeat(back)
        ))
    }

    /// Puts `inserted` where the cursor is.
    fn insert(&mut self, inserted: &str) -> io::Result<()> {
        self.text.insert_str(self.cursor, inserted);
        self.cursor += inserted.len();
        self.write(inserted)?;
        self.write_rest(0)
    }

    /// Removes the text from the byte offset `from` up to the cursor.
    fn remove_back_to(&mut self, from: usize) -> io::Result<()> {
        let removed = self.text[from..self.cursor].width();
        self.text.replace_range(from..self.cursor, "");
        self.cursor = from;
        self.write(&BACK.repeat(removed))?;
        self.write_rest(removed)
    }

    /// Removes the text from the cursor up to the byte offset `to`.
    fn remove_up_to(&mut self, to: usize) -> io::Result<()> {
        let removed = self.text[self.cursor..to].width();
        self.text.replace_range(self.cursor..to, "");
        self.write_rest(removed)
    }

    /// The byte offset the row of the cursor starts at: lines before it cannot be
    /// reached again.
    fn row_start(&self) -> usize {
        self.text.rfind('\n').map_or(0, |feed| feed + 1)
    }

    /// The byte offset of the character before the cursor.
    fn before(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(offset, _)| offset)
    }

    /// The byte offset after the character at the cursor.
    fn after(&self) -> usize {
        let next = self.text[self.cursor..].chars().next();
        self.cursor + next.map_or(0, char::len_utf8)
    }

    fn move_to(&mut self, to: usize) -> io::Result<()> {
        if to < self.cursor {
            let back = self.text[to..self.cursor].width();
            self.write(&BACK.repeat(back))?;
        } else {
            self.write(&self.text[self.cursor..to])?;
        }
        self.cursor = to;
        Ok(())
    }

    /// Shows the command of the history before the one that is shown, or the one after
    /// it, which after the last is the new line. Commands of several lines are passed
    /// over, and a line that is part of one stays: only the row of the cursor can be
    /// written again.
    fn recall(&mut self, direction: Recall, context: &dyn Context) -> io::Result<()> {
        if self.text.contains('\n') {
            return Ok(());
        }
        let newest = context.recall_len();
        let mut index = self.index;
        loop {
            index = match direction {
                Recall::Older if index > 0 => index - 1,
                Recall::Newer if index < newest => index + 1,
                _ => return Ok(()),
            };
            let several = |line: Recalled| line.text().contains('\n');
            if !context.recall(index).is_some_and(several) {
                break;
            }
        }
        if self.index == newest {
            self.stash.clone_from(&self.text);
        }
        let shown = match context.recall(index) {
            Some(line) => line.text().to_owned(),
            None => std::mem::take(&mut self.stash),
        };
        self.index = index;
        self.move_to(self.text.len())?;
        self.remove_back_to(0)?;
        self.insert(&shown)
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
        // What was put off has nothing to wait for here: no key is seen until it is done.
        while context.has_idle_work() {
            context.idle();
        }
        let modes = ponsh_sys::terminal_modes(self.input)?;
        let editing = modes.for_editing();
        ponsh_sys::set_terminal_modes(self.input, &editing)?;
        let _restore = Restore {
            input: self.input,
            modes,
        };
        self.prompt.clone_from(&prompts.left);
        self.text.clear();
        self.cursor = 0;
        self.index = context.recall_len();
        self.stash.clear();
        self.partial.clear();
        self.write(&self.prompt)?;
        loop {
            self.wait(context)?;
            let Some(byte) = self.byte()? else {
                return Ok(Outcome::Eof);
            };
            let outcome = match byte {
                b'\r' | b'\n' => self.accept(prompts, context)?,
                0x03 => {
                    self.write("^C\n")?;
                    Some(Outcome::Interrupted)
                }
                0x04 if self.text.is_empty() => Some(Outcome::Eof),
                b'\t' => {
                    // The interrupt key stops a completion that does not end. What is
                    // typed meanwhile is neither shown by the terminal nor taken for a
                    // line.
                    ponsh_sys::set_terminal_modes(self.input, &editing.with_signals())?;
                    let completion = Self::ask(context, &self.text[..self.cursor]);
                    ponsh_sys::set_terminal_modes(self.input, &editing)?;
                    if let Some(completion) = completion {
                        self.complete(&completion)?;
                    }
                    None
                }
                other => {
                    self.edit(other, context)?;
                    None
                }
            };
            if let Some(outcome) = outcome {
                return Ok(outcome);
            }
        }
    }

    /// Takes a key that changes the line or moves in it.
    fn edit(&mut self, key: u8, context: &dyn Context) -> io::Result<()> {
        let start = self.row_start();
        match key {
            0x01 => self.move_to(start),
            0x05 => self.move_to(self.text.len()),
            0x02 if self.cursor > start => self.move_to(self.before()),
            0x06 => self.move_to(self.after()),
            0x7f | 0x08 if self.cursor > start => self.remove_back_to(self.before()),
            // At the start of the row there is nothing to remove.
            0x7f => Ok(()),
            0x04 => self.remove_up_to(self.after()),
            0x15 => self.remove_back_to(start),
            0x0b => self.remove_up_to(self.text.len()),
            0x10 => self.recall(Recall::Older, context),
            0x0e => self.recall(Recall::Newer, context),
            0x1b => self.sequence(context),
            control if control < 0x20 => Ok(()),
            other => {
                self.partial.push(other);
                match std::str::from_utf8(&self.partial) {
                    Ok(typed) => {
                        let typed = typed.to_owned();
                        self.partial.clear();
                        self.insert(&typed)
                    }
                    Err(error) => {
                        if error.error_len().is_some() {
                            self.partial.clear();
                        }
                        Ok(())
                    }
                }
            }
        }
    }

    /// Takes the rest of the sequence of a key without a letter, of which the keys with
    /// an arrow do what the keys with a letter do.
    fn sequence(&mut self, context: &dyn Context) -> io::Result<()> {
        let mut introduced = false;
        let mut last = None;
        // The introducer, any parameters, and the byte that says which key it is.
        while ponsh_sys::wait_readable(&[self.input], Some(SEQUENCE_WAIT))?[0] {
            let Some(byte) = self.byte()? else {
                return Ok(());
            };
            if last.is_none() && matches!(byte, b'[' | b'O') {
                introduced = true;
                last = Some(byte);
                continue;
            }
            last = Some(byte);
            if !introduced || (0x40..=0x7e).contains(&byte) {
                break;
            }
        }
        // A key with Alt is the escape and the key, and does nothing here.
        match last.filter(|_| introduced) {
            Some(b'A') => self.edit(0x10, context),
            Some(b'B') => self.edit(0x0e, context),
            Some(b'C') => self.edit(0x06, context),
            Some(b'D') => self.edit(0x02, context),
            Some(b'H') => self.edit(0x01, context),
            Some(b'F') => self.edit(0x05, context),
            _ => Ok(()),
        }
    }

    /// Ends the line, unless the command goes on in another or names a command of the
    /// history that there is not.
    fn accept(
        &mut self,
        prompts: &Prompts,
        context: &mut dyn Context,
    ) -> io::Result<Option<Outcome>> {
        self.move_to(self.text.len())?;
        self.write("\n")?;
        if !context.is_complete(&self.text) {
            self.text.push('\n');
            self.cursor = self.text.len();
            self.prompt = context.continuation();
            self.write(&self.prompt)?;
            return Ok(None);
        }
        match context.expand(&self.text) {
            Ok(None) => Ok(Some(Outcome::Line(std::mem::take(&mut self.text)))),
            Ok(Some(expanded)) => {
                // What runs in the place of what was typed is shown, as it cannot be
                // looked at first.
                self.write(&format!("{expanded}\n"))?;
                Ok(Some(Outcome::Line(expanded)))
            }
            Err(error) => {
                self.text.clear();
                self.cursor = 0;
                self.prompt.clone_from(&prompts.left);
                self.write(&format!("{error}\n{}", self.prompt))?;
                Ok(None)
            }
        }
    }

    /// What the word that ends `before` can become, waited for.
    fn ask(context: &mut dyn Context, before: &str) -> Option<Completion> {
        loop {
            match context.complete(before) {
                Asked::Answered(completion) => return completion,
                Asked::Waiting { fd, until } => {
                    let left = until.saturating_duration_since(Instant::now());
                    let _ = ponsh_sys::wait_readable(&[fd], Some(left));
                }
            }
        }
    }

    /// Writes into the line what all the candidates of `completion` start with, and
    /// lists them if there is more than one.
    fn complete(&mut self, completion: &Completion) -> io::Result<()> {
        let candidates = &completion.candidates;
        // A word that starts in an earlier row cannot be written again.
        if completion.start < self.row_start() {
            return Ok(());
        }
        let Some(typed) = self.text.get(completion.start..self.cursor) else {
            return Ok(());
        };
        let written: Vec<String> = candidates
            .iter()
            .map(|candidate| completion.written(&candidate.value))
            .collect();
        let replacement = match (candidates.as_slice(), written.as_slice()) {
            ([], _) | (_, []) => return Ok(()),
            ([only], [written]) if only.end == End::Space => format!("{written} "),
            ([_], [written]) => written.clone(),
            _ => common_prefix(written.iter().map(String::as_str)).to_owned(),
        };
        let several = candidates.len() > 1;
        match replacement.strip_prefix(typed) {
            // The line is written anew below the list, with what all of them start with.
            Some(more) if several => {
                let more = more.to_owned();
                self.text.insert_str(self.cursor, &more);
                self.cursor += more.len();
            }
            Some(more) => {
                let more = more.to_owned();
                self.insert(&more)?;
            }
            None if several => {}
            None => {
                self.remove_back_to(completion.start)?;
                self.insert(&replacement)?;
            }
        }
        if several {
            let mut listing = String::new();
            for candidate in candidates {
                listing.push('\n');
                listing.push_str(&candidate.display);
            }
            let row = &self.text[self.row_start()..];
            self.write(&format!("{listing}\n{}{row}", self.prompt))?;
            let back = self.text[self.cursor..].width();
            self.write(&BACK.repeat(back))?;
        }
        Ok(())
    }
}
