//! Checks that the history file can be written anew while shells go on appending to it.

use ponsh_history::{Duplicates, Entry, Found, History, Keeping, Stage, Store};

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
        .replace(|mut entries, read_before| {
            assert_eq!(read_before, None);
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

/// The commands that a history which keeps duplicates as `duplicates` says has, after
/// these were run, and what the next shell reads of them.
fn kept(duplicates: Duplicates) -> (Vec<String>, Vec<String>) {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut keeping = Keeping::default();
    keeping.duplicates = duplicates;
    let mut history = History::open_with(&path, 1, keeping).expect("the history opens");
    for (started, command) in (1..).zip(["a", "a", "b", "a", "c", "c"]) {
        history
            .add(at(started, command))
            .expect("the entry is written");
    }
    let owned = |history: &History| commands(history).into_iter().map(String::from).collect();
    let reopened = History::open_with(&path, 2, keeping).expect("the history opens");
    (owned(&history), owned(&reopened))
}

#[test]
fn duplicates_are_kept_as_the_history_is_told() {
    let all = ["a", "a", "b", "a", "c", "c"].map(String::from).to_vec();
    assert_eq!(kept(Duplicates::Keep), (all.clone(), all));
    let apart = ["a", "b", "a", "c"].map(String::from).to_vec();
    assert_eq!(kept(Duplicates::Adjacent), (apart.clone(), apart));
    let once = ["b", "a", "c"].map(String::from).to_vec();
    assert_eq!(kept(Duplicates::Erase), (once.clone(), once));
}

#[test]
fn of_commands_in_a_row_the_last_run_is_kept() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut keeping = Keeping::default();
    keeping.duplicates = Duplicates::Adjacent;
    let mut history = History::open_with(&path, 1, keeping).expect("the history opens");
    history.add(at(1, "a")).expect("the entry is written");
    history.add(at(2, "a")).expect("the entry is written");
    assert_eq!(history.entries()[0].started, 2);
    let reopened = History::open_with(&path, 2, keeping).expect("the history opens");
    assert_eq!(reopened.entries()[0].started, 2);
}

#[test]
fn the_limit_can_change_while_the_history_is_used() {
    let mut history = History::in_memory();
    for command in ["a", "b", "c"] {
        history
            .add(Entry::new(command))
            .expect("nothing is written");
    }
    let mut keeping = Keeping::default();
    keeping.limit = 2;
    keeping.duplicates = Duplicates::Keep;
    history.set_keeping(keeping);
    assert_eq!(commands(&history), ["b", "c"]);
    history.add(Entry::new("c")).expect("nothing is written");
    assert_eq!(commands(&history), ["c", "c"]);
    // Every earlier run goes when runs are to be erased, not only the last of them.
    keeping.limit = 9;
    keeping.duplicates = Duplicates::Erase;
    history.set_keeping(keeping);
    history.add(Entry::new("b")).expect("nothing is written");
    history.add(Entry::new("c")).expect("nothing is written");
    assert_eq!(commands(&history), ["b", "c"]);
}

#[test]
fn a_history_that_keeps_nothing_writes_nothing() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut keeping = Keeping::default();
    keeping.limit = 0;
    let mut history = History::open_with(&path, 1, keeping).expect("the history opens");
    history
        .add(Entry::new("secret"))
        .expect("nothing is written");
    assert!(history.is_empty());
    assert!(!path.exists());
}

#[test]
fn a_file_is_written_anew_without_what_nobody_reads() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    // Two commands, run over and over.
    for started in 0..3000 {
        let command = if started % 2 == 0 {
            "make"
        } else {
            "make test"
        };
        history
            .add(at(started, command))
            .expect("the entry is written");
    }
    history
        .add(at(3000, "echo last"))
        .expect("the entry is written");
    assert!(
        !history.is_worth_tidying(),
        "what it wrote itself is not counted"
    );
    let before = std::fs::metadata(&path).expect("the file is there").len();

    let mut other = History::open(&path, 2).expect("the history opens");
    let mut reader = History::open(&path, 3).expect("the history opens");
    assert!(other.is_worth_tidying());
    other.tidy().expect("the file is written anew");
    assert!(!other.is_worth_tidying());
    let after = std::fs::metadata(&path).expect("the file is there").len();
    assert!(after * 100 < before, "{after} bytes are left of {before}");
    let left = ["make", "make test", "echo last"];
    assert_eq!(commands(&other), left);
    assert_eq!(
        commands(&History::open(&path, 4).expect("the history opens")),
        left
    );
    // The shells that had the old file go on with the new one.
    history
        .add(at(3001, "echo more"))
        .expect("the entry is written");
    reader.sync().expect("the file is read");
    assert_eq!(
        commands(&reader),
        ["make", "make test", "echo last", "echo more"]
    );
}

