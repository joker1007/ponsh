//! The interpreter of the ponsh shell.
//!
//! A [`Shell`] holds the state of one shell and runs source text: it expands words, runs
//! commands and builtins, and applies redirections.

mod builtins;
mod capture;
mod child_trap;
mod complete;
mod computed;
mod escape;
mod exec;
mod expand;
mod fields;
mod interactive;
mod jobs;
mod line;
mod live;
mod redirect;
mod regex;
mod script_input;
mod shell;
mod shown;
mod targets;
mod test;
mod trace;
mod util;
mod vars;

pub use builtins::{OptionName, StartOption, UnknownOption};
pub use complete::{Behavior, Engine, Origin, Programmed, Source};
pub use interactive::{CommandSearch, CommandWord};
pub use shell::{Outcome, Shell};

/// Whether the crate that lays commands out as bash does, which is under the GPL, is
/// linked into this one. A program that has it is under the GPL too.
pub const HAS_BASH_FORMAT: bool = cfg!(feature = "bash-format");
