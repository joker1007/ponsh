//! The colors of a command line while it is typed: which words are commands, and whether
//! there is such a command, which are strings, variables, comments and files.
//!
//! The variable `PONSH_COLORS` changes the colors. It is written like `LS_COLORS`:
//! `command=1;32:unknown=31:suggestion=2`, each name with the parameters of the control
//! sequence for its style, and with nothing for no style at all. The names are those of
//! [`NAMES`], for the command line, and `suggestion`, `mark`, `selected`, `description`,
//! `group` and `status` for what the editor draws around it. An entry whose style has
//! anything but digits and semicolons is passed over.

use ponsh_line::{Span, Styles};

/// What a stretch of a command line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A command that exists.
    Command,
    /// A word where a command is expected that names none.
    Unknown,
    /// A word of the language.
    Keyword,
    /// Quoted text.
    Quoted,
    /// A parameter.
    Variable,
    Comment,
    /// A word that names a file.
    File,
}

/// How many kinds there are.
const KINDS: usize = 7;

/// The longest style that is followed: more than any style that means something needs.
const MAX_STYLE: usize = 64;

/// The kinds, with the names they have in `PONSH_COLORS`.
const NAMES: [(&str, Kind); KINDS] = [
    ("command", Kind::Command),
    ("unknown", Kind::Unknown),
    ("keyword", Kind::Keyword),
    ("quoted", Kind::Quoted),
    ("variable", Kind::Variable),
    ("comment", Kind::Comment),
    ("file", Kind::File),
];

/// The styles a command line and what is around it are drawn in.
#[derive(Debug, Clone)]
pub(crate) struct Colors {
    /// The value of the variable that these were read from.
    source: Option<Vec<u8>>,
    /// The style of each kind, in the order of [`NAMES`].
    kinds: [String; KINDS],
    editor: Styles,
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            source: None,
            kinds: NAMES.map(|(_, kind)| kind.style().to_owned()),
            editor: Styles::default(),
        }
    }
}

impl Colors {
    /// Makes these the colors that `value`, the value of `PONSH_COLORS`, asks for. A value
    /// that was followed before is not read again.
    pub(crate) fn follow(&mut self, value: Option<&[u8]>) {
        if self.source.as_deref() == value {
            return;
        }
        *self = Colors {
            source: value.map(<[u8]>::to_vec),
            ..Colors::default()
        };
        let text = String::from_utf8_lossy(value.unwrap_or_default());
        for (name, style) in text.split(':').filter_map(|entry| entry.split_once('=')) {
            // Only digits and semicolons go to the terminal.
            let plain = |byte: u8| byte.is_ascii_digit() || byte == b';';
            if style.len() > MAX_STYLE || !style.bytes().all(plain) {
                continue;
            }
            let menu = &mut self.editor.menu;
            let place = match name {
                "suggestion" => &mut self.editor.suggestion,
                "mark" => &mut self.editor.mark,
                "selected" => &mut menu.selected,
                "description" => &mut menu.description,
                "group" => &mut menu.group,
                "status" => &mut menu.status,
                _ => match NAMES.iter().position(|(known, _)| *known == name) {
                    Some(at) => &mut self.kinds[at],
                    None => continue,
                },
            };
            style.clone_into(place);
        }
    }

    /// The styles of what the editor draws itself.
    pub(crate) fn editor(&self) -> &Styles {
        &self.editor
    }

    fn style(&self, kind: Kind) -> &str {
        &self.kinds[kind as usize]
    }
}

impl Kind {
    /// The parameters of the control sequence for the color, unless another is asked for.
    fn style(self) -> &'static str {
        match self {
            Kind::Command => "32",
            Kind::Unknown => "31",
            Kind::Keyword => "35",
            Kind::Quoted => "33",
            Kind::Variable => "36",
            Kind::Comment => "90",
            Kind::File => "4",
        }
    }
}

