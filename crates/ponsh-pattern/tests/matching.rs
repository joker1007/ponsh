//! Pattern matching, by example and against the C library.

use std::ffi::CString;

use ponsh_pattern::{Charset, MatchOptions, Pattern, escape};
use proptest::prelude::*;

fn extended() -> MatchOptions {
    let mut options = MatchOptions::default();
    options.extended = true;
    options
}

fn matches(pattern: &str, text: &str) -> bool {
    Pattern::new(pattern.as_bytes(), extended()).matches(text.as_bytes())
}

#[test]
fn patterns_match_the_expected_texts() {
    let cases: &[(&str, &str, bool)] = &[
        ("", "", true),
        ("", "a", false),
        ("abc", "abc", true),
        ("abc", "abd", false),
        ("a?c", "abc", true),
        ("a?c", "ac", false),
        ("?", "日", true),
        ("??", "日", false),
        ("*", "", true),
        ("*", "anything", true),
        ("a*", "abc", true),
        ("*c", "abc", true),
        ("a*c", "abbbc", true),
        ("a*c", "abbbd", false),
        ("*.md", "README.md", true),
        (
            "*a*a*a*b",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            false,
        ),
        ("[abc]", "b", true),
        ("[abc]", "d", false),
        ("[a-c]x", "bx", true),
        ("[!a-c]", "d", true),
        ("[^a-c]", "b", false),
        ("[]]", "]", true),
        ("[!]]", "a", true),
        ("[a-]", "-", true),
        ("[[:digit:]]*", "42", true),
        ("[[:alpha:][:digit:]]", "_", false),
        ("[abc", "[abc", true),
        ("a\\*b", "a*b", true),
        ("a\\*b", "axb", false),
        ("\\[a]", "[a]", true),
        ("@(foo|bar)", "foo", true),
        ("@(foo|bar)", "baz", false),
        ("?(a)b", "b", true),
        ("?(a)b", "ab", true),
        ("?(a)b", "aab", false),
        ("*(ab)", "", true),
        ("*(ab)", "ababab", true),
        ("*(ab)", "aba", false),
        ("+(ab)", "", false),
        ("+(ab|c)d", "abcabd", true),
        ("!(foo)", "bar", true),
        ("!(foo)", "foo", false),
        ("!(*.txt)", "a.md", true),
        ("!(*.txt)", "a.txt", false),
        ("a@(b|c", "a@(b|c", true),
        ("*.@(c|h)", "main.c", true),
    ];
    for &(pattern, text, expected) in cases {
        assert_eq!(
            matches(pattern, text),
            expected,
            "pattern {pattern:?}, text {text:?}"
        );
    }
}

#[test]
fn case_can_be_ignored() {
    let mut options = MatchOptions::default();
    options.ignore_case = true;
    let pattern = Pattern::new(b"a[b-d]E*", options);
    assert!(pattern.matches(b"ACe"));
    assert!(pattern.matches(b"abEXY"));
    assert!(!pattern.matches(b"aze"));
}

#[test]
fn characters_can_be_bytes() {
    let of_bytes = |ignore_case: bool| {
        let mut options = extended();
        options.charset = Charset::Bytes;
        options.ignore_case = ignore_case;
        options
    };
    let cases: &[(&str, &[u8], bool)] = &[
        ("?", "日".as_bytes(), false),
        ("???", "日".as_bytes(), true),
        ("日", "日".as_bytes(), true),
        ("[日]", "日".as_bytes(), false),
        ("[日][日][日]", "日".as_bytes(), true),
        ("[[:alpha:]]*", "é".as_bytes(), false),
        ("[![:alpha:]]*", "é".as_bytes(), true),
        ("@(??|???)", "日".as_bytes(), true),
        ("[a-é]", b"\xc3", true),
        ("É", "é".as_bytes(), false),
        ("É", "É".as_bytes(), true),
        ("A", b"a", true),
    ];
    for &(pattern, text, expected) in cases {
        let pattern = Pattern::new(pattern.as_bytes(), of_bytes(true));
        assert_eq!(pattern.matches(text), expected, "{pattern:?}, {text:?}");
    }
    // A byte is found within a character of UTF-8.
    let middle = Pattern::new(b"*\x97", of_bytes(false));
    assert_eq!(middle.shortest_prefix("日本".as_bytes()), Some(2));
    let middle = Pattern::new(b"*\x97", extended());
    assert_eq!(middle.shortest_prefix("日本".as_bytes()), None);
}

