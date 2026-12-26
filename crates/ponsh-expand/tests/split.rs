//! Field splitting.

use ponsh_expand::split::Ifs;
use proptest::prelude::*;

fn fields(ifs: &str, text: &str) -> Vec<String> {
    Ifs::new(ifs.as_bytes())
        .fields(text.as_bytes())
        .into_iter()
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect()
}

#[test]
fn text_splits_as_posix_specifies() {
    let cases: &[(&str, &str, &[&str])] = &[
        (" \t\n", "", &[]),
        (" \t\n", "   ", &[]),
        (" \t\n", "a", &["a"]),
        (" \t\n", "  a  b\tc\n", &["a", "b", "c"]),
        (":", "a:b", &["a", "b"]),
        (":", "a::b", &["a", "", "b"]),
        (":", ":a", &["", "a"]),
        (":", "a:", &["a"]),
        (":", ":", &[""]),
        (":", "::", &["", ""]),
        (" :", "a : b", &["a", "b"]),
        (" :", " a :: b ", &["a", "", "b"]),
        (" :", "a :", &["a"]),
        ("", "a b", &["a b"]),
    ];
    for &(ifs, text, expected) in cases {
        assert_eq!(fields(ifs, text), expected, "IFS {ifs:?}, text {text:?}");
    }
}

proptest! {
    #[test]
    fn fields_never_contain_a_separator(text in "[a-c :\t]{0,30}") {
        for field in fields(" :\t", &text) {
            prop_assert!(!field.contains([' ', ':', '\t']), "field {:?}", field);
        }
    }

    #[test]
    fn joining_fields_with_a_separator_and_splitting_again_changes_nothing(
        words in prop::collection::vec("[a-c]{1,4}", 0..6),
    ) {
        prop_assert_eq!(fields(" ", &words.join(" ")), words.clone());
        prop_assert_eq!(fields(":", &words.join(":")), words);
    }
}
