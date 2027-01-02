//! Checks that lines kept out of the history can be stepped back to, and are nowhere else.

use proptest::prelude::*;

use ponsh_history::{Duplicates, Entry, History, Keeping, Recalled};

/// The lines to step through, oldest first, those that are not in the history in brackets.
fn lines(history: &History) -> Vec<String> {
    let lines: Vec<String> = (0..history.recall_len())
        .filter_map(|index| history.recall(index))
        .map(|line| match line {
            Recalled::Kept(entry) => entry.command.clone(),
            Recalled::Unsaved(line) => format!("[{line}]"),
        })
        .collect();
    assert_eq!(lines.len(), history.recall_len());
    assert_eq!(history.recall(lines.len()), None);
    lines
}

fn keeping(duplicates: Duplicates, limit: usize) -> Keeping {
    let mut keeping = Keeping::default();
    keeping.duplicates = duplicates;
    keeping.limit = limit;
    keeping
}

/// An entry that ran at `started`.
fn at(started: i64, command: &str) -> Entry {
    Entry {
        started,
        ..Entry::new(command)
    }
}

/// Adds the lines to `history`, a second apart from `started` on. Those in brackets are not
/// kept.
fn run(history: &mut History, started: i64, lines: &[&str]) {
    for (started, line) in (started..).zip(lines) {
        match line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            Some(line) => history.remember_unsaved(line),
            None => history
                .add(at(started, line))
                .expect("the entry is written"),
        }
    }
}

#[test]
fn a_line_that_is_not_kept_is_between_the_commands_it_ran_between() {
    let mut history = History::in_memory();
    run(
        &mut history,
        1,
        &["[ a]", "one", "[ b]", "[ c]", "two", "[ d]"],
    );
    assert_eq!(
        lines(&history),
        ["[ a]", "one", "[ b]", "[ c]", "two", "[ d]"]
    );
    // To everything else there is no such line.
    assert_eq!(history.len(), 2);
    assert_eq!(history.search_backward(" ", 9), None);
    let expanded = history.expand("!!").expect("there is a command");
    assert_eq!(
        expanded.map(|expansion| expansion.line),
        Some("two".to_owned())
    );
    let mut written = Vec::new();
    history.write_bash(&mut written).expect("memory is written");
    assert!(!written.contains(&b' '));
    // A line of blanks is none.
    history.remember_unsaved("  ");
    assert_eq!(history.recall_len(), 6);
    history.clear();
    assert_eq!(history.recall_len(), 0);
}

#[test]
fn a_line_that_is_not_kept_is_there_once_as_commands_are() {
    let same = ["a", "[ x]", "[ x]", "b", "[ x]", "[b]", "b"];
    let after = |duplicates| {
        let mut history = History::in_memory();
        history.set_keeping(keeping(duplicates, 100));
        run(&mut history, 1, &same);
        lines(&history)
    };
    assert_eq!(after(Duplicates::Keep), same);
    assert_eq!(after(Duplicates::Adjacent), ["a", "[ x]", "b"]);
    assert_eq!(after(Duplicates::Erase), ["a", "[ x]", "b"]);
    // A command of the history stays when the same line is run without being kept.
    let mut history = History::in_memory();
    run(&mut history, 1, &["a", "b", "[b]", "[a]"]);
    assert_eq!(lines(&history), ["a", "b", "[a]"]);
    // Two that come to be next to each other are one.
    let mut history = History::in_memory();
    history.set_keeping(keeping(Duplicates::Adjacent, 100));
    run(&mut history, 1, &["[ x]", "a", "[ x]", "b"]);
    history.delete(0..1).expect("nothing is written");
    assert_eq!(lines(&history), ["[ x]", "b"]);
}

#[test]
fn lines_that_are_not_kept_go_with_the_commands_of_their_time() {
    let mut history = History::in_memory();
    history.set_keeping(keeping(Duplicates::Erase, 2));
    run(&mut history, 1, &["[ x]", "a", "[ y]", "b", "[ z]", "c"]);
    assert_eq!(lines(&history), ["[ y]", "b", "[ z]", "c"]);
    run(&mut history, 7, &["[ 1]", "[ 2]", "[ 3]"]);
    assert_eq!(lines(&history), ["b", "c", "[ 2]", "[ 3]"]);
    history.set_keeping(keeping(Duplicates::Erase, 0));
    assert_eq!(history.recall_len(), 0);
    run(&mut history, 9, &["[ 1]"]);
    assert_eq!(history.recall_len(), 0);
    // Where all commands are remembered, these are not.
    history.set_keeping(keeping(Duplicates::Keep, usize::MAX));
    for number in 0..1500 {
        history.remember_unsaved(&format!(" {number}"));
    }
    assert_eq!(history.recall_len(), 1000);
    assert_eq!(history.recall(0), Some(Recalled::Unsaved(" 500")));
}