/// What the scanner asks about the words it finds.
pub(crate) trait Lookup {
    /// Whether `word` names a command.
    fn is_command(&mut self, word: &str) -> bool;
    /// Whether `word` names a file.
    fn is_file(&mut self, word: &str) -> bool;
}

const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function", "select", "time", "{", "}", "!", "[[", "]]", "coproc",
];

/// The keywords after which a command follows.
const BEFORE_COMMAND: &[&str] = &[
    "if", "then", "else", "elif", "while", "until", "do", "time", "{", "!",
];

struct Scanner<'a, L> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    spans: Vec<Span>,
    lookup: &'a mut L,
    colors: &'a Colors,
}

/// Whether `word` starts with an assignment to a variable.
fn is_assignment(word: &str) -> bool {
    let name_end = word.find(['=', '+', '[']).unwrap_or(0);
    let name = &word[..name_end];
    let named = !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    named
        && word[name_end..]
            .trim_start_matches(|skipped| skipped != '=')
            .starts_with('=')
}

impl<L: Lookup> Scanner<'_, L> {
    fn push(&mut self, start: usize, end: usize, kind: Kind) {
        let style = self.colors.style(kind);
        if start < end && !style.is_empty() {
            self.spans.push(Span {
                start,
                end,
                style: style.to_owned().into(),
            });
        }
    }

    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at + ahead).copied()
    }

    /// Scans a parameter, which starts at the dollar sign the scanner is at. Returns
    /// whether it was one.
    fn variable(&mut self) -> bool {
        let start = self.at;
        match self.peek(1) {
            Some(b'{') => {
                let end = self.text[start..]
                    .find('}')
                    .map_or(self.text.len(), |end| start + end + 1);
                self.at = end;
            }
            Some(b'(') => {
                // The commands inside are scanned as commands.
                self.at += 2;
                self.commands(Some(b')'));
                return true;
            }
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' => {
                self.at += 1;
                while self
                    .peek(0)
                    .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                {
                    self.at += 1;
                }
            }
            Some(byte) if byte.is_ascii_digit() || b"?!#$*@-".contains(&byte) => self.at += 2,
            _ => {
                self.at += 1;
                return false;
            }
        }
        self.push(start, self.at, Kind::Variable);
        true
    }

    /// Scans a word. Returns whether it has parts with colors of their own.
    fn word(&mut self) -> bool {
        let mut parts = false;
        while let Some(byte) = self.peek(0) {
            match byte {
                b' ' | b'\t' | b'\n' | b';' | b'|' | b'&' | b'(' | b')' | b'<' | b'>' => break,
                b'\\' => self.at = (self.at + 2).min(self.bytes.len()),
                b'\'' | b'`' => {
                    let start = self.at;
                    let rest = &self.bytes[start + 1..];
                    let end = rest.iter().position(|&close| close == byte);
                    self.at = end.map_or(self.bytes.len(), |end| start + end + 2);
                    self.push(start, self.at, Kind::Quoted);
                    parts = true;
                }
                b'"' => {
                    let mut start = self.at;
                    self.at += 1;
                    loop {
                        match self.peek(0) {
                            None => break,
                            Some(b'"') => {
                                self.at += 1;
                                break;
                            }
                            Some(b'\\') => self.at = (self.at + 2).min(self.bytes.len()),
                            Some(b'$') => {
                                let dollar = self.at;
                                self.push(start, dollar, Kind::Quoted);
                                if !self.variable() {
                                    self.push(dollar, self.at, Kind::Quoted);
                                }
                                start = self.at;
                            }
                            Some(_) => self.at += 1,
                        }
                    }
                    self.push(start, self.at, Kind::Quoted);
                    parts = true;
                }
                b'$' => parts |= self.variable(),
                _ => self.at += 1,
            }
        }
        // A cut inside a character cannot happen: every byte the scanner stops at is ASCII.
        while !self.text.is_char_boundary(self.at) {
            self.at += 1;
        }
        parts
    }

    /// Scans commands up to the end of the text, or to the byte `close` that ends a
    /// command substitution.
    fn commands(&mut self, close: Option<u8>) {
        let mut command = true;
        let mut redirected = false;
        while let Some(byte) = self.peek(0) {
            match byte {
                b' ' | b'\t' => self.at += 1,
                b')' if close == Some(b')') => {
                    self.at += 1;
                    return;
                }
                b'\n' | b';' | b'|' | b'&' | b'(' | b')' => {
                    self.at += 1;
                    command = true;
                    if byte == b'&' && self.peek(0) == Some(b'>') {
                        command = false;
                    }
                }
                b'<' | b'>' => {
                    while self.peek(0).is_some_and(|byte| b"<>&|".contains(&byte)) {
                        self.at += 1;
                    }
                    redirected = true;
                }
                b'#' => {
                    let start = self.at;
                    let end = self.text[start..]
                        .find('\n')
                        .map_or(self.text.len(), |end| start + end);
                    self.at = end;
                    self.push(start, end, Kind::Comment);
                }
                _ => {
                    let start = self.at;
                    let parts = self.word();
                    if self.at == start {
                        // Nothing a word starts with: it is stepped over.
                        self.at += 1;
                        continue;
                    }
                    let word = &self.text[start..self.at];
                    if std::mem::take(&mut redirected) {
                        continue;
                    }
                    if !command {
                        if !parts && self.lookup.is_file(word) {
                            self.push(start, self.at, Kind::File);
                        }
                        continue;
                    }
                    if is_assignment(word) {
                        continue;
                    }
                    if KEYWORDS.contains(&word) {
                        self.push(start, self.at, Kind::Keyword);
                        command = BEFORE_COMMAND.contains(&word);
                        continue;
                    }
                    command = false;
                    if !parts {
                        let found = self.lookup.is_command(word);
                        let kind = if found { Kind::Command } else { Kind::Unknown };
                        self.push(start, self.at, kind);
                    }
                }
            }
        }
    }
}

