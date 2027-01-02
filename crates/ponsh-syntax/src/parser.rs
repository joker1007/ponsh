//! The grammar: lists, pipelines and commands.

use crate::Span;
use crate::alias::{Aliases, Expanded, Lines};
use crate::ast::{
    AndOr, AndOrList, Arg, ArithForCommand, ArrayElement, AssignValue, Assignment, CaseArm,
    CaseCommand, CaseTerminator, Command, CommandKind, CondExpr, Coproc, ForCommand, FunctionDef,
    HereDoc, IfBranch, IfCommand, List, ListItem, LoopCommand, Pipe, Pipeline, Redirect,
    RedirectFd, RedirectOp, RedirectTarget, Script, SimpleCommand, TimeFormat, Word, WordPartKind,
};
use crate::error::{ParseError, ParseErrorKind};
use crate::lexer::{
    ArithEnd, ArithScan, AssignPrefix, Mode, Op, PendingHereDoc, Position, Prefixes, Result,
    SingleQuotes, Token, TokenKind, stack_position,
};
use crate::text::Text;
use std::collections::BTreeSet;

/// The builtins whose arguments may be assignments, array literals included.
pub(crate) const DECLARATION_BUILTINS: [&str; 5] =
    ["declare", "typeset", "local", "export", "readonly"];

/// The words that have a meaning of their own at the start of a command.
pub const RESERVED_WORDS: [&str; 22] = [
    "!", "{", "}", "[[", "]]", "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for",
    "function", "if", "in", "select", "then", "time", "until", "while",
];

/// Settings that change how source text is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ParseOptions {
    /// Whether `?(...)`, `*(...)`, `+(...)`, `@(...)` and `!(...)` are pattern groups everywhere, as
    /// with bash's `extglob` option. They always are on the right-hand side inside `[[ ]]`.
    pub extglob: bool,
    /// Whether the shell is in POSIX mode. In the words of `"${x:-word}"` and its relatives a
    /// brace between two single quotes then ends the expansion, and `$'` means nothing.
    pub posix: bool,
}

/// Parses `source` with the default options.
///
/// The source is text or bytes: a script need not be valid UTF-8, since everything that
/// has a meaning in the grammar is ASCII.
///
/// # Errors
///
/// Returns an error if `source` is not a valid script. [`ParseError::is_incomplete`] tells
/// whether more input could complete it.
pub fn parse<S>(source: &S) -> std::result::Result<Script, ParseError>
where
    S: AsRef<[u8]> + ?Sized,
{
    parse_with(source, ParseOptions::default())
}

/// Parses `source`.
///
/// # Errors
///
/// Returns an error if `source` is not a valid script. [`ParseError::is_incomplete`] tells
/// whether more input could complete it.
pub fn parse_with<S>(source: &S, options: ParseOptions) -> std::result::Result<Script, ParseError>
where
    S: AsRef<[u8]> + ?Sized,
{
    let source = source.as_ref();
    check_length(source.len())?;
    let mut parser = Parser::new(source, options);
    Ok(parser.script(Extent::Whole)?.0)
}

/// Parses `source` like [`parse_with`], and puts the values of `aliases` in the place of their
/// names while it reads.
///
/// As in bash the word that starts a command can be an alias, and the one after the value of
/// an alias that ends in a blank. A name is no alias within its own value.
///
/// # Errors
///
/// Returns an error if what the source stands for is not a valid script. Its span is one of
/// `source`.
pub fn parse_expanding<S>(
    source: &S,
    options: ParseOptions,
    aliases: Aliases<'_>,
) -> std::result::Result<Expanded, ParseError>
where
    S: AsRef<[u8]> + ?Sized,
{
    Lines::new(source, 0).read_whole(options, aliases)
}

/// Parses the first line of commands at or after `start`, and nothing beyond it.
///
/// A shell runs a script this way, one line at a time, because running a command can change
/// how the following lines are read: `shopt -s extglob` does, and so does defining an alias.
/// A line here is a whole list of commands up to an unquoted line break, so a compound
/// command or a quoted string that spans several physical lines is one line, and the bodies
/// of its here-documents belong to it.
///
/// Returns the commands and the offset to continue from. The spans in the tree are offsets
/// into the whole of `source`. Once only blank lines and comments remain, the script is empty
/// and the offset is the length of `source`.
///
/// # Errors
///
/// Returns an error if the line is not valid. Later lines are not looked at.
///
/// # Panics
///
/// Panics if `start` is beyond the end of `source`.
pub fn parse_line<S>(
    source: &S,
    start: usize,
    options: ParseOptions,
) -> std::result::Result<(Script, usize), ParseError>
where
    S: AsRef<[u8]> + ?Sized,
{
    let source = source.as_ref();
    assert!(
        start <= source.len(),
        "offset {start} is beyond the {} bytes of the source",
        source.len()
    );
    check_length(source.len())?;
    let mut parser = Parser::new(source, options);
    parser.pos = start;
    parser.script(Extent::Line)
}

