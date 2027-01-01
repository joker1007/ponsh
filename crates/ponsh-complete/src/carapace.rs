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

/// The commands that `carapace --list` names in `listing`, each with the arguments that
/// carapace is asked about it with, before `export`. Newer versions write an object with a
/// member for each command, and older ones a line for each that starts with its name.
///
/// Asked about a command by its name alone, carapace reads every spec of the user to look
/// for it, which takes longer than all else it does once there are many. So it is told
/// where the words are, if the listing says so.
#[must_use]
pub fn commands(listing: &str) -> Vec<(String, Vec<String>)> {
    let by_name = |name: &str| (name.to_owned(), vec![name.to_owned()]);
    if !listing.trim_start().starts_with('{') {
        let names = listing
            .lines()
            .filter_map(|line| line.split_whitespace().next());
        return names.map(by_name).collect();
    }
    let Ok(Value::Object(members)) = json::parse(listing) else {
        return Vec::new();
    };
    let commands = members.into_iter().map(|(name, entries)| {
        // The first is the one that carapace chooses for the name.
        let entry = entries.as_array().and_then(<[Value]>::first);
        let asked_with = entry.and_then(|entry| placed(&name, entry));
        let asked_with = asked_with.unwrap_or_else(|| vec![name.clone()]);
        (name, asked_with)
    });
    commands.collect()
}

/// The arguments that ask about the command `name` by the place that `entry` of the
/// listing gives for its words, unless only its name will do.
fn placed(name: &str, entry: &Value) -> Option<Vec<String>> {
    let text = |member: &str| entry.get(member).and_then(Value::as_str);
    if let Some(spec) = text("spec") {
        // An overlay is not looked at when a spec is run.
        return text("overlay")
            .is_none()
            .then(|| ["--run", spec, "_carapace"].map(str::to_owned).to_vec());
    }
    let group = text("group")?;
    Some(vec![match text("variant") {
        Some(variant) => format!("{name}/{variant}@{group}"),
        None => format!("{name}@{group}"),
    }])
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
