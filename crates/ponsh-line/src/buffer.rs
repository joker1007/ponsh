//! The text being edited and the place of the cursor in it.

use crate::layout::width;

/// A line of text, which may hold line breaks, with a cursor and the text last killed.
#[derive(Debug, Default, Clone)]
pub struct Buffer {
    text: String,
    /// The byte offset of the cursor, always at the start of a character.
    cursor: usize,
    killed: String,
}

/// Whether a character is part of a word, for the keys that move by words.
fn in_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

impl Buffer {
    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The byte offset of the cursor in the text.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Replaces the text and puts the cursor at its end.
    pub fn set(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.cursor = self.text.len();
    }

    /// Inserts `text` at the cursor.
    pub fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn before(&self) -> Option<char> {
        self.text[..self.cursor].chars().next_back()
    }

    fn after(&self) -> Option<char> {
        self.text[self.cursor..].chars().next()
    }

    /// Moves the cursor back by one character and what is drawn over it. Returns whether
    /// it moved.
    pub fn left(&mut self) -> bool {
        let start = self.cursor;
        while let Some(character) = self.before() {
            self.cursor -= character.len_utf8();
            if width(character) > 0 || character == '\n' {
                break;
            }
        }
        self.cursor != start
    }

    /// Moves the cursor forward by one character and what is drawn over it. Returns
    /// whether it moved.
    pub fn right(&mut self) -> bool {
        let Some(character) = self.after() else {
            return false;
        };
        self.cursor += character.len_utf8();
        while let Some(next) = self.after() {
            if width(next) > 0 || next == '\n' {
                break;
            }
            self.cursor += next.len_utf8();
        }
        true
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self) -> usize {
        self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |at| self.cursor + at)
    }

    /// Moves the cursor to the start of its line.
    pub fn home(&mut self) {
        self.cursor = self.line_start();
    }

    /// Moves the cursor to the end of its line.
    pub fn end(&mut self) {
        self.cursor = self.line_end();
    }

    /// Moves the cursor to the end of the text.
    pub fn finish(&mut self) {
        self.cursor = self.text.len();
    }

    /// Moves the cursor to the line above, to the same count of characters from its start
    /// if the line is that long. Returns whether there is a line above.
    pub fn line_up(&mut self) -> bool {
        let start = self.line_start();
        if start == 0 {
            return false;
        }
        let offset = self.text[start..self.cursor].chars().count();
        self.cursor = start - 1;
        self.cursor = self.line_start();
        self.forward_in_line(offset);
        true
    }

    /// Moves the cursor to the line below. Returns whether there is one.
    pub fn line_down(&mut self) -> bool {
        let end = self.line_end();
        if end == self.text.len() {
            return false;
        }
        let offset = self.text[self.line_start()..self.cursor].chars().count();
        self.cursor = end + 1;
        self.forward_in_line(offset);
        true
    }

    fn forward_in_line(&mut self, count: usize) {
        for _ in 0..count {
            match self.after() {
                Some(character) if character != '\n' => self.cursor += character.len_utf8(),
                _ => break,
            }
        }
    }

    /// Moves the cursor back to the start of a word.
    pub fn word_left(&mut self) {
        while self.before().is_some_and(|character| !in_word(character)) {
            self.left();
        }
        while self.before().is_some_and(in_word) {
            self.left();
        }
    }

    /// Moves the cursor forward to the end of a word.
    pub fn word_right(&mut self) {
        while self.after().is_some_and(|character| !in_word(character)) {
            self.right();
        }
        while self.after().is_some_and(in_word) {
            self.right();
        }
    }

    /// Removes the text between the cursor and `other`, keeping it for [`Buffer::yank`]
    /// if `keep` is set, and leaves the cursor where the text was.
    fn remove(&mut self, other: usize, keep: Keep) {
        let range = self.cursor.min(other)..self.cursor.max(other);
        if range.is_empty() {
            return;
        }
        let removed: String = self.text.drain(range.clone()).collect();
        if keep == Keep::Killed {
            self.killed = removed;
        }
        self.cursor = range.start;
    }

    /// Deletes the character before the cursor.
    pub fn delete_back(&mut self) {
        let end = self.cursor;
        if self.left() {
            let start = std::mem::replace(&mut self.cursor, end);
            self.remove(start, Keep::Dropped);
        }
    }

    /// Deletes the character at the cursor.
    pub fn delete_forward(&mut self) {
        let start = self.cursor;
        if self.right() {
            self.remove(start, Keep::Dropped);
        }
    }

    /// Kills the text from the cursor to the end of its line, or the line break if the
    /// cursor is at it.
    pub fn kill_to_end(&mut self) {
        let end = self.line_end();
        let end = if end == self.cursor {
            (end + 1).min(self.text.len())
        } else {
            end
        };
        self.remove(end, Keep::Killed);
    }

    /// Kills the text from the start of the line to the cursor.
    pub fn kill_to_start(&mut self) {
        self.remove(self.line_start(), Keep::Killed);
    }

    /// Kills back to the start of the word before the cursor, where a word is what stands
    /// between blanks.
    pub fn kill_blank_word_back(&mut self) {
        let end = self.cursor;
        while self.before().is_some_and(char::is_whitespace) {
            self.left();
        }
        while self
            .before()
            .is_some_and(|character| !character.is_whitespace())
        {
            self.left();
        }
        let start = std::mem::replace(&mut self.cursor, end);
        self.remove(start, Keep::Killed);
    }

    /// Kills back to the start of the word before the cursor.
    pub fn kill_word_back(&mut self) {
        let end = self.cursor;
        self.word_left();
        let start = std::mem::replace(&mut self.cursor, end);
        self.remove(start, Keep::Killed);
    }

    /// Kills forward to the end of the word after the cursor.
    pub fn kill_word_forward(&mut self) {
        let start = self.cursor;
        self.word_right();
        self.remove(start, Keep::Killed);
    }

    /// Inserts the text that was killed last.
    pub fn yank(&mut self) {
        let killed = std::mem::take(&mut self.killed);
        self.insert(&killed);
        self.killed = killed;
    }

    /// Swaps the characters around the cursor, or the last two at the end of the text.
    pub fn transpose(&mut self) {
        if self.after().is_none() {
            self.left();
        }
        let (Some(before), Some(after)) = (self.before(), self.after()) else {
            return;
        };
        let start = self.cursor - before.len_utf8();
        let end = self.cursor + after.len_utf8();
        let mut swapped = String::with_capacity(end - start);
        swapped.push(after);
        swapped.push(before);
        self.text.replace_range(start..end, &swapped);
        self.cursor = end;
    }
}

/// What becomes of removed text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// It can be yanked back.
    Killed,
    /// It is gone.
    Dropped,
}
