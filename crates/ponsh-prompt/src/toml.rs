//! As much of TOML as it takes to find settings in the configuration of starship: the
//! strings, numbers and flags that keys are set to, and where in the text they are set.

use std::ops::Range;

/// What a key is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Text(String),
    Integer(i64),
    Flag(bool),
    /// A value of a kind that nothing here asks for.
    Other,
}

/// A key and what it is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The key with the tables it is in before it, as in `time.time_format`.
    pub(crate) path: String,
    /// Where the key and its value are in the text.
    pub(crate) span: Range<usize>,
    pub(crate) value: Value,
}

/// The keys that `text` sets, in the order it sets them. `None` if the text is not
/// understood, which is the case for what is not TOML and may be for TOML that is unusual.
fn entries(text: &str) -> Option<Vec<Entry>> {
    // Some editors start a file with a mark of its byte order.
    let at = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut reader = Reader { text, at };
    let mut entries = Vec::new();
    let mut table = String::new();
    loop {
        reader.skip_blank_lines();
        let Some(next) = reader.peek() else {
            return Some(entries);
        };
        if next == '[' {
            table = reader.header()?;
        } else {
            let start = reader.at;
            let key = reader.key()?;
            let value = reader.value()?;
            let path = if table.is_empty() {
                key
            } else {
                format!("{table}.{key}")
            };
            entries.push(Entry {
                path,
                span: start..reader.at,
                value,
            });
        }
        reader.end_of_line()?;
    }
}

/// What a configuration sets.
#[derive(Debug, Default)]
pub(crate) struct Settings {
    entries: Vec<Entry>,
}

impl Settings {
    /// Reads the settings in `text`. `None` if the text is not understood.
    pub(crate) fn read(text: &str) -> Option<Settings> {
        entries(text).map(|entries| Settings { entries })
    }

    /// The keys with what they are set to, in the order of the text.
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// What `path` is set to, where it is set last.
    fn value(&self, path: &str) -> Option<&Value> {
        let entry = self.entries.iter().rev().find(|entry| entry.path == path);
        entry.map(|entry| &entry.value)
    }

    /// Whether `path` itself is set, as a table written in one line is.
    pub(crate) fn is_set(&self, path: &str) -> bool {
        self.value(path).is_some()
    }

    /// Whether `path` or a key below it is set.
    pub(crate) fn has(&self, path: &str) -> bool {
        self.entries.iter().any(|entry| {
            let below = entry.path.strip_prefix(path);
            below.is_some_and(|below| below.is_empty() || below.starts_with('.'))
        })
    }

    /// The text that `path` is set to, or `default` if it is not set. `None` if it is set
    /// to something else than a text.
    pub(crate) fn text<'s>(&'s self, path: &str, default: &'s str) -> Option<&'s str> {
        match self.value(path) {
            Some(Value::Text(text)) => Some(text),
            Some(_) => None,
            None => Some(default),
        }
    }

    /// The number that `path` is set to, as [`Settings::text`] gives the text.
    pub(crate) fn integer(&self, path: &str, default: i64) -> Option<i64> {
        match self.value(path) {
            Some(Value::Integer(number)) => Some(*number),
            Some(_) => None,
            None => Some(default),
        }
    }

    /// Whether `path` is set to true, as [`Settings::text`] gives the text.
    pub(crate) fn flag(&self, path: &str, default: bool) -> Option<bool> {
        match self.value(path) {
            Some(Value::Flag(flag)) => Some(*flag),
            Some(_) => None,
            None => Some(default),
        }
    }
}

