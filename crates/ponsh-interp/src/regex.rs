//! The ranges of letters beyond ASCII in the regular expressions of `[[ =~ ]]`.

use std::collections::BTreeSet;

use ponsh_pattern::Charset;
use ponsh_sys::{Case, Encoding, Regex};

use crate::util::{Bytes, c_string, char_len, chars};

/// The last character of ASCII.
const LAST_ASCII: u8 = 0x7f;

/// Compiles `regex` to match `text`, and no other text, or returns `None` if it is not a
/// valid expression.
pub(crate) fn compile_for(
    text: &[u8],
    regex: &[u8],
    case: Case,
    encoding: Encoding,
) -> Option<Regex> {
    let compiled = Regex::new(&c_string(regex), case, encoding);
    if compiled.is_some() || encoding == Encoding::Bytes {
        return compiled;
    }
    // The C library has no order for letters beyond ASCII, so it refuses their ranges.
    let spelled_out = spell_out_ranges(regex, text, case)?;
    Regex::new(&c_string(&spelled_out), case, encoding)
}

/// Writes the ranges of `regex` that go beyond ASCII, such as `[ぁ-ん]`, as lists of their
/// characters in the order of Unicode, as the patterns of the shell take them where the case
/// matters. Where it does not, the C library puts the ends of a range within ASCII and the
/// text in the same case first, which the patterns do not: for `[_-あ]` only a pattern takes
/// `z`.
///
/// Only the characters that `text` has are listed: the others make no difference to whether
/// `text` matches. `None` if there is no such range or one is wrong.
fn spell_out_ranges(regex: &[u8], text: &[u8], case: Case) -> Option<Bytes> {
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
/// range is wrong. A range with a collating symbol (`[.x.]`) for an end is not spelled out,
/// and the C library goes on refusing it.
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
    use ponsh_pattern::{MatchOptions, Pattern};
    use proptest::prelude::*;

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
        check("[a\\]-あ][ぁ-ん]", "あ", Some("[a\\]-あ][ぁあ]"));
        check("[\\-あ]", "あ", Some("[\\-\u{7f}あ]"));
        check("(\\[[あ-い])", "い", Some("(\\[[あい])"));
    }

    #[test]
    fn what_has_no_range_beyond_ascii_is_left_alone() {
        for regex in [
            "[[.a.]-あ]",
            "[あ-[.い.]]",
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

    /// Whether `regex` matches `text`, which must not make the expression a wrong one.
    fn matches(regex: &str, text: &str) -> bool {
        compile_for(
            text.as_bytes(),
            regex.as_bytes(),
            Case::Sensitive,
            Encoding::Utf8,
        )
        .unwrap_or_else(|| panic!("{regex} is a valid expression"))
        .captures(&c_string(text.as_bytes()))
        .is_some()
    }

    /// Any character, but often one of a few that lie close together.
    fn any_character() -> impl Strategy<Value = char> {
        prop_oneof![
            proptest::char::range('a', 'f'),
            proptest::char::range('à', 'å'),
            proptest::char::range('あ', 'お'),
            proptest::char::range('\u{10000}', '\u{10004}'),
            any::<char>().prop_filter("a letter or beyond ASCII", |character| {
                character.is_ascii_alphanumeric() || !character.is_ascii()
            }),
        ]
    }

    proptest! {
        #[test]
        fn ranges_are_those_of_the_patterns(
            ends in prop::collection::vec((any_character(), any_character()), 1..4),
            text in any_character(),
        ) {
            // A system without a locale for UTF-8 has no characters to compare.
            if !matches("^.$", "あ") {
                return Ok(());
            }
            let mut members = String::new();
            for &(a, b) in &ends {
                members.extend([a.min(b), '-', a.max(b)]);
            }
            let text = text.to_string();
            for negation in ["", "^"] {
                let set = format!("[{negation}{members}]");
                let pattern = Pattern::new(set.as_bytes(), MatchOptions::default());
                prop_assert_eq!(
                    matches(&format!("^{set}$"), &text),
                    pattern.matches(text.as_bytes()),
                    "{} and {}", set, text
                );
            }
        }
    }
}
