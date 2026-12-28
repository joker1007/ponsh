//! Checks that what is shown of a function can be read again, and is shown the same then.

use ponsh_bashfmt::function_as_bash;
use ponsh_syntax::ast::{CommandKind, FunctionDef};
use ponsh_syntax::{Script, parse};
use proptest::prelude::*;

#[path = "../../ponsh-syntax/tests/common/mod.rs"]
mod common;
use common::{fragment_soup, script};

/// Takes `source` for the body of a function, if it can be one, and checks that the
/// function as bash would show it parses, and is shown the same again.
fn check_bash_form(source: &str) -> Result<(), TestCaseError> {
    fn function(script: &Script) -> Option<&FunctionDef> {
        let [item] = script.items.as_slice() else {
            return None;
        };
        let pipeline = &item.list.first;
        if item.background || !item.list.rest.is_empty() || !pipeline.rest.is_empty() {
            return None;
        }
        match &pipeline.first.kind {
            CommandKind::Function(function) => Some(function),
            _ => None,
        }
    }
    let wrapped = format!("f() {{\n{source}\n}}");
    let Ok(script) = parse(&wrapped) else {
        return Ok(());
    };
    let Some(defined) = function(&script) else {
        return Ok(());
    };
    let shown = function_as_bash(b"f", &defined.body, &script.heredocs, wrapped.as_bytes());
    let text = String::from_utf8_lossy(&shown);
    let again = match parse(&shown) {
        Ok(again) => again,
        Err(error) => {
            return Err(TestCaseError::fail(format!(
                "{text:?}, shown for {wrapped:?}, does not parse: {error}"
            )));
        }
    };
    let Some(defined) = function(&again) else {
        return Err(TestCaseError::fail(format!(
            "{text:?}, shown for {wrapped:?}, is no function"
        )));
    };
    let reshown = function_as_bash(b"f", &defined.body, &again.heredocs, &shown);
    prop_assert_eq!(
        String::from_utf8_lossy(&reshown),
        text,
        "shown for {:?}",
        wrapped
    );
    Ok(())
}

#[test]
fn a_word_that_ends_like_the_end_of_a_command_is_shown_with_what_ends_it() {
    let sources = [
        "if echo \\&; then :; fi",
        "while echo > a\\&; do echo b\\&; done",
        "if echo a\\\n; then :; fi",
        "{ echo \\&; }; ( echo \\& )",
        "for i in 1; do echo \\&; done",
    ];
    for source in sources {
        check_bash_form(source).unwrap_or_else(|error| panic!("{source:?}: {error}"));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn what_bash_would_show_of_a_function_defines_it_again(source in script()) {
        check_bash_form(&source)?;
    }

    #[test]
    fn what_bash_would_show_of_fragment_soup_is_read_again(source in fragment_soup()) {
        check_bash_form(&source)?;
    }
}
