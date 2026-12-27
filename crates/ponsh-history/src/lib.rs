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
pub use store::{Found, Store};

/// How many commands a history keeps unless told otherwise.
const DEFAULT_LIMIT: usize = 100_000;

/// What becomes of a command that the history has already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Duplicates {
    /// Every run of a command is kept.
    Keep,
    /// A command that is the same as the one before it takes its place.
    Adjacent,
    /// A command takes the place of every earlier run of it.
    #[default]
    Erase,
}

/// How a history keeps its commands. [`Keeping::default`] is how one does that is not told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Keeping {
    /// How many commands are kept; the oldest go first.
    pub limit: usize,
    /// What becomes of a command that is there already.
    pub duplicates: Duplicates,
}

impl Default for Keeping {
    fn default() -> Self {
        Keeping {
            limit: DEFAULT_LIMIT,
            duplicates: Duplicates::default(),
        }
    }
}

/// The commands a shell remembers, oldest first.
#[derive(Debug)]
pub struct History {
    entries: Vec<Entry>,
    store: Option<Store>,
    session: u64,
    keeping: Keeping,
}

impl History {
    /// A history that is kept in memory only.
    #[must_use]
    pub fn in_memory() -> Self {
        History {
            entries: Vec::new(),
            store: None,
            session: 0,
            keeping: Keeping::default(),
        }
    }

    /// The history in the file at `path`, for the shell session `session`. The file is
    /// created when the first command is added.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn open(path: impl Into<PathBuf>, session: u64) -> io::Result<Self> {
        Self::open_with(path, session, Keeping::default())
    }

    /// The history in the file at `path`, for the shell session `session`, with the
    /// commands of the file kept as `keeping` says.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn open_with(path: impl Into<PathBuf>, session: u64, keeping: Keeping) -> io::Result<Self> {
        let mut store = Store::new(path);
        let entries = store.read_new()?;
        let mut history = History {
            entries: Vec::new(),
            store: Some(store),
            session,
            keeping,
        };
        history.load(entries);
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

    /// Sets how commands are kept from now on. Duplicates that are there already stay until
    /// the file is read anew.
    pub fn set_keeping(&mut self, keeping: Keeping) {
        self.keeping = keeping;
        self.trim();
    }

    /// Remembers `entry` as a command of this session and appends it to the file.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file; the command is remembered all the same.
    pub fn add(&mut self, mut entry: Entry) -> io::Result<()> {
        entry.session = self.session;
        // A history that is to keep nothing keeps nothing in its file either.
        let written = match &self.store {
            Some(store) if self.keeping.limit > 0 => store.append(&entry),
            _ => Ok(()),
        };
        self.remember(entry);
        written
    }

    /// Takes in what other shells have added to the file, and returns how many commands. If
    /// another shell has written the file anew, what the file has takes the place of what
    /// was remembered.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file.
    pub fn sync(&mut self) -> io::Result<usize> {
        let Some(store) = &mut self.store else {
            return Ok(0);
        };
        match store.read()? {
            Found::Added(entries) => Ok(self.take_in(entries)),
            // Another shell wrote the file anew, without what it wanted forgotten: what the
            // file has now is what there is.
            Found::Whole(entries) => {
                self.load(entries);
                Ok(self.entries.len())
            }
        }
    }

    /// Makes `entries`, which are what the file has, what is remembered.
    fn load(&mut self, mut entries: Vec<Entry>) {
        // Imported commands are at the end of the file and older than what is before them.
        entries.sort_by_key(|entry| entry.started);
        self.entries = match self.keeping.duplicates {
            Duplicates::Keep => entries,
            Duplicates::Adjacent => {
                // Of commands in a row that are the same, the last one stays.
                entries.dedup_by(|later, earlier| {
                    let same = later.command == earlier.command;
                    if same {
                        std::mem::swap(later, earlier);
                    }
                    same
                });
                entries
            }
            Duplicates::Erase => keep_last_of_each(entries),
        };
        self.trim();
    }

    /// Remembers those of `entries` that other shells ran, and returns how many.
    fn take_in(&mut self, entries: Vec<Entry>) -> usize {
        let session = self.session;
        let mut added = 0;
        for entry in entries {
            if entry.session != session {
                self.remember(entry);
                added += 1;
            }
        }
        added
    }

    /// Forgets the commands at the positions `range`, here and in the file: every time
    /// they were run, so that nothing of them is left to read. Positions beyond the history
    /// name nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file anew. Nothing is forgotten then, so that the
    /// same positions can be named again.
    pub fn delete(&mut self, range: std::ops::Range<usize>) -> io::Result<()> {
        let end = range.end.min(self.entries.len());
        let Some(gone) = self.entries.get(range.start..end) else {
            return Ok(());
        };
        let gone: HashSet<String> = gone.iter().map(|entry| entry.command.clone()).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let stays = |entry: &Entry| !gone.contains(&entry.command);
        let found = match &mut self.store {
            Some(store) => store.replace(|mut entries| {
                entries.retain(stays);
                entries
            })?,
            None => Found::Added(Vec::new()),
        };
        match found {
            // What other shells added meanwhile is read here, as the next look at the file
            // would have read it.
            Found::Added(unseen) => {
                self.entries.retain(stays);
                self.take_in(unseen.into_iter().filter(stays).collect());
            }
            Found::Whole(entries) => self.load(entries),
        }
        Ok(())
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
        self.load(all);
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
        let same = |other: &Entry| other.command == entry.command;
        match self.keeping.duplicates {
            Duplicates::Keep => {}
            Duplicates::Adjacent => {
                self.entries.pop_if(|last| same(last));
            }
            // Every earlier run: there are several after a time in which all were kept.
            Duplicates::Erase => self.entries.retain(|other| !same(other)),
        }
        self.entries.push(entry);
        self.trim();
    }

    fn trim(&mut self) {
        let excess = self.entries.len().saturating_sub(self.keeping.limit);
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