#[test]
fn prefixes_and_suffixes_are_found_by_length() {
    let pattern = Pattern::new(b"*/", MatchOptions::default());
    let text = b"/usr/local/bin";
    assert_eq!(pattern.shortest_prefix(text), Some(1));
    assert_eq!(pattern.longest_prefix(text), Some(11));
    let pattern = Pattern::new(b"/*", MatchOptions::default());
    assert_eq!(pattern.shortest_suffix(text), Some(10));
    assert_eq!(pattern.longest_suffix(text), Some(0));
    assert_eq!(
        Pattern::new(b"x", MatchOptions::default()).shortest_prefix(text),
        None
    );
}

#[test]
fn find_returns_the_leftmost_longest_match() {
    let pattern = Pattern::new(b"a*b", MatchOptions::default());
    assert_eq!(pattern.find(b"xxabxabx"), Some((2, 7)));
    assert_eq!(pattern.find(b"xyz"), None);
}

/// Patterns the C library and this crate are both asked about.
///
/// Bracket expressions with ranges are left out: their meaning depends on the C library's
/// locale. So are negated groups next to other parts: for `*!(a)` the C library, bash and
/// the plain reading of the pattern give three different answers on the empty string and on
/// `a`. This crate follows the plain reading.
fn pattern_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        4 => "[abc]".prop_map(String::from),
        2 => Just("*".to_owned()),
        2 => Just("?".to_owned()),
        1 => Just("[ab]".to_owned()),
        1 => Just("[!a]".to_owned()),
        1 => Just("\\*".to_owned()),
        1 => Just("@(a|bc)".to_owned()),
        1 => Just("*(ab)".to_owned()),
        1 => Just("+(a|b)".to_owned()),
        1 => Just("?(c)".to_owned()),
    ];
    prop::collection::vec(piece, 0..6).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn matching_agrees_with_the_c_library(pattern in pattern_text(), text in "[abc]{0,8}") {
        let expected = ponsh_sys::fnmatch(
            &CString::new(pattern.as_str()).expect("no NUL in the pattern"),
            &CString::new(text.as_str()).expect("no NUL in the text"),
            true,
        );
        prop_assert_eq!(matches(&pattern, &text), expected, "pattern {:?}, text {:?}", pattern, text);
    }

    #[test]
    fn escaped_text_matches_only_itself(text in "\\PC{0,12}", other in "\\PC{0,12}") {
        let mut pattern = Vec::new();
        escape(text.as_bytes(), &mut pattern);
        let pattern = Pattern::new(&pattern, extended());
        prop_assert!(pattern.matches(text.as_bytes()));
        prop_assert_eq!(pattern.matches(other.as_bytes()), text == other);
    }

    #[test]
    fn escaped_text_between_brackets_stands_for_its_characters(
        text in "[-!^a-e:.\\\\\\[\\]]{1,5}",
        other in "[-!^a-e:.\\\\\\[\\]]",
    ) {
        let mut pattern = b"[".to_vec();
        escape(text.as_bytes(), &mut pattern);
        pattern.push(b']');
        let pattern = Pattern::new(&pattern, extended());
        prop_assert_eq!(pattern.matches(other.as_bytes()), text.contains(&other));
    }

    #[test]
    fn any_bytes_are_a_pattern_and_a_text(pattern in prop::collection::vec(any::<u8>(), 0..24), text in prop::collection::vec(any::<u8>(), 0..24)) {
        let _ = Pattern::new(&pattern, extended()).matches(&text);
    }
}

proptest! {
    /// A `*` beside literal text takes a shortcut; a group around the text does not, and
    /// means the same.
    #[test]
    fn prefixes_and_suffixes_of_simple_patterns_agree_with_the_general_matcher(
        literal in "[ab/.日]{0,3}",
        text in "[ab/.日]{0,8}",
        charset in prop::sample::select(vec![Charset::Utf8, Charset::Bytes]),
    ) {
        let mut options = extended();
        options.charset = charset;
        let pairs = [
            (format!("*{literal}"), format!("*@({literal})")),
            (format!("{literal}*"), format!("@({literal})*")),
            (literal.clone(), format!("@({literal})")),
        ];
        for (simple, grouped) in pairs {
            let simple = Pattern::new(simple.as_bytes(), options);
            let grouped = Pattern::new(grouped.as_bytes(), options);
            let text = text.as_bytes();
            prop_assert_eq!(simple.shortest_prefix(text), grouped.shortest_prefix(text));
            prop_assert_eq!(simple.longest_prefix(text), grouped.longest_prefix(text));
            prop_assert_eq!(simple.shortest_suffix(text), grouped.shortest_suffix(text));
            prop_assert_eq!(simple.longest_suffix(text), grouped.longest_suffix(text));
            prop_assert_eq!(simple.find(text), grouped.find(text));
        }
    }
}