#[test]
fn a_few_duplicates_are_not_worth_writing_the_file_anew() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    for started in 0..100 {
        history
            .add(at(started, "make"))
            .expect("the entry is written");
    }
    assert!(
        !History::open(&path, 2)
            .expect("the history opens")
            .is_worth_tidying()
    );
}

#[test]
fn the_file_is_left_with_no_more_than_its_limit() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    for started in 0..2000 {
        let command = format!("echo {started}");
        history
            .add(at(started, &command))
            .expect("the entry is written");
    }
    let mut keeping = Keeping::default();
    keeping.file_limit = 10;
    let mut limited = History::open_with(&path, 2, keeping).expect("the history opens");
    // The shell remembers more than the file is to keep.
    assert_eq!(limited.len(), 2000);
    assert!(limited.is_worth_tidying());
    limited.tidy().expect("the file is written anew");
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(reopened.len(), 10);
    assert_eq!(reopened.entries()[0].command, "echo 1990");
}

#[test]
fn writing_the_history_puts_what_is_remembered_in_the_file() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one = History::open(&path, 1).expect("the history opens");
    let mut two = History::open(&path, 2).expect("the history opens");
    one.add(at(1, "echo old")).expect("the entry is written");
    one.add(at(2, "echo older")).expect("the entry is written");
    // What another shell added, and this one has not read, stays in the file.
    two.add(at(3, "echo other")).expect("the entry is written");
    one.clear();
    one.add(at(4, "echo new")).expect("the entry is written");
    one.write().expect("the file is written anew");
    assert_eq!(commands(&one), ["echo new", "echo other"]);
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(commands(&reopened), ["echo other", "echo new"]);
}

#[test]
fn what_was_forgotten_is_not_taken_back_from_a_file_another_shell_wrote_anew() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one = History::open(&path, 1).expect("the history opens");
    for (started, command) in (1..).zip(["secret", "b", "c"]) {
        one.add(at(started, command)).expect("the entry is written");
    }
    let mut two = History::open(&path, 2).expect("the history opens");
    // The other shell writes the file anew while this one waits for a line.
    one.delete(0..1).expect("the file is written anew");
    two.clear();
    // A time after the commands were forgotten, as a command that runs then has.
    two.add(at(i64::MAX, "new")).expect("the entry is written");
    two.write().expect("the file is written anew");
    assert_eq!(commands(&two), ["new"]);
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(commands(&reopened), ["new"]);
}

#[test]
fn writing_does_not_put_back_what_another_shell_deleted() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut one = History::open(&path, 1).expect("the history opens");
    for (started, command) in (1..).zip(["secret", "b", "c"]) {
        one.add(at(started, command)).expect("the entry is written");
    }
    let mut keeping = Keeping::default();
    keeping.duplicates = Duplicates::Keep;
    let mut two = History::open_with(&path, 2, keeping).expect("the history opens");
    one.delete(0..1).expect("the file is written anew");
    two.write().expect("the file is written anew");
    assert_eq!(commands(&two), ["b", "c"]);
    let reopened = History::open_with(&path, 3, keeping).expect("the history opens");
    assert_eq!(commands(&reopened), ["b", "c"]);
}

#[test]
fn a_file_with_records_of_a_newer_version_is_not_tidied() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut records = Vec::new();
    for started in 0..3000 {
        at(started, "make").encode(&mut records);
    }
    // A record whose version this code does not know: the byte after the mark and the
    // length.
    let mut newer = Vec::new();
    at(3000, "from the future").encode(&mut newer);
    newer[6] = 0xff;
    records.extend(newer);
    std::fs::write(&path, &records).expect("the file is written");
    let mut history = History::open(&path, 1).expect("the history opens");
    assert_eq!(history.len(), 1);
    assert!(!history.is_worth_tidying());
    assert!(history.tidy().is_err());
    assert_eq!(std::fs::read(&path).expect("the file is read"), records);
}

