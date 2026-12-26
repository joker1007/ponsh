//! The command history of ponsh.
//!
//! [`History`] is the list a shell works with: it remembers commands, keeps them in a file
//! that other shells append to as well, and expands references such as `!!`. The file format
//! is in [`record`]; [`zsh`] reads the history of zsh so that it can be imported.

pub mod expand;
pub mod record;
pub mod store;
pub mod zsh;

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;

pub use expand::{ExpandError, Expansion};
pub use record::Entry;
pub use store::Store;

/// How many commands a history keeps unless told otherwise.
const DEFAULT_LIMIT: usize = 100_000;

/// The commands a shell remembers, oldest first, each command once.
#[derive(Debug)]
pub struct History {
    entries: Vec<Entry>,
    store: Option<Store>,
    session: u64,
    limit: usize,
}

impl History {
    /// A history that is kept in memory only.
    #[must_use]
    pub fn in_memory() -> Self {
        History {
            entries: Vec::new(),
            store: None,
            session: 0,
            limit: DEFAULT_LIMIT,
        }
    }

    /// The history in the file at `path`, for the shell session `session`. The file is
    /// created when the first command is added.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn open(path: impl Into<PathBuf>, session: u64) -> io::Result<Self> {
        let mut store = Store::new(path);
        // Imported commands are at the end of the file and older than what is before them.
        let mut entries = store.read_new()?;
        entries.sort_by_key(|entry| entry.started);
        let entries = keep_last_of_each(entries);
        let mut history = History {
            entries,
            store: Some(store),
            session,
            limit: DEFAULT_LIMIT,
        };
        history.trim();
        Ok(history)
    }

    /// The commands, oldest first.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many commands there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there is no command.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Sets how many commands are kept; the oldest go first.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim();
    }

    /// Remembers `entry` as a command of this session and appends it to the file.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file; the command is remembered all the same.
    pub fn add(&mut self, mut entry: Entry) -> io::Result<()> {
        entry.session = self.session;
        let written = match &self.store {
            Some(store) => store.append(&entry),
            None => Ok(()),
        };
        self.remember(entry);
        written
    }

    /// Takes in what other shells have added to the file, and returns how many commands.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn sync(&mut self) -> io::Result<usize> {
        let Some(store) = &mut self.store else {
            return Ok(0);
        };
        let session = self.session;
        let mut added = 0;
        for entry in store.read_new()? {
            if entry.session != session {
                self.remember(entry);
                added += 1;
            }
        }
        Ok(added)
    }

    /// Adds `entries` from elsewhere, such as the history of zsh, and returns how many were
    /// new. An entry that the file already has, with the same command at the same time, is
    /// left out, so importing the same history twice adds nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of reading or writing the file.
    pub fn import(&mut self, entries: &[Entry]) -> io::Result<usize> {
        let on_file = match &self.store {
            Some(store) => Store::new(store.path()).read_new()?,
            None => self.entries.clone(),
        };
        let mut known: HashSet<(i64, &str)> = on_file
            .iter()
            .map(|entry| (entry.started, entry.command.as_str()))
            .collect();
        let fresh: Vec<&Entry> = entries
            .iter()
            .filter(|entry| known.insert((entry.started, entry.command.as_str())))
            .collect();
        if let Some(store) = &self.store {
            for entry in &fresh {
                store.append(entry)?;
            }
        }
        let added = fresh.len();
        let fresh: Vec<Entry> = fresh.into_iter().cloned().collect();
        // Imported commands are older than what this shell has seen: they go in by time.
        let mut all = std::mem::take(&mut self.entries);
        all.extend(fresh);
        all.sort_by_key(|entry| entry.started);
        self.entries = keep_last_of_each(all);
        self.trim();
        Ok(added)
    }

    /// Forgets every command. The file keeps them.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Writes the commands in the format of bash's history file: a line with `#` and the
    /// time before each command that has one.
    ///
    /// # Errors
    ///
    /// Returns the error of writing to `out`.
    pub fn write_bash(&self, out: &mut impl io::Write) -> io::Result<()> {
        for entry in &self.entries {
            if entry.started > 0 {
                writeln!(out, "#{}", entry.started)?;
            }
            writeln!(out, "{}", entry.command)?;
        }
        Ok(())
    }

    /// Expands the history references in `line`; see [`expand::expand`].
    ///
    /// # Errors
    ///
    /// Returns the error of the expansion.
    pub fn expand(&self, line: &str) -> Result<Option<Expansion>, ExpandError> {
        if !line.contains('!') && !line.starts_with('^') {
            return Ok(None);
        }
        let commands: Vec<&str> = self
            .entries
            .iter()
            .map(|entry| entry.command.as_str())
            .collect();
        expand::expand(line, &commands)
    }

    /// The newest command before position `before` that starts with `prefix`.
    #[must_use]
    pub fn search_backward(&self, prefix: &str, before: usize) -> Option<usize> {
        let before = before.min(self.entries.len());
        self.entries[..before]
            .iter()
            .rposition(|entry| entry.command.starts_with(prefix))
    }

    /// The oldest command after position `after` that starts with `prefix`.
    #[must_use]
    pub fn search_forward(&self, prefix: &str, after: usize) -> Option<usize> {
        let from = after.checked_add(1)?;
        let later = self.entries.get(from..)?;
        let found = later
            .iter()
            .position(|entry| entry.command.starts_with(prefix))?;
        Some(from + found)
    }

    fn remember(&mut self, entry: Entry) {
        if let Some(same) = self
            .entries
            .iter()
            .rposition(|other| other.command == entry.command)
        {
            self.entries.remove(same);
        }
        self.entries.push(entry);
        self.trim();
    }

    fn trim(&mut self) {
        let excess = self.entries.len().saturating_sub(self.limit);
        self.entries.drain(..excess);
    }
}

/// Drops every entry whose command occurs again later.
fn keep_last_of_each(entries: Vec<Entry>) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut keep: Vec<bool> = entries
        .iter()
        .rev()
        .map(|entry| seen.insert(entry.command.as_str()))
        .collect();
    keep.reverse();
    drop(seen);
    let mut keep = keep.into_iter();
    let mut entries = entries;
    entries.retain(|_| keep.next().unwrap_or(false));
    entries
}
