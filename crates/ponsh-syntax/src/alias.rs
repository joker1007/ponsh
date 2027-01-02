//! Aliases, which are replaced while the source is read.
//!
//! The value of an alias takes the place of its name in the text, and the lexer reads on from
//! there: a value can hold a part of a command, an open quote or an operator. What was parsed
//! before lies in front of that place, so its spans stay as they are.
//!
//! The commands of a substitution are read as they are written, which finds their end. Whoever
//! runs them reads them again, with the aliases that there are then.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use crate::Span;
use crate::ast::{Script, Word, WordPartKind};
use crate::error::{ParseError, ParseErrorKind};
use crate::lexer::{Position, Prefixes, Result, Token, TokenKind};
use crate::parser::{Extent, ParseOptions, Parser, RESERVED_WORDS, check_length};
use crate::text::{GapBuffer, Text};

/// How many bytes the values of aliases may add to what is read at once.
const MAX_GROWTH: usize = 64 << 20;

/// How many of them may be for aliases within the values of others.
///
/// What is written grows with the length of the values only. Aliases that stand for each other
/// several times over double it with every step, and each word takes many times its length in
/// the tree.
const MAX_NESTED_GROWTH: usize = 1 << 20;

/// How long the text of one command may get that is waited for line by line.
const MAX_AWAITED: usize = 1 << 30;

/// What returns the next line of a source with its line break, and nothing at the end of it.
type More<'a> = &'a mut dyn FnMut() -> Vec<u8>;

/// Whether an alias can take the place of a reserved word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservedWords {
    /// It can, as in bash.
    Replaceable,
    /// It cannot where the word starts a command, as in the POSIX mode of bash.
    Kept,
}

/// What names stand for as aliases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AliasTable {
    values: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The bits of [`AliasTable::mark`] of all names there have been. Nearly all commands are no
    /// aliases, and this tells for most of them without a search.
    marks: [u64; 8],
}

impl AliasTable {
    /// A table without aliases.
    #[must_use]
    pub const fn new() -> Self {
        AliasTable {
            values: BTreeMap::new(),
            marks: [0; 8],
        }
    }

    /// Lets `name` stand for `value`.
    pub fn insert(&mut self, name: Vec<u8>, value: Vec<u8>) {
        let (word, bit) = Self::mark(&name);
        self.marks[word] |= bit;
        self.values.insert(name, value);
    }

    /// Drops the alias `name`. Returns what it stood for.
    pub fn remove(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        self.values.remove(name)
    }

    /// Drops all aliases.
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// What `name` stands for.
    #[must_use]
    pub fn get(&self, name: &[u8]) -> Option<&Vec<u8>> {
        let (word, bit) = Self::mark(name);
        if self.marks[word] & bit == 0 {
            return None;
        }
        self.values.get(name)
    }

    /// The names and what they stand for, in the order of the names.
    pub fn iter(&self) -> impl Iterator<Item = (&Vec<u8>, &Vec<u8>)> {
        self.values.iter()
    }

    /// The names, in order.
    pub fn names(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.values.keys()
    }

    /// Whether there are no aliases.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The bit for `name`, and the index of the word it is in.
    fn mark(name: &[u8]) -> (usize, u64) {
        let byte = |byte: Option<&u8>| byte.copied().map_or(0, usize::from);
        let sum = name.len() * 71 + byte(name.first()) * 37 + byte(name.last());
        (sum / 64 % 8, 1 << (sum % 64))
    }
}

impl FromIterator<(Vec<u8>, Vec<u8>)> for AliasTable {
    fn from_iter<I: IntoIterator<Item = (Vec<u8>, Vec<u8>)>>(aliases: I) -> Self {
        let mut table = Self::new();
        for (name, value) in aliases {
            table.insert(name, value);
        }
        table
    }
}

/// The aliases to replace in a source.
#[derive(Debug, Clone, Copy)]
pub struct Aliases<'a> {
    values: &'a AliasTable,
    reserved: ReservedWords,
}

static NO_VALUES: AliasTable = AliasTable::new();

impl<'a> Aliases<'a> {
    /// No aliases at all.
    pub const NONE: Aliases<'static> = Aliases {
        values: &NO_VALUES,
        reserved: ReservedWords::Replaceable,
    };

    /// The aliases of `values`.
    #[must_use]
    pub fn new(values: &'a AliasTable, reserved: ReservedWords) -> Self {
        Aliases { values, reserved }
    }
}