#[test]
fn a_line_that_is_not_kept_stays_in_its_place_when_the_file_changes() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one = History::open(&path, 1).expect("the history opens");
    let mut two = History::open(&path, 2).expect("the history opens");
    run(&mut one, 1, &["a", "b", "[ secret]", "c"]);
    // Commands of other shells come after all there is.
    run(&mut two, 5, &["d"]);
    one.sync().expect("the file is read");
    run(&mut one, 6, &["[ word]", "e"]);
    assert_eq!(
        lines(&one),
        ["a", "b", "[ secret]", "c", "d", "[ word]", "e"]
    );
    // One that is run again leaves its old place.
    run(&mut two, 7, &["b"]);
    one.sync().expect("the file is read");
    assert_eq!(
        lines(&one),
        ["a", "[ secret]", "c", "d", "[ word]", "e", "b"]
    );
    // Another shell writes the file anew, without the command that came before the line.
    two.sync().expect("the file is read");
    let gone = two.entries().iter().position(|entry| entry.command == "a");
    let gone = gone.expect("the command was read");
    two.delete(gone..gone + 1)
        .expect("the file is written anew");
    one.sync().expect("the file is read");
    assert_eq!(lines(&one), ["[ secret]", "c", "d", "[ word]", "e", "b"]);
    let gone = one.entries().iter().position(|entry| entry.command == "d");
    let gone = gone.expect("the command was read");
    one.delete(gone..gone + 1)
        .expect("the file is written anew");
    one.write().expect("the file is written anew");
    one.tidy().expect("the file is written anew");
    assert_eq!(lines(&one), ["[ secret]", "c", "[ word]", "e", "b"]);
    two.sync().expect("the file is read");
    assert_eq!(lines(&two), ["c", "e", "b"]);
    // What is imported is older, and goes in by its time.
    one.import(&[at(3, "old"), at(5, "older")])
        .expect("the entries are written");
    assert_eq!(
        lines(&one),
        ["old", "[ secret]", "c", "[ word]", "older", "e", "b"]
    );
    let bytes = std::fs::read(&path).expect("the file is there");
    for line in [&b" secret"[..], b" word"] {
        assert!(!bytes.windows(line.len()).any(|window| window == line));
    }
}

#[test]
fn a_line_that_is_not_kept_stays_when_the_file_has_more_than_is_remembered() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one =
        History::open_with(&path, 1, keeping(Duplicates::Erase, 2)).expect("the history opens");
    run(&mut one, 1, &["a", "[ x]", "b", "[ y]", "c"]);
    assert_eq!(lines(&one), ["[ x]", "b", "[ y]", "c"]);
    let mut two = History::open(&path, 2).expect("the history opens");
    two.tidy().expect("the file is written anew");
    one.sync().expect("the file is read");
    assert_eq!(lines(&one), ["[ x]", "b", "[ y]", "c"]);
}

#[test]
fn what_was_deleted_is_not_left_among_the_lines_that_were_not_kept() {
    let mut history = History::in_memory();
    run(&mut history, 1, &["pass", "a", "[pass]", "b"]);
    history.delete(0..1).expect("nothing is written");
    assert_eq!(lines(&history), ["a", "b"]);
}

/// Something that happens to a history.
#[derive(Debug, Clone)]
enum Step {
    Kept(u8),
    Unsaved(u8),
    Elsewhere(u8),
    Delete(usize),
    /// Another shell writes the file anew with all that it has.
    Anew,
    Limit(usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..6_u8).prop_map(Step::Kept),
        4 => (0..6_u8).prop_map(Step::Unsaved),
        2 => (0..6_u8).prop_map(Step::Elsewhere),
        1 => (0..6_usize).prop_map(Step::Delete),
        1 => Just(Step::Anew),
        1 => (0..8_usize).prop_map(Step::Limit),
    ]
}

/// A list that is kept in the plainest way, with whether each line is in the history.
#[derive(Debug, Default)]
struct Model(Vec<(bool, String)>);

impl Model {
    fn add(&mut self, kept: bool, text: &str, duplicates: Duplicates) {
        let lines = &mut self.0;
        match duplicates {
            // A line that is not kept takes none from the history.
            Duplicates::Erase => lines.retain(|line| line.1 != text || (line.0 && !kept)),
            Duplicates::Adjacent if kept => {
                let last = lines.iter().rposition(|line| line.0);
                if let Some(last) = last.filter(|&last| lines[last].1 == text) {
                    lines.remove(last);
                }
            }
            _ => {}
        }
        lines.push((kept, text.to_owned()));
    }

