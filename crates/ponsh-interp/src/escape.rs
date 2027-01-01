//! Backslash escapes and quoting for output.

use ponsh_pattern::Charset;

use crate::util::Bytes;

/// Which dialect of backslash escapes to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// `$'...'`: `\'` and `\"` are quotes, and octal is `\nnn`.
    AnsiC,
    /// `echo -e` and `printf %b`: octal is `\0nnn` and `\c` ends the output.
    Echo,
    /// A `printf` format: octal is `\nnn`, and `\c` is not special.
    Format,
}

/// Appends the character with the number `code`. Where characters are bytes, one that is not
/// ASCII stays an escape, as in bash.
fn push_char(out: &mut Bytes, code: u32, charset: Charset) {
    if charset == Charset::Bytes && code > 0x7f {
        let escape = if code <= 0xffff {
            format!("\\u{code:04X}")
        } else {
            format!("\\U{code:08X}")
        };
        out.extend_from_slice(escape.as_bytes());
        return;
    }
    match char::from_u32(code) {
        Some(character) => out.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes()),
        None => out.push(b'?'),
    }
}

/// Reads up to `max` digits of `radix` from the front of `text`.
fn digits(text: &[u8], radix: u32, max: usize) -> (u32, usize) {
    let mut value = 0_u32;
    let mut used = 0;
    while used < max {
        let Some(digit) = text
            .get(used)
            .and_then(|&byte| char::from(byte).to_digit(radix))
        else {
            break;
        };
        value = value.wrapping_mul(radix).wrapping_add(digit);
        used += 1;
    }
    (value, used)
}

/// Replaces the backslash escapes in `text`. Returns the result and whether `\c` cut it
/// short.
pub(crate) fn unescape(text: &[u8], dialect: Dialect, charset: Charset) -> (Bytes, bool) {
    let mut out = Bytes::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let byte = text[index];
        index += 1;
        if byte != b'\\' || index == text.len() {
            out.push(byte);
            continue;
        }
        let escape = text[index];
        index += 1;
        let rest = &text[index..];
        match escape {
            b'a' => out.push(0x07),
            b'b' => out.push(0x08),
            b'e' | b'E' => out.push(0x1b),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            b'\\' => out.push(b'\\'),
            b'\'' | b'"' | b'?' if dialect == Dialect::AnsiC => out.push(escape),
            b'"' if dialect == Dialect::Format => out.push(escape),
            b'c' if dialect == Dialect::Echo => return (out, true),
            b'c' if dialect == Dialect::AnsiC && !rest.is_empty() => {
                out.push(rest[0] & 0x1f);
                index += 1;
            }
            b'0' if dialect == Dialect::Echo => {
                let (value, used) = digits(rest, 8, 3);
                out.push(value.to_le_bytes()[0]);
                index += used;
            }
            b'0'..=b'7' if dialect != Dialect::Echo => {
                let (value, used) = digits(&text[index - 1..], 8, 3);
                out.push(value.to_le_bytes()[0]);
                index += used - 1;
            }
            b'x' => {
                let (value, used) = digits(rest, 16, 2);
                if used == 0 {
                    out.extend_from_slice(b"\\x");
                } else {
                    out.push(value.to_le_bytes()[0]);
                    index += used;
                }
            }
            b'u' | b'U' => {
                let (value, used) = digits(rest, 16, if escape == b'u' { 4 } else { 8 });
                if used == 0 {
                    out.extend_from_slice(&[b'\\', escape]);
                } else {
                    push_char(&mut out, value, charset);
                    index += used;
                }
            }
            other => out.extend_from_slice(&[b'\\', other]),
        }
    }
    (out, false)
}

/// Whether `byte` stands for itself in an argument or a value, outside of quotes.
fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'_' | b'/' | b'.' | b'-' | b'+' | b':' | b'@' | b'%' | b'='
        )
        || byte >= 0x80
}

/// Quotes `text` with single quotes so that the shell reads it back as the same text.
pub(crate) fn quote_single(text: &[u8]) -> Bytes {
    if text.iter().any(|&byte| byte < 0x20 || byte == 0x7f) {
        return quote_ansi_c(text);
    }
    quote_literal(text)
}

/// Quotes `text` with single quotes, in which control characters stand as they are.
/// A single quote alone gets a backslash, as in bash.
pub(crate) fn quote_literal(text: &[u8]) -> Bytes {
    if text == b"'" {
        return b"\\'".to_vec();
    }
    let mut out = Bytes::with_capacity(text.len() + 2);
    out.push(b'\'');
    for &byte in text {
        if byte == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(byte);
        }
    }
    out.push(b'\'');
    out
}