/// What was read of a source in which aliases are replaced.
#[derive(Debug, Clone)]
pub struct Expanded {
    /// The commands. Their spans are offsets into `text`.
    pub script: Script,
    /// The text that was read, with the values of the aliases in it.
    pub text: Rc<[u8]>,
    /// Where `text` differs from what was written.
    pub replacements: Replacements,
}

/// The places of a text where something else was written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replacements {
    /// Where the start of the text is in the source.
    start: usize,
    /// Those that are not in the value of another alias, in order.
    places: Vec<Replacement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Replacement {
    /// Where the value is in the text.
    text: Range<usize>,
    /// Where the name is in the source.
    written: Range<usize>,
}

impl Replacements {
    /// Where `offset` of the text is in the source. All of the value of an alias is where its
    /// name is.
    #[must_use]
    pub fn written(&self, offset: usize) -> usize {
        let after = self
            .places
            .partition_point(|place| place.text.start <= offset);
        let Some(last) = after
            .checked_sub(1)
            .and_then(|index| self.places.get(index))
        else {
            return self.start + offset;
        };
        if last.text.contains(&offset) {
            last.written.start
        } else {
            last.written.end + (offset - last.text.end)
        }
    }

    /// `error`, which was found in the text, as one of the source.
    fn error(&self, error: &ParseError) -> ParseError {
        let first = self.written(error.span.start as usize);
        let end = self.written(error.span.end as usize).max(first);
        ParseError {
            span: Span::new(first, end),
            kind: error.kind,
            at_end: error.at_end,
        }
    }

    /// Whether the text is what was written, from the start of the source on.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == 0 && self.places.is_empty()
    }

    /// Those of the text behind its first `length` bytes, behind which nothing was replaced.
    fn behind(&self, length: usize) -> Self {
        match self.places.last() {
            Some(last) if last.text.end > length => Replacements {
                start: last.written.end,
                places: vec![Replacement {
                    text: 0..last.text.end - length,
                    written: last.written.clone(),
                }],
            },
            _ => Replacements {
                start: self.written(length),
                places: Vec::new(),
            },
        }
    }
}

/// A source that is read line by line, with the values of aliases in the place of their names.
///
/// A line break in the value of an alias ends a line too, if no command is open there. The rest
/// of the value is read next, and may then have other aliases in it.
///
/// ```
/// use ponsh_syntax::{AliasTable, Aliases, Lines, ParseOptions, ReservedWords};
///
/// let mut table = AliasTable::new();
/// table.insert(b"two".to_vec(), b"echo a\necho b".to_vec());
/// let mut lines = Lines::new("two c\n", 0);
/// let mut texts = Vec::new();
/// while !lines.is_at_end() {
///     let aliases = Aliases::new(&table, ReservedWords::Replaceable);
///     texts.push(lines.read(ParseOptions::default(), aliases)?.text);
/// }
/// assert_eq!(*texts[0], *b"echo a\n");
/// assert_eq!(*texts[1], *b"echo b c\n");
/// # Ok::<(), ponsh_syntax::ParseError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Lines {
    /// What is not read yet, and during a parse also the line that is read.
    buffer: GapBuffer,
    replacements: Replacements,
    /// The values that the lexer has not left behind, a value within another after that.
    values: Vec<Value>,
    /// Where the last token started, or the last value that was put in.
    last_start: usize,
    /// The word after that can be an alias because of a value before it.
    looks_on: bool,
}

impl Lines {
    /// Starts to read `source` at `start`.
    ///
    /// # Panics
    ///
    /// Panics if `start` is beyond the end of `source`.
    #[must_use]
    pub fn new<S>(source: &S, start: usize) -> Self
    where
        S: AsRef<[u8]> + ?Sized,
    {
        Lines {
            buffer: GapBuffer::new(&source.as_ref()[start..]),
            replacements: Replacements {
                start,
                places: Vec::new(),
            },
            values: Vec::new(),
            last_start: 0,
            looks_on: false,
        }
    }

    /// Reads the next line of commands like [`parse_line`](crate::parse_line), and replaces
    /// `aliases` in it. The tree is one of the text that comes back.
    ///
    /// # Errors
    ///
    /// Returns an error if the line is not valid. Its span is one of the source. Nothing useful
    /// can be read after that.
    pub fn read(
        &mut self,
        options: ParseOptions,
        aliases: Aliases<'_>,
    ) -> std::result::Result<Expanded, ParseError> {
        self.parse(options, aliases, Extent::Line, None)
    }

