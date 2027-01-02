//! Putting values into the text of a prompt so that they stay text.
//!
//! Where a value stands decides how it has to be quoted: in the commands of a prompt it can be
//! outside quotes, between quotes of either kind or in a here-document. So the text is parsed
//! with a mark in the place of each value first.

use std::ops::Range;

use crate::ast::{HereDoc, WordPartKind};
use crate::error::ParseError;
use crate::lexer::{ArithEnd, Mode, Quoting, Stop};
use crate::parser::{self, ParseOptions, Parser, check_length};
use crate::span::Span;
use crate::text::Text;

/// What can stand for a value while the text is parsed: characters of names that are in no
/// reserved word.
const MARKS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ_bgjkqvz";

/// What a value has in the place of a character that could mean something where it stands.
const STAND_IN: u8 = b'_';

/// The characters that a backslash quotes in double quotes.
const IN_DOUBLE: &[u8] = b"\\$`\"";

/// Something that belongs into the text of a prompt as it is, such as the name of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptValue {
    /// The offset in the text that it belongs in front of.
    pub at: usize,
    /// The value, without quotes.
    pub text: Vec<u8>,
}

impl PromptValue {
    /// Whether no character of the value means anything, wherever it stands.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.text.iter().copied().all(is_plain)
    }
}

/// Puts `values` into `text`, which is for [`parse_prompt`](crate::parse_prompt), with the
/// quoting that each needs where it stands. The values are in the order of their places.
///
/// Where no quoting keeps a value from being more than text, as in an arithmetic expression,
/// every character of it that could mean something is replaced by an underscore.
///
/// A command may read what it is given as a program of its own. Between single quotes and in a
/// here-document the value therefore keeps the backslashes that bash puts into it, which hold
/// in the double quotes of most languages.
///
/// # Errors
///
/// Returns an error if a substitution or an expansion in `text` is not valid.
pub fn fill_prompt(
    text: &[u8],
    values: &[PromptValue],
    options: ParseOptions,
) -> Result<Vec<u8>, ParseError> {
    let plain: Vec<&[u8]> = values
        .iter()
        .filter(|value| value.is_plain())
        .map(|value| value.text.as_slice())
        .collect();
    let in_use = |mark: &u8| text.contains(mark) || plain.iter().any(|value| value.contains(mark));
    // A mark that is in the text too could make a line the end of a here-document.
    let free = MARKS.iter().copied().find(|mark| !in_use(mark));
    let (marked, marks, values) = mark(text, values, free.unwrap_or(STAND_IN));
    check_length(marked.len())?;
    let text = MarkedText {
        text: &marked,
        marks: &marks,
    };
    let quoted = text.quote(&values, Extent::Prompt, options)?;
    let quoted = quoted.filter(|_| free.is_some());
    Ok(text.filled(&quoted.unwrap_or_else(|| without_meanings(&values))))
}

/// The text with a mark in the place of each value that is not plain, where the marks are, and
/// the values they stand for. The others are put in as they are: they need no quoting, and may
/// be a part of the syntax around them, as in `${x` and `}` with a value between them.
fn mark<'v>(
    text: &[u8],
    values: &'v [PromptValue],
    mark: u8,
) -> (Vec<u8>, Vec<usize>, Vec<&'v [u8]>) {
    let mut marked = Vec::with_capacity(text.len() + values.len());
    let mut marks = Vec::with_capacity(values.len());
    let mut marked_values = Vec::with_capacity(values.len());
    let mut from = 0;
    for value in values {
        marked.extend_from_slice(&text[from..value.at]);
        if value.is_plain() {
            marked.extend_from_slice(&value.text);
        } else {
            marks.push(marked.len());
            marked.push(mark);
            marked_values.push(value.text.as_slice());
        }
        from = value.at;
    }
    marked.extend_from_slice(&text[from..]);
    (marked, marks, marked_values)
}

/// What a text with marks is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Extent {
    /// The text of a prompt.
    Prompt,
    /// Commands.
    Commands,
}

