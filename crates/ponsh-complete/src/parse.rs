//! Which word of a command line is being completed, and what kind of word it is. The line
//! is read as far as the cursor and need not be a whole command.

use std::ops::Range;

/// What kind of word is being completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The name of a command.
    Command,
    /// An argument of the command whose words are in [`Line::words`].
    Argument,
    /// The file of a redirection.
    Redirect,
    /// The name of a variable, after a dollar sign.
    Variable,
}

/// A command line up to the cursor, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Where the simple command that the cursor is in starts.
    pub command_start: usize,
    /// Where the first of [`Line::words`] starts: the name of the command. Where the word
    /// being completed starts if there is none.
    pub words_start: usize,
    /// The words of that command before the one being completed, without their quoting.
    /// Assignments before the command and the files of redirections are left out.
    pub words: Vec<String>,
    /// The word being completed, as far as it is typed, without its quoting.
    pub current: String,
    /// Where the text that a candidate takes the place of starts.
    pub start: usize,
    /// What kind of word it is.
    pub role: Role,
    /// How much of [`Line::current`] is a reference to a variable that the word starts
    /// with, such as `$HOME` or `${HOME}`; zero if it starts with none.
    pub reference: usize,
    /// Where in [`Line::current`] the tildes are that were typed for a home directory, as
    /// [`typed_tildes`] finds them.
    pub tildes: Vec<usize>,
}

/// The words after which a command starts.
const BEFORE_COMMAND: &[&str] = &[
    "if", "then", "else", "elif", "while", "until", "do", "time", "{", "!",
];

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether `word`, as it was typed, is an assignment to a variable; if so, where its value
/// starts.
fn assignment(word: &str) -> Option<usize> {
    let equals = word.find('=')?;
    let name = word[..equals].strip_suffix('+').unwrap_or(&word[..equals]);
    let named =
        !name.is_empty() && !name.as_bytes()[0].is_ascii_digit() && name.bytes().all(is_name_byte);
    named.then_some(equals + 1)
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    command_start: usize,
    words: Vec<String>,
    /// Whether the next word is the file of a redirection.
    redirect: bool,
    /// Where the first of the words starts.
    first: Option<usize>,
}

/// A word that was read: where it starts, what it says without its quoting, and where
/// the name of a variable that it ends with starts.
#[derive(Default)]
struct Word {
    start: usize,
    text: String,
    variable: Option<usize>,
    /// Where in the text a reference to a variable is that starts the word, or the value
    /// that the word assigns.
    reference: Range<usize>,
    /// Where in the text the tildes are that can stand for a home directory.
    tildes: Vec<usize>,
}

impl Word {
    /// How long the reference to a variable is that the text has at `start`; zero if it
    /// has none there.
    fn reference_from(&self, start: usize) -> usize {
        if self.reference.start == start {
            self.reference.len()
        } else {
            0
        }
    }

    /// The tildes of the text that it has from `start` on.
    fn tildes_from(&self, start: usize) -> Vec<usize> {
        let behind = self.tildes.iter().filter_map(|at| at.checked_sub(start));
        behind.collect()
    }
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Scanner {
            text,
            bytes: text.as_bytes(),
            at: 0,
            command_start: 0,
            words: Vec::new(),
            redirect: false,
            first: None,
        }
    }
}