struct Reader<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Reader<'t> {
    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn eat(&mut self, expected: &str) -> bool {
        let found = self.rest().starts_with(expected);
        if found {
            self.at += expected.len();
        }
        found
    }

    fn skip_spaces(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start_matches([' ', '\t']).len();
    }

    fn skip_comment(&mut self) {
        if self.peek() == Some('#') {
            self.at += self.rest().find('\n').unwrap_or(self.rest().len());
        }
    }

    /// Skips blanks, comments and line breaks.
    fn skip_blank_lines(&mut self) {
        loop {
            let before = self.at;
            let rest = self.rest();
            self.at += rest.len() - rest.trim_start().len();
            self.skip_comment();
            if self.at == before {
                return;
            }
        }
    }

    /// Checks that nothing but a comment is left on the line.
    fn end_of_line(&mut self) -> Option<()> {
        self.skip_spaces();
        self.skip_comment();
        matches!(self.peek(), None | Some('\n' | '\r')).then_some(())
    }

    /// Reads `[table]` or `[[table]]`, and returns the name with its quotes taken off.
    fn header(&mut self) -> Option<String> {
        let double = self.eat("[[");
        if !double {
            self.eat("[");
        }
        let name = self.dotted(']')?;
        self.eat(if double { "]]" } else { "]" }).then_some(name)
    }

    /// Reads a key and the `=` after it.
    fn key(&mut self) -> Option<String> {
        let key = self.dotted('=')?;
        self.eat("=").then_some(key)
    }

    /// Reads the parts of a name up to `end`, and joins them with dots.
    fn dotted(&mut self, end: char) -> Option<String> {
        let mut parts = Vec::new();
        loop {
            self.skip_spaces();
            let part = match self.peek()? {
                '"' | '\'' => self.string()?,
                _ => {
                    let rest = self.rest();
                    let bare = |character: char| {
                        character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
                    };
                    let length = rest
                        .find(|character| !bare(character))
                        .unwrap_or(rest.len());
                    if length == 0 {
                        return None;
                    }
                    self.at += length;
                    rest[..length].to_owned()
                }
            };
            parts.push(part);
            self.skip_spaces();
            if self.peek()? == end {
                return Some(parts.join("."));
            }
            if !self.eat(".") {
                return None;
            }
        }
    }

    fn value(&mut self) -> Option<Value> {
        self.skip_spaces();
        match self.peek()? {
            '"' | '\'' => self.string().map(Value::Text),
            '[' | '{' => {
                self.nested()?;
                Some(Value::Other)
            }
            _ => {
                let rest = self.rest();
                let length = rest.find(['#', '\n', '\r']).unwrap_or(rest.len());
                let word = rest[..length].trim_end();
                self.at += word.len();
                Some(match word {
                    "" => return None,
                    "true" => Value::Flag(true),
                    "false" => Value::Flag(false),
                    _ if word.contains([' ', '\t', '"', '\'']) => return None,
                    _ => word
                        .replace('_', "")
                        .parse()
                        .map_or(Value::Other, Value::Integer),
                })
            }
        }
    }

    /// Skips an array or an inline table, with what is nested in it.
    fn nested(&mut self) -> Option<()> {
        let mut depth = 0_usize;
        loop {
            let next = self.peek()?;
            match next {
                '"' | '\'' => {
                    self.string()?;
                    continue;
                }
                '#' => {
                    self.skip_comment();
                    continue;
                }
                '[' | '{' => depth += 1,
                ']' | '}' => depth = depth.checked_sub(1)?,
                _ => {}
            }
            self.at += next.len_utf8();
            if depth == 0 {
                return Some(());
            }
        }
    }

    /// Reads a string of any of the four kinds.
    fn string(&mut self) -> Option<String> {
        let quote = self.peek()?;
        let triple = if quote == '"' { "\"\"\"" } else { "'''" };
        let long = self.eat(triple);
        if long {
            // A line break right after the quotes is not part of the string.
            let _ = self.eat("\r\n") || self.eat("\n");
        } else {
            self.at += 1;
        }
        let mut value = String::new();
        loop {
            let next = self.peek()?;
            if long && self.rest().starts_with(triple) {
                // Up to two quotes before the closing ones belong to the string.
                let quotes = self.rest().chars().take_while(|&c| c == quote).count();
                let inside = quotes.min(5) - 3;
                value.extend(std::iter::repeat_n(quote, inside));
                self.at += inside + 3;
                return Some(value);
            }
            self.at += next.len_utf8();
            match next {
                _ if next == quote && !long => return Some(value),
                '\n' if !long => return None,
                '\\' if quote == '"' => self.escape(long, &mut value)?,
                _ => value.push(next),
            }
        }
    }

    /// Reads what follows a backslash in a string between double quotes.
    fn escape(&mut self, long: bool, value: &mut String) -> Option<()> {
        let kind = self.peek()?;
        self.at += kind.len_utf8();
        let plain = match kind {
            'b' => Some('\u{8}'),
            't' => Some('\t'),
            'n' => Some('\n'),
            'f' => Some('\u{c}'),
            'r' => Some('\r'),
            'e' => Some('\u{1b}'),
            '"' | '\\' => Some(kind),
            _ => None,
        };
        if let Some(plain) = plain {
            value.push(plain);
            return Some(());
        }
        let digits = match kind {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            // A backslash at the end of a line takes the line break and the blanks of the
            // next lines with it.
            ' ' | '\t' | '\r' | '\n' if long => {
                let rest = self.rest();
                let blank = rest.len() - rest.trim_start().len();
                if kind != '\n' && !rest[..blank].contains('\n') {
                    return None;
                }
                self.at += blank;
                return Some(());
            }
            _ => return None,
        };
        let code = self.rest().get(..digits)?;
        let character = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
        self.at += digits;
        value.push(character);
        Some(())
    }
}

