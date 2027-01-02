//! The lines that a shell can step back through: the commands of the history, and between
//! them those that were run but kept out of it.
//!
//! What was kept out may be a secret. It is a plain string here and never an [`Entry`], the
//! one thing that a history file is written from.

use std::collections::HashMap;

use crate::record::Entry;

/// How many of the lines that were kept out of the history are remembered at most.
const UNSAVED_LIMIT: usize = 1000;

/// A line that a shell can step back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recalled<'a> {
    /// A command of the history.
    Kept(&'a Entry),
    /// A line that was kept out of the history. It is in no file, and in no other shell.
    Unsaved(&'a str),
}

#[derive(Debug)]
struct Unsaved {
    text: String,
    /// How many of the entries come before this line.
    after: usize,
}

/// The entries of a history, oldest first, and the lines that were kept out of it. Whatever
/// changes the entries goes through here, so that each line stays where it was among them.
#[derive(Debug, Default)]
pub(crate) struct Lines {
    entries: Vec<Entry>,
    /// Oldest first, so that `after` never falls from one to the next.
    unsaved: Vec<Unsaved>,
}

impl Lines {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many lines there are to step through.
    pub(crate) fn len(&self) -> usize {
        self.entries.len() + self.unsaved.len()
    }

    /// The line at `index` of all of them, oldest first.
    pub(crate) fn get(&self, index: usize) -> Option<Recalled<'_>> {
        // The line `at` of those that were kept out has that many of them before it, and
        // `after` entries. How many of them come before the one that is looked for?
        let (mut before, mut end) = (0, self.unsaved.len());
        while before < end {
            let at = before.midpoint(end);
            let line = &self.unsaved[at];
            match (line.after + at).cmp(&index) {
                std::cmp::Ordering::Less => before = at + 1,
                std::cmp::Ordering::Equal => return Some(Recalled::Unsaved(&line.text)),
                std::cmp::Ordering::Greater => end = at,
            }
        }
        self.entries.get(index - before).map(Recalled::Kept)
    }

    pub(crate) fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub(crate) fn push_unsaved(&mut self, text: String) {
        let after = self.entries.len();
        self.unsaved.push(Unsaved { text, after });
    }

    pub(crate) fn remove(&mut self, at: usize) {
        self.entries.remove(at);
        for line in &mut self.unsaved {
            line.after -= usize::from(line.after > at);
        }
    }

    /// Drops the entries that `stays` does not hold for.
    pub(crate) fn retain(&mut self, stays: impl Fn(&Entry) -> bool) {
        // Mostly nothing goes, and a history can be long.
        if self.entries.iter().all(&stays) {
            return;
        }
        let mut lines = self.unsaved.iter_mut().peekable();
        let (mut seen, mut kept) = (0, 0);
        self.entries.retain(|entry| {
            while let Some(line) = lines.next_if(|line| line.after == seen) {
                line.after = kept;
            }
            seen += 1;
            let stays = stays(entry);
            kept += usize::from(stays);
            stays
        });
        for line in lines {
            line.after = kept;
        }
    }

    /// Drops the lines kept out of the history that `stays` does not hold for.
    pub(crate) fn retain_unsaved(&mut self, stays: impl Fn(&str) -> bool) {
        self.unsaved.retain(|line| stays(&line.text));
    }

    /// Puts `entries` in the place of those there are. They are mostly the same ones, with
    /// some gone and some of other shells between them: a line that was kept out comes
    /// after all that it came after before, or, if none of those is left, right before the
    /// first that is.
    pub(crate) fn replace(&mut self, entries: Vec<Entry>) {
        let old = std::mem::replace(&mut self.entries, entries);
        if self.unsaved.is_empty() {
            return;
        }
        let run = |entry: &Entry| (entry.session, entry.started);
        let mut runs: HashMap<_, Vec<usize>> = HashMap::new();
        for (at, entry) in self.entries.iter().enumerate() {
            runs.entry(run(entry)).or_default().push(at);
        }
        let place = |entry: &Entry| {
            let same = |&at: &usize| self.entries[at].is_same_run(entry);
            runs.get(&run(entry))?.iter().copied().rfind(same)
        };
        let mut after = old.iter().find_map(place).unwrap_or(0);
        let mut seen = 0;
        for line in &mut self.unsaved {
            for at in old[seen..line.after].iter().filter_map(place) {
                after = after.max(at + 1);
            }
            seen = line.after;
            line.after = after;
        }
    }

    /// Drops the oldest entries beyond `limit`, with the lines older than they are, and the
    /// oldest of the lines that were kept out where there are too many.
    pub(crate) fn limit(&mut self, limit: usize) {
        let excess = self.entries.len().saturating_sub(limit);
        if excess > 0 {
            self.entries.drain(..excess);
            self.unsaved.retain(|line| line.after >= excess);
            for line in &mut self.unsaved {
                line.after -= excess;
            }
        }
        let excess = self.unsaved.len().saturating_sub(limit.min(UNSAVED_LIMIT));
        self.unsaved.drain(..excess);
    }

    /// Drops each line kept out of the history that is the same as the one next to it. An
    /// entry always stays.
    pub(crate) fn drop_repeated(&mut self) {
        let mut at = 0;
        while let Some(line) = self.unsaved.get(at) {
            let entry = |at: usize| Some(self.entries.get(at)?.command.as_str());
            let newer = match self.unsaved.get(at + 1) {
                Some(next) if next.after == line.after => Some(next.text.as_str()),
                _ => entry(line.after),
            };
            // An older line that was kept out has been compared with this one already.
            let first = at == 0 || self.unsaved[at - 1].after < line.after;
            let older = line.after.checked_sub(1).filter(|_| first).and_then(entry);
            let text = Some(line.text.as_str());
            if text == newer || text == older {
                self.unsaved.remove(at);
            } else {
                at += 1;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.unsaved.clear();
    }
}
