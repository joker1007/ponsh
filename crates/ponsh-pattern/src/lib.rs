//! Shell patterns: `*`, `?`, bracket expressions and the extended groups of ksh and bash.
//!
//! [`Pattern`] matches byte strings. Text is read as UTF-8 where it is valid, so `?` matches
//! one character and not one byte; a byte that is not part of a valid character counts as a
//! character of its own. With [`Charset::Bytes`] every byte is a character. [`glob`] expands
//! a pattern against the file system.
//!
//! In a pattern, a backslash makes the character after it literal. The shell uses that to
//! pass on which characters of a word were quoted.

mod glob;
mod matcher;
mod parse;

pub use glob::{GlobOptions, glob};
pub use parse::{Charset, MatchOptions, Pattern, escape, has_special};