/// The colors of the command line `text`.
pub(crate) fn highlight(text: &str, lookup: &mut impl Lookup, colors: &Colors) -> Vec<Span> {
    let mut scanner = Scanner {
        text,
        bytes: text.as_bytes(),
        at: 0,
        spans: Vec::new(),
        lookup,
        colors,
    };
    scanner.commands(None);
    scanner.spans
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Lookup for Fixed {
        fn is_command(&mut self, word: &str) -> bool {
            matches!(word, "echo" | "grep" | "ls")
        }

        fn is_file(&mut self, word: &str) -> bool {
            word == "notes.txt"
        }
    }

    /// The colored stretches of `text`, as the text of each and its style.
    fn colored(text: &str) -> Vec<(&str, &'static str)> {
        let spans = highlight(text, &mut Fixed, &Colors::default());
        let mut end = 0;
        let mut colored = Vec::new();
        for span in &spans {
            assert!(span.start >= end, "{spans:?} overlap in {text:?}");
            end = span.end;
            let style = Kind::style;
            let kind = [
                Kind::Command,
                Kind::Unknown,
                Kind::Keyword,
                Kind::Quoted,
                Kind::Variable,
                Kind::Comment,
                Kind::File,
            ]
            .into_iter()
            .find(|kind| style(*kind) == span.style)
            .expect("a style of the scanner");
            colored.push((&text[span.start..span.end], style(kind)));
        }
        colored
    }

    #[test]
    fn commands_are_told_from_words_that_name_none() {
        assert_eq!(colored("echo hi"), [("echo", "32")]);
        assert_eq!(colored("ehco hi"), [("ehco", "31")]);
        assert_eq!(
            colored("ls | grep x && nope; echo"),
            [("ls", "32"), ("grep", "32"), ("nope", "31"), ("echo", "32")]
        );
        assert_eq!(colored("A=1 B+=2 echo"), [("echo", "32")]);
    }

    #[test]
    fn keywords_strings_variables_and_comments_have_colors() {
        assert_eq!(
            colored("if ls; then echo 'a b' \"c $d e\" $f; fi # done"),
            [
                ("if", "35"),
                ("ls", "32"),
                ("then", "35"),
                ("echo", "32"),
                ("'a b'", "33"),
                ("\"c ", "33"),
                ("$d", "36"),
                (" e\"", "33"),
                ("$f", "36"),
                ("fi", "35"),
                ("# done", "90"),
            ]
        );
        assert_eq!(
            colored("for x in a b; do echo; done"),
            [("for", "35"), ("do", "35"), ("echo", "32"), ("done", "35")]
        );
    }

    #[test]
    fn substitutions_redirections_and_files() {
        assert_eq!(
            colored("echo $(ls nope) > out notes.txt"),
            [("echo", "32"), ("ls", "32"), ("notes.txt", "4")]
        );
        assert_eq!(
            colored("echo \"$(grep)\""),
            [("echo", "32"), ("\"", "33"), ("grep", "32"), ("\"", "33")]
        );
    }

    #[test]
    fn text_that_is_not_finished_is_scanned_to_its_end() {
        for text in [
            "echo 'open",
            "echo \"open $",
            "echo $(",
            "echo \\",
            "\u{3042} '\u{3044}",
            "$",
            "a=$((1",
        ] {
            colored(text);
        }
    }

    /// The styles of the stretches of `text` with the colors that `value` asks for.
    fn styles(text: &str, value: &str) -> Vec<String> {
        let mut colors = Colors::default();
        colors.follow(Some(value.as_bytes()));
        let spans = highlight(text, &mut Fixed, &colors);
        spans
            .into_iter()
            .map(|span| span.style.into_owned())
            .collect()
    }

    #[test]
    fn the_colors_are_those_the_variable_asks_for() {
        let text = "echo $HOME 'a' notes.txt nosuch # x";
        assert_eq!(styles(text, ""), ["32", "36", "33", "4", "90"]);
        let asked = "command=1;34:variable=38;5;208:file=4;36:comment=2";
        assert_eq!(styles(text, asked), ["1;34", "38;5;208", "33", "4;36", "2"]);
        // A kind with no style is not drawn in any, and what is no style is not followed.
        assert_eq!(
            styles(text, "quoted=:command=x[31:nosuch=1"),
            ["32", "36", "4", "90"]
        );
        assert_eq!(styles("nosuch", "unknown=1;31"), ["1;31"]);
    }

    #[test]
    fn the_kinds_are_named_in_their_order() {
        for (at, (_, kind)) in NAMES.into_iter().enumerate() {
            assert_eq!(kind as usize, at);
        }
    }

    #[test]
    fn the_editor_is_told_its_colors() {
        let mut colors = Colors::default();
        colors.follow(Some(
            b"suggestion=2:selected=1;7:description=:group=1:status=36",
        ));
        let editor = colors.editor();
        assert_eq!(editor.suggestion, "2");
        assert_eq!(editor.menu.selected, "1;7");
        assert_eq!(editor.menu.description, "");
        assert_eq!(editor.menu.group, "1");
        assert_eq!(editor.menu.status, "36");
        // Without the variable the colors are the usual ones again, as they are with a
        // value that says nothing, or nothing that can be read.
        for value in [None, Some(&b""[..]), Some(&b"suggestion=\xff1"[..])] {
            colors.follow(Some(b"suggestion=2"));
            colors.follow(value);
            assert_eq!(colors.editor(), &Styles::default());
        }
        let long = format!("suggestion={}", "1;".repeat(40));
        colors.follow(Some(long.as_bytes()));
        assert_eq!(colors.editor(), &Styles::default());
    }
}
