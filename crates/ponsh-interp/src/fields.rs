//! Building the fields a word expands to.

use ponsh_expand::split::{Ifs, Piece};

use crate::util::Bytes;

/// One field under construction, or finished.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Field {
    pub(crate) text: Bytes,
    /// The byte ranges of `text` that were quoted, in order.
    quoted: Vec<(usize, usize)>,
    /// Whether an unquoted part has a character that could make the field a pattern.
    pub(crate) maybe_pattern: bool,
}

impl Field {
    /// Returns whether the byte at `index` of the text was quoted.
    pub(crate) fn is_quoted(&self, index: usize) -> bool {
        self.quoted
            .iter()
            .any(|&(start, end)| (start..end).contains(&index))
    }

    /// The field as a pattern: quoted characters are escaped so that they match themselves.
    pub(crate) fn pattern(&self) -> Bytes {
        let mut pattern = Bytes::with_capacity(self.text.len() + 8);
        let mut done = 0;
        for &(start, end) in &self.quoted {
            pattern.extend_from_slice(&self.text[done..start]);
            ponsh_pattern::escape(&self.text[start..end], &mut pattern);
            done = end;
        }
        pattern.extend_from_slice(&self.text[done..]);
        pattern
    }
}

impl Field {
    /// The field as an extended regular expression: quoted characters match themselves.
    pub(crate) fn regex(&self) -> Bytes {
        let mut regex = Bytes::with_capacity(self.text.len() + 8);
        let mut done = 0;
        for &(start, end) in &self.quoted {
            regex.extend_from_slice(&self.text[done..start]);
            for &byte in &self.text[start..end] {
                if b".[]{}()*+?^$|\\".contains(&byte) {
                    regex.push(b'\\');
                }
                regex.push(byte);
            }
            done = end;
        }
        regex.extend_from_slice(&self.text[done..]);
        regex
    }
}

/// Collects the result of expanding one or more words.
#[derive(Debug)]
pub(crate) struct Fields {
    done: Vec<Field>,
    current: Option<Field>,
    /// Whether unquoted expansions are split at `IFS`.
    split: bool,
    /// Set when a quoted `$@` with no elements was expanded: the quotes around it then do
    /// not make a field.
    pub(crate) at_empty: bool,
}

fn has_pattern_char(text: &[u8]) -> bool {
    text.iter()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b'('))
}

impl Fields {
    pub(crate) fn new(split: bool) -> Self {
        Fields {
            done: Vec::new(),
            current: None,
            split,
            at_empty: false,
        }
    }

    /// Returns whether unquoted expansions are split into fields.
    pub(crate) fn splits(&self) -> bool {
        self.split
    }

    fn current(&mut self) -> &mut Field {
        self.current.get_or_insert_with(Field::default)
    }

    /// Appends quoted text. Even empty, it makes the current field exist.
    pub(crate) fn quoted(&mut self, text: &[u8]) {
        let field = self.current();
        let start = field.text.len();
        field.text.extend_from_slice(text);
        if !text.is_empty() {
            match field.quoted.last_mut() {
                Some(last) if last.1 == start => last.1 = field.text.len(),
                _ => field.quoted.push((start, field.text.len())),
            }
        }
    }

    /// Appends unquoted text from the source: never split, and a pattern if it looks like one.
    pub(crate) fn literal(&mut self, text: &[u8]) {
        let pattern = has_pattern_char(text);
        let field = self.current();
        field.text.extend_from_slice(text);
        field.maybe_pattern |= pattern;
    }

    /// Appends the result of an unquoted expansion: split at `ifs` when splitting is on.
    pub(crate) fn expansion(&mut self, text: &[u8], ifs: &Ifs) {
        if !self.split || ifs.is_empty() {
            if !text.is_empty() {
                self.literal(text);
            }
            return;
        }
        ifs.split(text, |piece| match piece {
            Piece::Text(text) => self.literal(text),
            Piece::Gap => self.end_field(),
            Piece::Delimiter => {
                self.current();
                self.end_field();
            }
        });
    }

    /// Ends the current field, if one was started.
    pub(crate) fn end_field(&mut self) {
        self.done.extend(self.current.take());
    }

    pub(crate) fn finish(mut self) -> Vec<Field> {
        self.end_field();
        self.done
    }
}
