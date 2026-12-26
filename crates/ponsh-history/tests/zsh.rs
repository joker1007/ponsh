//! Importing the history of zsh.

use ponsh_history::record::Entry;
use ponsh_history::{History, zsh};

#[test]
fn the_extended_format_gives_times_and_commands() {
    let file = b": 1761839652:0;rmpc sticker --help\n: 1761839700:12;sleep 12\n";
    let entries = zsh::parse(file);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].command, "rmpc sticker --help");
    assert_eq!(entries[0].started, 1_761_839_652);
    assert_eq!(entries[1].duration_ms, 12_000);
}

#[test]
fn plain_lines_are_commands_without_a_time() {
    let entries = zsh::parse(b"ls -l\n\necho : 1:2;x\n");
    let commands: Vec<&str> = entries.iter().map(|entry| entry.command.as_str()).collect();
    assert_eq!(commands, ["ls -l", "echo : 1:2;x"]);
    assert_eq!(entries[0].started, 0);
}

#[test]
fn a_backslash_before_the_line_break_continues_the_command() {
    let entries = zsh::parse(b": 1:0;for x in a b; do\\\n  echo $x\\\ndone\n: 2:0;next\n");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].command, "for x in a b; do\n  echo $x\ndone");
    assert_eq!(entries[1].command, "next");
}

#[test]
fn a_backslash_that_ends_a_command_is_followed_by_a_blank_in_the_file() {
    let entries = zsh::parse(b": 1:0;cd dir-\\ \n: 2:0;next\n");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].command, "cd dir-\\");
}

/// zsh stores the bytes 0x83 to 0x9f and a few more as 0x83 and the byte with bit 5 flipped.
/// The second byte of U+7C73 is 0xb1, stored as it is, and of U+3042 is 0x81; the third of
/// U+3043 is 0x83, which is the one that is changed.
#[test]
fn changed_bytes_are_restored() {
    let text = "echo \u{3043}\u{7c73}";
    let mut stored = Vec::new();
    for &byte in text.as_bytes() {
        if (0x83..=0x9f).contains(&byte) {
            stored.extend_from_slice(&[0x83, byte ^ 32]);
        } else {
            stored.push(byte);
        }
    }
    assert_ne!(stored, text.as_bytes());
    stored.push(b'\n');
    assert_eq!(zsh::parse(&stored)[0].command, text);
}

#[test]
fn importing_twice_adds_nothing_the_second_time() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history
        .add(Entry {
            started: 50,
            ..Entry::new("mine")
        })
        .expect("the entry is written");
    let file = b": 10:0;old\n: 20:0;older twice\n: 30:0;older twice\n: 99:0;newest\n";
    assert_eq!(
        history.import(&zsh::parse(file)).expect("the import works"),
        4
    );
    assert_eq!(
        history.import(&zsh::parse(file)).expect("the import works"),
        0
    );
    let commands: Vec<&str> = history
        .entries()
        .iter()
        .map(|entry| entry.command.as_str())
        .collect();
    assert_eq!(commands, ["old", "older twice", "mine", "newest"]);

    // The order is the same for a shell that starts later.
    let reopened = History::open(&path, 2).expect("the history opens");
    let commands: Vec<&str> = reopened
        .entries()
        .iter()
        .map(|entry| entry.command.as_str())
        .collect();
    assert_eq!(commands, ["old", "older twice", "mine", "newest"]);
}
