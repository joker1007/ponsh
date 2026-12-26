//! The text being edited and the place of the cursor in it.

use crate::layout::width;

/// A line of text, which may hold line breaks, with a cursor and the texts that were
/// killed.
#[derive(Debug, Default, Clone)]
pub struct Buffer {
    text: String,
    /// The byte offset of the cursor, always at the start of a character.
    cursor: usize,
    /// The killed texts, the last one at the end.
    ring: Vec<String>,
    /// Where the text that was yanked last stands and which of the ring it is, until
    /// something else is done.
    yanked: Option<(std::ops::Range<usize>, usize)>,
    /// The characters that are part of a word besides letters and digits.
    word_chars: String,
    /// Whether the last thing done was a kill, which the next kill then adds to.
    killing: bool,
}

/// How many killed texts are kept.
const RING_SIZE: usize = 16;

/// How the letters of a word are changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// All to capitals.
    Upper,
    /// All to small letters.
    Lower,
    /// The first to a capital and the others to small letters.
    Capitalized,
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

    /// Whether a character is part of a word, for the keys that move by words.
    fn in_word(&self, character: char) -> bool {
        character.is_alphanumeric() || self.word_chars.contains(character)
    }

    /// Sets the characters that are part of a word besides letters and digits.
    pub fn set_word_chars(&mut self, word_chars: &str) {
        word_chars.clone_into(&mut self.word_chars);
    }

    /// Moves the cursor to the byte offset `cursor`, or to the start of the character it
    /// is in, or to the end of the text if it is beyond that.
    pub fn set_cursor(&mut self, cursor: usize) {
        let mut cursor = cursor.min(self.text.len());
        while !self.text.is_char_boundary(cursor) {
            cursor -= 1;
        }
        self.cursor = cursor;
    }

    /// Replaces the text and moves the cursor to the byte offset `cursor` in it.
    pub fn set_with_cursor(&mut self, text: &str, cursor: usize) {
        text.clone_into(&mut self.text);
        self.set_cursor(cursor);
    }

    /// Replaces the text from the byte offset `start` to the cursor with `text`.
    ///
    /// # Panics
    ///
    /// Panics if `start` is after the cursor or inside a character.
    pub fn replace_before_cursor(&mut self, start: usize, text: &str) {
        self.text.replace_range(start..self.cursor, text);
        self.cursor = start + text.len();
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
        while self
            .before()
            .is_some_and(|character| !self.in_word(character))
        {
            self.left();
        }
        while self
            .before()
            .is_some_and(|character| self.in_word(character))
        {
            self.left();
        }
    }

    /// Moves the cursor forward to the end of a word.
    pub fn word_right(&mut self) {
        while self
            .after()
            .is_some_and(|character| !self.in_word(character))
        {
            self.right();
        }
        while self
            .after()
            .is_some_and(|character| self.in_word(character))
        {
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
            let backward = other < self.cursor;
            match self.ring.last_mut() {
                // Kills in a row make one text, in the order it stood in.
                Some(last) if self.killing && backward => last.insert_str(0, &removed),
                Some(last) if self.killing => last.push_str(&removed),
                _ => {
                    if self.ring.len() == RING_SIZE {
                        self.ring.remove(0);
                    }
                    self.ring.push(removed);
                }
            }
            self.killing = true;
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
        let Some(index) = self.ring.len().checked_sub(1) else {
            return;
        };
        self.yank_from(index);
    }

    fn yank_from(&mut self, index: usize) {
        let start = self.cursor;
        let killed = std::mem::take(&mut self.ring[index]);
        self.insert(&killed);
        self.ring[index] = killed;
        self.yanked = Some((start..self.cursor, index));
    }

    /// Replaces the text that was just yanked with the one killed before it.
    pub fn yank_pop(&mut self) {
        let Some((range, index)) = self.yanked.take() else {
            return;
        };
        // The text may have changed since without the yank having been ended.
        if self.text.get(range.clone()) != self.ring.get(index).map(String::as_str) {
            return;
        }
        self.text.replace_range(range.clone(), "");
        self.cursor = range.start;
        let index = index.checked_sub(1).unwrap_or(self.ring.len() - 1);
        self.yank_from(index);
    }

    /// Ends a row of kills: the next kill starts a text of its own.
    pub fn end_kill(&mut self) {
        self.killing = false;
    }

    /// Forgets which text was yanked last: what comes next is no continuation of it.
    pub fn end_yank(&mut self) {
        self.yanked = None;
    }

    /// Moves the cursor forward to the start of the next word.
    pub fn next_word(&mut self) {
        while self
            .after()
            .is_some_and(|character| self.in_word(character))
        {
            self.right();
        }
        while self
            .after()
            .is_some_and(|character| !self.in_word(character))
        {
            self.right();
        }
    }

    /// Moves the cursor to the start of the text.
    pub fn start(&mut self) {
        self.cursor = 0;
    }

    /// Kills the line the cursor is in, without its line break.
    pub fn kill_line(&mut self) {
        self.cursor = self.line_start();
        self.remove(self.line_end(), Keep::Killed);
    }

    /// Kills all of the text.
    pub fn kill_all(&mut self) {
        self.cursor = 0;
        self.remove(self.text.len(), Keep::Killed);
    }

    /// Changes the letters of the word after the cursor and moves past it.
    pub fn change_case(&mut self, case: Case) {
        while self
            .after()
            .is_some_and(|character| !self.in_word(character))
        {
            self.right();
        }
        let start = self.cursor;
        self.word_right();
        let word = &self.text[start..self.cursor];
        let changed = match case {
            Case::Upper => word.to_uppercase(),
            Case::Lower => word.to_lowercase(),
            Case::Capitalized => {
                let mut characters = word.chars();
                let first = characters.next().map(char::to_uppercase);
                let mut changed: String = first.into_iter().flatten().collect();
                changed.push_str(&characters.as_str().to_lowercase());
                changed
            }
        };
        self.replace_before_cursor(start, &changed);
    }

    /// Inserts the word of the shell that stands before the cursor once more.
    pub fn copy_previous_word(&mut self) {
        let words = crate::widgets::shell_words(&self.text[..self.cursor]);
        if let Some(word) = words.last() {
            let word = self.text[word.clone()].to_owned();
            self.insert(&word);
        }
    }

    /// Swaps the characters around the cursor, or the last two at the end of the text.
    pub fn transpose(&mut self) {
        let cursor = self.cursor;
        if self.after().is_none() {
            self.left();
        }
        let (Some(before), Some(after)) = (self.before(), self.after()) else {
            self.cursor = cursor;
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