/// What the pattern is asked about a text.
type Answers = (
    Option<usize>,
    Option<usize>,
    Option<usize>,
    Option<usize>,
    Option<(usize, usize)>,
);

fn answers(pattern: &str, text: &[u8]) -> Answers {
    let pattern = Pattern::new(pattern.as_bytes(), extended());
    (
        pattern.shortest_prefix(text),
        pattern.longest_prefix(text),
        pattern.shortest_suffix(text),
        pattern.longest_suffix(text),
        pattern.find(text),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    /// A pattern without groups has its prefixes found in one reading of the text; with a
    /// group that matches nothing put before it, every division of the text is tried. Both
    /// mean the same.
    #[test]
    fn prefixes_found_in_one_reading_agree_with_the_general_matcher(
        pattern in pattern_text(),
        text in "[abc日]{0,10}",
        bad in prop::collection::vec(prop::sample::select(vec![0xff_u8, 0xe3, 0x81]), 0..3),
        at in any::<prop::sample::Index>(),
        ignore_case in any::<bool>(),
        charset in prop::sample::select(vec![Charset::Utf8, Charset::Bytes]),
    ) {
        let text = if ignore_case { text.to_uppercase() } else { text };
        // Bytes that are no characters, somewhere in the text.
        let mut text = text.into_bytes();
        let at = at.index(text.len() + 1);
        text.splice(at..at, bad);
        let mut options = extended();
        options.ignore_case = ignore_case;
        options.charset = charset;
        let ask = |pattern: &str| {
            let pattern = Pattern::new(pattern.as_bytes(), options);
            let text = text.as_slice();
            (pattern.shortest_prefix(text), pattern.longest_prefix(text), pattern.find(text))
        };
        prop_assert_eq!(ask(&pattern), ask(&format!("?(){pattern}")), "pattern {:?}", pattern);
    }
}

#[test]
fn a_long_pattern_is_matched_like_a_short_one() {
    // More places than the set of one reading holds.
    let long = format!("{}*{}", "a".repeat(100), "[b]".repeat(100));
    let text = format!("{}xx{}", "a".repeat(100), "b".repeat(100));
    let all = Some(text.len());
    assert_eq!(answers(&long, text.as_bytes()).1, all);
    assert_eq!(answers(&long, &text.as_bytes()[1..]).1, None);
    // As many places as the set holds, and one more.
    for marks in [126, 127] {
        let pattern = format!("{}*", "?".repeat(marks));
        let text = "a".repeat(200);
        assert_eq!(
            answers(&pattern, text.as_bytes()).4,
            Some((0, 200)),
            "{marks}"
        );
        assert_eq!(
            answers(&pattern, &text.as_bytes()[..marks]).4,
            Some((0, marks))
        );
        assert_eq!(answers(&pattern, &text.as_bytes()[..marks - 1]).4, None);
    }
    // Text that reaches the star and has nothing for what follows it is given up at once.
    let run = "a".repeat(200_000);
    for pattern in ["a*b", "[ab]*c", "?*x", "a?*b*c"] {
        let pattern = Pattern::new(pattern.as_bytes(), extended());
        assert_eq!(pattern.find(run.as_bytes()), None, "{pattern:?}");
    }
    assert_eq!(answers("b*c", b"abxbyc").4, Some((1, 6)));
    assert_eq!(answers("b?*c", b"abcbbxc").4, Some((1, 7)));
    // A byte that is no character is not found inside one.
    assert_eq!(answers("\u{e9}", "\u{e9}".as_bytes()).4, Some((0, 2)));
    let pattern = Pattern::new(b"\xc3", extended());
    assert_eq!(pattern.find("\u{e9}".as_bytes()), None);
    assert_eq!(pattern.find(b"a\xc3"), Some((1, 2)));
    // A run of stars, and a pattern that is only stars.
    assert_eq!(
        answers("a***b", b"axxbxb"),
        (Some(4), Some(6), Some(0), Some(0), Some((0, 6)))
    );
    assert_eq!(answers("**", b"ab").4, Some((0, 2)));
    assert_eq!(
        answers("", b"ab"),
        (Some(0), Some(0), Some(2), Some(2), Some((0, 0)))
    );
    assert_eq!(answers("b?", b"abab").4, Some((1, 3)));
    assert_eq!(answers("b?", b"aab").4, None);
}
