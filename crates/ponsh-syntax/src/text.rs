//! The text that a parse reads: a source as it is, or one in which aliases are replaced.

use std::ops::Range;
use std::rc::Rc;

use crate::ast::WordPartKind;
use crate::lexer::{Mode, Result, Token};
use crate::parser::Parser;
use crate::span::Span;

/// What the lexer reads.
///
/// The parser is made for each kind of text, so that a source without aliases costs nothing for
/// what the other kind has to do.
pub(crate) trait Text: Sized {
    /// Whether aliases may be replaced.
    const REPLACES: bool;

    fn len(&self) -> usize;

    /// The byte at `index`, which is less than the length and not in front of the token that is
    /// lexed.
    fn byte(&self, index: usize) -> u8;

    /// The bytes at `range`, which reaches from a place behind the last token to any other, or
    /// is that of a token.
    fn slice(&self, range: Range<usize>) -> &[u8];

    /// Lexes the next token.
    fn lex(parser: &mut Parser<Self>) -> Result<Token> {
        parser.lex_untracked()
    }

    /// Whether what is behind `offset` is no part of the word before it, because the value of
    /// an alias ends there.
    fn separates(_parser: &mut Parser<Self>, _offset: usize) -> Result<bool> {
        Ok(false)
    }

    /// Leaves aliases alone until [`Text::resume`]. Returns whether they were replaced.
    fn suspend(&mut self) -> bool {
        false
    }

    /// Goes on as before [`Text::suspend`], which returned `replacing`.
    fn resume(&mut self, _replacing: bool) {}

    /// Keeps `offset` until [`Text::unmark`] while text in front of it may be replaced.
    fn mark(&mut self, _offset: usize) {}

    /// Where `offset`, the last one that was kept, is now.
    fn unmark(&mut self, offset: usize) -> usize {
        offset
    }

    /// Notes that a group in braces starts, in which `}` is no alias.
    fn open_brace(&mut self) {}

    /// Notes that a group in braces has ended.
    fn close_brace(&mut self) {}

    /// Notes the part of a word that was read in `mode`.
    #[inline]
    fn note(&mut self, _part: Span, _kind: &WordPartKind, _mode: Mode) {}

    /// Whether there may be more of the text than what is here.
    #[inline]
    fn can_grow(&self) -> bool {
        false
    }

    /// Waits for the next line of the text and puts it at the end. Goes on until there is a line
    /// with `closer` in it, if that is given. Returns whether there was anything.
    fn grow(&mut self, _closer: Option<u8>) -> bool {
        false
    }
}

impl Text for &[u8] {
    const REPLACES: bool = false;

    #[inline]
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }

    #[inline]
    fn byte(&self, index: usize) -> u8 {
        self[index]
    }

    #[inline]
    fn slice(&self, range: Range<usize>) -> &[u8] {
        &self[range]
    }
}

/// A text in which parts are replaced from the front to the back.
///
/// It has a gap where the last part was replaced. What is behind the gap stays where it is while
/// parts in front of it are replaced, however long it is.
#[derive(Debug, Clone, Default)]
pub(crate) struct GapBuffer {
    bytes: Vec<u8>,
    /// Where the gap is, and how long.
    gap: usize,
    shift: usize,
}