/// Parses `source` as the text of a prompt whose escapes have been replaced.
///
/// It is read like the text between two double quotes, except that a double quote stands for
/// itself. In the substitutions and expansions it holds, quotes have their usual meaning.
/// Returns the text and the here-documents of the commands in it.
///
/// # Errors
///
/// Returns an error if a substitution or an expansion in `source` is not valid.
pub fn parse_prompt<S>(
    source: &S,
    options: ParseOptions,
) -> std::result::Result<(Word, Vec<HereDoc>), ParseError>
where
    S: AsRef<[u8]> + ?Sized,
{
    let source = source.as_ref();
    check_length(source.len())?;
    let mut parser = Parser::new(source, options);
    let text = parser.word(Mode::Prompt)?;
    Ok((text, parser.heredocs))
}

/// The state of one parse. The lexer's methods are in [`crate::lexer`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent lexer contexts that can be active at the same time"
)]
pub(crate) struct Parser<T> {
    /// The source. It need not be text.
    pub(crate) text: T,
    /// The offset of the next byte to lex.
    pub(crate) pos: usize,
    /// Where the input ends; lowered while a here-document body or a subscript is lexed.
    pub(crate) end: usize,
    pub(crate) depth: u32,
    /// A token that was lexed and not consumed. Lexer contexts may only change while this
    /// is empty, because they do not apply to a token that already exists.
    pub(crate) peeked: Option<Token>,
    /// Inside `[[ ]]`.
    pub(crate) cond: bool,
    /// The next word is the right-hand side of `=~`.
    pub(crate) regex: bool,
    /// Inside an array literal.
    pub(crate) array: bool,
    /// Inside the body of a here-document, but not in a command substitution of it.
    pub(crate) in_heredoc: bool,
    pub(crate) extglob: bool,
    pub(crate) posix: bool,
    /// Where the brace is that ends the innermost parameter expansion, if that is known.
    pub(crate) brace: Option<usize>,
    /// How single quotes that stand for themselves are read in that expansion, and so in those
    /// within it, if there are any.
    pub(crate) single_quotes: Option<SingleQuotes>,
    pub(crate) pending: Vec<PendingHereDoc>,
    pub(crate) heredocs: Vec<HereDoc>,
    /// The end of the last consumed token.
    pub(crate) last_end: usize,
    /// Where the next word stands in its command.
    pub(crate) position: Position,
    pub(crate) prefixes: Prefixes,
    /// The next word is the target of a redirection.
    pub(crate) redirect_target: bool,
    /// Where a word looked like an assignment to an array element and was not one.
    pub(crate) failed_subscripts: BTreeSet<usize>,
    /// Where the message of `"${x:?message}"` cannot be read with the quotes in it as quotes.
    pub(crate) failed_messages: BTreeSet<usize>,
    /// Where the stack was when the parse began, to bound how much of it the parse uses.
    pub(crate) stack_base: usize,
}

/// How far a list of commands reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extent {
    /// To the first token that cannot start a command.
    Whole,
    /// No further than the line break after the first command.
    Line,
}

/// What the next token is, as far as the grammar needs to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Peek<'s> {
    /// A word. The text is that of a word made of plain characters only, and empty for any
    /// other, so that a quoted `"if"` is not taken for a reserved word.
    Word(&'s str),
    Op(Op),
    /// A file descriptor in front of a redirection operator.
    Io,
    Newline,
    Eof,
}

impl Peek<'_> {
    /// Whether a redirection starts there.
    fn is_redirect(self) -> bool {
        match self {
            Peek::Io => true,
            Peek::Op(op) => op.is_redirect(),
            _ => false,
        }
    }
}

/// The text of a word made of plain characters only, and the empty string for any other.
///
/// Only such a word can be a reserved word: quoting any part of `if` makes it a command name.
///
/// A word that is not text is none of the words that the grammar knows, so it counts as
/// empty too.
#[must_use]
pub fn plain_text<'s>(word: &Word, source: &'s [u8]) -> &'s str {
    plain_span(word).map_or("", |span| {
        std::str::from_utf8(span.bytes(source)).unwrap_or_default()
    })
}

/// The place of the one part of a word that is made of plain characters only.
fn plain_span(word: &Word) -> Option<Span> {
    match word.parts.as_slice() {
        [part] if part.kind == WordPartKind::Literal => Some(part.span),
        _ => None,
    }
}

/// Does what [`plain_text`] does with the text of a parse.
pub(crate) fn plain_word<'t, T: Text>(word: &Word, text: &'t T) -> &'t str {
    plain_span(word).map_or("", |span| {
        std::str::from_utf8(text.slice(span.range())).unwrap_or_default()
    })
}

