//! The ranges of letters beyond ASCII in the regular expressions of `[[ =~ ]]`.

use std::collections::BTreeSet;

use ponsh_pattern::Charset;
use ponsh_sys::Case;

use crate::util::{Bytes, char_len, chars};

/// The last character of ASCII.
const LAST_ASCII: u8 = 0x7f;

/// Writes the ranges of `regex` that go beyond ASCII, such as `[ぁ-ん]`, as lists of their
/// characters in the order of Unicode, as the patterns of the shell take them.
///
/// Only the characters that `text` has are listed: the others make no difference to whether
/// `text` matches. `None` if there is no such range or one is wrong.
pub(crate) fn spell_out_ranges(regex: &[u8], text: &[u8], case: Case) -> Option<Bytes> {
    let present = characters_beyond_ascii(text, case);
    let mut out = Bytes::with_capacity(regex.len() + 16);
    let mut spelled_out = false;
    let mut rest = regex;
    while let Some(&byte) = rest.first() {
        match byte {
            b'\\' => rest = copy(&mut out, rest, 2),
            b'[' => {
                let (after, changed) = bracket(&mut out, rest, &present)?;
                rest = after;
                spelled_out |= changed;
            }
            _ => rest = copy(&mut out, rest, 1),
        }
    }
    spelled_out.then_some(out)
}

/// The characters of `text` that are not ASCII, and those that stand for them if the case
/// does not matter.
fn characters_beyond_ascii(text: &[u8], case: Case) -> BTreeSet<char> {
    let mut present = BTreeSet::new();
    for character in chars(text, Charset::Utf8).filter_map(character) {
        present.insert(character);
        if case == Case::Insensitive {
            present.extend(character.to_lowercase().chain(character.to_uppercase()));
        }
    }
    present.retain(|character| !character.is_ascii());
    present
}

/// The character that `bytes` are, unless they are not UTF-8.
fn character(bytes: &[u8]) -> Option<char> {
    std::str::from_utf8(bytes).ok()?.chars().next()
}

/// Moves up to `count` bytes from the front of `rest` to `out` and returns what is left.
fn copy<'a>(out: &mut Bytes, rest: &'a [u8], count: usize) -> &'a [u8] {
    let (front, rest) = rest.split_at(count.min(rest.len()));
    out.extend_from_slice(front);
    rest
}

/// Copies the bracket expression at the start of `rest`, with its ranges beyond ASCII
/// spelled out. Returns what follows it and whether there was such a range, or `None` if a
/// range is wrong.
fn bracket<'a>(
    out: &mut Bytes,
    rest: &'a [u8],
    present: &BTreeSet<char>,
) -> Option<(&'a [u8], bool)> {
    let negated = rest.get(1) == Some(&b'^');
    let mut rest = copy(out, rest, if negated { 2 } else { 1 });
    let mut spelled_out = false;
    let mut is_first = true;
    while let Some(&byte) = rest.first() {
        if byte == b']' && !is_first {
            return Some((copy(out, rest, 1), spelled_out));
        }
        is_first = false;
        if let Some(length) = class_len(rest) {
            rest = copy(out, rest, length);
            continue;
        }
        let (first, after) = rest.split_at(char_len(rest, Charset::Utf8));
        let last = match after {
            [b'-', after @ ..] if !after.is_empty() && after[0] != b']' => {
                &after[..char_len(after, Charset::Utf8)]
            }
            _ => {
                rest = copy(out, rest, first.len());
                continue;
            }
        };
        let length = first.len() + 1 + last.len();
        if first.is_ascii() && last.is_ascii() {
            rest = copy(out, rest, length);
            continue;
        }
        let (from, to) = (character(first)?, character(last)?);
        if from > to {
            return None;
        }
        out.extend_from_slice(first);
        if from.is_ascii() {
            out.extend_from_slice(&[b'-', LAST_ASCII]);
        }
        for member in present.range(from..=to) {
            out.extend_from_slice(member.encode_utf8(&mut [0; 4]).as_bytes());
        }
        spelled_out = true;
        rest = &rest[length..];
    }
    Some((rest, spelled_out))
}

/// The length of the class, such as `[:alpha:]`, at the start of `rest` if there is one.
fn class_len(rest: &[u8]) -> Option<usize> {
    let [b'[', kind @ (b':' | b'.' | b'='), name @ ..] = rest else {
        return None;
    };
    let end = name.windows(2).position(|pair| pair == [*kind, b']'])?;
    Some(end + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(regex: &str, text: &str, expected: Option<&str>) {
        let spelled = spell_out_ranges(regex.as_bytes(), text.as_bytes(), Case::Sensitive);
        let spelled = spelled.map(|regex| String::from_utf8(regex).expect("text stays text"));
        assert_eq!(spelled.as_deref(), expected, "{regex}");
    }

    #[test]
    fn a_range_becomes_the_characters_that_the_text_has() {
        check("^[ぁ-ん]+$", "あいxア", Some("^[ぁあい]+$"));
        check("[^ぁ-んァ-ヶー]", "アあー", Some("[^ぁあァアー]"));
        check("[]ぁ-ん-]", "あ", Some("[]ぁあ-]"));
        check("[^]-é]", "è", Some("[^]-\u{7f}è]"));
        check("[a-z[:digit:]à-ý]", "é", Some("[a-z[:digit:]àé]"));
        check("(\\[[あ-い])", "い", Some("(\\[[あい])"));
    }

    #[test]
    fn what_has_no_range_beyond_ascii_is_left_alone() {
        for regex in [
            "あ-い",
            "[あい-]",
            "[a-z]あ",
            "\\[あ-い]",
            "[[:foo:]]あ",
            "",
        ] {
            check(regex, "あ", None);
        }
    }

    #[test]
    fn a_range_that_goes_backwards_is_wrong() {
        check("[ん-ぁ]", "あ", None);
        check("[é-a]", "あ", None);
        check("[ぁ-ん][ん-ぁ]", "あ", None);
        let half = spell_out_ranges(b"[\xe3\x81-\xe3\x82]", b"\xe3\x81", Case::Sensitive);
        assert_eq!(half, None);
    }

    #[test]
    fn without_case_a_range_has_the_other_letter_too() {
        let spelled = spell_out_ranges("[á-ý]".as_bytes(), "È".as_bytes(), Case::Insensitive);
        assert_eq!(spelled, Some("[áè]".as_bytes().to_vec()));
    }
}
