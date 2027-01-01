//! Compiling pattern text.

use crate::matcher::{self, Extent};

/// What counts as a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Charset {
    /// The characters of UTF-8. A byte that is not part of a valid one is a character of its
    /// own.
    #[default]
    Utf8,
    /// Every byte is a character, and those above ASCII are in no named class and have no
    /// other case, as in the C locale.
    Bytes,
}

/// Settings that change what a pattern means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct MatchOptions {
    /// Whether `?(...)`, `*(...)`, `+(...)`, `@(...)` and `!(...)` are groups of alternatives.
    pub extended: bool,
    /// Whether letters match regardless of case.
    pub ignore_case: bool,
    /// What one `?` or one `[...]` matches.
    pub charset: Charset,
}

/// A compiled pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub(crate) nodes: Vec<Node>,
    pub(crate) options: MatchOptions,
    /// Set for the common patterns whose prefix and suffix matches are a search for text.
    affix: Option<Affix>,
    /// Whether the prefixes that match are found in one reading of the text: the pattern
    /// has no groups, and is not too long for that.
    in_one_reading: bool,
}

/// A pattern that is literal text, alone or with one `*` before or after it, such as `*/`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Affix {
    /// `*text`
    Ends(Vec<u8>),
    /// `text*`
    Starts(Vec<u8>),
    /// `text`
    Exact(Vec<u8>),
}

impl Affix {
    fn of(nodes: &[Node], charset: Charset) -> Option<Self> {
        let literal = |nodes: &[Node]| {
            let mut text = Vec::new();
            for node in nodes {
                let Node::Literal(character) = node else {
                    return None;
                };
                // A byte that is no character is not searched for as text: it would be
                // found inside a character.
                if charset == Charset::Utf8 && *character >= LONE_BYTES {
                    return None;
                }
                push_char(*character, &mut text);
            }
            Some(text)
        };
        match nodes {
            [Node::AnyString, rest @ ..] => literal(rest).map(Affix::Ends),
            [rest @ .., Node::AnyString] => literal(rest).map(Affix::Starts),
            _ => literal(nodes).map(Affix::Exact),
        }
    }
}

/// Where `needle` first starts in `text`.
fn first_at(text: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    text.windows(needle.len())
        .position(|window| window == needle)
}

