//! Test and benchmark infrastructure for ponsh.
//!
//! - [`spec`] parses spec test files, and [`runner`] executes their cases against any shell.
//! - [`pty`] drives an interactive shell through a pseudoterminal.
//! - [`summary`] reduces latency samples to summary statistics.

pub mod pty;
pub mod runner;
pub mod spec;
pub mod summary;
