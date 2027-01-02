//! The command history of ponsh.
//!
//! [`History`] is the list a shell works with: it remembers commands, keeps them in a file
//! that other shells append to as well, and expands references such as `!!`. The file format
//! is in [`record`]; [`zsh`] reads the history of zsh so that it can be imported.

pub mod expand;
mod lines;
pub mod record;
pub mod store;
pub mod zsh;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use lines::Lines;

pub use expand::{ExpandError, Expansion};
pub use lines::Recalled;
pub use record::{Entry, Stage};
pub use store::{Found, Store};

/// How many commands a history keeps unless told otherwise.
const DEFAULT_LIMIT: usize = 100_000;

/// How many records a file may have beyond those it would have if it were written anew,
/// before that is worth doing. Beyond a quarter of what would be left it is worth it too.
const SURPLUS_WORTH_TIDYING: usize = 1024;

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
    /// How many commands the file is left with when it is written anew.
    pub file_limit: usize,
}

impl Default for Keeping {
    fn default() -> Self {
        Keeping {
            limit: DEFAULT_LIMIT,
            duplicates: Duplicates::default(),
            file_limit: usize::MAX,
        }
    }
}

/// The commands a shell remembers, oldest first. Lines that were run and are not to be kept
/// can be stepped back to as well, but are no commands of the history: see
/// [`History::recall`].
#[derive(Debug)]
pub struct History {
    lines: Lines,
    store: Option<Store>,
    session: u64,
    keeping: Keeping,
    /// How many records the file would have, when it was last read whole, if it were
    /// written anew, and how many it had beyond those.
    left: usize,
    surplus: usize,
    /// When the commands were last forgotten: what the file has from before is not taken
    /// back from it.
    cleared: Option<i64>,
    /// The command of this session that the file says has started and nothing more.
    running: Option<Entry>,
}

impl History {
    /// A history that is kept in memory only.
    #[must_use]
    pub fn in_memory() -> Self {
        History {
            lines: Lines::default(),
            store: None,
            session: 0,
            keeping: Keeping::default(),
            left: 0,
            surplus: 0,
            cleared: None,
            running: None,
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
            lines: Lines::default(),
            store: Some(store),
            session,
            keeping,
            left: 0,
            surplus: 0,
            cleared: None,
            running: None,
        };
        history.load(entries);
        Ok(history)
    }

