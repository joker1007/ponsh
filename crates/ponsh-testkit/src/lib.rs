//! Test and benchmark infrastructure for ponsh.
//!
//! - [`spec`] parses spec test files, and [`runner`] executes their cases against any shell.
//! - [`pty`] drives an interactive shell through a pseudoterminal.
//! - [`summary`] reduces latency samples to summary statistics.
//! - [`script`] makes up scripts, and [`differ`] finds those that two shells run differently.
//! - [`typing`] makes up what somebody types, and [`terminal`] types it and checks the shell.

pub mod differ;
pub mod pty;
pub mod runner;
pub mod script;
pub mod spec;
pub mod summary;
pub mod terminal;
pub mod typing;
