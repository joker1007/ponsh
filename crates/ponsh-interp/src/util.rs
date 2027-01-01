//! Small helpers for byte strings.

use std::borrow::Cow;
use std::ffi::CString;

use ponsh_pattern::Charset;

/// The text of a shell value: any bytes except NUL, usually UTF-8.
pub(crate) type Bytes = Vec<u8>;

/// Reads a decimal integer with an optional sign, ignoring blanks around it.
pub(crate) fn parse_int(text: &[u8]) -> Option<i64> {
    std::str::from_utf8(text).ok()?.trim().parse().ok()
}

/// The length in bytes of a character that starts with `first`, if what follows is right.
pub(crate) fn char_width(first: u8, charset: Charset) -> usize {
    match first {
        _ if charset == Charset::Bytes => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    }
}

/// The length in bytes of the character at the start of `bytes`, which must not be empty.
///
/// A byte that does not start a valid UTF-8 sequence is a character of its own.
pub(crate) fn char_len(bytes: &[u8], charset: Charset) -> usize {
    let width = char_width(bytes[0], charset);
    if width == 1 {
        return 1;
    }
    let valid = bytes
        .get(..width)
        .is_some_and(|sequence| std::str::from_utf8(sequence).is_ok());
    if valid { width } else { 1 }
}

/// The characters of `bytes`, each as the bytes that encode it.
pub(crate) fn chars(mut bytes: &[u8], charset: Charset) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let (character, rest) = bytes.split_at(char_len(bytes, charset));
        bytes = rest;
        Some(character)
    })
}

/// How many characters `bytes` are.
pub(crate) fn char_count(bytes: &[u8], charset: Charset) -> usize {
    match charset {
        Charset::Utf8 => chars(bytes, charset).count(),
        Charset::Bytes => bytes.len(),
    }
}

/// Returns whether `text` is a valid variable name.
pub(crate) fn is_name(text: &[u8]) -> bool {
    let mut bytes = text.iter();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

/// `bytes` as text for a message.
pub(crate) fn lossy(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

/// `bytes` as a C string, cut at the first NUL if there is one.
pub(crate) fn c_string(bytes: &[u8]) -> CString {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    CString::new(&bytes[..end]).expect("the text was cut at its first NUL")
}

/// `bytes` as a file name for the standard library.
pub(crate) fn os_str(bytes: &[u8]) -> &std::ffi::OsStr {
    std::os::unix::ffi::OsStrExt::from_bytes(bytes)
}

/// The message of a system error, without the error number Rust appends.
pub(crate) fn describe(error: &std::io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(end) => text[..end].to_owned(),
        None => text,
    }
}

/// Appends the decimal digits of `number` to `text`.
pub(crate) fn push_int(text: &mut Bytes, number: i64) {
    use std::io::Write as _;
    write!(text, "{number}").expect("writing to a vector does not fail");
}

/// The decimal digits of `number`.
pub(crate) fn int_bytes(number: i64) -> Bytes {
    let mut text = Bytes::new();
    push_int(&mut text, number);
    text
}

/// A hash map for the shell's own tables: variables, functions and caches.
///
/// Their keys are short names that the script itself wrote, so the flood resistance of the
/// standard hasher buys nothing here and costs a tenth of a tight loop's time.
pub(crate) type FastMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<FnvHasher>>;

/// The 64-bit FNV-1a hash.
pub(crate) struct FnvHasher(u64);

impl Default for FnvHasher {
    fn default() -> Self {
        FnvHasher(0xcbf2_9ce4_8422_2325)
    }
}

impl std::hash::Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}
