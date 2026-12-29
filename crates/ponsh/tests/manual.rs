//! The manual in `docs/man/` names every builtin and option, none that are not there, and
//! the widgets that keys are bound to. What it says of them is not checked.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The page `name` of the manual, as it is written.
fn page(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/man")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The lines of `page` under the heading `title`, up to the next heading of its level.
#[track_caller]
fn section<'page>(page: &'page str, title: &str) -> impl Iterator<Item = &'page str> {
    let heading = format!("# {title}");
    let mut lines = page.lines();
    assert!(
        lines.any(|line| line == heading),
        "there is no section {title}"
    );
    lines.take_while(|line| !line.starts_with("# "))
}

/// The names that the lines which start with `mark` are about: the pieces of code at their
/// start, with commas between them.
fn names<'page>(lines: impl Iterator<Item = &'page str>, mark: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    // The names of an entry can go on in the next line.
    let mut goes_on = false;
    for line in lines {
        let mut rest = match line.strip_prefix(mark) {
            Some(rest) => rest,
            None if goes_on => line.trim_start(),
            None => continue,
        };
        goes_on = false;
        while let Some((name, after)) = rest.strip_prefix('`').and_then(|code| code.split_once('`'))
        {
            found.insert(name.to_owned());
            goes_on = after == ",";
            rest = after.strip_prefix(", ").unwrap_or("");
        }
    }
    found
}

/// The words that `script` writes.
fn words(script: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("ponsh starts");
    assert!(output.status.success(), "{script:?} failed");
    let text = String::from_utf8(output.stdout).expect("the output is text");
    text.split_whitespace().map(str::to_owned).collect()
}

#[track_caller]
fn assert_same(documented: &BTreeSet<String>, there: &BTreeSet<String>) {
    let missing: Vec<_> = there.difference(documented).collect();
    let unknown: Vec<_> = documented.difference(there).collect();
    assert!(
        missing.is_empty() && unknown.is_empty(),
        "not in the manual: {missing:?}, not in the shell: {unknown:?}"
    );
}

#[test]
fn every_builtin_is_in_the_manual() {
    let page = page("ponshbuiltins.md");
    let mut documented = names(section(&page, "BUILTINS OF PONSH"), "## ");
    documented.extend(names(section(&page, "BUILTINS OF BASH"), "## "));
    assert_same(&documented, &words("compgen -b"));
}

#[test]
fn every_option_is_in_the_manual() {
    let page = page("ponshoptions.md");
    let documented = |title| names(section(&page, title), "- ");
    assert_same(&documented("OPTIONS OF SETOPT"), &words("setopt; unsetopt"));
    assert_same(&documented("OPTIONS OF SET"), &words("compgen -A setopt"));
    assert_same(&documented("OPTIONS OF SHOPT"), &words("compgen -A shopt"));
}

#[test]
fn every_widget_that_a_key_is_bound_to_is_in_the_manual() {
    let page = page("ponshline.md");
    let documented = names(section(&page, "WIDGETS"), "- ");
    let bound = words("bindkey | sed 's/.* //'");
    let missing: Vec<_> = bound.difference(&documented).collect();
    assert!(!bound.is_empty());
    assert!(missing.is_empty(), "not in the manual: {missing:?}");
}