/// Where `needle` last starts in `text`.
fn last_at(text: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(text.len());
    }
    text.windows(needle.len())
        .rposition(|window| window == needle)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    /// One character that must appear as it is.
    Literal(u32),
    /// `?`
    AnyChar,
    /// `*`
    AnyString,
    /// `[...]`
    Class(Class),
    /// An extended group and its alternatives.
    Group(GroupKind, Vec<Vec<Node>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupKind {
    /// `?(...)`: at most one of the alternatives.
    Optional,
    /// `*(...)`: any number of them.
    ZeroOrMore,
    /// `+(...)`: at least one of them.
    OneOrMore,
    /// `@(...)`: exactly one of them.
    One,
    /// `!(...)`: anything none of them matches.
    Not,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Class {
    pub(crate) negated: bool,
    pub(crate) items: Vec<ClassItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassItem {
    Range(u32, u32),
    Named(NamedClass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NamedClass {
    Alnum,
    Alpha,
    Blank,
    Cntrl,
    Digit,
    Graph,
    Lower,
    Print,
    Punct,
    Space,
    Upper,
    Word,
    Xdigit,
}

/// Where the numbers start of the bytes that are characters of their own: above every Unicode
/// scalar value.
const LONE_BYTES: u32 = 0x11_0000;

/// Reads the character at the start of `bytes`, which must not be empty.
///
/// Returns the character and its length. A byte above ASCII that does not start a valid UTF-8
/// sequence is a character of its own, and so is every one if the characters are bytes.
pub(crate) fn decode(bytes: &[u8], charset: Charset) -> (u32, usize) {
    let first = bytes[0];
    let length = match first {
        0x00..=0x7f => return (u32::from(first), 1),
        _ if charset == Charset::Bytes => 0,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    };
    let valid = bytes
        .get(..length)
        .and_then(|sequence| std::str::from_utf8(sequence).ok())
        .and_then(|text| text.chars().next());
    match valid {
        Some(character) if length > 0 => (u32::from(character), length),
        _ => (LONE_BYTES + u32::from(first), 1),
    }
}

/// Returns whether `pattern` has a character that makes it more than a literal string.
#[must_use]
pub fn has_special(pattern: &[u8], options: MatchOptions) -> bool {
    let mut bytes = pattern.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'*' | b'?' => return true,
            // A bracket that is never closed is literal. The first character of a bracket
            // expression may itself be a closing bracket.
            b'[' if bytes.clone().skip(1).any(|byte| byte == b']') => return true,
            b'+' | b'@' | b'!' if options.extended && bytes.peek() == Some(&b'(') => return true,
            _ => {}
        }
    }
    false
}

/// Appends `text` to `pattern` so that every character of it matches only itself, between
/// brackets too, where `-` and `^` have a meaning.
pub fn escape(text: &[u8], pattern: &mut Vec<u8>) {
    for &byte in text {
        if matches!(
            byte,
            b'*' | b'?'
                | b'['
                | b']'
                | b'\\'
                | b'('
                | b')'
                | b'|'
                | b'+'
                | b'@'
                | b'!'
                | b'^'
                | b'-'
        ) {
            pattern.push(b'\\');
        }
        pattern.push(byte);
    }
}

impl Pattern {
    /// Compiles `pattern`. Every byte string is a pattern: an unclosed bracket or group is
    /// literal text.
    #[must_use]
    pub fn new(pattern: &[u8], options: MatchOptions) -> Self {
        let mut parser = Parser {
            bytes: pattern,
            pos: 0,
            options,
        };
        let nodes = parser.sequence(Stop::End).unwrap_or_default();
        let affix = if options.ignore_case {
            None
        } else {
            Affix::of(&nodes, options.charset)
        };
        let in_one_reading = nodes.len() <= matcher::MOST_PLACES
            && !nodes.iter().any(|node| matches!(node, Node::Group(..)));
        Pattern {
            nodes,
            options,
            affix,
            in_one_reading,
        }
    }

    /// Returns whether the whole of `text` matches.
    #[must_use]
    pub fn matches(&self, text: &[u8]) -> bool {
        matcher::matches(&self.nodes, text, self.options)
    }

    /// Returns the text the pattern is, if no part of it is special.
    #[must_use]
    pub fn as_literal(&self) -> Option<Vec<u8>> {
        let mut text = Vec::new();
        for node in &self.nodes {
            let Node::Literal(character) = node else {
                return None;
            };
            push_char(*character, &mut text);
        }
        Some(text)
    }

    /// The length of the shortest prefix of `text` that matches.
    #[must_use]
    pub fn shortest_prefix(&self, text: &[u8]) -> Option<usize> {
        match &self.affix {
            Some(Affix::Ends(end)) => return first_at(text, end).map(|at| at + end.len()),
            Some(Affix::Starts(start) | Affix::Exact(start)) => {
                return text.starts_with(start).then_some(start.len());
            }
            None => {}
        }
        if self.in_one_reading {
            return matcher::prefix(&self.nodes, text, self.options, Extent::Shortest);
        }
        boundaries(text, self.options.charset).find(|&end| self.matches(&text[..end]))
    }

    /// The length of the longest prefix of `text` that matches.
    #[must_use]
    pub fn longest_prefix(&self, text: &[u8]) -> Option<usize> {
        match &self.affix {
            Some(Affix::Ends(end)) => return last_at(text, end).map(|at| at + end.len()),
            Some(Affix::Starts(start)) => return text.starts_with(start).then_some(text.len()),
            Some(Affix::Exact(exact)) => return text.starts_with(exact).then_some(exact.len()),
            None => {}
        }
        if self.in_one_reading {
            return matcher::prefix(&self.nodes, text, self.options, Extent::Longest);
        }
        let ends: Vec<usize> = boundaries(text, self.options.charset).collect();
        ends.into_iter()
            .rev()
            .find(|&end| self.matches(&text[..end]))
    }

    /// The offset at which the shortest suffix of `text` that matches starts.
    #[must_use]
    pub fn shortest_suffix(&self, text: &[u8]) -> Option<usize> {
        match &self.affix {
            Some(Affix::Ends(end) | Affix::Exact(end)) => {
                return text.ends_with(end).then(|| text.len() - end.len());
            }
            Some(Affix::Starts(start)) => return last_at(text, start),
            None => {}
        }
        let starts: Vec<usize> = boundaries(text, self.options.charset).collect();
        starts
            .into_iter()
            .rev()
            .find(|&start| self.matches(&text[start..]))
    }

    /// The offset at which the longest suffix of `text` that matches starts.
    #[must_use]
    pub fn longest_suffix(&self, text: &[u8]) -> Option<usize> {
        match &self.affix {
            Some(Affix::Ends(end)) => return text.ends_with(end).then_some(0),
            Some(Affix::Starts(start)) => return first_at(text, start),
            Some(Affix::Exact(exact)) => {
                return text.ends_with(exact).then(|| text.len() - exact.len());
            }
            None => {}
        }
        boundaries(text, self.options.charset).find(|&start| self.matches(&text[start..]))
    }

    /// The first part of `text` that matches, as a byte range: the leftmost, and of those
    /// the longest.
    #[must_use]
    pub fn find(&self, text: &[u8]) -> Option<(usize, usize)> {
        match &self.affix {
            Some(Affix::Exact(exact)) => {
                return first_at(text, exact).map(|start| (start, start + exact.len()));
            }
            Some(Affix::Ends(end)) => return last_at(text, end).map(|at| (0, at + end.len())),
            Some(Affix::Starts(start)) => {
                return first_at(text, start).map(|at| (at, text.len()));
            }
            None => {}
        }
        // A pattern that starts with a character of its own can only match where that is.
        let first = match self.nodes.first() {
            Some(&Node::Literal(first)) if !self.options.ignore_case => {
                u8::try_from(first).ok().filter(u8::is_ascii)
            }
            _ => None,
        };
        // What comes before the first `*`, where the prefixes are found in one reading.
        let star = |node: &Node| matches!(node, Node::AnyString);
        let head = self
            .nodes
            .iter()
            .position(star)
            .filter(|_| self.in_one_reading);
        let mut start = 0;
        loop {
            if let Some(first) = first {
                start += text[start..].iter().position(|&byte| byte == first)?;
            }
            let rest = &text[start..];
            if let Some(length) = self.longest_prefix(rest) {
                return Some((start, start + length));
            }
            if rest.is_empty() {
                return None;
            }
            // The text matches up to the `*`, and nothing that follows it here matches what
            // follows the `*`. A later start has less to follow it, and the `*` could have
            // taken what lies between.
            if let Some(head) = head
                && matcher::prefix(&self.nodes[..head], rest, self.options, Extent::Shortest)
                    .is_some()
            {
                return None;
            }
            start += decode(rest, self.options.charset).1;
        }
    }
}

/// The offsets in `text` where a character starts, and its length.
pub(crate) fn boundaries(text: &[u8], charset: Charset) -> impl Iterator<Item = usize> + '_ {
    let mut next = Some(0);
    std::iter::from_fn(move || {
        let offset = next?;
        next = (offset < text.len()).then(|| offset + decode(&text[offset..], charset).1);
        Some(offset)
    })
}

fn push_char(character: u32, text: &mut Vec<u8>) {
    match char::from_u32(character) {
        Some(character) => {
            text.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        }
        // A byte that is a character of its own: see `decode`.
        None => text.push(character.to_le_bytes()[0]),
    }
}

/// What ends the sequence being parsed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    End,
    /// A `|` or `)` of the enclosing group.
    Group,
}

struct Parser<'p> {
    bytes: &'p [u8],
    pos: usize,
    options: MatchOptions,
}