impl Scanner<'_> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at + ahead).copied()
    }

    fn start_command(&mut self) {
        self.words.clear();
        self.first = None;
        self.redirect = false;
        self.command_start = self.at;
    }

    /// Steps over what stands between `open`, which the scanner is past, and its `close`.
    /// Returns whether the close is there.
    fn skip_to_close(&mut self, open: u8, close: u8) -> bool {
        let mut depth = 1_usize;
        while let Some(byte) = self.peek(0) {
            self.at += 1;
            match byte {
                b'\\' => self.at = (self.at + 1).min(self.bytes.len()),
                b'\'' => {
                    let rest = &self.bytes[self.at..];
                    let end = rest.iter().position(|&quote| quote == b'\'');
                    self.at = end.map_or(self.bytes.len(), |end| self.at + end + 1);
                }
                _ if byte == close => {
                    depth -= 1;
                    if depth == 0 {
                        return true;
                    }
                }
                _ if byte == open && open != close => depth += 1,
                _ => {}
            }
        }
        false
    }

    /// Reads what follows a dollar sign, which the scanner is at, into `word`. Returns
    /// whether the cursor is inside a command substitution, whose commands are then read
    /// as the line.
    fn dollar(&mut self, word: &mut Word) -> bool {
        let dollar = self.at;
        let start = word.text.len();
        let leading = start == 0 || word.text.ends_with('=');
        let mut named = false;
        self.at += 1;
        match self.peek(0) {
            Some(b'(') => {
                self.at += 1;
                let inside = self.at;
                if !self.skip_to_close(b'(', b')') {
                    self.at = inside;
                    return true;
                }
            }
            Some(b'{') => {
                self.at += 1;
                let name = self.at;
                if self.skip_to_close(b'{', b'}') {
                    let inside = &self.bytes[name..self.at - 1];
                    named = !inside.is_empty() && inside.iter().all(|&byte| is_name_byte(byte));
                } else {
                    let named = self.bytes[name..].iter().all(|&byte| is_name_byte(byte));
                    word.variable = named.then_some(name);
                }
            }
            _ => {
                let name = self.at;
                while self.peek(0).is_some_and(is_name_byte) {
                    self.at += 1;
                }
                word.variable = (self.at == self.bytes.len()).then_some(name);
                named = self.at > name;
            }
        }
        word.text.push_str(&self.text[dollar..self.at]);
        if leading && named {
            word.reference = start..word.text.len();
        }
        false
    }

    /// Reads a word. Returns `None` if the cursor turned out to be inside a command
    /// substitution, at whose start the scanner then is.
    fn word(&mut self) -> Option<Word> {
        let mut word = Word {
            start: self.at,
            text: String::new(),
            variable: None,
            reference: 0..0,
            tildes: Vec::new(),
        };
        // Whether the scanner is where a tilde stands for a home directory: at the start, or
        // after an equals sign or a colon that is not quoted.
        let mut at_place = true;
        while let Some(byte) = self.peek(0) {
            let is_place = std::mem::take(&mut at_place);
            match byte {
                b' ' | b'\t' | b'\n' | b';' | b'|' | b'&' | b'(' | b')' | b'<' | b'>' => break,
                b'\\' => {
                    self.at += 1;
                    if let Some(escaped) = self.text[self.at..].chars().next() {
                        word.text.push(escaped);
                        self.at += escaped.len_utf8();
                    }
                }
                b'\'' => {
                    let rest = &self.text[self.at + 1..];
                    let end = rest.find('\'');
                    word.text.push_str(&rest[..end.unwrap_or(rest.len())]);
                    self.at = end.map_or(self.bytes.len(), |end| self.at + end + 2);
                }
                b'"' => {
                    self.at += 1;
                    loop {
                        match self.peek(0) {
                            None => break,
                            Some(b'"') => {
                                self.at += 1;
                                break;
                            }
                            Some(b'\\')
                                if self.peek(1).is_some_and(|next| b"\"\\$`".contains(&next)) =>
                            {
                                word.text.push(char::from(self.bytes[self.at + 1]));
                                self.at += 2;
                            }
                            Some(b'$') => {
                                if self.dollar(&mut word) {
                                    return None;
                                }
                            }
                            Some(_) => {
                                let character = self.text[self.at..].chars().next().unwrap_or(' ');
                                word.text.push(character);
                                self.at += character.len_utf8();
                            }
                        }
                    }
                }
                b'$' => {
                    if self.dollar(&mut word) {
                        return None;
                    }
                }
                b'`' => {
                    self.at += 1;
                    let inside = self.at;
                    if !self.skip_to_close(b'`', b'`') {
                        self.at = inside;
                        return None;
                    }
                    word.text.push_str(&self.text[inside - 1..self.at]);
                }
                _ => {
                    let character = self.text[self.at..].chars().next().unwrap_or(' ');
                    if character == '~' && is_place {
                        word.tildes.push(word.text.len());
                    }
                    at_place = matches!(character, '=' | ':');
                    word.text.push(character);
                    self.at += character.len_utf8();
                }
            }
        }
        Some(word)
    }
}