#[test]
fn a_history_that_keeps_nothing_does_not_tidy_the_file() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    for started in 0..3000 {
        history
            .add(at(started, "make"))
            .expect("the entry is written");
    }
    let mut keeping = Keeping::default();
    keeping.limit = 0;
    keeping.file_limit = 0;
    let nothing = History::open_with(&path, 2, keeping).expect("the history opens");
    assert!(!nothing.is_worth_tidying());
}

#[test]
fn a_command_that_started_is_kept_by_a_shell_that_does_not_see_it_end() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history.add(at(1, "echo a")).expect("the entry is written");
    history
        .begin(at(2, "exec vim"))
        .expect("the start is written");
    // It is not remembered before it has ended, but it is in the file.
    assert_eq!(commands(&history), ["echo a"]);
    let mut other = History::open(&path, 2).expect("the history opens");
    assert_eq!(commands(&other), ["echo a", "exec vim"]);
    assert_eq!(other.entries()[1].stage, Stage::Started);
    // A shell that reads on finds how it ended in the place of that it started.
    let ended = Entry {
        status: 3,
        duration_ms: 40,
        ..at(2, "exec vim")
    };
    history.add(ended).expect("the entry is written");
    assert_eq!(commands(&history), ["echo a", "exec vim"]);
    other.sync().expect("the file is read");
    assert_eq!(commands(&other), ["echo a", "exec vim"]);
    assert_eq!(other.entries()[1].status, 3);
    assert_eq!(other.entries()[1].stage, Stage::Ended);
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(commands(&reopened), ["echo a", "exec vim"]);
    assert_eq!(reopened.entries()[1].status, 3);
}

#[test]
fn a_start_is_taken_back_when_something_else_is_kept_for_the_line() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    history.begin(at(1, "fc -s")).expect("the start is written");
    let mut other = History::open(&path, 2).expect("the history opens");
    assert_eq!(commands(&other), ["fc -s"]);
    history.add(at(1, "make")).expect("the entry is written");
    history.end().expect("the start is taken back");
    assert_eq!(commands(&history), ["make"]);
    other.sync().expect("the file is read");
    assert_eq!(commands(&other), ["make"]);
    assert_eq!(
        commands(&History::open(&path, 3).expect("the history opens")),
        ["make"]
    );
    // Nothing is left to take back, and a start that nothing follows is taken back by
    // the next one.
    history.end().expect("nothing is written");
    history.begin(at(2, "one")).expect("the start is written");
    history.begin(at(3, "two")).expect("the start is written");
    assert_eq!(
        commands(&History::open(&path, 4).expect("the history opens")),
        ["make", "two"]
    );
}

#[test]
fn writing_the_file_anew_leaves_one_record_of_each_run() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let path = scratch.path().join("history");
    let mut history = History::open(&path, 1).expect("the history opens");
    for started in 1..=50 {
        let command = format!("echo {started}");
        history
            .begin(at(started, &command))
            .expect("the start is written");
        history
            .add(at(started, &command))
            .expect("the entry is written");
    }
    history
        .begin(at(51, "exec sh"))
        .expect("the start is written");
    let before = std::fs::metadata(&path).expect("the file is there").len();
    let mut tidy = History::open(&path, 2).expect("the history opens");
    assert_eq!(tidy.len(), 51);
    tidy.tidy().expect("the file is written anew");
    let after = std::fs::metadata(&path).expect("the file is there").len();
    assert!(after * 3 < before * 2, "{after} bytes are left of {before}");
    // The run that has not ended is still there, and its end still finds it.
    history
        .add(at(51, "exec sh"))
        .expect("the entry is written");
    let reopened = History::open(&path, 3).expect("the history opens");
    assert_eq!(reopened.len(), 51);
    assert_eq!(reopened.entries()[50].stage, Stage::Ended);
}
