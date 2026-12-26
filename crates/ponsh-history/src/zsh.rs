//! Reading the history file of zsh.

use crate::record::Entry;

/// The byte with which zsh marks a byte it stored changed: the next byte has bit 5 flipped.
const META: u8 = 0x83;

fn unmetafy(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut bytes = bytes.iter();
    while let Some(&byte) = bytes.next() {
        if byte == META {
            out.extend(bytes.next().map(|next| next ^ 32));
        } else {
            out.push(byte);
        }
    }
    out
}

/// Splits the `: start:elapsed;` that the extended format puts before a command.
fn extended(line: &[u8]) -> Option<(i64, u64, &[u8])> {
    let rest = line.strip_prefix(b": ")?;
    let colon = rest.iter().position(|&byte| byte == b':')?;
    let semicolon = rest.iter().position(|&byte| byte == b';')?;
    if semicolon < colon {
        return None;
    }
    let number = |digits: &[u8]| std::str::from_utf8(digits).ok()?.trim().parse::<u64>().ok();
    let started = number(&rest[..colon])?;
    let elapsed = number(&rest[colon + 1..semicolon])?;
    Some((
        i64::try_from(started).ok()?,
        elapsed,
        &rest[semicolon + 1..],
    ))
}

/// Reads the commands in the contents of a zsh history file, plain or extended.
///
/// A command that spans lines is stored by zsh with a backslash before each line break.
/// Bytes that are not UTF-8 after decoding are replaced, and a command of nothing but
/// blanks is left out.
#[must_use]
pub fn parse(bytes: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut lines = bytes.split(|&byte| byte == b'\n').peekable();
    while let Some(first) = lines.next() {
        if first.is_empty() && lines.peek().is_none() {
            break;
        }
        let (started, elapsed, text) = extended(first).unwrap_or((0, 0, first));
        let mut command = text.to_vec();
        while command.last() == Some(&b'\\') && lines.peek().is_some() {
            command.pop();
            command.push(b'\n');
            command.extend_from_slice(lines.next().unwrap_or_default());
        }
        // zsh writes a blank after a backslash that ends a command, so that it is not
        // taken for one before a line break.
        if command.ends_with(b"\\ ") {
            command.pop();
        }
        let command = String::from_utf8_lossy(&unmetafy(&command)).into_owned();
        if command.trim().is_empty() {
            continue;
        }
        entries.push(Entry {
            command,
            started,
            duration_ms: elapsed.saturating_mul(1000),
            ..Entry::default()
        });
    }
    entries
}