    /// The commands, oldest first.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        self.lines.entries()
    }

    /// How many commands there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Whether there is no command.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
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
        entry.stage = Stage::Ended;
        if self
            .running
            .as_ref()
            .is_some_and(|running| running.is_same_run(&entry))
        {
            // This is the record that takes the place of the one that it started.
            self.running = None;
        }
        // A file that another shell wrote anew may have given the start back.
        self.settle_start(&entry);
        let written = self.append(&entry);
        self.remember(entry);
        written
    }

    /// Writes into the file that the command of `entry` has started, before it runs: a
    /// shell that does not see it end, as one that the command takes the place of or one
    /// that is killed, leaves it there. [`History::add`] with the same command and time
    /// puts what is known at the end in its place, and [`History::end`] takes it away if
    /// that did not come. The command is not remembered here before it has ended.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file.
    pub fn begin(&mut self, mut entry: Entry) -> io::Result<()> {
        let ended = self.end();
        entry.session = self.session;
        entry.stage = Stage::Started;
        let written = self.append(&entry);
        if written.is_ok() && self.store.is_some() && self.keeping.limit > 0 {
            self.running = Some(entry);
        }
        ended.and(written)
    }

    /// Takes the command that [`History::begin`] wrote out of the file again, unless
    /// [`History::add`] has put its end there: it is not to be kept after all.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file.
    pub fn end(&mut self) -> io::Result<()> {
        let Some(mut running) = self.running.take() else {
            return Ok(());
        };
        running.stage = Stage::Withdrawn;
        self.append(&running)
    }

    /// Remembers `line`, which ran and is not to be kept, so that it can be stepped back to
    /// with [`History::recall`]. It is in memory only, and no command of this history: nothing
    /// else tells of it. It may be a secret.
    pub fn remember_unsaved(&mut self, line: &str) {
        // As commands are kept: a blank at the end makes no other line.
        let line = line.trim_end();
        if line.is_empty() {
            return;
        }
        if self.keeping.duplicates == Duplicates::Erase {
            self.lines.retain_unsaved(|other| other != line);
        }
        self.lines.push_unsaved(line.to_owned());
        self.trim();
    }

    /// How many lines there are to step back through: the commands, and the lines that
    /// were not to be kept.
    #[must_use]
    pub fn recall_len(&self) -> usize {
        self.lines.len()
    }

    /// The line at `index` of those to step back through, oldest first. They are in the
    /// order in which they ran.
    #[must_use]
    pub fn recall(&self, index: usize) -> Option<Recalled<'_>> {
        self.lines.get(index)
    }

    /// Appends `entry` to the file. A history that is to keep nothing keeps nothing in
    /// its file either.
    fn append(&self, entry: &Entry) -> io::Result<()> {
        match &self.store {
            Some(store) if self.keeping.limit > 0 => store.append(entry),
            _ => Ok(()),
        }
    }

    /// Forgets the start of the run that `entry` is a later record of, if it is
    /// remembered.
    fn settle_start(&mut self, entry: &Entry) {
        let start = |other: &Entry| other.stage == Stage::Started && other.is_same_run(entry);
        if let Some(at) = self.entries().iter().rposition(start) {
            self.lines.remove(at);
        }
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
                self.reload(entries);
                Ok(self.len())
            }
        }
    }

    /// Makes `entries`, which are what a file that another shell wrote anew has, what is
    /// remembered, but for what this shell was told to forget.
    fn reload(&mut self, mut entries: Vec<Entry>) {
        if let Some(cleared) = self.cleared {
            entries.retain(|entry| entry.started >= cleared);
        }
        self.load(entries);
    }

    /// Makes `entries`, which are what the file has, what is remembered.
    fn load(&mut self, entries: Vec<Entry>) {
        let read = entries.len();
        self.lines.replace(tidied(
            settled(entries),
            self.keeping.duplicates,
            usize::MAX,
        ));
        self.left = self.len().min(self.keeping.file_limit);
        self.surplus = read - self.left;
        self.trim();
    }

    /// Whether the file had, when it was last read whole, so much that nobody reads any
    /// more that it is worth writing anew: runs of commands that were run again since, the
    /// records that commands started, which those of their ends have replaced, and what
    /// is beyond the limit. It is not for a history that keeps nothing, which says
    /// nothing about what the file is to keep, nor where the file has records of a newer
    /// version, which writing it anew would lose.
    #[must_use]
    pub fn is_worth_tidying(&self) -> bool {
        self.keeping.limit > 0
            && self.surplus >= SURPLUS_WORTH_TIDYING.max(self.left / 4)
            && self
                .store
                .as_ref()
                .is_some_and(|store| store.unreadable() == 0)
    }

    /// Writes the file anew with what a shell that keeps commands as this one does would
    /// read from it: without the duplicates it would drop, and with no more commands than
    /// the limit of the file.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file anew, which is then as it was, and
    /// [`io::ErrorKind::Unsupported`] for a file with records of a newer version, which
    /// would be lost.
    pub fn tidy(&mut self) -> io::Result<()> {
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        if store.unreadable() > 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the file has records of a newer version",
            ));
        }
        let keeping = self.keeping;
        let found = store.replace(|entries, _| {
            tidied(settled(entries), keeping.duplicates, keeping.file_limit)
        })?;
        self.surplus = 0;
        self.settle(found);
        Ok(())
    }

    /// Writes the file anew with the commands that are remembered here, and with what other
    /// shells have added to it that this one has not read yet, up to the limit of the file.
    /// What was forgotten here, as by [`History::clear`], is then gone from the file.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the file anew, which is then as it was.
    pub fn write(&mut self) -> io::Result<()> {
        // What another shell has made of the file meanwhile comes first: what it deleted
        // is not written back.
        self.sync()?;
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        let (session, remembered) = (self.session, self.lines.entries());
        let limit = self.keeping.file_limit;
        let found = store.replace(|entries, read_before| {
            // A file that took the place of the one just read has nothing that is known to
            // be new: what is remembered is what there is.
            let others = entries.into_iter().skip(read_before.unwrap_or(usize::MAX));
            let mut all = remembered.to_vec();
            all.extend(others.filter(|entry| entry.session != session));
            let mut all = settled(all);
            let excess = all.len().saturating_sub(limit);
            all.drain(..excess);
            all
        })?;
        self.surplus = 0;
        // The file has nothing from before the commands were forgotten any more.
        self.cleared = None;
        self.settle(found);
        Ok(())
    }

    /// Takes in what writing the file anew found in it that this shell had not read.
    fn settle(&mut self, found: Found) {
        match found {
            Found::Added(unseen) => {
                self.take_in(unseen);
            }
            Found::Whole(entries) => self.reload(entries),
        }
    }

    /// Remembers those of `entries` that other shells ran, and returns how many.
    fn take_in(&mut self, entries: Vec<Entry>) -> usize {
        let session = self.session;
        let mut added = 0;
        for entry in entries {
            if entry.session == session {
                continue;
            }
            if entry.stage != Stage::Started {
                self.settle_start(&entry);
            }
            if entry.stage != Stage::Withdrawn {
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
        let end = range.end.min(self.len());
        let Some(gone) = self.entries().get(range.start..end) else {
            return Ok(());
        };
        let gone: HashSet<String> = gone.iter().map(|entry| entry.command.clone()).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let stays = |entry: &Entry| !gone.contains(&entry.command);
        let found = match &mut self.store {
            Some(store) => store.replace(|mut entries, _| {
                entries.retain(stays);
                entries
            })?,
            None => Found::Added(Vec::new()),
        };
        self.lines.retain_unsaved(|line| !gone.contains(line));
        match found {
            // What other shells added meanwhile is read here, as the next look at the file
            // would have read it.
            Found::Added(unseen) => {
                self.lines.retain(stays);
                self.take_in(unseen.into_iter().filter(stays).collect());
            }
            Found::Whole(entries) => self.reload(entries),
        }
        self.trim();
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
            None => self.entries().to_vec(),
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
        let mut all = self.entries().to_vec();
        all.extend(fresh);
        self.load(all);
        Ok(added)
    }

    /// Forgets every command. The file keeps them, until [`History::write`], but this
    /// history does not take them back from it. The lines that were not to be kept are
    /// forgotten as well.
    pub fn clear(&mut self) {
        self.lines.clear();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        self.cleared = Some(i64::try_from(now.as_secs()).unwrap_or(i64::MAX));
    }

    /// Writes the commands in the format of bash's history file: a line with `#` and the
    /// time before each command that has one.
    ///
    /// # Errors
    ///
    /// Returns the error of writing to `out`.
    pub fn write_bash(&self, out: &mut impl io::Write) -> io::Result<()> {
        for entry in self.entries() {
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
            .entries()
            .iter()
            .map(|entry| entry.command.as_str())
            .collect();
        expand::expand(line, &commands)
    }

    /// The newest command before position `before` that starts with `prefix`.
    #[must_use]
    pub fn search_backward(&self, prefix: &str, before: usize) -> Option<usize> {
        let before = before.min(self.len());
        self.entries()[..before]
            .iter()
            .rposition(|entry| entry.command.starts_with(prefix))
    }

    /// The oldest command after position `after` that starts with `prefix`.
    #[must_use]
    pub fn search_forward(&self, prefix: &str, after: usize) -> Option<usize> {
        let from = after.checked_add(1)?;
        let later = self.entries().get(from..)?;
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
                if self.entries().last().is_some_and(same) {
                    self.lines.remove(self.len() - 1);
                }
            }
            // Every earlier run: there are several after a time in which all were kept.
            Duplicates::Erase => {
                self.lines.retain(|other| !same(other));
                self.lines.retain_unsaved(|line| line != entry.command);
            }
        }
        self.lines.push(entry);
        self.trim();
    }

    fn trim(&mut self) {
        self.lines.limit(self.keeping.limit);
        if self.keeping.duplicates != Duplicates::Keep {
            self.lines.drop_repeated();
        }
    }
}