    /// Does what [`Lines::read`] does with a source of which only the start may be here. Calls
    /// `more` for each line that the command goes on in, and not for one behind it, which may be
    /// for somebody else. At the end of the source `more` returns nothing.
    ///
    /// What is here has to end at the end of a line.
    ///
    /// ```
    /// use ponsh_syntax::{Aliases, Lines, ParseOptions};
    ///
    /// let mut rest = ["echo yes\n", "fi\n", "echo not read\n"].into_iter();
    /// let mut more = || rest.next().unwrap_or_default().as_bytes().to_vec();
    /// let mut lines = Lines::new("if true; then\n", 0);
    /// let command = lines.read_growing(ParseOptions::default(), Aliases::NONE, &mut more)?;
    /// assert_eq!(*command.text, *b"if true; then\necho yes\nfi\n");
    /// assert!(lines.is_at_end());
    /// # Ok::<(), ponsh_syntax::ParseError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns an error if the command is not valid, as [`Lines::read`] does.
    pub fn read_growing(
        &mut self,
        options: ParseOptions,
        aliases: Aliases<'_>,
        more: &mut dyn FnMut() -> Vec<u8>,
    ) -> std::result::Result<Expanded, ParseError> {
        self.parse(options, aliases, Extent::Line, Some(more))
    }

    /// Reads all that is left.
    pub(crate) fn read_whole(
        &mut self,
        options: ParseOptions,
        aliases: Aliases<'_>,
    ) -> Result<Expanded> {
        self.parse(options, aliases, Extent::Whole, None)
    }

    fn parse(
        &mut self,
        options: ParseOptions,
        aliases: Aliases<'_>,
        extent: Extent,
        more: Option<More<'_>>,
    ) -> Result<Expanded> {
        check_length(self.replacements.start + self.buffer.len() + MAX_GROWTH)?;
        let mut parser = Parser::new(Expansion::new(aliases, self, more), options);
        let result = parser.script(extent);
        self.buffer = parser.text.buffer;
        let (script, end) = result.map_err(|error| self.replacements.error(&error))?;
        let text = self.buffer.take_head(end);
        let rest = self.replacements.behind(end);
        self.values.retain_mut(|value| {
            let Range {
                start,
                end: value_end,
            } = value.range;
            value.range = start.saturating_sub(end)..value_end.saturating_sub(end);
            value_end > end
        });
        self.last_start = 0;
        self.looks_on = false;
        Ok(Expanded {
            script,
            text,
            replacements: mem::replace(&mut self.replacements, rest),
        })
    }

    /// How much of the source was read. A name whose value is not read to its end counts.
    #[must_use]
    pub fn offset(&self) -> usize {
        self.replacements.start
    }

    /// Whether the last line ended within the value of an alias.
    #[must_use]
    pub fn is_within_value(&self) -> bool {
        !self.replacements.places.is_empty()
    }

    /// Whether everything was read.
    #[must_use]
    pub fn is_at_end(&self) -> bool {
        self.buffer.len() == 0
    }
}

/// The value of an alias in the text.
#[derive(Debug, Clone)]
struct Value {
    name: Vec<u8>,
    range: Range<usize>,
    /// It ends in a blank, so the word behind it can be an alias too.
    ends_in_blank: bool,
}

/// The replacements in one parse, and the text they are made in.
pub(crate) struct Expansion<'a, 'm> {
    aliases: Aliases<'a>,
    lines: &'a mut Lines,
    /// The text of the lines, which is here during the parse.
    buffer: GapBuffer,
    /// Whether aliases are left alone.
    suspended: bool,
    /// Where the token starts that is lexed.
    token_start: usize,
    /// How many bytes were added, and how many of them within values.
    growth: usize,
    nested_growth: usize,
    /// Offsets that the parser goes back to, which move with what is replaced before them.
    marks: Vec<usize>,
    /// How many groups in braces are open.
    open_braces: usize,
    /// Where more of the text comes from, unless all of it is here.
    more: Option<More<'m>>,
}

impl<'a, 'm> Expansion<'a, 'm> {
    fn new(aliases: Aliases<'a>, lines: &'a mut Lines, more: Option<More<'m>>) -> Self {
        let buffer = mem::take(&mut lines.buffer);
        Expansion {
            aliases,
            lines,
            buffer,
            suspended: false,
            token_start: 0,
            growth: 0,
            nested_growth: 0,
            marks: Vec::new(),
            open_braces: 0,
            more,
        }
    }

