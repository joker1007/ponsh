//! The parts of word expansion that need no shell: they compute on text alone.
//!
//! - [`arith`] parses and evaluates arithmetic expressions. Variables are reached through
//!   the [`arith::Env`] trait.
//! - [`split`] divides text into fields at the characters of `IFS`.
//! - [`brace`] expands `{a,b}` and `{1..3}`.
//!
//! The shell's interpreter drives these while it walks a word.

pub mod arith;
pub mod brace;
pub mod split;
