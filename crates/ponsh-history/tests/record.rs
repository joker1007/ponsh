//! The record format and the file.

use ponsh_history::record::{Entry, decode};
use ponsh_history::{History, Store};
use proptest::prelude::*;

fn entry() -> impl Strategy<Value = Entry> {
    (
        "\\PC{0,40}",
        any::<i64>(),
        any::<u64>(),
        any::<i32>(),
        proptest::collection::vec(any::<u8>(), 0..20),
        any::<u64>(),
    )
        .prop_map(
            |(command, started, duration_ms, status, cwd, session)| Entry {
                command,
                started,
                duration_ms,
                status,
                cwd,
                session,
                ..Entry::default()
            },
        )
}

proptest! {
    #[test]
    fn records_read_back_as_written(entries in proptest::collection::vec(entry(), 0..8)) {
        let mut bytes = Vec::new();
        for entry in &entries {
            entry.encode(&mut bytes);
        }
        let decoded = decode(&bytes);
        prop_assert_eq!(decoded.consumed, bytes.len());
        prop_assert_eq!(decoded.skipped, 0);
        prop_assert_eq!(decoded.entries, entries);
    }

    /// Whatever lies between two records, both are found; no input makes the reader panic.
    #[test]
    fn damage_between_records_is_skipped(
        first in entry(),
        second in entry(),
        damage in proptest::collection::vec(any::<u8>(), 0..40),
    ) {
        let mut bytes = Vec::new();
        first.encode(&mut bytes);
        bytes.extend_from_slice(&damage);
        // A record is found again only from its first byte on.
        bytes.push(0);
        second.encode(&mut bytes);
        let decoded = decode(&bytes);
        prop_assert_eq!(decoded.entries.first(), Some(&first));
        prop_assert_eq!(decoded.entries.last(), Some(&second));
    }

    #[test]
    fn a_record_cut_short_is_left_for_the_next_read(entry in entry(), keep in 0_usize..100) {
        let mut bytes = Vec::new();
        Entry::new("whole").encode(&mut bytes);
        let whole = bytes.len();
        entry.encode(&mut bytes);
        let cut = whole + keep % (bytes.len() - whole);
        let decoded = decode(&bytes[..cut]);
        prop_assert_eq!(decoded.entries.len(), 1);
        prop_assert_eq!(decoded.consumed, whole);
    }
}

#[test]
fn shells_see_what_the_others_append() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("deep/history");
    let mut one = History::open(&path, 1).expect("the history opens");
    let mut two = History::open(&path, 2).expect("the history opens");
    one.add(Entry::new("echo one"))
        .expect("the entry is written");
    two.add(Entry::new("echo two"))
        .expect("the entry is written");
    assert_eq!(one.sync().expect("the file is read"), 1);
    assert_eq!(two.sync().expect("the file is read"), 1);
    let commands = |history: &History| -> Vec<String> {
        history
            .entries()
            .iter()
            .map(|entry| entry.command.clone())
            .collect()
    };
    assert_eq!(commands(&one), ["echo one", "echo two"]);
    assert_eq!(commands(&two), ["echo two", "echo one"]);
    // Nothing is new the second time.
    assert_eq!(one.sync().expect("the file is read"), 0);

    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(commands(&reopened), ["echo one", "echo two"]);
}

#[test]
fn a_repeated_command_is_kept_once_at_its_latest_place() {
    let mut history = History::in_memory();
    for command in ["a", "b", "a", "c", "b"] {
        history
            .add(Entry::new(command))
            .expect("nothing is written");
    }
    let commands: Vec<&str> = history
        .entries()
        .iter()
        .map(|entry| entry.command.as_str())
        .collect();
    assert_eq!(commands, ["a", "c", "b"]);
    assert_eq!(history.search_backward("a", history.len()), Some(0));
    assert_eq!(history.search_backward("", 2), Some(1));
    assert_eq!(history.search_forward("b", 0), Some(2));
    assert_eq!(history.search_forward("b", 2), None);
    let mut keeping = ponsh_history::Keeping::default();
    keeping.limit = 2;
    history.set_keeping(keeping);
    assert_eq!(history.len(), 2);
}

#[test]
fn the_store_reads_only_what_is_new() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let mut store = Store::new(scratch.path().join("history"));
    let found = store.read_new().expect("a missing file is empty");
    assert_eq!(found, []);
    store
        .append(&Entry::new("first"))
        .expect("the entry is written");
    assert_eq!(store.read_new().expect("the file is read").len(), 1);
    store
        .append(&Entry::new("second"))
        .expect("the entry is written");
    let new = store.read_new().expect("the file is read");
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].command, "second");
}

#[test]
fn a_record_cut_short_does_not_hide_the_whole_ones_after_it() {
    let mut bytes = Vec::new();
    Entry::new("before").encode(&mut bytes);
    let mut torn = Vec::new();
    Entry::new("x".repeat(5000)).encode(&mut torn);
    bytes.extend_from_slice(&torn[..100]);
    for index in 0..20 {
        Entry::new(format!("after {index}")).encode(&mut bytes);
    }
    let decoded = decode(&bytes);
    assert_eq!(decoded.entries.len(), 21);
    assert_eq!(decoded.consumed, bytes.len());
}
