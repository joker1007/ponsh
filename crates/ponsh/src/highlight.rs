//! The colors of a command line while it is typed: which words are commands, and whether
//! there is such a command, which are strings, variables, comments and files.

use ponsh_line::Span;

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

impl Kind {
    /// The parameters of the control sequence for the color.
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
        if start < end {
            self.spans.push(Span {
                start,
                end,
                style: kind.style().into(),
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
pub(crate) fn highlight(text: &str, lookup: &mut impl Lookup) -> Vec<Span> {
    let mut scanner = Scanner {
        text,
        bytes: text.as_bytes(),
        at: 0,
        spans: Vec::new(),
        lookup,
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
        let spans = highlight(text, &mut Fixed);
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
}