/// Whether `character` is a control character, or ends a line as one does.
fn is_hidden(character: char) -> bool {
    character.is_control() || matches!(character, '\u{2028}' | '\u{2029}')
}

/// Quotes `text`, a value, as [`quote_single`] does, and where characters are bytes as `$'...'`
/// if it is not ASCII.
pub(crate) fn quote_value(text: &[u8], charset: Charset) -> Bytes {
    if charset == Charset::Bytes && !text.is_ascii() {
        quote_bytes(text, charset)
    } else {
        quote_single(text)
    }
}

/// Quotes `text` the way `set -x` does: only if the shell would read it as something else, or
/// if it has characters that cannot be shown.
pub(crate) fn quote_traced(text: &[u8], charset: Charset) -> Bytes {
    if has_unprintable(text, charset) {
        return quote_bytes(text, charset);
    }
    let mut previous = None;
    let plain = text.iter().all(|&byte| {
        let previous = previous.replace(byte);
        match byte {
            // Here it can stand for a home directory.
            b'~' => !matches!(previous, None | Some(b':' | b'=')),
            // Here it starts a comment.
            b'#' => previous.is_some(),
            _ => byte == b',' || is_plain(byte),
        }
    });
    if plain && !text.is_empty() {
        text.to_vec()
    } else {
        quote_literal(text)
    }
}

/// Whether `text` has a control character or a byte that is not part of a character, or, where
/// characters are bytes, one that is not ASCII.
pub(crate) fn has_unprintable(text: &[u8], charset: Charset) -> bool {
    match charset {
        Charset::Utf8 => std::str::from_utf8(text).map_or(true, |text| text.contains(is_hidden)),
        Charset::Bytes => !text.iter().all(|byte| matches!(byte, 0x20..=0x7e)),
    }
}

/// Quotes `text` as `$'...'`, also what is in it that cannot be shown.
pub(crate) fn quote_bytes(text: &[u8], charset: Charset) -> Bytes {
    let mut out = b"$'".to_vec();
    match charset {
        Charset::Utf8 => {
            for chunk in text.utf8_chunks() {
                for character in chunk.valid().chars() {
                    let mut buffer = [0; 4];
                    let encoded = character.encode_utf8(&mut buffer).as_bytes();
                    if !character.is_ascii() && is_hidden(character) {
                        push_octal(&mut out, encoded);
                    } else {
                        push_ansi_c(&mut out, encoded);
                    }
                }
                push_octal(&mut out, chunk.invalid());
            }
        }
        Charset::Bytes => {
            for part in text.chunk_by(|left, right| left.is_ascii() == right.is_ascii()) {
                if part.is_ascii() {
                    push_ansi_c(&mut out, part);
                } else {
                    push_octal(&mut out, part);
                }
            }
        }
    }
    out.push(b'\'');
    out
}

fn push_octal(out: &mut Bytes, bytes: &[u8]) {
    for byte in bytes {
        out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
    }
}

fn quote_ansi_c(text: &[u8]) -> Bytes {
    let mut out = b"$'".to_vec();
    push_ansi_c(&mut out, text);
    out.push(b'\'');
    out
}

/// Writes `text` as it stands inside `$'...'`.
fn push_ansi_c(out: &mut Bytes, text: &[u8]) {
    for &byte in text {
        match byte {
            0x07 => out.extend_from_slice(b"\\a"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0b => out.extend_from_slice(b"\\v"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0x1b => out.extend_from_slice(b"\\E"),
            b'\'' | b'\\' => out.extend_from_slice(&[b'\\', byte]),
            byte if byte < 0x20 || byte == 0x7f => {
                push_octal(out, &[byte]);
            }
            byte => out.push(byte),
        }
    }
}

/// Quotes `text` the way `printf %q` does: a backslash before each special character. It reads
/// back as the same text also after `name=`, within a path list, and as an item of `{a,b}`.
/// Where characters are bytes, text that is not ASCII is written as `$'...'`.
pub(crate) fn quote_backslash(text: &[u8], charset: Charset) -> Bytes {
    if text.is_empty() {
        return b"''".to_vec();
    }
    if charset == Charset::Bytes && !text.is_ascii() {
        return quote_bytes(text, charset);
    }
    if text.iter().any(|&byte| byte < 0x20 || byte == 0x7f) {
        return quote_ansi_c(text);
    }
    let mut out = Bytes::with_capacity(text.len() + 4);
    let mut previous = None;
    for &byte in text {
        let plain = match byte {
            // Here it can stand for a home directory.
            b'~' => !matches!(previous, None | Some(b':' | b'=')),
            // Here it starts a comment.
            b'#' => previous.is_some(),
            _ => is_plain(byte),
        };
        if !plain {
            out.push(b'\\');
        }
        out.push(byte);
        previous = Some(byte);
    }
    out
}
