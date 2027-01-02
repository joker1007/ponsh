//! Checks that the parser takes sources that are not text.

use ponsh_syntax::ast::CommandKind;
use ponsh_syntax::{
    ParseOptions, PromptValue, fill_prompt, parse, parse_prompt, print_command, print_function,
};
use proptest::prelude::*;

#[test]
fn bytes_that_are_not_text_are_parts_of_words() {
    let source: &[u8] = b"echo a\xffb \xe9 # \xfe\ncat <<E\xfd\nin \xfc\nE\xfd\n";
    let script = parse(source).expect("the source parses");
    assert_eq!(script.items.len(), 2, "{script:?}");
    let [document] = script.heredocs.as_slice() else {
        panic!("one here-document, not {:?}", script.heredocs);
    };
    assert_eq!(document.body.span.bytes(source), b"in \xfc\n");
}

#[test]
fn a_function_is_printed_with_the_bytes_it_was_written_with() {
    let source: &[u8] = b"f\xe9() { echo \xff; cat <<E\nin \xfc\nE\n}";
    let script = parse(source).expect("the source parses");
    let CommandKind::Function(function) = &script.items[0].list.first.first.kind else {
        panic!("a function, not {:?}", script.items[0]);
    };
    let name = function.name.bytes(source);
    assert_eq!(name, b"f\xe9");
    let printed = print_function(name, &function.body, &script.heredocs, source);
    assert!(printed.starts_with(b"f\xe9 () \n"), "{printed:?}");
    let again = parse(&printed).expect("what was printed parses");
    let CommandKind::Function(reparsed) = &again.items[0].list.first.first.kind else {
        panic!("a function, not {:?}", again.items[0]);
    };
    assert_eq!(
        print_function(name, &reparsed.body, &again.heredocs, &printed),
        printed,
        "printing is not idempotent"
    );
}

/// The name of something that may hold what means something to a shell.
fn value() -> impl Strategy<Value = Vec<u8>> {
    let byte = prop_oneof![
        prop::sample::select(b"ab ~$()`'\"\\;&|<>#*{}[]!=\t".to_vec()),
        any::<u8>()
    ];
    prop::collection::vec(byte, 0..8)
}

/// Pieces of syntax and bytes that are no text, to string together.
fn piece() -> impl Strategy<Value = Vec<u8>> {
    let syntax = prop::sample::select(vec![
        "echo ", "$(", ")", "`", "\"", "'", "${x", "}", "{ ", "; ", "\n", "<<E\n", "E\n", "(", "|",
        "&&", "if ", "then ", "fi", "case ", " in ", "esac", "$((", "))", "[[ ", " ]]", "=", "#",
        "\\", "<(", "x() ", "for ", "do ", "done", ">", "*",
    ])
    .prop_map(|text| text.as_bytes().to_vec());
    let raw = prop::collection::vec(0x80..=0xff_u8, 1..3);
    prop_oneof![3 => syntax, 1 => raw]
}

proptest! {
    /// Whatever the bytes are, the parser answers, and what it parsed can be printed.
    #[test]
    fn any_bytes_are_parsed_or_refused(pieces in prop::collection::vec(piece(), 0..24)) {
        let source = pieces.concat();
        if let Ok(script) = parse(&source) {
            for item in &script.items {
                let command = &item.list.first.first;
                let printed = print_command(command, &script.heredocs, &source);
                prop_assert!(parse(&printed).is_ok(), "printed form {:?} of {:?}", printed, source);
            }
        }
    }

    /// The text of a prompt is read to its end or refused.
    #[test]
    fn any_bytes_are_read_as_a_prompt_or_refused(pieces in prop::collection::vec(piece(), 0..24)) {
        let source = pieces.concat();
        if let Ok((text, _)) = parse_prompt(&source, ParseOptions::default()) {
            prop_assert_eq!(text.span.bytes(&source), &source);
        }
    }

    /// A prompt that can be read can still be read with any values in it.
    #[test]
    fn any_values_fit_into_a_prompt(
        pieces in prop::collection::vec((piece(), prop::option::of(value())), 0..12),
    ) {
        let (mut source, mut values) = (Vec::new(), Vec::new());
        for (piece, value) in pieces {
            source.extend(piece);
            values.extend(value.map(|text| PromptValue { at: source.len(), text }));
        }
        if let Ok(filled) = fill_prompt(&source, &values, ParseOptions::default()) {
            let read = parse_prompt(&filled, ParseOptions::default());
            prop_assert!(read.is_ok(), "{read:?}: {:?}", String::from_utf8_lossy(&filled));
        }
    }
}
