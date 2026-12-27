//! The format strings of starship, as far as it takes to tell their parts from each other.

/// The parts that `format` is made of at its outermost level: a variable, a text group
/// with its style, a conditional group, or a run of text. Whole, if the brackets of the
/// string do not match.
pub(crate) fn parts(format: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut at = 0;
    while at < format.len() {
        let rest = &format[at..];
        let length = match rest.as_bytes()[0] {
            b'$' => variable_length(rest),
            b'[' => closed(rest, b'[', b']')
                .and_then(|text| Some(text + closed(rest.get(text..)?, b'(', b')')?)),
            b'(' => closed(rest, b'(', b')'),
            _ => Some(text_length(rest)),
        };
        let Some(length) = length else {
            return vec![format];
        };
        parts.push(&rest[..length]);
        at += length;
    }
    parts
}

/// The name of the variable that `part` is, if it is one and nothing else.
pub(crate) fn variable(part: &str) -> Option<&str> {
    let name = part.strip_prefix('$')?;
    let name = name
        .strip_prefix('{')
        .map_or(Some(name), |name| name.strip_suffix('}'))?;
    let named =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '.');
    (!name.is_empty() && name.chars().all(named)).then_some(name)
}

/// Whether `part` has a variable in it.
pub(crate) fn has_variable(part: &str) -> bool {
    let mut escaped = false;
    for byte in part.bytes() {
        match byte {
            b'$' if !escaped => return true,
            b'\\' if !escaped => escaped = true,
            _ => escaped = false,
        }
    }
    false
}

/// The length of the variable that `text` starts with. A `$` that names nothing is text.
fn variable_length(text: &str) -> Option<usize> {
    if text[1..].starts_with('{') {
        return text.find('}').map(|end| end + 1);
    }
    let named = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let name = text[1..].find(|character| !named(character));
    Some(1 + name.unwrap_or(text.len() - 1))
}

/// The length of the run of text that `text` starts with.
fn text_length(text: &str) -> usize {
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'$' | b'[' | b'(' if !escaped => return at,
            b'\\' if !escaped => escaped = true,
            _ => escaped = false,
        }
    }
    text.len()
}

/// The length of what `text` starts with, from `open` to the `close` that belongs to it.
fn closed(text: &str, open: u8, close: u8) -> Option<usize> {
    if text.as_bytes().first() != Some(&open) {
        return None;
    }
    let mut depth = 0_usize;
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' => escaped = true,
            b'[' | b'(' => depth += 1,
            b']' | b')' => {
                depth -= 1;
                if depth == 0 {
                    return (byte == close).then_some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_taken_apart() {
        let format = "[┌>](bold green) $os${custom.tool}(on [$a$b](red) )\\$x \\[y\\]\n$character";
        assert_eq!(
            parts(format),
            [
                "[┌>](bold green)",
                " ",
                "$os",
                "${custom.tool}",
                "(on [$a$b](red) )",
                "\\$x \\[y\\]\n",
                "$character",
            ]
        );
        assert_eq!(parts(""), Vec::<&str>::new());
        assert_eq!(parts("$all"), ["$all"]);
        assert_eq!(
            parts("[a [b](red) c](green)$d"),
            ["[a [b](red) c](green)", "$d"]
        );
    }

    #[test]
    fn a_format_with_brackets_that_do_not_match_stays_whole() {
        for format in ["[a(b]c) $d", "$a (b", "[text] $a", "$a [b](c"] {
            assert_eq!(parts(format), [format]);
        }
    }

    #[test]
    fn variables_are_told_from_what_has_them() {
        assert_eq!(variable("$git_branch"), Some("git_branch"));
        assert_eq!(variable("${env_var.HOME}"), Some("env_var.HOME"));
        assert_eq!(variable("$a "), None);
        assert_eq!(variable("[$a](red)"), None);
        assert!(has_variable("(on $a )"));
        assert!(!has_variable("[┌>](bold green)"));
        assert!(!has_variable("\\$5"));
    }
}
