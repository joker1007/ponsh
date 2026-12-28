//! The records of the history file.
//!
//! The file is a log that is only ever appended to. A record is
//!
//! ```text
//! magic (2 bytes)  length (u32)  payload (length bytes)  length (u32)
//! ```
//!
//! with integers in little-endian order. The length is there twice so that the file can also
//! be read from its end. A shell appends a record with one write, so records of several
//! shells do not mix; a reader that still meets damage skips ahead to the next record.

/// Starts every record. The first byte never occurs in UTF-8 text.
const MAGIC: [u8; 2] = [0xff, b'H'];

/// What a record says of its command. The payload starts with a byte for it, which was
/// the version of the layout when there was but one kind of record: code from then passes
/// over the other kinds as over records of a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum Stage {
    /// It ran and has ended, or is known of without having run here.
    #[default]
    Ended,
    /// It has started. The record is written before the command runs, so that the command
    /// is not lost with a shell that does not live to see it end; the record that it ended
    /// follows and takes the place of this one.
    Started,
    /// It was started, but is not to be kept after all: this takes the record that it
    /// started away.
    Withdrawn,
}

impl Stage {
    fn byte(self) -> u8 {
        match self {
            Stage::Ended => 1,
            Stage::Started => 2,
            Stage::Withdrawn => 3,
        }
    }

    fn of(byte: u8) -> Option<Self> {
        [Stage::Ended, Stage::Started, Stage::Withdrawn]
            .into_iter()
            .find(|stage| stage.byte() == byte)
    }
}

/// The payload before the working directory: version, start, duration, status, session and
/// the length of the directory.
const FIXED: usize = 1 + 8 + 8 + 4 + 8 + 4;

/// No record is longer than this. A length beyond it is damage, not a record to wait for.
const MAX_PAYLOAD: usize = 1 << 20;

/// One command that was run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// The command as it was typed, which may span lines.
    pub command: String,
    /// When it started, in seconds since the epoch; zero if unknown.
    pub started: i64,
    /// How long it ran, in milliseconds.
    pub duration_ms: u64,
    /// Its exit status.
    pub status: i32,
    /// The working directory it started in; empty if unknown.
    pub cwd: Vec<u8>,
    /// The shell session that ran it; zero for imported entries.
    pub session: u64,
    /// How far it is known to have come.
    pub stage: Stage,
}

impl Entry {
    /// Whether this and `other` are records of the same run of a command.
    #[must_use]
    pub fn is_same_run(&self, other: &Entry) -> bool {
        self.session == other.session
            && self.started == other.started
            && self.command == other.command
    }

    /// An entry for `command` with nothing else known about it.
    #[must_use]
    pub fn new(command: impl Into<String>) -> Self {
        Entry {
            command: command.into(),
            ..Entry::default()
        }
    }

    /// Appends the record of this entry to `out`.
    ///
    /// A command or directory too long for a record is cut short.
    ///
    /// # Panics
    ///
    /// Never: what is written is cut to a length that fits the record.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let cwd = &self.cwd[..self.cwd.len().min(MAX_PAYLOAD / 4)];
        let room = MAX_PAYLOAD - FIXED - cwd.len();
        let mut end = self.command.len().min(room);
        while !self.command.is_char_boundary(end) {
            end -= 1;
        }
        let command = &self.command.as_bytes()[..end];
        let length = u32::try_from(FIXED + cwd.len() + command.len())
            .expect("the payload is at most MAX_PAYLOAD bytes");
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&length.to_le_bytes());
        out.push(self.stage.byte());
        out.extend_from_slice(&self.started.to_le_bytes());
        out.extend_from_slice(&self.duration_ms.to_le_bytes());
        out.extend_from_slice(&self.status.to_le_bytes());
        out.extend_from_slice(&self.session.to_le_bytes());
        let cwd_length = u32::try_from(cwd.len()).expect("the directory fits the payload");
        out.extend_from_slice(&cwd_length.to_le_bytes());
        out.extend_from_slice(cwd);
        out.extend_from_slice(command);
        out.extend_from_slice(&length.to_le_bytes());
    }
}

