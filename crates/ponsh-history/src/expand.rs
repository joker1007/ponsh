//! History expansion, as bash does it: `!!`, `!$`, `!-2:1`, `^old^new` and the rest.

use std::fmt;

/// A line after history expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    /// The line with every history reference replaced.
    pub line: String,
    /// Whether the `:p` modifier asked for the line to be shown and not run.
    pub print_only: bool,
}

/// Why a line could not be expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandError {
    message: String,
}

impl fmt::Display for ExpandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExpandError {}

fn error<T>(message: impl Into<String>) -> Result<T, ExpandError> {
    Err(ExpandError {
        message: message.into(),
    })
}

/// Replaces the history references in `line`. `history` holds the earlier commands, oldest
/// first. Returns `None` if the line has no reference.
///
/// # Errors
///
/// Returns an error if a reference names no command or no word, or if a substitution finds
/// nothing to replace.
pub fn expand<S: AsRef<str>>(line: &str, history: &[S]) -> Result<Option<Expansion>, ExpandError> {
    if !line.contains('!') && !line.starts_with('^') {
        return Ok(None);
    }
    let expander = Expander {
        line,
        pos: 0,
        history: history.iter().map(AsRef::as_ref).collect(),
        out: String::with_capacity(line.len()),
        print_only: false,
        substitution: None,
    };
    expander.run()
}

/// The characters that make a word of their own, as the shell's operators do.
const META: &[u8] = b"|&;()<>";

/// The operators of more than one character, longest first.
const OPERATORS: &[&str] = &[
    "<<<", "<<-", "&>>", ";;&", "&&", "||", ";;", ";&", "|&", "<<", ">>", "<&", ">&", "<>", ">|",
    "&>",
];

/// Splits a command into words roughly as the shell would: at blanks outside quotes, with
/// each operator a word of its own.
pub(crate) fn split_words(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let blank = |byte: u8| matches!(byte, b' ' | b'\t' | b'\n');
    let mut words = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if blank(bytes[at]) {
            at += 1;
            continue;
        }
        let start = at;
        if META.contains(&bytes[at]) {
            let operator = OPERATORS
                .iter()
                .find(|operator| line[at..].starts_with(**operator));
            at += operator.map_or(1, |operator| operator.len());
        } else {
            while at < bytes.len() && !blank(bytes[at]) && !META.contains(&bytes[at]) {
                match bytes[at] {
                    b'\\' => at += 2,
                    // A substitution is part of its word, blanks and parentheses and all.
                    b'$' if bytes.get(at + 1) == Some(&b'(') => {
                        let mut depth = 0_usize;
                        at += 1;
                        while at < bytes.len() {
                            match bytes[at] {
                                b'(' => depth += 1,
                                b')' => depth -= 1,
                                b'\\' => at += 1,
                                _ => {}
                            }
                            at += 1;
                            if depth == 0 {
                                break;
                            }
                        }
                    }
                    quote @ (b'\'' | b'"') => {
                        at += 1;
                        while at < bytes.len() && bytes[at] != quote {
                            at += if quote == b'"' && bytes[at] == b'\\' {
                                2
                            } else {
                                1
                            };
                        }
                        at += 1;
                    }
                    _ => at += 1,
                }
            }
            // A backslash or an open quote may have stepped past the end or into a
            // character: the word ends where the next one can start.
            at = at.min(bytes.len());
            while !line.is_char_boundary(at) {
                at += 1;
            }
        }
        words.push(&line[start..at]);
    }
    words
}

/// One end of a range of words.
#[derive(Clone, Copy)]
enum Bound {
    Index(usize),
    Last,
    BeforeLast,
}

struct Expander<'a> {
    line: &'a str,
    pos: usize,
    history: Vec<&'a str>,
    out: String,
    print_only: bool,
    /// The last `s/old/new/`, for `:&` and for an empty `old`.
    substitution: Option<(String, String)>,
}

impl<'a> Expander<'a> {
    fn rest(&self) -> &'a str {
        &self.line[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.rest().chars().nth(ahead)
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.pos += next.len_utf8();
        Some(next)
    }

    fn run(mut self) -> Result<Option<Expansion>, ExpandError> {
        let mut changed = false;
        if self.line.starts_with('^') {
            self.pos = 1;
            let event = self.back_from_end(1, "^")?;
            let text = self.substitute(event, '^', false)?;
            self.out.push_str(&text);
            changed = true;
        }
        let mut in_double = false;
        while let Some(character) = self.bump() {
            match character {
                '\\' => {
                    self.out.push(character);
                    let escaped = self.bump();
                    self.out.extend(escaped);
                }
                '\'' if !in_double => {
                    self.out.push(character);
                    while let Some(quoted) = self.bump() {
                        self.out.push(quoted);
                        if quoted == '\'' {
                            break;
                        }
                    }
                }
                // The parameters of the last background process and of indirection, and a
                // pattern that excludes characters, are no references.
                '!' if self.out.ends_with('$')
                    || self.out.ends_with("${")
                    || (self.out.ends_with('[') && self.rest().contains(']')) =>
                {
                    self.out.push('!');
                }
                '!' => match self.peek() {
                    None | Some(' ' | '\t' | '\n' | '=' | '(') => self.out.push('!'),
                    Some('"') if in_double => self.out.push('!'),
                    Some(_) => {
                        let text = self.reference()?;
                        self.out.push_str(&text);
                        changed = true;
                    }
                },
                _ => {
                    in_double ^= character == '"';
                    self.out.push(character);
                }
            }
        }
        Ok(changed.then_some(Expansion {
            line: self.out,
            print_only: self.print_only,
        }))
    }

