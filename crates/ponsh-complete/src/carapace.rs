//! The answers of [carapace](https://carapace.sh): what `carapace NAME export NAME ARGS`
//! prints.

use crate::json::{self, JsonError, Value};
use crate::{Candidate, End};

/// The parameters of the control sequence for a style as carapace names it, such as
/// `bold blue` or `#ff0000`.
#[must_use]
pub fn style(names: &str) -> String {
    let mut codes: Vec<String> = Vec::new();
    for name in names.split_whitespace() {
        let (base, name) = match name.strip_prefix("bg-") {
            Some(name) => (40, name),
            None => (30, name),
        };
        let (bright, name) = match name.strip_prefix("bright-") {
            Some(name) => (60, name),
            None => (0, name),
        };
        let color = match name {
            "black" => Some(0),
            "red" => Some(1),
            "green" => Some(2),
            "yellow" => Some(3),
            "blue" => Some(4),
            "magenta" => Some(5),
            "cyan" => Some(6),
            "white" => Some(7),
            "gray" | "grey" => Some(60),
            _ => None,
        };
        let code = match (color, name) {
            (Some(color), _) => (base + bright + color).to_string(),
            (None, "bold") => "1".to_owned(),
            (None, "dim") => "2".to_owned(),
            (None, "italic") => "3".to_owned(),
            (None, "underlined") => "4".to_owned(),
            (None, "blink") => "5".to_owned(),
            (None, "inverse") => "7".to_owned(),
            (None, hex) if hex.len() == 7 && hex.starts_with('#') && hex.is_ascii() => {
                let part = |from: usize| u8::from_str_radix(&hex[from..from + 2], 16);
                match (part(1), part(3), part(5)) {
                    (Ok(red), Ok(green), Ok(blue)) => {
                        format!("{};2;{red};{green};{blue}", base + 8)
                    }
                    _ => continue,
                }
            }
            (None, number)
                if number
                    .strip_prefix("color")
                    .is_some_and(|n| n.parse::<u8>().is_ok()) =>
            {
                format!("{};5;{}", base + 8, &number["color".len()..])
            }
            _ => continue,
        };
        codes.push(code);
    }
    codes.join(";")
}

/// The commands that `carapace --list` names in `listing`. Newer versions write an object
/// with a member for each command, and older ones a line for each that starts with its
/// name.
#[must_use]
pub fn commands(listing: &str) -> Vec<String> {
    if !listing.trim_start().starts_with('{') {
        let names = listing
            .lines()
            .filter_map(|line| line.split_whitespace().next());
        return names.map(str::to_owned).collect();
    }
    match json::parse(listing) {
        Ok(Value::Object(members)) => members.into_iter().map(|(name, _)| name).collect(),
        _ => Vec::new(),
    }
}

/// The candidates in the answer `answer`.
///
/// # Errors
///
/// Returns where and why the answer is not JSON.
pub fn candidates(answer: &str) -> Result<Vec<Candidate>, JsonError> {
    let answer = json::parse(answer)?;
    let text = |value: &Value, name: &str| -> String {
        value
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    // The characters after which a word goes on; a star stands for all.
    let open = text(&answer, "nospace");
    let values = answer
        .get("values")
        .and_then(Value::as_array)
        .unwrap_or_default();
    let candidates = values.iter().filter_map(|entry| {
        let value = entry.get("value")?.as_str()?.to_owned();
        let display = match text(entry, "display") {
            display if display.is_empty() => value.clone(),
            display => display,
        };
        let goes_on = open.contains('*')
            || value
                .chars()
                .next_back()
                .is_some_and(|last| open.contains(last));
        Some(Candidate {
            display,
            description: text(entry, "description"),
            tag: text(entry, "tag"),
            style: style(&text(entry, "style")),
            end: if goes_on { End::Open } else { End::Space },
            value,
        })
    });
    Ok(candidates.collect())
}
