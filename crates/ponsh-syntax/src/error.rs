//! Parse errors.

use std::{error, fmt};

use crate::Span;

/// Why source text is not a valid script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub(crate) span: Span,
    pub(crate) kind: ParseErrorKind,
    pub(crate) at_end: bool,
}

/// The kinds of [`ParseError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseErrorKind {
    /// Something else was required at this position. The payload names what was expected.
    Unexpected(&'static str),
    /// The named construct was opened and never closed.
    Unterminated(&'static str),
    /// Commands, substitutions or quotes are nested deeper than the parser supports.
    NestingTooDeep,
    /// The source is longer than the 4 GiB a [`Span`] can address.
    SourceTooLarge,
    /// The aliases of one command stand for more text than the parser supports.
    AliasesTooLong,
}

impl ParseError {
    /// Where the error was found. The span is empty at the end of the input.
    #[must_use]
    pub fn span(&self) -> Span {
        self.span
    }

    /// What went wrong.
    #[must_use]
    pub fn kind(&self) -> ParseErrorKind {
        self.kind
    }

    /// The same error in a source that has `length` more bytes in front.
    #[must_use]
    pub fn behind(self, length: usize) -> Self {
        let length = u32::try_from(length).unwrap_or(u32::MAX);
        let span = Span {
            start: self.span.start.saturating_add(length),
            end: self.span.end.saturating_add(length),
        };
        ParseError { span, ..self }
    }

    /// Returns whether more input could make the source valid.
    ///
    /// An interactive shell uses this to ask for a continuation line instead of reporting an
    /// error.
    #[must_use]
    pub fn is_incomplete(&self) -> bool {
        match self.kind {
            ParseErrorKind::Unterminated(_) => true,
            ParseErrorKind::Unexpected(_) => self.at_end,
            ParseErrorKind::NestingTooDeep
            | ParseErrorKind::SourceTooLarge
            | ParseErrorKind::AliasesTooLong => false,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ParseErrorKind::Unexpected(expected) if self.at_end => {
                write!(f, "unexpected end of input, expected {expected}")
            }
            ParseErrorKind::Unexpected(expected) => {
                write!(
                    f,
                    "syntax error at byte {}, expected {expected}",
                    self.span.start
                )
            }
            ParseErrorKind::Unterminated(construct) => {
                write!(
                    f,
                    "unterminated {construct} starting at byte {}",
                    self.span.start
                )
            }
            ParseErrorKind::NestingTooDeep => {
                write!(f, "nesting too deep at byte {}", self.span.start)
            }
            ParseErrorKind::SourceTooLarge => f.write_str("source is larger than 4 GiB"),
            ParseErrorKind::AliasesTooLong => {
                write!(f, "aliases stand for too much at byte {}", self.span.start)
            }
        }
    }
}

impl error::Error for ParseError {}