    /// The command `back` places before the end of the history.
    fn back_from_end(&self, back: usize, written: &str) -> Result<&'a str, ExpandError> {
        let found = self.history.len().checked_sub(back);
        match found.and_then(|index| self.history.get(index)) {
            Some(event) if back > 0 => Ok(event),
            _ => error(format!("{written}: event not found")),
        }
    }

    fn number(&mut self) -> usize {
        let digits: &str = self.rest();
        let length = digits.bytes().take_while(u8::is_ascii_digit).count();
        self.pos += length;
        digits[..length].parse().unwrap_or(usize::MAX)
    }

    /// Expands the reference whose `!` was just read.
    fn reference(&mut self) -> Result<String, ExpandError> {
        let start = self.pos - 1;
        let written = |expander: &Self| expander.line[start..expander.pos].to_owned();
        let event: String = match self.peek() {
            Some('!') => {
                self.pos += 1;
                self.back_from_end(1, "!!")?.to_owned()
            }
            Some('#') => {
                self.pos += 1;
                self.out.clone()
            }
            Some(':' | '$' | '^' | '*' | '%') => self.back_from_end(1, "!")?.to_owned(),
            Some('-') if self.peek_at(1).is_some_and(|next| next.is_ascii_digit()) => {
                self.pos += 1;
                let back = self.number();
                self.back_from_end(back, &written(self))?.to_owned()
            }
            Some(digit) if digit.is_ascii_digit() => {
                let number = self.number();
                match number
                    .checked_sub(1)
                    .and_then(|index| self.history.get(index))
                {
                    Some(event) => (*event).to_owned(),
                    None => return error(format!("{}: event not found", written(self))),
                }
            }
            Some('?') => {
                self.pos += 1;
                let rest = self.rest();
                let length = rest.find(['?', '\n']).unwrap_or(rest.len());
                let wanted = &rest[..length];
                self.pos += length;
                if self.peek() == Some('?') {
                    self.pos += 1;
                }
                let found = self
                    .history
                    .iter()
                    .rev()
                    .find(|event| event.contains(wanted));
                match found {
                    Some(event) if !wanted.is_empty() => (*event).to_owned(),
                    _ => return error(format!("{}: event not found", written(self))),
                }
            }
            _ => {
                let rest = self.rest();
                let ends = |character: char| {
                    character.is_whitespace() || ":^$*%-;&()|<>\"".contains(character)
                };
                let length = rest.find(ends).unwrap_or(rest.len());
                let wanted = &rest[..length];
                self.pos += length;
                let found = self
                    .history
                    .iter()
                    .rev()
                    .find(|event| event.starts_with(wanted));
                match found {
                    Some(event) if !wanted.is_empty() => (*event).to_owned(),
                    _ => return error(format!("{}: event not found", written(self))),
                }
            }
        };
        let event = match self.word_range() {
            Some((first, last, may_be_empty)) => select(&event, first, last, may_be_empty)
                .or_else(|()| error(format!("{}: bad word specifier", written(self))))?,
            None => event,
        };
        self.modifiers(event)
    }

    /// Reads a word designator, if one follows: the first and last word, and whether an
    /// empty range is allowed.
    fn word_range(&mut self) -> Option<(Bound, Bound, bool)> {
        let colon = self.peek() == Some(':');
        let first = if colon { self.peek_at(1) } else { self.peek() };
        match first {
            Some('^' | '$' | '*' | '%') => {}
            Some(next) if colon && (next == '-' || next.is_ascii_digit()) => {}
            _ => return None,
        }
        self.pos += usize::from(colon);
        let first = match self.peek() {
            Some('*') => {
                self.pos += 1;
                return Some((Bound::Index(1), Bound::Last, true));
            }
            Some('$') => {
                self.pos += 1;
                return Some((Bound::Last, Bound::Last, false));
            }
            Some('%') => {
                // The word matched by the last `?string?` search is not kept.
                self.pos += 1;
                return Some((Bound::Index(usize::MAX), Bound::Index(usize::MAX), false));
            }
            Some('^') => {
                self.pos += 1;
                Bound::Index(1)
            }
            Some('-') => Bound::Index(0),
            _ => Bound::Index(self.number()),
        };
        match self.peek() {
            Some('*') => {
                self.pos += 1;
                Some((first, Bound::Last, true))
            }
            Some('-') => {
                self.pos += 1;
                let last = match self.peek() {
                    Some('$') => {
                        self.pos += 1;
                        Bound::Last
                    }
                    Some('^') => {
                        self.pos += 1;
                        Bound::Index(1)
                    }
                    Some(digit) if digit.is_ascii_digit() => Bound::Index(self.number()),
                    _ => Bound::BeforeLast,
                };
                Some((first, last, false))
            }
            _ => Some((first, first, false)),
        }
    }

    /// Applies the modifiers that follow, such as `:h` or `:s/old/new/`, to `text`.
    fn modifiers(&mut self, mut text: String) -> Result<String, ExpandError> {
        while self.peek() == Some(':') {
            let mut ahead = 1;
            let mut all = false;
            if matches!(self.peek_at(1), Some('g' | 'a'))
                && matches!(self.peek_at(2), Some('s' | '&'))
            {
                all = true;
                ahead = 2;
            }
            let Some(modifier) = self.peek_at(ahead) else {
                break;
            };
            if !"htrepqxs&".contains(modifier) {
                break;
            }
            self.pos += ahead + 1;
            let tail = text.rfind('/');
            match modifier {
                'h' => {
                    if let Some(slash) = tail {
                        text.truncate(slash.max(1));
                    }
                }
                't' => {
                    if let Some(slash) = tail {
                        text.drain(..=slash);
                    }
                }
                'r' | 'e' => {
                    let dot = text
                        .rfind('.')
                        .filter(|&dot| tail.is_none_or(|slash| dot > slash));
                    match (modifier, dot) {
                        ('r', Some(dot)) => text.truncate(dot),
                        ('e', Some(dot)) => {
                            text.drain(..dot);
                        }
                        _ => {}
                    }
                }
                'p' => self.print_only = true,
                'q' => text = quote(&text),
                'x' => {
                    let quoted: Vec<String> = split_words(&text).into_iter().map(quote).collect();
                    text = quoted.join(" ");
                }
                '&' => {
                    let Some((old, new)) = self.substitution.clone() else {
                        return error(":&: no previous substitution");
                    };
                    text = replace(&text, &old, &new, all)?;
                }
                _ => {
                    let Some(delimiter) = self.bump() else {
                        break;
                    };
                    text = self.substitute(&text, delimiter, all)?;
                }
            }
        }
        Ok(text)
    }

    /// Reads `old<delimiter>new<delimiter>` and replaces `old` in `text`.
    fn substitute(
        &mut self,
        text: &str,
        delimiter: char,
        all: bool,
    ) -> Result<String, ExpandError> {
        let part = |expander: &mut Self| {
            let mut part = String::new();
            while let Some(next) = expander.peek() {
                if next == '\n' {
                    break;
                }
                expander.pos += next.len_utf8();
                if next == delimiter {
                    break;
                }
                if next == '\\' && expander.peek() == Some(delimiter) {
                    expander.pos += delimiter.len_utf8();
                    part.push(delimiter);
                } else {
                    part.push(next);
                }
            }
            part
        };
        let mut old = part(self);
        let template = part(self);
        if old.is_empty() {
            match &self.substitution {
                Some((previous, _)) => old.clone_from(previous),
                None => return error(":s: no previous substitution"),
            }
        }
        // In the new text `&` stands for the old, unless a backslash is before it.
        let mut new = String::new();
        let mut characters = template.chars().peekable();
        while let Some(character) = characters.next() {
            match character {
                '\\' if characters.peek() == Some(&'&') => {
                    new.push('&');
                    characters.next();
                }
                '&' => new.push_str(&old),
                _ => new.push(character),
            }
        }
        let replaced = replace(text, &old, &new, all);
        self.substitution = Some((old, new));
        replaced
    }
}

fn replace(text: &str, old: &str, new: &str, all: bool) -> Result<String, ExpandError> {
    if !text.contains(old) {
        return error(format!(":s{old}: substitution failed"));
    }
    Ok(if all {
        text.replace(old, new)
    } else {
        text.replacen(old, new, 1)
    })
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The words `first` to `last` of `event`, joined by spaces.
fn select(event: &str, first: Bound, last: Bound, may_be_empty: bool) -> Result<String, ()> {
    let words = split_words(event);
    let top = words.len().checked_sub(1).ok_or(())?;
    let resolve = |bound: Bound| match bound {
        Bound::Index(index) => Some(index),
        Bound::Last => Some(top),
        Bound::BeforeLast => top.checked_sub(1),
    };
    let (Some(first), Some(last)) = (resolve(first), resolve(last)) else {
        return Err(());
    };
    if may_be_empty && first > top {
        return if first == top + 1 {
            Ok(String::new())
        } else {
            Err(())
        };
    }
    if first > last || last > top {
        return Err(());
    }
    Ok(words[first..=last].join(" "))
}
