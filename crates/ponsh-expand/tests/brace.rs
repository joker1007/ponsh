//! Brace expansion.

use ponsh_expand::brace::{Unit, expand};

fn braces(word: &str) -> Vec<String> {
    let units: Vec<Unit> = word.bytes().map(Unit::Byte).collect();
    match expand(&units) {
        None => vec![word.to_owned()],
        Some(words) => words
            .into_iter()
            .map(|units| {
                units
                    .into_iter()
                    .map(|unit| match unit {
                        Unit::Byte(byte) => char::from(byte),
                        Unit::Opaque(_) => '?',
                    })
                    .collect()
            })
            .collect(),
    }
}

#[test]
fn braces_expand_as_in_bash() {
    let cases: &[(&str, &[&str])] = &[
        ("abc", &["abc"]),
        ("a{b,c}d", &["abd", "acd"]),
        ("{a,b}{1,2}", &["a1", "a2", "b1", "b2"]),
        ("a{b,c{d,e}}f", &["abf", "acdf", "acef"]),
        ("{a,}", &["a", ""]),
        ("{,}", &["", ""]),
        ("{a}", &["{a}"]),
        ("{}", &["{}"]),
        ("a{b", &["a{b"]),
        ("a{b,c", &["a{b,c"]),
        ("{1..5}", &["1", "2", "3", "4", "5"]),
        ("{5..1}", &["5", "4", "3", "2", "1"]),
        ("{1..10..3}", &["1", "4", "7", "10"]),
        ("{10..1..-3}", &["10", "7", "4", "1"]),
        ("{-2..2}", &["-2", "-1", "0", "1", "2"]),
        ("{01..03}", &["01", "02", "03"]),
        ("{a..e}", &["a", "b", "c", "d", "e"]),
        ("{e..a..2}", &["e", "c", "a"]),
        ("{1..3}{a,b}", &["1a", "1b", "2a", "2b", "3a", "3b"]),
        ("{a..3}", &["{a..3}"]),
        ("{1..}", &["{1..}"]),
        ("${a,b}", &["${a,b}"]),
        ("{a,b}{", &["a{", "b{"]),
        ("x{{a,b}}y", &["x{a}y", "x{b}y"]),
    ];
    for &(word, expected) in cases {
        assert_eq!(braces(word), expected, "word {word:?}");
    }
}

#[test]
fn opaque_units_are_carried_along_and_never_split() {
    let word = [
        Unit::Byte(b'{'),
        Unit::Opaque(0),
        Unit::Byte(b','),
        Unit::Byte(b'b'),
        Unit::Byte(b'}'),
        Unit::Opaque(1),
    ];
    let expected = vec![
        vec![Unit::Opaque(0), Unit::Opaque(1)],
        vec![Unit::Byte(b'b'), Unit::Opaque(1)],
    ];
    assert_eq!(expand(&word), Some(expected));
}
