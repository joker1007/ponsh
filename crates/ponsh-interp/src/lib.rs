//! The interpreter of the ponsh shell.
//!
//! A [`Shell`] holds the state of one shell and runs source text: it expands words, runs
//! commands and builtins, and applies redirections.

mod builtins;
mod capture;
mod complete;
mod escape;
mod exec;
mod expand;
mod fields;
mod interactive;
mod jobs;
mod line;
mod redirect;
mod shell;
mod shown;
mod test;
mod util;
mod vars;

pub use complete::{Behavior, Engine, Origin, Programmed, Source};
pub use interactive::{CommandSearch, CommandWord};
pub use shell::Shell;