pub(crate) fn is_name(text: &[u8]) -> bool {
    let mut bytes = text.iter().copied();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn is_unary_test(text: &str) -> bool {
    matches!(text.as_bytes(), [b'-', letter] if letter.is_ascii_alphabetic())
}

fn is_binary_test(text: &str) -> bool {
    matches!(
        text,
        "==" | "="
            | "!="
            | "=~"
            | "-eq"
            | "-ne"
            | "-lt"
            | "-le"
            | "-gt"
            | "-ge"
            | "-nt"
            | "-ot"
            | "-ef"
    )
}

/// Fails if a text of `length` bytes is too long for a [`Span`] to address.
pub(crate) fn check_length(length: usize) -> Result<()> {
    match u32::try_from(length) {
        Ok(_) => Ok(()),
        Err(_) => Err(ParseError {
            span: Span::default(),
            kind: ParseErrorKind::SourceTooLarge,
            at_end: false,
        }),
    }
}

impl<S: Text> Parser<S> {
    /// Starts a parse of `text`, which is not too long for a [`Span`] to address.
    pub(crate) fn new(text: S, options: ParseOptions) -> Self {
        Parser {
            pos: 0,
            end: text.len(),
            text,
            depth: 0,
            peeked: None,
            cond: false,
            regex: false,
            array: false,
            in_heredoc: false,
            extglob: options.extglob,
            posix: options.posix,
            brace: None,
            single_quotes: None,
            pending: Vec::new(),
            heredocs: Vec::new(),
            last_end: 0,
            position: Position::CommandStart,
            prefixes: Prefixes::Open,
            redirect_target: false,
            failed_subscripts: BTreeSet::new(),
            failed_messages: BTreeSet::new(),
            stack_base: stack_position(),
        }
    }

    pub(crate) fn next(&mut self) -> Result<Token> {
        let token = match self.peeked.take() {
            Some(token) => token,
            None => self.lex_token()?,
        };
        self.last_end = token.span.end as usize;
        Ok(token)
    }

    fn peek(&mut self) -> Result<Peek<'_>> {
        let token = match self.peeked.take() {
            Some(token) => token,
            None => self.lex_token()?,
        };
        let token = self.peeked.insert(token);
        Ok(match &token.kind {
            TokenKind::Word(word, _) => Peek::Word(plain_word(word, &self.text)),
            TokenKind::Op(op) => Peek::Op(*op),
            TokenKind::IoNumber(_) | TokenKind::IoVar(_) => Peek::Io,
            TokenKind::Newline => Peek::Newline,
            TokenKind::Eof => Peek::Eof,
        })
    }

    /// Where the next token starts.
    fn next_start(&mut self) -> Result<usize> {
        self.peek()?;
        Ok(self
            .peeked
            .as_ref()
            .map_or(self.pos, |token| token.span.start as usize))
    }

    /// Fails on the next token.
    fn unexpected<T>(&mut self, expected: &'static str) -> Result<T> {
        let token = self.next()?;
        self.fail(token.span, ParseErrorKind::Unexpected(expected))
    }

    fn expect_keyword(&mut self, keyword: &str, expected: &'static str) -> Result<()> {
        if self.peek()? == Peek::Word(keyword) {
            self.next()?;
            Ok(())
        } else {
            self.unexpected(expected)
        }
    }

    fn expect_op(&mut self, op: Op, expected: &'static str) -> Result<()> {
        if self.peek()? == Peek::Op(op) {
            self.next()?;
            Ok(())
        } else {
            self.unexpected(expected)
        }
    }

    fn expect_word(&mut self, expected: &'static str) -> Result<(Word, Option<AssignPrefix>)> {
        let token = self.next()?;
        match token.kind {
            TokenKind::Word(word, prefix) => Ok((word, prefix)),
            _ => self.fail(token.span, ParseErrorKind::Unexpected(expected)),
        }
    }

    fn skip_newlines(&mut self) -> Result<()> {
        while self.peek()? == Peek::Newline {
            self.next()?;
        }
        Ok(())
    }

    /// Parses as far as `extent` says. Returns the script and the offset where it ends.
    pub(crate) fn script(&mut self, extent: Extent) -> Result<(Script, usize)> {
        let items = self.list(extent)?;
        let end = match self.peeked.as_ref() {
            // The line break that ended the line has been consumed, with any here-documents.
            None => self.pos,
            Some(token) if matches!(token.kind, TokenKind::Eof) => self.text.len(),
            Some(_) => return self.unexpected("a command"),
        };
        if let Some(pending) = self.pending.first() {
            let start = self.heredocs[pending.index].delimiter.span.start as usize;
            return self.unterminated(start, "here-document");
        }
        let heredocs = std::mem::take(&mut self.heredocs);
        Ok((Script { items, heredocs }, end))
    }

    /// Notes that a command starts behind the reserved word or the name just consumed.
    ///
    /// The lexer cannot tell: the same word is an argument elsewhere.
    fn start_command(&mut self) {
        debug_assert!(self.peeked.is_none(), "the next word has been lexed");
        self.position = Position::CommandStart;
        self.prefixes = Prefixes::Open;
    }

    /// Consumes a reserved word that a command follows.
    fn keyword(&mut self) -> Result<()> {
        self.next()?;
        self.start_command();
        Ok(())
    }

    /// Parses commands up to a token that cannot start one, which is left unconsumed.
    pub(crate) fn parse_list(&mut self) -> Result<List> {
        self.list(Extent::Whole)
    }

    fn list(&mut self, extent: Extent) -> Result<List> {
        let mut items = Vec::new();
        loop {
            if extent == Extent::Line && !items.is_empty() && self.peek()? == Peek::Newline {
                self.next()?;
                break;
            }
            self.skip_newlines()?;
            let at_end = match self.peek()? {
                Peek::Eof | Peek::Op(Op::RParen | Op::DSemi | Op::SemiAnd | Op::DSemiAnd) => true,
                Peek::Word(word) => {
                    matches!(
                        word,
                        "then" | "else" | "elif" | "fi" | "do" | "done" | "esac" | "}"
                    )
                }
                _ => false,
            };
            if at_end {
                break;
            }
            let list = self.and_or()?;
            let background = match self.peek()? {
                Peek::Op(Op::Amp) => {
                    self.next()?;
                    true
                }
                Peek::Op(Op::Semi) => {
                    self.next()?;
                    false
                }
                Peek::Newline => false,
                _ => {
                    items.push(ListItem {
                        list,
                        background: false,
                    });
                    break;
                }
            };
            items.push(ListItem { list, background });
        }
        Ok(items)
    }

    /// Parses a list that must hold at least one command.
    fn body(&mut self) -> Result<List> {
        let list = self.parse_list()?;
        if list.is_empty() {
            return self.unexpected("a command");
        }
        Ok(list)
    }

    fn and_or(&mut self) -> Result<AndOrList> {
        let first = self.pipeline()?;
        let mut rest = Vec::new();
        loop {
            let op = match self.peek()? {
                Peek::Op(Op::AndIf) => AndOr::And,
                Peek::Op(Op::OrIf) => AndOr::Or,
                _ => break,
            };
            self.next()?;
            self.skip_newlines()?;
            rest.push((op, self.pipeline()?));
        }
        Ok(AndOrList { first, rest })
    }

    fn pipeline(&mut self) -> Result<Pipeline> {
        let mut timed = None;
        let mut negated = false;
        // Whether there is a `!`, also if another one takes it back.
        let mut marked = false;
        loop {
            match self.peek()? {
                Peek::Word("time") => {
                    self.keyword()?;
                    timed = Some(TimeFormat::Default);
                    if self.peek()? == Peek::Word("-p") {
                        self.keyword()?;
                        timed = Some(TimeFormat::Posix);
                    }
                    if self.peek()? == Peek::Word("--") {
                        self.keyword()?;
                        timed = Some(TimeFormat::Posix);
                    }
                }
                Peek::Word("!") => {
                    self.keyword()?;
                    negated = !negated;
                    marked = true;
                }
                _ => break,
            }
        }
        // `time` and `!` can stand alone where the command ends.
        let ends = matches!(
            self.peek()?,
            Peek::Op(Op::Semi | Op::Amp) | Peek::Newline | Peek::Eof
        );
        if ends && (timed.is_some() || marked) {
            return Ok(Pipeline {
                timed,
                negated,
                first: Command {
                    span: Span::new(self.last_end, self.last_end),
                    kind: CommandKind::Simple(SimpleCommand::default()),
                    redirects: Vec::new(),
                },
                rest: Vec::new(),
            });
        }
        let first = self.command()?;
        let mut rest = Vec::new();
        loop {
            let pipe = match self.peek()? {
                Peek::Op(Op::Pipe) => Pipe::Stdout,
                Peek::Op(Op::PipeAmp) => Pipe::StdoutAndStderr,
                _ => break,
            };
            self.next()?;
            self.skip_newlines()?;
            // `!` negates a whole pipeline; bash rejects it in the middle of one.
            if self.peek()? == Peek::Word("!") {
                return self.unexpected("a command");
            }
            rest.push((pipe, self.command()?));
        }
        Ok(Pipeline {
            timed,
            negated,
            first,
            rest,
        })
    }

    fn command(&mut self) -> Result<Command> {
        self.nested(Self::command_at_depth)
    }

    fn command_at_depth(&mut self) -> Result<Command> {
        let start = self.next_start()?;
        let (kind, mut redirects) = match self.peek()? {
            Peek::Op(Op::LParen) => (self.paren_command()?, Vec::new()),
            Peek::Word("{") => {
                self.text.open_brace();
                self.keyword()?;
                let list = self.body()?;
                self.expect_keyword("}", "`}`")?;
                self.text.close_brace();
                (CommandKind::BraceGroup(list), Vec::new())
            }
            Peek::Word("if") => (self.if_command()?, Vec::new()),
            Peek::Word("while") => (CommandKind::While(self.loop_command()?), Vec::new()),
            Peek::Word("until") => (CommandKind::Until(self.loop_command()?), Vec::new()),
            Peek::Word("for") => (self.for_command()?, Vec::new()),
            Peek::Word("select") => {
                self.next()?;
                (CommandKind::Select(self.for_clause()?), Vec::new())
            }
            Peek::Word("case") => (self.case_command()?, Vec::new()),
            Peek::Word("[[") => (self.cond_command()?, Vec::new()),
            Peek::Word("function") => {
                self.next()?;
                let (name, _) = self.expect_word("a function name")?;
                self.start_command();
                if self.peek()? == Peek::Op(Op::LParen) {
                    self.next()?;
                    self.expect_op(Op::RParen, "`)`")?;
                }
                (self.function_body(name.span)?, Vec::new())
            }
            Peek::Word("coproc") => (self.coproc()?, Vec::new()),
            // These close a construct. They can only name a command after a redirection or
            // an assignment, which the arm below handles once it has consumed one.
            Peek::Word("then" | "else" | "elif" | "fi" | "do" | "done" | "esac" | "}") => {
                return self.unexpected("a command");
            }
            _ => self.simple_command(None)?,
        };
        let takes_redirects = !matches!(
            kind,
            CommandKind::Simple(_) | CommandKind::Function(_) | CommandKind::Coproc(_)
        );
        if takes_redirects {
            // Only what an alias stands for can be right in the place of a word here.
            if S::REPLACES {
                self.start_command();
            }
            while self.at_redirect()? {
                redirects.push(self.redirect()?);
                self.position = Position::Args;
            }
        }
        Ok(Command {
            span: Span::new(start, self.last_end),
            kind,
            redirects,
        })
    }

    fn at_redirect(&mut self) -> Result<bool> {
        Ok(self.peek()?.is_redirect())
    }

    /// Parses `( list )` or `(( expression ))`.
    fn paren_command(&mut self) -> Result<CommandKind> {
        let open = self.next()?.span.start as usize;
        if self.cur() == Some(b'(') {
            match self.arith_scan(self.pos + 1) {
                ArithScan::Arith(close) => {
                    let expression = self.within(self.pos + 1, close, |parser| {
                        parser.word(Mode::Arith(ArithEnd::Paren))
                    })?;
                    self.pos = close + 2;
                    self.last_end = self.pos;
                    return Ok(CommandKind::Arith(expression));
                }
                ArithScan::Command(seen) => {
                    self.text.mark(seen);
                    let kind = self.subshell(open)?;
                    let seen = self.text.unmark(seen);
                    self.check_scan(open, seen)?;
                    return Ok(kind);
                }
                ArithScan::Open => return self.unterminated(open, "arithmetic command"),
            }
        }
        self.subshell(open)
    }

    /// Parses the rest of a subshell that was opened at `open`. Nothing is peeked behind it.
    fn subshell(&mut self, open: usize) -> Result<CommandKind> {
        let list = self.body()?;
        match self.peek()? {
            Peek::Op(Op::RParen) => {
                self.next()?;
            }
            Peek::Eof => return self.unterminated(open, "subshell"),
            _ => return self.unexpected("`)`"),
        }
        Ok(CommandKind::Subshell(list))
    }

    fn if_command(&mut self) -> Result<CommandKind> {
        self.keyword()?;
        let mut branches = Vec::new();
        let mut else_body = None;
        loop {
            let condition = self.body()?;
            self.expect_keyword("then", "`then`")?;
            self.start_command();
            let body = self.body()?;
            branches.push(IfBranch { condition, body });
            match self.peek()? {
                Peek::Word("elif") => {
                    self.keyword()?;
                }
                Peek::Word("else") => {
                    self.keyword()?;
                    else_body = Some(self.body()?);
                    break;
                }
                _ => break,
            }
        }
        self.expect_keyword("fi", "`fi`")?;
        Ok(CommandKind::If(IfCommand {
            branches,
            else_body,
        }))
    }

    fn loop_command(&mut self) -> Result<LoopCommand> {
        self.keyword()?;
        let condition = self.body()?;
        let body = self.do_group()?;
        Ok(LoopCommand { condition, body })
    }

    fn do_group(&mut self) -> Result<List> {
        self.expect_keyword("do", "`do`")?;
        self.start_command();
        let body = self.body()?;
        self.expect_keyword("done", "`done`")?;
        Ok(body)
    }

    fn for_command(&mut self) -> Result<CommandKind> {
        self.next()?;
        if self.peek()? != Peek::Op(Op::LParen) {
            return Ok(CommandKind::For(self.for_clause()?));
        }
        let open = self.next()?.span;
        if self.cur() != Some(b'(') {
            return self.fail(open, ParseErrorKind::Unexpected("`((`"));
        }
        self.pos += 1;
        let start = open.start as usize;
        let init = self.word(Mode::Arith(ArithEnd::Section))?;
        self.expect_text(";", start)?;
        let condition = self.word(Mode::Arith(ArithEnd::Section))?;
        self.expect_text(";", start)?;
        let update = self.word(Mode::Arith(ArithEnd::Section))?;
        self.expect_text("))", start)?;
        self.last_end = self.pos;
        self.position = Position::Args;
        if self.peek()? == Peek::Op(Op::Semi) {
            self.next()?;
        }
        self.skip_newlines()?;
        // Braces can stand for do and done here.
        let body = if self.peek()? == Peek::Word("{") {
            self.text.open_brace();
            self.keyword()?;
            let list = self.body()?;
            self.expect_keyword("}", "`}`")?;
            self.text.close_brace();
            list
        } else {
            self.do_group()?
        };
        Ok(CommandKind::ArithFor(ArithForCommand {
            init,
            condition,
            update,
            body,
        }))
    }

    /// Consumes `text` in the header of a C-style `for` that was opened at `open`.
    fn expect_text(&mut self, text: &'static str, open: usize) -> Result<()> {
        if self
            .text
            .slice(self.pos..self.end)
            .starts_with(text.as_bytes())
        {
            self.pos += text.len();
            Ok(())
        } else if self.pos >= self.end {
            self.unterminated(open, "arithmetic expression")
        } else {
            self.fail_here(if text == ";" { "`;`" } else { "`))`" })
        }
    }

    /// Parses the part of `for` and `select` after the keyword.
    fn for_clause(&mut self) -> Result<ForCommand> {
        let (name, _) = self.expect_word("a variable name")?;
        if !is_name(self.text.slice(name.span.range())) {
            return self.fail(name.span, ParseErrorKind::Unexpected("a variable name"));
        }
        // In bash neither `in` nor a `do` without it can be an alias, on any line.
        self.position = Position::Pattern;
        let mut words = None;
        if self.peek()? == Peek::Op(Op::Semi) {
            self.next()?;
            self.skip_newlines()?;
        } else {
            self.skip_newlines()?;
            if self.peek()? == Peek::Word("in") {
                self.next()?;
                self.position = Position::Args;
                let mut list = Vec::new();
                loop {
                    match self.peek()? {
                        Peek::Word(_) => list.push(self.expect_word("a word")?.0),
                        Peek::Op(Op::Semi) | Peek::Newline => {
                            self.next()?;
                            break;
                        }
                        _ => return self.unexpected("`;` or a newline"),
                    }
                }
                words = Some(list);
                self.skip_newlines()?;
            }
        }
        let body = self.do_group()?;
        Ok(ForCommand {
            variable: name.span,
            words,
            body,
        })
    }

    fn case_command(&mut self) -> Result<CommandKind> {
        self.next()?;
        let (subject, _) = self.expect_word("a word")?;
        self.position = Position::Pattern;
        self.skip_newlines()?;
        self.expect_keyword("in", "`in`")?;
        let mut arms = Vec::new();
        loop {
            debug_assert!(self.peeked.is_none(), "the patterns are lexed as patterns");
            self.position = Position::Pattern;
            self.skip_newlines()?;
            match self.peek()? {
                Peek::Word("esac") => {
                    self.next()?;
                    self.position = Position::Args;
                    break;
                }
                Peek::Op(Op::LParen) => {
                    self.next()?;
                }
                _ => {}
            }
            let mut patterns = vec![self.expect_word("a pattern")?.0];
            while self.peek()? == Peek::Op(Op::Pipe) {
                self.next()?;
                patterns.push(self.expect_word("a pattern")?.0);
            }
            self.expect_op(Op::RParen, "`)`")?;
            let body = self.parse_list()?;
            let terminator = match self.peek()? {
                Peek::Op(Op::DSemi) => CaseTerminator::Break,
                Peek::Op(Op::SemiAnd) => CaseTerminator::FallThrough,
                Peek::Op(Op::DSemiAnd) => CaseTerminator::Continue,
                Peek::Word("esac") => {
                    self.next()?;
                    arms.push(CaseArm {
                        patterns,
                        body,
                        terminator: CaseTerminator::Break,
                    });
                    break;
                }
                _ => return self.unexpected("`;;`"),
            };
            self.next()?;
            arms.push(CaseArm {
                patterns,
                body,
                terminator,
            });
        }
        Ok(CommandKind::Case(CaseCommand { subject, arms }))
    }

    fn cond_command(&mut self) -> Result<CommandKind> {
        self.next()?;
        self.cond = true;
        let result = self.cond_or().and_then(|expression| {
            self.skip_newlines()?;
            self.expect_keyword("]]", "`]]`")?;
            Ok(expression)
        });
        self.cond = false;
        self.regex = false;
        Ok(CommandKind::Cond(result?))
    }

    fn cond_or(&mut self) -> Result<CondExpr> {
        let mut left = self.cond_and()?;
        loop {
            self.skip_newlines()?;
            if self.peek()? != Peek::Op(Op::OrIf) {
                return Ok(left);
            }
            self.next()?;
            let right = self.cond_and()?;
            left = CondExpr::Or(Box::new(left), Box::new(right));
        }
    }

    fn cond_and(&mut self) -> Result<CondExpr> {
        let mut left = self.cond_term()?;
        loop {
            self.skip_newlines()?;
            if self.peek()? != Peek::Op(Op::AndIf) {
                return Ok(left);
            }
            self.next()?;
            let right = self.cond_term()?;
            left = CondExpr::And(Box::new(left), Box::new(right));
        }
    }

    fn cond_term(&mut self) -> Result<CondExpr> {
        self.nested(Self::cond_term_at_depth)
    }

    fn cond_term_at_depth(&mut self) -> Result<CondExpr> {
        self.skip_newlines()?;
        match self.peek()? {
            Peek::Word("!") => {
                self.next()?;
                Ok(CondExpr::Not(Box::new(self.cond_term()?)))
            }
            Peek::Op(Op::LParen) => {
                self.next()?;
                let inner = self.cond_or()?;
                self.expect_op(Op::RParen, "`)`")?;
                Ok(CondExpr::Group(Box::new(inner)))
            }
            Peek::Word("]]") => self.unexpected("a conditional expression"),
            Peek::Word(text) => {
                let is_unary = is_unary_test(text);
                let (left, _) = self.expect_word("a word")?;
                if is_unary && matches!(self.peek()?, Peek::Word(next) if next != "]]") {
                    let (operand, _) = self.expect_word("a word")?;
                    return Ok(CondExpr::Unary(left.span, operand));
                }
                let regex = match self.peek()? {
                    Peek::Word(op) if is_binary_test(op) => op == "=~",
                    Peek::Op(Op::Less | Op::Great) => false,
                    _ => return Ok(CondExpr::Word(left)),
                };
                let op = self.next()?.span;
                self.regex = regex;
                let right = self.expect_word("a word");
                self.regex = false;
                Ok(CondExpr::Binary(left, op, right?.0))
            }
            _ => self.unexpected("a conditional expression"),
        }
    }

    /// Parses the body of a function whose name and parentheses have been consumed.
    fn function_body(&mut self, name: Span) -> Result<CommandKind> {
        self.skip_newlines()?;
        let body = self.command()?;
        if matches!(
            body.kind,
            CommandKind::Simple(_) | CommandKind::Function(_) | CommandKind::Coproc(_)
        ) {
            return self.fail(body.span, ParseErrorKind::Unexpected("a compound command"));
        }
        Ok(CommandKind::Function(FunctionDef {
            name,
            body: Box::new(body),
        }))
    }

    fn coproc(&mut self) -> Result<CommandKind> {
        self.keyword()?;
        let mut name = None;
        let body = match self.peek()? {
            // A word is the coprocess's name only when a compound command follows it.
            Peek::Word(text) if is_name(text.as_bytes()) && !RESERVED_WORDS.contains(&text) => {
                let start = self.next_start()?;
                let first = self.expect_word("a command")?;
                // What an alias stands for can be the compound command.
                let position = self.position;
                self.start_command();
                let compound = match self.peek()? {
                    Peek::Op(Op::LParen) => true,
                    Peek::Word(word) => {
                        matches!(
                            word,
                            "{" | "if" | "while" | "until" | "for" | "select" | "case" | "[["
                        )
                    }
                    _ => false,
                };
                if compound {
                    name = Some(first.0.span);
                    self.command()?
                } else {
                    if matches!(self.peek()?, Peek::Word(_)) {
                        self.position = position;
                    }
                    let (kind, redirects) = self.simple_command(Some(first))?;
                    Command {
                        span: Span::new(start, self.last_end),
                        kind,
                        redirects,
                    }
                }
            }
            _ => self.command()?,
        };
        Ok(CommandKind::Coproc(Coproc {
            name,
            body: Box::new(body),
        }))
    }

    /// Parses a simple command, or a function definition of the form `name() body`.
    ///
    /// `first` is a word the caller has already consumed.
    fn simple_command(
        &mut self,
        first: Option<(Word, Option<AssignPrefix>)>,
    ) -> Result<(CommandKind, Vec<Redirect>)> {
        let mut simple = SimpleCommand::default();
        let mut redirects = Vec::new();
        let mut declaration = false;
        let mut consumed = first;
        loop {
            let (word, prefix) = if let Some(word) = consumed.take() {
                word
            } else {
                match self.peek()? {
                    Peek::Word(_) => self.expect_word("a word")?,
                    Peek::Op(Op::LParen)
                        if simple.assignments.is_empty() && redirects.is_empty() =>
                    {
                        let [Arg::Word(name)] = simple.args.as_slice() else {
                            break;
                        };
                        let name = name.span;
                        self.next()?;
                        self.expect_op(Op::RParen, "`)`")?;
                        return Ok((self.function_body(name)?, redirects));
                    }
                    peeked if peeked.is_redirect() => {
                        redirects.push(self.redirect()?);
                        continue;
                    }
                    _ => break,
                }
            };
            match prefix {
                Some(prefix) if simple.args.is_empty() => {
                    simple.assignments.push(self.assignment(word, prefix)?);
                }
                Some(prefix) if declaration => {
                    simple
                        .args
                        .push(Arg::Assignment(self.assignment(word, prefix)?));
                }
                _ => {
                    if simple.args.is_empty() {
                        let name = self.text.slice(word.span.range());
                        declaration = DECLARATION_BUILTINS
                            .iter()
                            .any(|builtin| builtin.as_bytes() == name);
                    }
                    simple.args.push(Arg::Word(word));
                }
            }
        }
        if simple.assignments.is_empty() && simple.args.is_empty() && redirects.is_empty() {
            return self.unexpected("a command");
        }
        Ok((CommandKind::Simple(simple), redirects))
    }

    /// Turns a word with an assignment prefix into an assignment, reading the array literal
    /// that follows it if there is one.
    fn assignment(&mut self, word: Word, prefix: AssignPrefix) -> Result<Assignment> {
        let start = word.span.start as usize;
        let word_end = word.span.end as usize;
        let mut parts = word.parts;
        let value_parts = parts.split_off(prefix.value_part);
        let is_array = value_parts.is_empty()
            && self.peeked.is_none()
            && self.pos == word_end
            && self.cur() == Some(b'(')
            && !S::separates(self, word_end)?;
        let value = if is_array {
            self.pos += 1;
            self.array = true;
            let elements = self.array_elements(word_end);
            self.array = false;
            AssignValue::Array(elements?)
        } else {
            AssignValue::Scalar(Word {
                span: Span::new(prefix.value_start, word_end),
                parts: value_parts,
            })
        };
        Ok(Assignment {
            span: Span::new(start, self.last_end),
            name: prefix.name,
            subscript: prefix.subscript,
            append: prefix.append,
            value,
        })
    }

    /// Parses the elements of an array literal opened at `open`, and its closing parenthesis.
    fn array_elements(&mut self, open: usize) -> Result<Vec<ArrayElement>> {
        let mut elements = Vec::new();
        loop {
            let token = self.next()?;
            match token.kind {
                TokenKind::Newline => {}
                TokenKind::Op(Op::RParen) => return Ok(elements),
                TokenKind::Word(word, Some(prefix)) if prefix.name.is_empty() => {
                    let mut parts = word.parts;
                    let value = Word {
                        span: Span::new(prefix.value_start, word.span.end as usize),
                        parts: parts.split_off(prefix.value_part),
                    };
                    elements.push(ArrayElement {
                        key: prefix.subscript,
                        value,
                    });
                }
                TokenKind::Word(word, _) => elements.push(ArrayElement {
                    key: None,
                    value: word,
                }),
                TokenKind::Eof => return self.unterminated(open, "array"),
                _ => return self.fail(token.span, ParseErrorKind::Unexpected("a word or `)`")),
            }
        }
    }

    fn redirect(&mut self) -> Result<Redirect> {
        let first = self.next()?;
        let start = first.span.start as usize;
        let (fd, operator) = match first.kind {
            TokenKind::IoNumber(number) => (Some(RedirectFd::Number(number)), self.next()?),
            TokenKind::IoVar(name) => (Some(RedirectFd::Variable(name)), self.next()?),
            _ => (None, first),
        };
        let op = match operator.kind {
            TokenKind::Op(Op::Less) => RedirectOp::Input,
            TokenKind::Op(Op::Great) => RedirectOp::Output,
            TokenKind::Op(Op::DGreat) => RedirectOp::Append,
            TokenKind::Op(Op::Clobber) => RedirectOp::Clobber,
            TokenKind::Op(Op::LessGreat) => RedirectOp::ReadWrite,
            TokenKind::Op(Op::LessAnd) => RedirectOp::DupInput,
            TokenKind::Op(Op::GreatAnd) => RedirectOp::DupOutput,
            TokenKind::Op(Op::AndGreat) => RedirectOp::OutputBoth,
            TokenKind::Op(Op::AndDGreat) => RedirectOp::AppendBoth,
            TokenKind::Op(Op::TLess) => RedirectOp::HereString,
            TokenKind::Op(Op::DLess) => RedirectOp::HereDoc,
            TokenKind::Op(Op::DLessDash) => RedirectOp::HereDocStripTabs,
            _ => {
                return self.fail(
                    operator.span,
                    ParseErrorKind::Unexpected("a redirection operator"),
                );
            }
        };
        let target = match op {
            RedirectOp::HereDoc | RedirectOp::HereDocStripTabs => {
                let (delimiter, _) = self.expect_word("a here-document delimiter")?;
                let strip_tabs = op == RedirectOp::HereDocStripTabs;
                RedirectTarget::HereDoc(self.add_heredoc(delimiter, strip_tabs))
            }
            _ => RedirectTarget::Word(self.expect_word("a redirection target")?.0),
        };
        Ok(Redirect {
            span: Span::new(start, self.last_end),
            fd,
            op,
            target,
        })
    }
}
