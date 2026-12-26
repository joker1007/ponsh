//! Spec test files: shell scripts paired with their expected output and exit status.
//!
//! A file is a sequence of cases. Each case starts with a `#### name` line, followed by
//! the script and then by `## key: value` directives:
//!
//! ```text
//! ## dialect: bash
//!
//! #### echo joins its arguments
//! echo a b
//! ## stdout: a b
//!
//! #### a block holds several lines
//! printf '%s\n' a b; exit 3
//! ## STDOUT:
//! a
//! b
//! ## END
//! ## status: 3
//! ```
//!
//! `## stdout: text` expects `text` and a newline, and an empty `## stdout:` expects no
//! output. Values are trimmed, so output with leading or trailing spaces needs a block. Without
//! a stdout directive the output is not checked. The status defaults to 0.
//!
//! The format has no escapes: a script cannot contain a line that starts with `## ` or `####`,
//! and a block cannot contain the line `## END`.

use std::str::FromStr;
use std::{error, fmt};

/// The language level a spec file needs from the shell that runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Dialect {
    /// POSIX shell command language only.
    #[default]
    Posix,
    /// POSIX plus bash extensions.
    Bash,
}

impl Dialect {
    /// Returns whether a shell speaking `self` can run files written in `required`.
    #[must_use]
    pub fn supports(self, required: Dialect) -> bool {
        required <= self
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Dialect::Posix => "posix",
            Dialect::Bash => "bash",
        })
    }
}

impl FromStr for Dialect {
    type Err = ParseDialectError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "posix" => Ok(Dialect::Posix),
            "bash" => Ok(Dialect::Bash),
            _ => Err(ParseDialectError),
        }
    }
}

/// The error for a dialect name other than `posix` or `bash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseDialectError;

impl fmt::Display for ParseDialectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown dialect, expected posix or bash")
    }
}

impl error::Error for ParseDialectError {}

/// What a case's script must produce.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Expectation {
    /// The exact standard output, or `None` when the output is not checked.
    pub stdout: Option<String>,
    /// The exit status.
    pub status: i32,
}

/// One script and what it must produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecCase {
    /// The name from the `####` line.
    pub name: String,
    /// The 1-based line of the `####` line, for error reports.
    pub line: usize,
    /// The script, with a trailing newline.
    pub script: String,
    /// The expected result.
    pub expected: Expectation,
}

/// A parsed spec file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpecFile {
    /// The dialect every case in the file needs.
    pub dialect: Dialect,
    /// The cases, in file order.
    pub cases: Vec<SpecCase>,
}

impl FromStr for SpecFile {
    type Err = ParseSpecError;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let mut file = SpecFile::default();
        let mut dialect_seen = false;
        let mut current: Option<CaseBuilder<'_>> = None;
        let mut lines = source.lines().zip(1..);