    /// Whether the word at `start` is behind a value that ends in a blank.
    fn follows_blank(&self, start: usize) -> bool {
        self.lines.looks_on
            || self.lines.values.iter().any(|value| {
                let end = value.range.end;
                value.ends_in_blank && self.lines.last_start < end && end <= start
            })
    }

    /// Whether `offset` is within the value of `name`, where that is no alias.
    fn is_barred(&self, name: &[u8], offset: usize) -> bool {
        let mut values = self.lines.values.iter();
        values.any(|value| value.range.contains(&offset) && value.name == name)
    }

    /// Notes that `value`, which `name` stands for, took the place of `replaced`.
    fn note(&mut self, name: Vec<u8>, replaced: &Range<usize>, value: &[u8]) {
        // The word can go on behind the value it starts in, after a backslash at its end.
        let moved = |end: usize| end.max(replaced.end) - replaced.len() + value.len();
        for around in &mut self.lines.values {
            if around.range.contains(&replaced.start) {
                around.range.end = moved(around.range.end);
            }
        }
        let replacements = &mut self.lines.replacements;
        match replacements.places.last_mut() {
            Some(last) if last.text.contains(&replaced.start) => {
                last.written.end += replaced.end.saturating_sub(last.text.end);
                last.text.end = moved(last.text.end);
            }
            _ => {
                let start = replacements.written(replaced.start);
                replacements.places.push(Replacement {
                    text: replaced.start..replaced.start + value.len(),
                    written: start..start + replaced.len(),
                });
            }
        }
        self.lines.values.push(Value {
            name,
            range: replaced.start..replaced.start + value.len(),
            ends_in_blank: value.ends_with(b" ") || value.ends_with(b"\t"),
        });
    }
}

impl Text for Expansion<'_, '_> {
    const REPLACES: bool = true;

    fn len(&self) -> usize {
        self.buffer.len()
    }

    #[inline]
    fn byte(&self, index: usize) -> u8 {
        #[cfg(test)]
        tests::note_look(1);
        self.buffer.byte(index)
    }

    fn slice(&self, range: Range<usize>) -> &[u8] {
        #[cfg(test)]
        if range.end == self.len() {
            // Only what is left of the text can be looked through again when there is more of it.
            tests::note_look(range.len());
        }
        self.buffer.slice(range)
    }

    #[inline]
    fn lex(parser: &mut Parser<Self>) -> Result<Token> {
        let Expansion {
            suspended, lines, ..
        } = &parser.text;
        if !*suspended && (lines.looks_on || !lines.values.is_empty()) {
            return parser.lex_near_values();
        }
        let suspended = *suspended;
        // Nearly all words are no aliases, so this is what has to be fast. The token is not moved.
        let result = parser.lex_untracked();
        if !suspended
            && parser.is_at_command()
            && let Ok(token) = &result
            && let TokenKind::Word(word, None) = &token.kind
            && parser.replace_alias(word, false)?
        {
            parser.pos = word.span.start as usize;
            return parser.lex_near_values();
        }
        result
    }

    /// As in bash an operator can go on behind a value and a word cannot: a blank is put there,
    /// so that the text says so too.
    fn separates(parser: &mut Parser<Self>, offset: usize) -> Result<bool> {
        let ends = |value: &Value| value.range.end == offset;
        if parser.text.suspended || !parser.text.lines.values.iter().any(ends) {
            return Ok(false);
        }
        parser.put(&(offset..offset), b" ")?;
        let lines = &mut *parser.text.lines;
        // It is a part of the values that end there.
        for value in &mut lines.values {
            if value.range.end >= offset {
                value.range.end += 1;
            }
        }
        if let Some(last) = lines.replacements.places.last_mut()
            && last.text.end >= offset
        {
            last.text.end += 1;
        }
        Ok(true)
    }

    fn suspend(&mut self) -> bool {
        !mem::replace(&mut self.suspended, true)
    }

    fn resume(&mut self, replacing: bool) {
        self.suspended = !replacing;
    }

    fn mark(&mut self, offset: usize) {
        self.marks.push(offset);
    }

    fn unmark(&mut self, offset: usize) -> usize {
        self.marks.pop().unwrap_or(offset)
    }