impl GapBuffer {
    pub(crate) fn new(text: &[u8]) -> Self {
        let shift = spare(text.len());
        GapBuffer {
            bytes: with_gap(&[], shift, text),
            gap: 0,
            shift,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len() - self.shift
    }

    /// Puts `more` at the end.
    pub(crate) fn extend(&mut self, more: &[u8]) {
        self.bytes.extend_from_slice(more);
    }

    /// The byte at `index`, which is not in front of the gap.
    #[inline]
    pub(crate) fn byte(&self, index: usize) -> u8 {
        debug_assert!(self.gap <= index, "{index} is in front of the gap");
        self.bytes[index + self.shift]
    }

    /// The bytes at `range`, which has the gap at one of its ends or not in it.
    #[inline]
    pub(crate) fn slice(&self, range: Range<usize>) -> &[u8] {
        debug_assert!(
            range.end <= self.gap || self.gap <= range.start,
            "{range:?} has the gap in it"
        );
        let shift = if range.start < self.gap {
            0
        } else {
            self.shift
        };
        &self.bytes[range.start + shift..range.end + shift]
    }

    /// Takes the first `length` bytes away. The gap is in them.
    pub(crate) fn take_head(&mut self, length: usize) -> Rc<[u8]> {
        debug_assert!(self.gap <= length, "the gap is behind what is taken");
        let behind = self.gap + self.shift..length + self.shift;
        self.bytes.copy_within(behind, self.gap);
        self.shift += length;
        self.gap = 0;
        Rc::from(&self.bytes[..length])
    }

    /// Puts `value` in the place of `range`. The gap goes to `start`, which is not behind it and
    /// not in front of where the gap is.
    pub(crate) fn replace(&mut self, start: usize, range: Range<usize>, value: &[u8]) {
        debug_assert!(self.gap <= start && start <= range.start);
        let passed = self.gap + self.shift..start + self.shift;
        self.bytes.copy_within(passed, self.gap);
        self.gap = start;

        let more = value.len().saturating_sub(range.len());
        if self.shift < more {
            let more = more.max(spare(self.bytes.len()));
            let (head, tail) = self.bytes.split_at(self.gap + self.shift);
            self.bytes = with_gap(head, more, tail);
            self.shift += more;
        }
        let kept = start + self.shift..range.start + self.shift;
        let end = range.end + self.shift;
        self.shift = self.shift + range.len() - value.len();
        self.bytes.copy_within(kept, start + self.shift);
        self.bytes[end - value.len()..end].copy_from_slice(value);
    }
}

/// How long the gap in a text of `length` bytes is made, so that this is seldom needed.
fn spare(length: usize) -> usize {
    length / 8 + 64
}

/// The bytes of `head` and `tail` with a gap of `length` bytes between them.
fn with_gap(head: &[u8], length: usize, tail: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(head.len() + length + tail.len());
    bytes.extend_from_slice(head);
    bytes.resize(head.len() + length, 0);
    bytes.extend_from_slice(tail);
    bytes
}

#[cfg(test)]
mod tests {
    use super::GapBuffer;

    /// All of the text.
    fn all(buffer: &GapBuffer) -> Vec<u8> {
        buffer.clone().take_head(buffer.len()).to_vec()
    }

    #[test]
    fn parts_are_replaced_from_front_to_back() {
        let mut buffer = GapBuffer::new(b"one two three");
        buffer.replace(0, 0..3, b"a longer value");
        assert_eq!(all(&buffer), b"a longer value two three");
        buffer.replace(0, 0..1, b"");
        buffer.replace(14, 14..17, b"2");
        assert_eq!(all(&buffer), b" longer value 2 three");
        assert_eq!(buffer.slice(14..21), b"2 three");
        assert_eq!(buffer.slice(1..7), b"longer");
        assert_eq!((buffer.byte(14), buffer.byte(20)), (b'2', b'e'));

        // The part that is kept in front of the place goes along. The gap is too small for this.
        buffer.replace(16, 18..18, &[b'+'; 400]);
        let text = format!(" longer value 2 th{}ree", "+".repeat(400));
        assert_eq!(all(&buffer), text.as_bytes());

        assert_eq!(&*buffer.take_head(16), b" longer value 2 ");
        assert_eq!(buffer.len(), 405);
        assert_eq!(buffer.slice(0..3), b"th+");
        buffer.replace(0, 0..402, b"");
        assert_eq!(&*buffer.take_head(3), b"ree");
        assert_eq!(buffer.len(), 0);
    }
}