/// What [`decode`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Decoded {
    /// The entries, in the order of the file.
    pub entries: Vec<Entry>,
    /// How many bytes were read. What follows is the start of a record that is not all
    /// there yet; a later read continues from here.
    pub consumed: usize,
    /// How many bytes were skipped because they were not part of any record.
    pub skipped: usize,
    /// How many records were passed over because a newer version of this code wrote them.
    pub foreign: usize,
}

enum Step {
    Record(Option<Entry>, usize),
    Incomplete,
    Damage,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at + N)?.try_into().ok()
}

fn step(bytes: &[u8]) -> Step {
    let header = MAGIC.len() + 4;
    if bytes.len() < header {
        let shown = bytes.len().min(MAGIC.len());
        return if bytes[..shown] == MAGIC[..shown] {
            Step::Incomplete
        } else {
            Step::Damage
        };
    }
    if bytes[..MAGIC.len()] != MAGIC {
        return Step::Damage;
    }
    let Some(written) = array(bytes, MAGIC.len()).map(u32::from_le_bytes) else {
        return Step::Damage;
    };
    let length = written as usize;
    if !(FIXED..=MAX_PAYLOAD).contains(&length) {
        return Step::Damage;
    }
    let total = header + length + 4;
    if bytes.len() < total {
        return Step::Incomplete;
    }
    if array(bytes, header + length).map(u32::from_le_bytes) != Some(written) {
        return Step::Damage;
    }
    let payload = &bytes[header..header + length];
    let Some(stage) = Stage::of(payload[0]) else {
        // A record of a newer version: well-formed, but not for this code to read.
        return Step::Record(None, total);
    };
    let fields = (
        array(payload, 1).map(i64::from_le_bytes),
        array(payload, 9).map(u64::from_le_bytes),
        array(payload, 17).map(i32::from_le_bytes),
        array(payload, 21).map(u64::from_le_bytes),
        array(payload, 29).map(u32::from_le_bytes),
    );
    let (Some(started), Some(duration_ms), Some(status), Some(session), Some(cwd_length)) = fields
    else {
        return Step::Damage;
    };
    let cwd_end = FIXED.checked_add(cwd_length as usize);
    let Some(cwd) = cwd_end.and_then(|end| payload.get(FIXED..end)) else {
        return Step::Damage;
    };
    let command = &payload[FIXED + cwd.len()..];
    let entry = Entry {
        command: String::from_utf8_lossy(command).into_owned(),
        started,
        duration_ms,
        status,
        cwd: cwd.to_vec(),
        session,
        stage,
    };
    Step::Record(Some(entry), total)
}

/// Reads the records in `bytes`.
#[must_use]
pub fn decode(bytes: &[u8]) -> Decoded {
    let mut decoded = Decoded::default();
    while decoded.consumed < bytes.len() {
        match step(&bytes[decoded.consumed..]) {
            Step::Record(entry, length) => {
                decoded.foreign += usize::from(entry.is_none());
                decoded.entries.extend(entry);
                decoded.consumed += length;
            }
            Step::Incomplete => {
                // A record that was cut short by a crash never becomes whole: if a whole
                // one follows, the cut one is damage and not the end of the file.
                let rest = &bytes[decoded.consumed + 1..];
                let next = (0..rest.len())
                    .filter(|&at| rest[at] == MAGIC[0])
                    .find(|&at| matches!(step(&rest[at..]), Step::Record(..)));
                let Some(next) = next else {
                    break;
                };
                decoded.consumed += next + 1;
                decoded.skipped += next + 1;
            }
            Step::Damage => {
                decoded.consumed += 1;
                decoded.skipped += 1;
            }
        }
    }
    decoded
}
