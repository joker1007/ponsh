//! Feeds arbitrary text to the parser and checks what must hold for any input.

#![no_main]

use libfuzzer_sys::fuzz_target;
use ponsh_syntax::{ParseOptions, Script, dump, parse_line, parse_with, print};

/// Parses `source` line by line, as a shell reads a script, and returns the trees of the lines.
fn lines(source: &str, options: ParseOptions) -> Option<String> {
    let mut trees = String::new();
    let mut position = 0;
    loop {
        let (script, next) = parse_line(source, position, options).ok()?;
        if script.items.is_empty() {
            assert_eq!(next, source.len(), "an empty line before the end of {source:?}");
            return Some(trees);
        }
        assert!(next > position, "no progress at {position} in {source:?}");
        trees.push_str(&dump(&script, source));
        position = next;
    }
}

fn check(source: &str, options: ParseOptions) {
    let whole: Option<Script> = parse_with(source, options).ok();
    let by_line = lines(source, options);
    let Some(script) = whole else {
        assert!(by_line.is_none(), "only the line by line parse accepts {source:?}");
        return;
    };

    let tree = dump(&script, source);
    assert_eq!(by_line.as_deref(), Some(tree.as_str()), "lines of {source:?}");

    let printed = print(&script, source);
    let reparsed = match parse_with(&printed, options) {
        Ok(reparsed) => reparsed,
        Err(error) => panic!("printed form {printed:?} of {source:?} does not parse: {error}"),
    };
    assert_eq!(tree, dump(&reparsed, &printed), "printed form {printed:?} of {source:?}");
    assert_eq!(print(&reparsed, &printed), printed, "printing {source:?} twice");
}

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let mut options = ParseOptions::default();
    check(source, options);
    options.extglob = true;
    check(source, options);
});