    fn open_brace(&mut self) {
        self.open_braces += 1;
    }

    fn close_brace(&mut self) {
        self.open_braces -= 1;
    }

    #[inline]
    fn can_grow(&self) -> bool {
        self.more.is_some()
    }

    fn grow(&mut self, closer: Option<u8>) -> bool {
        let before = self.buffer.len();
        while let Some(more) = &mut self.more {
            let line = more();
            if line.is_empty() || self.buffer.len() + line.len() > MAX_AWAITED {
                self.more = None;
                break;
            }
            self.buffer.extend(&line);
            if closer.is_none_or(|closer| line.contains(&closer)) {
                break;
            }
        }
        self.buffer.len() > before
    }
}

/// The text of a word without any quoting or expansion, which can be the name of an alias.
fn plain_name<'t>(word: &Word, text: &'t impl Text) -> Option<Cow<'t, [u8]>> {
    let literal = |kind: &WordPartKind| matches!(kind, WordPartKind::Literal);
    match word.parts.as_slice() {
        [] => None,
        [part] => literal(&part.kind).then(|| Cow::Borrowed(text.slice(part.span.range()))),
        // A line that goes on in the next one, or a subscript.
        parts => parts.iter().all(|part| literal(&part.kind)).then(|| {
            let texts = parts.iter().map(|part| text.slice(part.span.range()));
            Cow::Owned(texts.collect::<Vec<_>>().concat())
        }),
    }
}

impl Parser<Expansion<'_, '_>> {
    /// Whether the word that is lexed starts a command, where it can be an alias.
    fn is_at_command(&self) -> bool {
        self.position == Position::CommandStart
            && self.prefixes != Prefixes::Closed
            && !self.redirect_target
            && !self.cond
            && !self.array
    }

    /// Lexes a token where values are in the text or just before it. Puts the values of aliases
    /// in the place of their names before that.
    #[cold]
    fn lex_near_values(&mut self) -> Result<Token> {
        let lines = &mut *self.text.lines;
        lines
            .values
            .retain(|value| value.range.end > lines.last_start);
        loop {
            self.skip_blanks();
            let start = self.pos;
            self.text.token_start = start;
            let follows_blank = self.text.follows_blank(start);
            let regex = self.regex;
            let token = self.lex_untracked()?;
            let replaced = match &token.kind {
                TokenKind::Word(word, None) => self.replace_alias(word, follows_blank)?,
                _ => false,
            };
            let lines = &mut *self.text.lines;
            lines.last_start = start;
            // bash goes on looking for an alias behind a word with quotes in it.
            lines.looks_on = follows_blank && (replaced || is_quoted(&token));
            if !replaced {
                return Ok(token);
            }
            self.pos = start;
            self.regex = regex;
        }
    }

    /// Puts the value of an alias in the place of `word`, which was just lexed, if it is the
    /// name of one where that counts.
    fn replace_alias(&mut self, word: &Word, follows_blank: bool) -> Result<bool> {
        if !follows_blank && !self.is_at_command() {
            return Ok(false);
        }
        let Some(name) = plain_name(word, &self.text) else {
            return Ok(false);
        };
        let Aliases { values, reserved } = self.text.aliases;
        let Some(value) = values.get(&name) else {
            return Ok(false);
        };
        let is_kept = || {
            let is_reserved = RESERVED_WORDS.iter().any(|word| word.as_bytes() == &*name);
            reserved == ReservedWords::Kept && !follows_blank && is_reserved
        };
        let closes_group = &*name == b"}" && self.text.open_braces > 0;
        if closes_group || is_kept() || self.text.is_barred(&name, word.span.start as usize) {
            return Ok(false);
        }
        let name = name.into_owned();
        let replaced = word.span.range();
        self.text.token_start = replaced.start;
        self.text.lines.last_start = replaced.start;
        self.put(&replaced, value)?;
        self.text.note(name, &replaced, value);
        Ok(true)
    }