impl Parser<'_> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.pos + ahead).copied()
    }

    fn literal(&mut self) -> Node {
        let (character, length) = decode(&self.bytes[self.pos..], self.options.charset);
        self.pos += length;
        Node::Literal(character)
    }

    /// Parses nodes up to what `stop` names. `None` means a group was not closed.
    fn sequence(&mut self, stop: Stop) -> Option<Vec<Node>> {
        let mut nodes = Vec::new();
        while let Some(byte) = self.peek(0) {
            if stop == Stop::Group && matches!(byte, b'|' | b')') {
                return Some(nodes);
            }
            let group = match byte {
                b'?' => Some(GroupKind::Optional),
                b'*' => Some(GroupKind::ZeroOrMore),
                b'+' => Some(GroupKind::OneOrMore),
                b'@' => Some(GroupKind::One),
                b'!' => Some(GroupKind::Not),
                _ => None,
            };
            if let Some(kind) = group
                && self.options.extended
                && self.peek(1) == Some(b'(')
                && let Some(alternatives) = self.group()
            {
                nodes.push(Node::Group(kind, alternatives));
                continue;
            }
            match byte {
                b'\\' if self.pos + 1 < self.bytes.len() => {
                    self.pos += 1;
                    nodes.push(self.literal());
                }
                b'?' => {
                    self.pos += 1;
                    nodes.push(Node::AnyChar);
                }
                b'*' => {
                    self.pos += 1;
                    if nodes.last() != Some(&Node::AnyString) {
                        nodes.push(Node::AnyString);
                    }
                }
                b'[' => match self.class() {
                    Some(class) => nodes.push(Node::Class(class)),
                    None => nodes.push(self.literal()),
                },
                _ => nodes.push(self.literal()),
            }
        }
        (stop == Stop::End).then_some(nodes)
    }

    /// Parses `(a|b)` after a group character. Leaves the position alone if it is not closed.
    fn group(&mut self) -> Option<Vec<Vec<Node>>> {
        let start = self.pos;
        self.pos += 2;
        let mut alternatives = Vec::new();
        loop {
            let Some(nodes) = self.sequence(Stop::Group) else {
                self.pos = start;
                return None;
            };
            alternatives.push(nodes);
            let close = self.peek(0) == Some(b')');
            self.pos += 1;
            if close {
                return Some(alternatives);
            }
        }
    }

    /// Parses a bracket expression. Leaves the position alone if it is not closed.
    fn class(&mut self) -> Option<Class> {
        let start = self.pos;
        let class = self.class_body();
        if class.is_none() {
            self.pos = start;
        }
        class
    }

    fn class_body(&mut self) -> Option<Class> {
        self.pos += 1;
        let negated = matches!(self.peek(0), Some(b'!' | b'^'));
        self.pos += usize::from(negated);
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let byte = self.peek(0)?;
            if byte == b']' && !first {
                self.pos += 1;
                return Some(Class { negated, items });
            }
            first = false;
            if byte == b'[' && self.peek(1) == Some(b':') {
                let rest = &self.bytes[self.pos + 2..];
                let end = rest.windows(2).position(|pair| pair == b":]")?;
                let named = named_class(&rest[..end])?;
                items.push(ClassItem::Named(named));
                self.pos += end + 4;
                continue;
            }
            let low = self.class_char()?;
            if self.peek(0) == Some(b'-') && !matches!(self.peek(1), Some(b']') | None) {
                self.pos += 1;
                let high = self.class_char()?;
                items.push(ClassItem::Range(low, high));
            } else {
                items.push(ClassItem::Range(low, low));
            }
        }
    }

    fn class_char(&mut self) -> Option<u32> {
        if self.peek(0)? == b'\\' && self.pos + 1 < self.bytes.len() {
            self.pos += 1;
        }
        let Node::Literal(character) = self.literal() else {
            return None;
        };
        Some(character)
    }
}

fn named_class(name: &[u8]) -> Option<NamedClass> {
    Some(match name {
        b"alnum" => NamedClass::Alnum,
        b"alpha" => NamedClass::Alpha,
        b"blank" => NamedClass::Blank,
        b"cntrl" => NamedClass::Cntrl,
        b"digit" => NamedClass::Digit,
        b"graph" => NamedClass::Graph,
        b"lower" => NamedClass::Lower,
        b"print" => NamedClass::Print,
        b"punct" => NamedClass::Punct,
        b"space" => NamedClass::Space,
        b"upper" => NamedClass::Upper,
        b"word" => NamedClass::Word,
        b"xdigit" => NamedClass::Xdigit,
        _ => return None,
    })
}