/// What the records `entries`, in the order of the file, come to: a command that started
/// is there once, with what its last record says of it, and one that was withdrawn is not
/// there.
fn settled(entries: Vec<Entry>) -> Vec<Entry> {
    if entries.iter().all(|entry| entry.stage == Stage::Ended) {
        return entries;
    }
    // Where the start of each run that has nothing later yet is.
    let mut starts: HashMap<(u64, i64, String), usize> = HashMap::new();
    let mut settled: Vec<Option<Entry>> = Vec::with_capacity(entries.len());
    for entry in entries {
        // Most records are of commands that ended with no start waiting for them.
        if entry.stage == Stage::Ended && starts.is_empty() {
            settled.push(Some(entry));
            continue;
        }
        let run = (entry.session, entry.started, entry.command.clone());
        match entry.stage {
            Stage::Started => {
                starts.insert(run, settled.len());
                settled.push(Some(entry));
            }
            Stage::Ended | Stage::Withdrawn => {
                if let Some(at) = starts.remove(&run) {
                    settled[at] = None;
                }
                if entry.stage == Stage::Ended {
                    settled.push(Some(entry));
                }
            }
        }
    }
    settled.into_iter().flatten().collect()
}

/// What a history that keeps duplicates as `duplicates` says makes of `entries`: in the
/// order they were run in, and the newest `limit` of them.
fn tidied(mut entries: Vec<Entry>, duplicates: Duplicates, limit: usize) -> Vec<Entry> {
    // Imported commands are at the end of the file and older than what is before them.
    entries.sort_by_key(|entry| entry.started);
    let mut entries = match duplicates {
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
    let excess = entries.len().saturating_sub(limit);
    entries.drain(..excess);
    entries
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