/// Parses `text`. Returns what has read it, and the here-documents in it.
fn read<T: Text>(
    text: T,
    extent: Extent,
    options: ParseOptions,
) -> Result<(T, Vec<HereDoc>), ParseError> {
    let mut parser = Parser::new(text, options);
    let heredocs = match extent {
        Extent::Prompt => {
            parser.word(Mode::Prompt)?;
            parser.heredocs
        }
        Extent::Commands => parser.script(parser::Extent::Whole)?.0.heredocs,
    };
    Ok((parser.text, heredocs))
}

/// A text in which marks, each of one byte, stand for values.
#[derive(Debug, Clone, Copy)]
struct MarkedText<'a> {
    text: &'a [u8],
    /// Where the marks are, in order.
    marks: &'a [usize],
}

impl MarkedText<'_> {
    /// The text with `values` in the place of the marks.
    fn filled(self, values: &[Vec<u8>]) -> Vec<u8> {
        let mut filled = Vec::with_capacity(self.text.len());
        let mut from = 0;
        for (&at, value) in self.marks.iter().zip(values) {
            filled.extend_from_slice(&self.text[from..at]);
            filled.extend_from_slice(value);
            from = at + 1;
        }
        filled.extend_from_slice(&self.text[from..]);
        filled
    }

    /// The `values` with the quoting that each needs in the place of its mark. `None` if the
    /// text would not mean the same with them.
    ///
    /// # Errors
    ///
    /// Returns an error if the text is not valid.
    fn quote(
        self,
        values: &[&[u8]],
        extent: Extent,
        options: ParseOptions,
    ) -> Result<Option<Vec<Vec<u8>>>, ParseError> {
        let (noted, heredocs) = read(Noted::new(self), extent, options)?;
        let quoted = quote_all(self, &noted.places(&heredocs), values, options);
        let same = heredocs.is_empty() || self.ends_alike(&heredocs, &quoted, extent, options);
        Ok(same.then_some(quoted))
    }

    /// Whether the here-documents are still the same ones with `values` in the place of the
    /// marks: a line with a value can be the one that ends a document.
    fn ends_alike(
        self,
        heredocs: &[HereDoc],
        values: &[Vec<u8>],
        extent: Extent,
        options: ParseOptions,
    ) -> bool {
        let filled = self.filled(values);
        let Ok((_, now)) = read(filled.as_slice(), extent, options) else {
            return false;
        };
        // How much longer the text is behind each of the marks.
        let mut length = 0;
        let ends: Vec<usize> = values
            .iter()
            .map(|value| {
                length += value.len();
                length
            })
            .collect();
        let moved = |offset: usize| {
            let before = self.marks.partition_point(|&mark| mark < offset);
            let longer = before.checked_sub(1).map_or(0, |last| ends[last]);
            offset - before + longer
        };
        heredocs.len() == now.len()
            && heredocs.iter().zip(&now).all(|(heredoc, now)| {
                let (was, is) = (heredoc.body.span.range(), now.body.span.range());
                moved(was.start) == is.start && moved(was.end) == is.end
            })
    }
}

/// Where a value stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// In a word of a command, outside quotes.
    Bare,
    /// Where a backslash quotes these characters and no others, as in double quotes.
    Quoted(&'static [u8]),
    /// Between brackets behind the name of an array.
    Subscript,
    /// Between single quotes.
    SingleQuoted,
    /// In `$'...'`.
    AnsiC,
    /// In a here-document that is not expanded.
    Verbatim,
    /// Between backquotes, which are at the ends of this range.
    Backquoted(Range<usize>, Mode),
    /// Anywhere else.
    Other,
}

/// A text that takes note of where its marks stand while it is parsed.
struct Noted<'a> {
    marked: MarkedText<'a>,
    places: Vec<Place>,
}

impl<'a> Noted<'a> {
    fn new(marked: MarkedText<'a>) -> Self {
        Noted {
            marked,
            places: vec![Place::Other; marked.marks.len()],
        }
    }

    /// The places of the marks in `span`.
    fn places_in(&mut self, span: Span) -> &mut [Place] {
        let range = span.range();
        let before = |end: usize| self.marked.marks.partition_point(|&mark| mark < end);
        let (from, to) = (before(range.start), before(range.end));
        &mut self.places[from..to]
    }

