//! The syntax of the ponsh shell language: bash, of which POSIX sh is a subset.
//!
//! [`parse`] turns source text into a [`Script`]. The tree does not own any text: it refers to
//! the source through [`Span`]s, so the source must be kept for as long as the tree is used.
//! [`print()`] writes a tree back as source in a canonical layout, and [`dump`] renders its
//! structure for tests and debugging.
//!
//! ```
//! let source = "if true; then echo yes; fi";
//! let script = ponsh_syntax::parse(source)?;
//! assert_eq!(ponsh_syntax::print(&script, source), "if true; then\n  echo yes\nfi\n");
//! # Ok::<(), ponsh_syntax::ParseError>(())
//! ```

mod alias;
pub mod ast;
mod dump;
mod error;
mod fill;
mod lexer;
pub mod lint;
mod parser;
mod printer;
mod span;
mod text;

pub use alias::{AliasTable, Aliases, Expanded, Lines, Replacements, ReservedWords};
pub use ast::Script;
pub use dump::dump;
pub use error::{ParseError, ParseErrorKind};
pub use fill::{PromptValue, fill_prompt};
pub use parser::{
    ParseOptions, RESERVED_WORDS, parse, parse_expanding, parse_line, parse_prompt, parse_with,
    plain_text,
};
pub use printer::{print, print_command, print_function};
pub use span::Span;