/// Takes apart `before`, the text of a command line before the cursor.
#[must_use]
pub fn parse(before: &str) -> Line {
    let mut scanner = Scanner::new(before);
    // The word the cursor is at the end of, if it is at one.
    let mut last: Option<Word> = None;
    while let Some(byte) = scanner.peek(0) {
        last = None;
        match byte {
            b' ' | b'\t' => scanner.at += 1,
            b'\n' | b';' | b'|' | b'&' | b'(' | b')' => {
                scanner.at += 1;
                if byte == b'&' && scanner.peek(0) == Some(b'>') {
                    continue;
                }
                scanner.start_command();
            }
            b'<' | b'>' => {
                while scanner.peek(0).is_some_and(|byte| b"<>&|".contains(&byte)) {
                    scanner.at += 1;
                }
                scanner.redirect = true;
            }
            b'#' => {
                let rest = &before[scanner.at..];
                scanner.at = rest.find('\n').map_or(before.len(), |end| scanner.at + end);
            }
            _ => {
                let Some(word) = scanner.word() else {
                    scanner.start_command();
                    continue;
                };
                if scanner.at < before.len() {
                    // A whole word before the cursor.
                    let typed = &before[word.start..scanner.at];
                    let number =
                        !typed.is_empty() && typed.bytes().all(|byte| byte.is_ascii_digit());
                    if number && matches!(scanner.peek(0), Some(b'<' | b'>')) {
                        // The descriptor of a redirection.
                    } else if std::mem::take(&mut scanner.redirect) {
                        // The file of a redirection.
                    } else if scanner.words.is_empty() && BEFORE_COMMAND.contains(&typed) {
                        scanner.start_command();
                    } else if !(scanner.words.is_empty() && assignment(typed).is_some()) {
                        scanner.first.get_or_insert(word.start);
                        scanner.words.push(word.text);
                    }
                } else {
                    last = Some(word);
                }
            }
        }
    }
    let word = last.unwrap_or_else(|| Word {
        start: before.len(),
        ..Word::default()
    });
    let command_start = scanner.command_start.min(word.start);
    let words_start = scanner.first.unwrap_or(word.start);
    if let Some(name) = word.variable {
        return Line {
            command_start,
            words_start,
            words: scanner.words,
            current: before[name..].to_owned(),
            start: name,
            role: Role::Variable,
            reference: 0,
            tildes: Vec::new(),
        };
    }
    let typed = &before[word.start..];
    let role = if scanner.redirect {
        Role::Redirect
    } else if !scanner.words.is_empty() {
        Role::Argument
    } else if let Some(value) = assignment(typed) {
        // The value of an assignment is completed as a file.
        let name_length = word.text.find('=').map_or(0, |equals| equals + 1);
        return Line {
            command_start,
            words_start,
            words: scanner.words,
            current: word.text[name_length..].to_owned(),
            start: word.start + value,
            role: Role::Redirect,
            reference: word.reference_from(name_length),
            tildes: word.tildes_from(name_length),
        };
    } else {
        Role::Command
    };
    Line {
        command_start,
        words_start,
        words: scanner.words,
        reference: word.reference_from(0),
        tildes: word.tildes_from(0),
        current: word.text,
        start: word.start,
        role,
    }
}

/// Where the tildes are in what the word `typed` says that were typed for a home directory:
/// those that are not quoted, at its start or after an equals sign or a colon.
#[must_use]
pub fn typed_tildes(typed: &str) -> Vec<usize> {
    let mut scanner = Scanner::new(typed);
    scanner.word().map_or_else(Vec::new, |word| word.tildes)
}

/// Writes `value` so that the shell reads it as one word that says just that, except for the
/// tildes at the offsets `homes`: they were typed for a home directory and stay as they are.
#[must_use]
pub fn quote(value: &str, homes: &[usize]) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    let mut previous = None;
    for (index, character) in value.char_indices() {
        match character {
            '\n' => {
                quoted.push_str("$'\\n'");
                previous = Some(character);
                continue;
            }
            ' ' | '\t' | '\\' | '"' | '\'' | '<' | '>' | ';' | '|' | '&' | '(' | ')' | '$'
            | '`' | '?' | '*' | '[' | '!' | '{' => quoted.push('\\'),
            '#' if index == 0 => quoted.push('\\'),
            '~' if matches!(previous, None | Some('=' | ':')) && !homes.contains(&index) => {
                quoted.push('\\');
            }
            _ => {}
        }
        quoted.push(character);
        previous = Some(character);
    }
    quoted
}