/// `text` as a string between double quotes.
pub(crate) fn quoted(text: &str) -> String {
    use std::fmt::Write as _;

    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            _ if character.is_control() => {
                let _ = write!(quoted, "\\u{:04x}", u32::from(character));
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(entries: &[Entry], path: &str) -> Option<String> {
        entries.iter().find_map(|entry| match &entry.value {
            Value::Text(text) if entry.path == path => Some(text.clone()),
            _ => None,
        })
    }

    #[test]
    fn keys_are_found_with_their_tables() {
        let source = r#""$schema" = 'https://example/schema.json'
# a comment
add_newline = false # after a value
format = "a\tb \"c\" \u00e9"

[time]
disabled = false
time_format = '%H:%M'
[cmd_duration]
min_time = 2_500
[os.symbols]
Gentoo = "G "
[custom."my tool"]
when = [ 'a]', "b" ] # list
map = { a = 1, b = [2] }
ratio = 1.5
"#;
        let entries = entries(source).expect("this is TOML");
        assert_eq!(text(&entries, "format").as_deref(), Some("a\tb \"c\" é"));
        assert_eq!(text(&entries, "time.time_format").as_deref(), Some("%H:%M"));
        assert_eq!(text(&entries, "os.symbols.Gentoo").as_deref(), Some("G "));
        let value = |path: &str| {
            let entry = entries.iter().find(|entry| entry.path == path);
            entry.map(|entry| entry.value.clone())
        };
        assert_eq!(value("add_newline"), Some(Value::Flag(false)));
        assert_eq!(value("time.disabled"), Some(Value::Flag(false)));
        assert_eq!(value("cmd_duration.min_time"), Some(Value::Integer(2500)));
        assert_eq!(value("custom.my tool.when"), Some(Value::Other));
        assert_eq!(value("custom.my tool.ratio"), Some(Value::Other));
        let format = entries.iter().find(|entry| entry.path == "format");
        let span = format.expect("format is set").span.clone();
        assert!(source[span.clone()].starts_with("format = \"a"));
        assert!(source[span].ends_with("e9\""));
    }

    #[test]
    fn strings_over_several_lines_are_read() {
        let source = "format = \"\"\"\n[a](bold) \\\n  $b\\\n$c\nd\"\"\"\"\nright_format = '''\n$e\\\n'''\nlast = 1\n";
        let entries = entries(source).expect("this is TOML");
        assert_eq!(
            text(&entries, "format").as_deref(),
            Some("[a](bold) $b$c\nd\"")
        );
        assert_eq!(text(&entries, "right_format").as_deref(), Some("$e\\\n"));
        assert_eq!(entries.len(), 3);
    }

    #[test]
    fn a_mark_of_the_byte_order_is_passed_over() {
        let source = "\u{feff}format = 'a'\nlast = 1\n";
        let entries = entries(source).expect("this is TOML");
        assert_eq!(text(&entries, "format").as_deref(), Some("a"));
        assert_eq!(&source[entries[0].span.clone()], "format = 'a'");
    }

    #[test]
    fn what_is_not_understood_is_said_to_be() {
        for source in [
            "format = \"open\n",
            "= 1\n",
            "[table\nkey = 1\n",
            "key = 1 2 \"x\"\n",
            "key\n",
            "key = [1\n",
        ] {
            assert_eq!(entries(source), None, "{source:?}");
        }
    }

    #[test]
    fn a_quoted_string_is_read_back_as_it_was() {
        for original in ["plain", "a \"b\" \\$ c", "line\nbreak\u{1f}and\ttab", "é日"] {
            let source = format!("key = {}\n", quoted(original));
            let entries = entries(&source).expect("this is TOML");
            assert_eq!(text(&entries, "key").as_deref(), Some(original));
        }
    }
}