    fn settle(&mut self, duplicates: Duplicates, limit: usize) {
        let lines = &mut self.0;
        while lines.iter().filter(|line| line.0).count() > limit {
            let oldest = lines.iter().position(|line| line.0).unwrap_or(0);
            lines.drain(..=oldest);
        }
        while lines.iter().filter(|line| !line.0).count() > limit {
            let oldest = lines.iter().position(|line| !line.0).unwrap_or(0);
            lines.remove(oldest);
        }
        let mut at = 1;
        while duplicates != Duplicates::Keep && at < lines.len() {
            let (older, newer) = (&lines[at - 1], &lines[at]);
            if older.1 != newer.1 || (older.0 && newer.0) {
                at += 1;
            } else {
                lines.remove(if lines[at - 1].0 { at } else { at - 1 });
                at = at.saturating_sub(1).max(1);
            }
        }
    }

    /// Drops the commands that are not among `entries`, which has all the others: a
    /// history that reads its file anew drops those that came to be next to the same one.
    fn follow(&mut self, entries: &[Entry]) {
        let mut entries = entries.iter().rev().peekable();
        let mut stays: Vec<bool> = (self.0.iter().rev())
            .map(|(kept, text)| !kept || entries.next_if(|entry| entry.command == *text).is_some())
            .collect();
        self.0.retain(|_| stays.pop().unwrap_or(false));
    }

    fn lines(&self) -> Vec<String> {
        let shown = self.0.iter().map(|(kept, text)| match kept {
            true => text.clone(),
            false => format!("[{text}]"),
        });
        shown.collect()
    }
}

proptest! {
    #[test]
    fn lines_stay_in_order_whatever_happens_to_the_history(
        steps in proptest::collection::vec(step(), 0..40),
        duplicates in prop_oneof![
            Just(Duplicates::Keep),
            Just(Duplicates::Adjacent),
            Just(Duplicates::Erase),
        ],
    ) {
        let scratch = tempfile::tempdir().expect("a scratch directory");
        let path = scratch.path().join("history");
        let mut limit = 100;
        let open = |session| {
            History::open_with(&path, session, keeping(duplicates, 100)).expect("the history opens")
        };
        let mut history = open(1);
        // The same without the lines that are not kept, which change nothing for the rest.
        let other_path = scratch.path().join("without");
        let mut without = History::open_with(&other_path, 1, keeping(duplicates, 100))
            .expect("the history opens");
        let mut model = Model::default();
        for (started, step) in (1..).zip(steps) {
            match step {
                Step::Kept(name) => {
                    let text = name.to_string();
                    history.add(at(started, &text)).expect("the entry is written");
                    without.add(at(started, &text)).expect("the entry is written");
                    model.add(true, &text, duplicates);
                }
                Step::Unsaved(name) => {
                    let text = name.to_string();
                    history.remember_unsaved(&text);
                    model.add(false, &text, duplicates);
                }
                Step::Elsewhere(name) => {
                    let text = name.to_string();
                    for (file, here) in [(&path, &mut history), (&other_path, &mut without)] {
                        let mut elsewhere = History::open(file, 2).expect("the history opens");
                        elsewhere.add(at(started, &text)).expect("the entry is written");
                        here.sync().expect("the file is read");
                    }
                    model.add(true, &text, duplicates);
                }
                // Commands that the limit had taken come back from the file: the model knows
                // nothing of those.
                Step::Delete(_) | Step::Anew if limit < 100 => {}
                Step::Delete(index) => {
                    let gone = history.entries().get(index).map(|entry| entry.command.clone());
                    history.delete(index..index + 1).expect("the file is written anew");
                    without.delete(index..index + 1).expect("the file is written anew");
                    model.0.retain(|line| Some(&line.1) != gone.as_ref());
                }
                Step::Anew => {
                    for (file, here) in [(&path, &mut history), (&other_path, &mut without)] {
                        let mut elsewhere = History::open_with(file, 2, keeping(Duplicates::Keep, 100))
                            .expect("the history opens");
                        elsewhere.write().expect("the file is written anew");
                        here.sync().expect("the file is read");
                    }
                }
                Step::Limit(size) => {
                    limit = limit.min(size);
                    history.set_keeping(keeping(duplicates, limit));
                    without.set_keeping(keeping(duplicates, limit));
                }
            }
            model.settle(duplicates, limit);
            model.follow(without.entries());
            model.settle(duplicates, limit);
            prop_assert_eq!(lines(&history), model.lines());
            prop_assert_eq!(history.entries(), without.entries());
        }
    }
}
