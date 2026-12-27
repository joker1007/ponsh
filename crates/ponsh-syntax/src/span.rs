//! Byte ranges into source text.

use std::ops::Range;

/// A byte range in the source text a syntax tree was parsed from.
///
/// Offsets are 32 bits wide, which halves the size of the tree; the parser rejects sources
/// that do not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Span {
    /// The offset of the first byte.
    pub start: u32,
    /// The offset one past the last byte.
    pub end: u32,
}

impl Span {
    /// Creates a span from offsets the parser has checked to fit.
    pub(crate) fn new(start: usize, end: usize) -> Self {
        debug_assert!(start <= end, "span {start}..{end} is reversed");
        Span {
            start: offset(start),
            end: offset(end),
        }
    }

    /// The span as a range usable for slicing.
    #[must_use]
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// The text this span covers.
    ///
    /// # Panics
    ///
    /// Panics if `source` is not the text the span was created from and the range does not fit
    /// it.
    #[must_use]
    pub fn text(self, source: &str) -> &str {
        &source[self.range()]
    }

    /// The bytes this span covers, of a source that need not be text.
    ///
    /// # Panics
    ///
    /// Panics if `source` is not what the span was created from and the range does not fit
    /// it.
    #[must_use]
    pub fn bytes(self, source: &[u8]) -> &[u8] {
        &source[self.range()]
    }

    /// Returns whether the span covers no bytes.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the parser rejects sources longer than u32::MAX"
)]
fn offset(position: usize) -> u32 {
    debug_assert!(
        u32::try_from(position).is_ok(),
        "offset {position} does not fit a span"
    );
    position as u32
}