    /// Where the marks stand, now that the text with the here-documents `heredocs` is parsed.
    fn places(mut self, heredocs: &[HereDoc]) -> Vec<Place> {
        for heredoc in heredocs.iter().filter(|heredoc| heredoc.quoted) {
            self.places_in(heredoc.body.span).fill(Place::Verbatim);
        }
        self.places
    }
}

impl Text for Noted<'_> {
    const REPLACES: bool = false;

    fn len(&self) -> usize {
        self.marked.text.len()
    }

    fn byte(&self, index: usize) -> u8 {
        self.marked.text[index]
    }

    fn slice(&self, range: Range<usize>) -> &[u8] {
        &self.marked.text[range]
    }

    // A part that is read again, because it was first taken for something else, is noted
    // again: the last time counts.
    fn note(&mut self, span: Span, kind: &WordPartKind, mode: Mode) {
        let place = match kind {
            WordPartKind::Literal => match mode {
                Mode::Normal
                | Mode::Regex
                | Mode::Param {
                    quoting: Quoting::Open,
                    stop: None | Some(Stop::Slash | Stop::LaterSlash),
                } => Place::Bare,
                // In a here-document the backslash before a double quote stays, as in bash.
                Mode::DoubleQuote | Mode::OperandQuote | Mode::Prompt | Mode::HereDoc => {
                    Place::Quoted(IN_DOUBLE)
                }
                Mode::Param {
                    quoting: Quoting::Double | Quoting::Text,
                    ..
                } => Place::Quoted(b"\\$`\"}"),
                Mode::Arith(ArithEnd::Subscript | ArithEnd::Assign(_)) => Place::Subscript,
                // The offset of a substring is an arithmetic expression too.
                Mode::Param { .. } | Mode::Arith(_) => Place::Other,
            },
            WordPartKind::SingleQuoted => Place::SingleQuoted,
            WordPartKind::AnsiC => Place::AnsiC,
            WordPartKind::Backquote => Place::Backquoted(span.range(), mode),
            // What is in the others is noted by itself.
            _ => return,
        };
        self.places_in(span).fill(place);
    }
}

/// The values with the quoting for their `places` in `marked`.
fn quote_all(
    marked: MarkedText<'_>,
    places: &[Place],
    values: &[&[u8]],
    options: ParseOptions,
) -> Vec<Vec<u8>> {
    let MarkedText { text, marks } = marked;
    let mut quoted: Vec<Vec<u8>> = Vec::with_capacity(values.len());
    while let Some(place) = places.get(quoted.len()) {
        let index = quoted.len();
        if let Place::Backquoted(range, mode) = place {
            // All that stand between these backquotes come next, and are looked at together.
            let count = marks[index..].iter().take_while(|&&mark| mark < range.end);
            let these = index..index + count.count();
            let inner = Backquotes {
                text: &text[..range.end - 1],
                from: range.start + 1,
                mode: *mode,
            };
            quoted.extend(inner.quote(&marks[these.clone()], &values[these], options));
            continue;
        }
        let value = values[index];
        // A backslash before the value would take the quoting of its first character away.
        let escaped = ends_in_backslash(&text[..marks[index]]);
        quoted.push(match place {
            Place::Bare | Place::Subscript => quote_bare(value),
            Place::Quoted(special) => quote_in_double(value, special, escaped),
            Place::SingleQuoted => quote_in_single(value),
            Place::AnsiC if !escaped => quote_in_single(value),
            Place::Verbatim => with_backslashes(value, IN_DOUBLE),
            Place::AnsiC | Place::Backquoted(..) | Place::Other => without_meaning(value),
        });
    }
    quoted
}

/// The text between two backquotes, the last of a text.
struct Backquotes<'a> {
    /// The text up to the closing backquote.
    text: &'a [u8],
    /// Where the text between the backquotes starts.
    from: usize,
    /// What the backquotes stand in.
    mode: Mode,
}

