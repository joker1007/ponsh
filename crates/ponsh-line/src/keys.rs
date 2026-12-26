//! Turning the bytes a terminal sends into keys.

/// A key, or what a terminal sends in place of one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Key {
    /// A character to insert.
    Char(char),
    /// A letter or one of `@ \ ] ^ _` typed with Control; the letter is in lower case.
    Ctrl(char),
    /// A character typed with Alt, or after Escape.
    Alt(char),
    /// Backspace typed with Alt.
    AltBackspace,
    /// Return.
    Enter,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// The up arrow.
    Up,
    /// The down arrow.
    Down,
    /// The left arrow.
    Left,
    /// The right arrow.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// The left arrow typed with Control or Alt.
    WordLeft,
    /// The right arrow typed with Control or Alt.
    WordRight,
    /// Text that was pasted, with its line breaks as line feeds.
    Paste(String),
}

/// The longest control sequence that is waited for; a longer one is not one.
const MAX_SEQUENCE: usize = 32;

const PASTE_END: &[u8] = b"\x1b[201~";

/// Collects bytes and gives out the keys they make.
#[derive(Debug, Default)]
pub struct Decoder {
    pending: Vec<u8>,
}

enum Parsed {
    Key(Key, usize),
    /// So many bytes mean nothing.
    Skip(usize),
    /// The bytes may be the start of a key.
    Incomplete,
}

impl Decoder {
    /// Takes `bytes` and returns the keys that are complete. Bytes that are the start of a
    /// key are kept for the next call.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Key> {
        self.pending.extend_from_slice(bytes);
        let mut keys = Vec::new();
        let mut at = 0;
        while at < self.pending.len() {
            match parse(&self.pending[at..]) {
                Parsed::Key(key, used) => {
                    keys.push(key);
                    at += used;
                }
                Parsed::Skip(used) => at += used,
                Parsed::Incomplete => break,
            }
        }
        self.pending.drain(..at);
        keys
    }
}

fn parse(bytes: &[u8]) -> Parsed {
    let Some(&first) = bytes.first() else {
        return Parsed::Incomplete;
    };
    match first {
        0x1b => escape(bytes),
        b'\r' | b'\n' => Parsed::Key(Key::Enter, 1),
        b'\t' => Parsed::Key(Key::Tab, 1),
        0x7f | 0x08 => Parsed::Key(Key::Backspace, 1),
        0x00 => Parsed::Key(Key::Ctrl('@'), 1),
        0x01..=0x1a => Parsed::Key(Key::Ctrl(char::from(first + 0x60)), 1),
        0x1c..=0x1f => Parsed::Key(Key::Ctrl(char::from(first + 0x40)), 1),
        _ => match character(bytes) {
            Some(Ok((character, used))) => Parsed::Key(Key::Char(character), used),
            Some(Err(())) => Parsed::Skip(1),
            None => Parsed::Incomplete,
        },
    }
}

/// The character at the start of `bytes` and its length; `None` if more bytes are needed.
fn character(bytes: &[u8]) -> Option<Result<(char, usize), ()>> {
    let length = match bytes.first()? {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Some(Err(())),
    };
    let Some(encoded) = bytes.get(..length) else {
        // What is there must at least be the start of a character.
        let plausible = bytes[1..].iter().all(|byte| (0x80..0xc0).contains(byte));
        return if plausible { None } else { Some(Err(())) };
    };
    let decoded = std::str::from_utf8(encoded)
        .ok()
        .and_then(|text| text.chars().next());
    Some(decoded.map(|character| (character, length)).ok_or(()))
}

fn escape(bytes: &[u8]) -> Parsed {
    let Some(&second) = bytes.get(1) else {
        return Parsed::Incomplete;
    };
    match second {
        b'[' => {
            let end = bytes[2..]
                .iter()
                .position(|byte| (0x40..=0x7e).contains(byte));
            let Some(end) = end.map(|end| end + 2) else {
                return if bytes.len() > MAX_SEQUENCE {
                    Parsed::Skip(1)
                } else {
                    Parsed::Incomplete
                };
            };
            let (parameters, last) = (&bytes[2..end], bytes[end]);
            if parameters == b"200" && last == b'~' {
                return paste(&bytes[end + 1..], end + 1);
            }
            match control_sequence(parameters, last) {
                Some(key) => Parsed::Key(key, end + 1),
                None => Parsed::Skip(end + 1),
            }
        }
        b'O' => {
            let Some(&third) = bytes.get(2) else {
                return Parsed::Incomplete;
            };
            match control_sequence(b"", third) {
                Some(key) => Parsed::Key(key, 3),
                None => Parsed::Skip(3),
            }
        }
        0x7f | 0x08 => Parsed::Key(Key::AltBackspace, 2),
        // The first of two escapes was a key of its own, and one without a meaning.
        0x1b => Parsed::Skip(1),
        _ => match character(&bytes[1..]) {
            Some(Ok((character, used))) if !character.is_control() => {
                Parsed::Key(Key::Alt(character), used + 1)
            }
            Some(_) => Parsed::Skip(2),
            None => Parsed::Incomplete,
        },
    }
}

/// The key of the control sequence with these parameters and this last byte.
fn control_sequence(parameters: &[u8], last: u8) -> Option<Key> {
    let mut fields = parameters.split(|&byte| byte == b';');
    let number = fields.next().unwrap_or_default();
    // Shift is 2, Alt 3, Control 5 and so on: anything but the plain key moves by words.
    let modified = fields.next().is_some_and(|modifier| modifier != b"1");
    Some(match last {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' if modified => Key::WordRight,
        b'D' if modified => Key::WordLeft,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'~' => match number {
            b"1" | b"7" => Key::Home,
            b"4" | b"8" => Key::End,
            b"3" => Key::Delete,
            _ => return None,
        },
        _ => return None,
    })
}

/// The pasted text in `bytes`, which follow the `start` bytes that announce it.
fn paste(bytes: &[u8], start: usize) -> Parsed {
    let Some(end) = bytes
        .windows(PASTE_END.len())
        .position(|window| window == PASTE_END)
    else {
        return Parsed::Incomplete;
    };
    let text = String::from_utf8_lossy(&bytes[..end]);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Parsed::Key(Key::Paste(text), start + end + PASTE_END.len())
}