        while let Some((line, number)) = lines.next() {
            let fail = |kind| Err(ParseSpecError { line: number, kind });

            if let Some(name) = line.strip_prefix("####") {
                if let Some(case) = current.take() {
                    file.cases.push(case.finish()?);
                }
                let name = name.trim();
                if name.is_empty() {
                    return fail(ErrorKind::EmptyName);
                }
                current = Some(CaseBuilder::new(name, number));
                continue;
            }

            let directive = match Directive::parse(line) {
                Some(Ok(directive)) => Some(directive),
                Some(Err(kind)) => return fail(kind),
                None => None,
            };

            let Some(case) = current.as_mut() else {
                match directive {
                    Some(Directive {
                        key: "dialect",
                        value,
                    }) if !dialect_seen => {
                        let Ok(dialect) = value.parse() else {
                            return fail(ErrorKind::InvalidValue("dialect"));
                        };
                        file.dialect = dialect;
                        dialect_seen = true;
                    }
                    Some(Directive { key: "dialect", .. }) => {
                        return fail(ErrorKind::Duplicate("dialect"));
                    }
                    Some(directive) => {
                        return fail(ErrorKind::UnknownDirective(directive.key.to_owned()));
                    }
                    None if line.trim().is_empty() || line.starts_with('#') => {}
                    None => return fail(ErrorKind::TextOutsideCase),
                }
                continue;
            };

            match directive {
                Some(Directive {
                    key: "STDOUT",
                    value: "",
                }) => {
                    let mut block = String::new();
                    loop {
                        match lines.next() {
                            Some(("## END", _)) => break,
                            Some((text, _)) => {
                                block.push_str(text);
                                block.push('\n');
                            }
                            None => return fail(ErrorKind::UnterminatedBlock),
                        }
                    }
                    case.set_stdout(block, number)?;
                }
                Some(Directive {
                    key: "stdout",
                    value,
                }) => {
                    let text = if value.is_empty() {
                        String::new()
                    } else {
                        format!("{value}\n")
                    };
                    case.set_stdout(text, number)?;
                }
                Some(Directive {
                    key: "status",
                    value,
                }) => {
                    let Ok(status) = value.parse() else {
                        return fail(ErrorKind::InvalidValue("status"));
                    };
                    case.set_status(status, number)?;
                }
                Some(directive) => {
                    return fail(ErrorKind::UnknownDirective(directive.key.to_owned()));
                }
                None if !case.has_directives => case.script.push(line),
                None if line.trim().is_empty() => {}
                None => return fail(ErrorKind::ScriptAfterDirective),
            }
        }

        if let Some(case) = current {
            file.cases.push(case.finish()?);
        }
        Ok(file)
    }
}

/// A `## key: value` line.
struct Directive<'src> {
    key: &'src str,
    value: &'src str,
}

impl<'src> Directive<'src> {
    /// Returns `None` for a line that is not a directive.
    fn parse(line: &'src str) -> Option<Result<Self, ErrorKind>> {
        let body = line.strip_prefix("## ")?;
        Some(match body.split_once(':') {
            Some((key, value)) => Ok(Directive {
                key: key.trim(),
                value: value.trim(),
            }),
            None => Err(ErrorKind::MalformedDirective),
        })
    }
}

struct CaseBuilder<'src> {
    name: &'src str,
    line: usize,
    script: Vec<&'src str>,
    stdout: Option<String>,
    status: Option<i32>,
    has_directives: bool,
}

impl<'src> CaseBuilder<'src> {
    fn new(name: &'src str, line: usize) -> Self {
        CaseBuilder {
            name,
            line,
            script: Vec::new(),
            stdout: None,
            status: None,
            has_directives: false,
        }
    }

    fn set_stdout(&mut self, text: String, line: usize) -> Result<(), ParseSpecError> {
        self.has_directives = true;
        if self.stdout.replace(text).is_some() {
            return Err(ParseSpecError {
                line,
                kind: ErrorKind::Duplicate("stdout"),
            });
        }
        Ok(())
    }

    fn set_status(&mut self, status: i32, line: usize) -> Result<(), ParseSpecError> {
        self.has_directives = true;
        if self.status.replace(status).is_some() {
            return Err(ParseSpecError {
                line,
                kind: ErrorKind::Duplicate("status"),
            });
        }
        Ok(())
    }

    fn finish(mut self) -> Result<SpecCase, ParseSpecError> {
        while self
            .script
            .last()
            .is_some_and(|line| line.trim().is_empty())
        {
            self.script.pop();
        }
        if self.script.is_empty() {
            return Err(ParseSpecError {
                line: self.line,
                kind: ErrorKind::EmptyScript,
            });
        }
        let mut script = self.script.join("\n");
        script.push('\n');
        Ok(SpecCase {
            name: self.name.to_owned(),
            line: self.line,
            script,
            expected: Expectation {
                stdout: self.stdout,
                status: self.status.unwrap_or(0),
            },
        })
    }
}

/// The error for a spec file that does not follow the format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSpecError {
    line: usize,
    kind: ErrorKind,
}