impl Backquotes<'_> {
    /// The `values` whose marks are at `marks`, all between the backquotes, with the quoting
    /// they need.
    fn quote(&self, marks: &[usize], values: &[&[u8]], options: ParseOptions) -> Vec<Vec<u8>> {
        let quoted = self.commands(marks).and_then(|(commands, inner)| {
            let commands = MarkedText {
                text: &commands,
                marks: &inner,
            };
            commands.quote(values, Extent::Commands, options).ok()?
        });
        // What cannot be read now may still run up to where it cannot be read.
        let quoted = quoted.unwrap_or_else(|| without_meanings(values));
        let quoted = quoted.into_iter().zip(values).zip(marks);
        quoted
            .map(|((quoted, value), &mark)| {
                let quoted = with_backslashes(&quoted, b"\\`$");
                if quoted.starts_with(b"\\") && ends_in_backslash(&self.text[..mark]) {
                    without_meaning(value)
                } else {
                    quoted
                }
            })
            .collect()
    }

    /// The commands between the backquotes, which is the text without one level of backslashes,
    /// and where `marks` are in it. `None` if what a backslash does is not known.
    fn commands(&self, marks: &[usize]) -> Option<(Vec<u8>, Vec<usize>)> {
        let mut commands = Vec::with_capacity(self.text.len() - self.from);
        let mut inner = Vec::with_capacity(marks.len());
        let mut index = self.from;
        while let Some(&byte) = self.text.get(index) {
            if byte == b'\\' {
                match self.text.get(index + 1) {
                    Some(b'$' | b'`' | b'\\') => index += 1,
                    Some(b'"') => match self.mode {
                        Mode::DoubleQuote | Mode::OperandQuote => index += 1,
                        Mode::Prompt | Mode::Normal => {}
                        _ => return None,
                    },
                    _ => {}
                }
            }
            if marks.binary_search(&index).is_ok() {
                inner.push(commands.len());
            }
            commands.push(self.text[index]);
            index += 1;
        }
        Some((commands, inner))
    }
}

/// Whether `byte` means nothing in any place, by itself or with what may be next to it.
fn is_plain(byte: u8) -> bool {
    !byte.is_ascii() || byte.is_ascii_alphanumeric() || b"/._-+,:@%~^".contains(&byte)
}

/// Whether `text` ends in a backslash that no other one quotes.
fn ends_in_backslash(text: &[u8]) -> bool {
    let backslashes = text.iter().rev().take_while(|&&byte| byte == b'\\');
    backslashes.count() % 2 == 1
}

/// The value as one word. A tilde for the home directory stays one.
///
/// The backslashes hold in double quotes and here-documents too, in case an alias puts the
/// value into one.
fn quote_bare(value: &[u8]) -> Vec<u8> {
    let mut quoted = Vec::with_capacity(value.len());
    for &byte in value {
        match byte {
            // A backslash before a line break would take it out.
            b'\n' => quoted.extend(b"'\n'"),
            byte if is_plain(byte) => quoted.push(byte),
            byte => quoted.extend([b'\\', byte]),
        }
    }
    quoted
}

/// The value as it has to be between single quotes. What the quotes hold may be a program with
/// quotes of its own, so a single quote is no more there than an underscore.
fn quote_in_single(value: &[u8]) -> Vec<u8> {
    let mut quoted = with_backslashes(value, IN_DOUBLE);
    for byte in quoted.iter_mut().filter(|byte| **byte == b'\'') {
        *byte = STAND_IN;
    }
    quoted
}

/// The value as it has to be where a backslash quotes the characters in `special`. `escaped`
/// tells that there is a backslash before it, which stands for itself.
fn quote_in_double(value: &[u8], special: &[u8], escaped: bool) -> Vec<u8> {
    let mut quoted = with_backslashes(value, special);
    if escaped && quoted.starts_with(b"\\") {
        quoted.insert(0, b'\\');
    }
    quoted
}

/// The value with a backslash before each of `special`.
fn with_backslashes(value: &[u8], special: &[u8]) -> Vec<u8> {
    let mut quoted = Vec::with_capacity(value.len());
    for &byte in value {
        if special.contains(&byte) {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted
}

/// The values without the characters that could mean something.
fn without_meanings(values: &[&[u8]]) -> Vec<Vec<u8>> {
    values.iter().map(|value| without_meaning(value)).collect()
}

/// The value without the characters that could mean something.
fn without_meaning(value: &[u8]) -> Vec<u8> {
    let bytes = value.iter().copied();
    bytes
        .map(|byte| if is_plain(byte) { byte } else { STAND_IN })
        .collect()
}
