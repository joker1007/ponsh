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
    /// A field of which it does not matter what was quoted.
    pub(crate) fn plain(text: Bytes) -> Self {
        Field {
            text,
            ..Field::default()
        }
    }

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
    /// The field with a backslash before those of the quoted characters that are in `special`,
    /// to show it.
    pub(crate) fn escaped(&self, special: &[u8]) -> Bytes {
        let mut text = Bytes::with_capacity(self.text.len() + 8);
        for (index, &byte) in self.text.iter().enumerate() {
            if special.contains(&byte) && self.is_quoted(index) {
                text.push(b'\\');
            }
            text.push(byte);
        }
        text
    }

    /// The field as an extended regular expression: quoted characters match themselves.
    /// Outside a bracket expression they get a backslash; inside one, where a backslash
    /// is a character like any other, they stand as they are.
    pub(crate) fn regex(&self) -> Bytes {
        let mut regex = Bytes::with_capacity(self.text.len() + 8);
        let mut quoted = self.quoted.iter().copied().peekable();
        // Where the bracket expression being read started its members, if one is open.
        let mut bracket: Option<usize> = None;
        let mut index = 0;
        while index < self.text.len() {
            while quoted.peek().is_some_and(|&(_, end)| end <= index) {
                quoted.next();
            }
            let is_quoted = quoted.peek().is_some_and(|&(start, _)| start <= index);
            let byte = self.text[index];
            match bracket {
                None if is_quoted => {
                    if b".[]{}()*+?^$|\\".contains(&byte) {
                        regex.push(b'\\');
                    }
                }
                None if byte == b'\\' && index + 1 < self.text.len() => {
                    regex.push(byte);
                    index += 1;
                    regex.push(self.text[index]);
                    index += 1;
                    continue;
                }
                None if byte == b'[' => {
                    let negated = self.text.get(index + 1) == Some(&b'^');
                    bracket = Some(index + 1 + usize::from(negated));
                }
                // A class such as [:alpha:] is passed over whole.
                Some(_) if !is_quoted && byte == b'[' => {
                    let rest = &self.text[index + 1..];
                    let class = rest.first().filter(|kind| b":.=".contains(kind));
                    let end = class.and_then(|&kind| {
                        rest[1..].windows(2).position(|pair| pair == [kind, b']'])
                    });
                    if let Some(end) = end {
                        regex.extend_from_slice(&self.text[index..index + end + 4]);
                        index += end + 4;
                        continue;
                    }
                }
                // The first member may be the closing bracket itself.
                Some(first) if !is_quoted && byte == b']' && index > first => bracket = None,
                None | Some(_) => {}
            }
            regex.push(byte);
            index += 1;
        }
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