impl ParseSpecError {
    /// The 1-based line the error was found on.
    #[must_use]
    pub fn line(&self) -> usize {
        self.line
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ErrorKind {
    EmptyName,
    EmptyScript,
    TextOutsideCase,
    MalformedDirective,
    UnknownDirective(String),
    InvalidValue(&'static str),
    Duplicate(&'static str),
    UnterminatedBlock,
    ScriptAfterDirective,
}

impl fmt::Display for ParseSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.kind {
            ErrorKind::EmptyName => f.write_str("case has no name"),
            ErrorKind::EmptyScript => f.write_str("case has no script"),
            ErrorKind::TextOutsideCase => f.write_str("text before the first case"),
            ErrorKind::MalformedDirective => f.write_str("directive is not of the form key: value"),
            ErrorKind::UnknownDirective(key) => write!(f, "unknown directive {key:?}"),
            ErrorKind::InvalidValue(key) => write!(f, "invalid value for {key}"),
            ErrorKind::Duplicate(key) => write!(f, "{key} is given twice"),
            ErrorKind::UnterminatedBlock => f.write_str("block is not closed by ## END"),
            ErrorKind::ScriptAfterDirective => f.write_str("script text after a directive"),
        }
    }
}

impl error::Error for ParseSpecError {}

#[cfg(test)]
mod tests {
    use proptest::prelude::{Just, Strategy, prop, prop_oneof, proptest};

    use super::*;

    fn parse(source: &str) -> SpecFile {
        source.parse().expect("source is a valid spec file")
    }

    fn error(source: &str) -> (usize, ErrorKind) {
        let error = source
            .parse::<SpecFile>()
            .expect_err("source is not a valid spec file");
        (error.line, error.kind)
    }

    #[test]
    fn empty_file_has_no_cases() {
        assert_eq!(parse(""), SpecFile::default());
    }

    #[test]
    fn single_line_directives() {
        let file = parse("#### greets\necho hi\n## stdout: hi\n## status: 0\n");
        assert_eq!(file.dialect, Dialect::Posix);
        assert_eq!(
            file.cases,
            [SpecCase {
                name: "greets".to_owned(),
                line: 1,
                script: "echo hi\n".to_owned(),
                expected: Expectation {
                    stdout: Some("hi\n".to_owned()),
                    status: 0
                },
            }]
        );
    }

    #[test]
    fn stdout_is_unchecked_and_status_is_zero_by_default() {
        let file = parse("#### quiet\ntrue\n");
        assert_eq!(
            file.cases[0].expected,
            Expectation {
                stdout: None,
                status: 0
            }
        );
    }

    #[test]
    fn empty_stdout_directive_expects_no_output() {
        let file = parse("#### silent\nexit 2\n## stdout:\n## status: 2\n");
        assert_eq!(
            file.cases[0].expected,
            Expectation {
                stdout: Some(String::new()),
                status: 2
            }
        );
    }

    #[test]
    fn stdout_block_keeps_lines_verbatim() {
        let file = parse("#### block\nfoo\n## STDOUT:\na\n\n## x: y\n  b\n## END\n");
        assert_eq!(
            file.cases[0].expected.stdout.as_deref(),
            Some("a\n\n## x: y\n  b\n")
        );
    }

    #[test]
    fn script_keeps_inner_blank_lines_and_drops_trailing_ones() {
        let file = parse("#### a\necho 1\n\n# comment\necho 2\n\n\n#### b\ntrue\n");
        assert_eq!(file.cases[0].script, "echo 1\n\n# comment\necho 2\n");
        assert_eq!(file.cases[1].line, 8);
    }

    #[test]
    fn header_sets_dialect_and_allows_comments() {
        let file = parse("# about this file\n## dialect: bash\n\n#### a\ntrue\n");
        assert_eq!(file.dialect, Dialect::Bash);
    }

    #[test]
    fn errors_report_the_line() {
        assert_eq!(error("echo stray\n"), (1, ErrorKind::TextOutsideCase));
        assert_eq!(error("####\ntrue\n"), (1, ErrorKind::EmptyName));
        assert_eq!(
            error("#### a\n\n#### b\ntrue\n"),
            (1, ErrorKind::EmptyScript)
        );
        assert_eq!(
            error("#### a\ntrue\n## END\n"),
            (3, ErrorKind::MalformedDirective)
        );
        assert_eq!(
            error("#### a\ntrue\n## stdin: x\n"),
            (3, ErrorKind::UnknownDirective("stdin".to_owned()))
        );
        assert_eq!(
            error("#### a\ntrue\n## status: zero\n"),
            (3, ErrorKind::InvalidValue("status"))
        );
        assert_eq!(
            error("#### a\ntrue\n## status: 1\n## status: 1\n"),
            (4, ErrorKind::Duplicate("status"))
        );
        assert_eq!(
            error("#### a\ntrue\n## stdout: x\n## STDOUT:\n## END\n"),
            (4, ErrorKind::Duplicate("stdout"))
        );
        assert_eq!(
            error("#### a\ntrue\n## STDOUT:\nx\n"),
            (3, ErrorKind::UnterminatedBlock)
        );
        assert_eq!(
            error("#### a\ntrue\n## status: 1\nfalse\n"),
            (4, ErrorKind::ScriptAfterDirective)
        );
        assert_eq!(
            error("## dialect: fish\n"),
            (1, ErrorKind::InvalidValue("dialect"))
        );
        assert_eq!(
            error("## dialect: bash\n## dialect: bash\n"),
            (2, ErrorKind::Duplicate("dialect"))
        );
    }

    #[test]
    fn dialect_support_is_ordered() {
        assert!(Dialect::Bash.supports(Dialect::Posix));
        assert!(Dialect::Bash.supports(Dialect::Bash));
        assert!(Dialect::Posix.supports(Dialect::Posix));
        assert!(!Dialect::Posix.supports(Dialect::Bash));
    }

    /// Renders a file in the format the parser reads, always using stdout blocks.
    fn render(file: &SpecFile) -> String {
        use std::fmt::Write;

        let mut out = String::new();
        let mut emit = |args: fmt::Arguments<'_>| {
            out.write_fmt(args)
                .expect("writing to a String cannot fail");
        };
        emit(format_args!("## dialect: {}\n", file.dialect));
        for case in &file.cases {
            emit(format_args!("\n#### {}\n{}", case.name, case.script));
            if let Some(stdout) = &case.expected.stdout {
                emit(format_args!("## STDOUT:\n{stdout}## END\n"));
            }
            emit(format_args!("## status: {}\n", case.expected.status));
        }
        out
    }

    /// A line that is neither a case header, a directive, nor blank at either end.
    fn script_line() -> impl Strategy<Value = String> {
        "[a-z$\"' |;#]{0,12}".prop_map(|text| format!("x{text}x"))
    }

    fn stdout_line() -> impl Strategy<Value = String> {
        prop_oneof![Just(String::new()), "[ -~]{0,12}"]
            .prop_filter("block terminator", |line| line != "## END")
    }

    fn lines(line: impl Strategy<Value = String>, min: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(line, min..5).prop_map(|lines| lines.join("\n") + "\n")
    }

    fn spec_file() -> impl Strategy<Value = SpecFile> {
        let case = (
            "[a-z]{1,8}( [a-z]{1,8})?",
            lines(script_line(), 1),
            prop::option::of(lines(stdout_line(), 0)),
            0..256,
        )
            .prop_map(|(name, script, stdout, status)| SpecCase {
                name,
                line: 0,
                script,
                expected: Expectation { stdout, status },
            });
        (
            prop_oneof![Just(Dialect::Posix), Just(Dialect::Bash)],
            prop::collection::vec(case, 0..5),
        )
            .prop_map(|(dialect, cases)| SpecFile { dialect, cases })
    }

    proptest! {
        #[test]
        fn rendered_files_parse_back(file in spec_file()) {
            let mut parsed = parse(&render(&file));
            for case in &mut parsed.cases {
                case.line = 0;
            }
            assert_eq!(parsed, file);
        }

        #[test]
        fn arbitrary_text_never_panics(source in "(####|## |[a-z:\\n ]){0,40}") {
            let _ = source.parse::<SpecFile>();
        }
    }
}