    /// Puts `value` in the place of `replaced`, a part of the token that is lexed or behind it.
    fn put(&mut self, replaced: &Range<usize>, value: &[u8]) -> Result<()> {
        debug_assert_eq!(self.end, self.text.len(), "a part of the text is lexed");
        let text = &mut self.text;
        let growth = value.len().saturating_sub(replaced.len());
        text.growth += growth;
        let last = text.lines.replacements.places.last();
        if last.is_some_and(|last| last.text.contains(&replaced.start)) {
            text.nested_growth += growth;
        }
        if text.growth > MAX_GROWTH || text.nested_growth > MAX_NESTED_GROWTH {
            let at = Span::new(replaced.start, replaced.end);
            return self.fail(at, ParseErrorKind::AliasesTooLong);
        }
        let start = text.token_start.min(replaced.start);
        text.buffer.replace(start, replaced.clone(), value);
        for mark in &mut text.marks {
            if *mark >= replaced.end {
                *mark = *mark - replaced.len() + value.len();
            }
        }
        self.end = self.text.len();
        // What failed there is another text now.
        self.failed_subscripts.split_off(&replaced.start);
        self.failed_messages.split_off(&replaced.start);
        Ok(())
    }
}

/// Whether `token` is a word with quotes in it.
fn is_quoted(token: &Token) -> bool {
    let TokenKind::Word(word, _) = &token.kind else {
        return false;
    };
    word.parts.iter().any(|part| {
        matches!(
            part.kind,
            WordPartKind::Escaped
                | WordPartKind::SingleQuoted
                | WordPartKind::DoubleQuoted(_)
                | WordPartKind::AnsiC
                | WordPartKind::Locale(_)
        )
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{Aliases, Lines};
    use crate::ParseOptions;

    thread_local! {
        /// How many bytes of texts were looked at.
        static LOOKS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn note_look(bytes: usize) {
        LOOKS.set(LOOKS.get() + bytes);
    }

    #[test]
    fn what_goes_on_over_many_lines_is_read_about_once() {
        const LINES: usize = 2000;
        let mut slow = Vec::new();
        for (start, line, end) in [
            ("awk '", "'\"$x\"' { print }", "'"),
            ("echo '", "I don'\\''t know", "'"),
            ("echo '", "a line", "'"),
            ("echo $'", "it\\'s", "'"),
            ("echo $'", "'$'", "'"),
            ("echo \"", "a $x ${y:-z} $(echo 'q')", "\""),
            ("echo \"", "\"'a'\"", "\""),
            ("echo `", "echo a", "`"),
            ("echo $((", "1 + (2) +", "0))"),
            ("echo $[", "1 + (2) +", "0]"),
            ("((", "1 + (2) +", "0))"),
            ("for ((i = ", "1 + (2) +", "0; i < 1; i++)); do :; done"),
            ("echo ${x:-", "it is (a) 'q' \"d\" $(echo) `b`", "}"),
            ("echo \"${x:-", "it is (a) 'q' $(echo) `b`", "}\""),
            ("echo \"${x:-'", "a }' \"d '}\" '", "'}\""),
            ("echo \"${x:-'", "{\"k\": {}}", "'}\""),
            ("echo \"${x#", "it is (a) 'q' \"d\"", "}\""),
            ("echo ${x:-", "${y:-z}", "}"),
            ("echo @(", "a|(b)|'c'|\"d\"|", "e)"),
            ("[[ x =~ (", "a|(b)|'c'|\"d\"|", "e) ]]"),
            ("echo $(", "echo 'a' \"b\" # c'", ")"),
            ("v=(", "[1]=a 'b' \"c\"", ")"),
            ("v[", "1 + 'a' +", "0]=1"),
            ("echo ", "a\\", "b"),
            ("cat <<E\n", "a $x ${y} $((1))", "E"),
            ("cat <<'E'\n", "a $x", "E"),
            ("f() {\n", "echo 'a' \"b\" # c'", "}"),
        ] {
            let mut source = start.to_owned();
            source.extend(std::iter::repeat_n(line, LINES).flat_map(|line| [line, "\n"]));
            source.push_str(end);
            source.push('\n');
            let mut rest = source.split_inclusive('\n');
            let mut more = || rest.next().unwrap_or_default().as_bytes().to_vec();
            let options = ParseOptions {
                extglob: true,
                ..ParseOptions::default()
            };
            LOOKS.set(0);
            let read = Lines::new("", 0).read_growing(options, Aliases::NONE, &mut more);
            let looks = LOOKS.get() / source.len();
            assert_eq!(
                read.map(|read| read.text.len()),
                Ok(source.len()),
                "{start}"
            );
            if looks >= 40 {
                slow.push((start, line, looks));
            }
        }
        assert!(
            slow.is_empty(),
            "each byte was looked at many times: {slow:?}"
        );
    }
}
