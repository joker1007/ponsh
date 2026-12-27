//! Checks that the history file can be written anew while shells go on appending to it.

use ponsh_history::{Entry, Found, History, Store};

fn commands(history: &History) -> Vec<&str> {
    history
        .entries()
        .iter()
        .map(|entry| entry.command.as_str())
        .collect()
}

/// An entry that ran at `started`, so that the order of entries is the same wherever they
/// are read.
fn at(started: i64, command: &str) -> Entry {
    Entry {
        started,
        ..Entry::new(command)
    }
}

#[test]
fn a_deleted_command_is_gone_from_the_file() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    for (started, command) in [(1, "echo a"), (2, "pass=secret"), (3, "echo b")] {
        history
            .add(at(started, command))
            .expect("the entry is written");
    }
    // An older run of the command is in the file, though the list has it once.
    history
        .add(at(4, "pass=secret"))
        .expect("the entry is written");
    assert_eq!(commands(&history), ["echo a", "echo b", "pass=secret"]);

    history.delete(2..3).expect("the file is written anew");
    assert_eq!(commands(&history), ["echo a", "echo b"]);
    let bytes = std::fs::read(&path).expect("the file is there");
    let secret = b"secret";
    assert!(
        !bytes.windows(secret.len()).any(|window| window == secret),
        "the file still has the command"
    );
    let reopened = History::open(&path, 2).expect("the history opens");
    assert_eq!(commands(&reopened), ["echo a", "echo b"]);
    assert_eq!(reopened.entries()[1].started, 3);
    // Positions beyond the history name nothing.
    history.delete(5..9).expect("nothing is written");
    assert_eq!(commands(&history), ["echo a", "echo b"]);
}

#[test]
fn other_shells_follow_a_file_that_was_written_anew() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one = History::open(&path, 1).expect("the history opens");
    let mut two = History::open(&path, 2).expect("the history opens");
    one.add(at(1, "echo one")).expect("the entry is written");
    one.add(at(2, "echo gone")).expect("the entry is written");
    two.sync().expect("the file is read");
    assert_eq!(commands(&two), ["echo one", "echo gone"]);
    // What the other shell adds before the file is written anew is not lost, and is seen.
    two.add(at(3, "echo two")).expect("the entry is written");
    one.delete(1..2).expect("the file is written anew");
    assert_eq!(commands(&one), ["echo one", "echo two"]);
    // The other shell forgets the command with the file, and appends to the new file.
    two.sync().expect("the file is read");
    assert_eq!(commands(&two), ["echo one", "echo two"]);
    two.add(at(4, "echo after")).expect("the entry is written");
    assert_eq!(one.sync().expect("the file is read"), 1);
    assert_eq!(commands(&one), ["echo one", "echo two", "echo after"]);
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(commands(&reopened), ["echo one", "echo two", "echo after"]);
}

#[test]
fn a_store_tells_a_new_file_from_more_of_the_old_one() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut reader = Store::new(&path);
    let mut writer = Store::new(&path);
    writer
        .append(&Entry::new("first"))
        .expect("the entry is written");
    assert_eq!(
        reader.read().expect("the file is read"),
        Found::Added(vec![Entry::new("first")])
    );
    writer
        .append(&Entry::new("second"))
        .expect("the entry is written");
    let unseen = writer
        .replace(|mut entries| {
            entries.retain(|entry| entry.command != "first");
            entries
        })
        .expect("the file is written anew");
    // The writer had read nothing of the file: what it wrote is all there is for it.
    assert_eq!(unseen, Found::Whole(vec![Entry::new("second")]));
    assert_eq!(
        reader.read().expect("the file is read"),
        Found::Whole(vec![Entry::new("second")])
    );
    // The writer has read all of the file it wrote.
    assert_eq!(
        writer.read().expect("the file is read"),
        Found::Added(Vec::new())
    );
    let left: Vec<_> = std::fs::read_dir(scratch.path())
        .expect("the directory is read")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(left, ["history"], "scratch files are left");
}

#[test]
fn a_link_to_the_file_stays_a_link() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let real = scratch.path().join("dotfiles/history");
    let link = scratch.path().join("history");
    std::fs::create_dir(scratch.path().join("dotfiles")).expect("the directory is made");
    let mut history = History::open(&real, 1).expect("the history opens");
    history
        .add(at(1, "pass=secret"))
        .expect("the entry is written");
    history
        .add(at(2, "echo kept"))
        .expect("the entry is written");
    std::os::unix::fs::symlink(&real, &link).expect("the link is made");

    let mut linked = History::open(&link, 2).expect("the history opens");
    linked.delete(0..1).expect("the file is written anew");
    assert!(link.is_symlink(), "the link was replaced by a file");
    let bytes = std::fs::read(&real).expect("the file is there");
    assert!(!bytes.windows(6).any(|window| window == b"secret"));
    assert_eq!(
        commands(&History::open(&real, 3).expect("the history opens")),
        ["echo kept"]
    );
}

#[test]
fn the_file_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history.add(at(1, "echo a")).expect("the entry is written");
    history.add(at(2, "echo b")).expect("the entry is written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640))
        .expect("the permissions are set");
    history.delete(0..1).expect("the file is written anew");
    let mode = std::fs::metadata(&path)
        .expect("the file is there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn a_file_that_cannot_be_written_anew_forgets_nothing() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = tempfile::tempdir().expect("a scratch directory");
    let directory = scratch.path().join("data");
    let path = directory.join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history.add(at(1, "echo a")).expect("the entry is written");
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o500))
        .expect("the permissions are set");
    let refused = history.delete(0..1);
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))
        .expect("the permissions are set");
    // Whoever may write anywhere, as root may, is not refused.
    if refused.is_err() {
        assert_eq!(commands(&history), ["echo a"]);
        history.delete(0..1).expect("the file is written anew");
    }
    assert!(history.is_empty());
    assert!(
        History::open(&path, 2)
            .expect("the history opens")
            .is_empty()
    );
}

#[test]
fn a_history_without_a_file_forgets_in_memory() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history.delete(0..1).expect("there is nothing to write");
    assert!(!path.exists());
    let mut memory = History::in_memory();
    memory
        .add(Entry::new("echo a"))
        .expect("nothing is written");
    memory.delete(0..1).expect("nothing is written");
    assert!(memory.is_empty());
}
