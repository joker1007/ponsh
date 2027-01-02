//! Tokens and words: the context-dependent part of the grammar.
//!
//! Shell tokens cannot be recognized without knowing where in the grammar they occur, and a
//! word can contain whole commands. The lexer is therefore a set of methods on the
//! [`Parser`], which it calls back into for substitutions.

use std::mem;

use memchr::{memchr, memchr2};

use crate::Span;
use crate::ast::{
    CaseChange, HereDoc, List, Param, ParamOp, ProcessDirection, ReplaceScope, Subscript, TestKind,
    TrimSide, Word, WordPart, WordPartKind,
};
use crate::error::{ParseError, ParseErrorKind};
use crate::parser::{DECLARATION_BUILTINS, Parser, plain_word};
use crate::text::Text;

pub(crate) type Result<T> = std::result::Result<T, ParseError>;

/// How deeply commands, substitutions and quotes may nest.
///
/// The parser recurses once or more per level, so a limit keeps hostile input from
/// overflowing the stack. Hand-written scripts stay far below it.
const MAX_DEPTH: u32 = 200;

/// How much stack one parse may use, in bytes.
///
/// An optimized build reaches [`MAX_DEPTH`] with less than this. An unoptimized build needs
/// several times more stack for each level, so it refuses deep nesting sooner instead of
/// overflowing a thread's stack, which is often no larger than 2 MiB.
const MAX_STACK: usize = 1024 * 1024;

/// An address inside the caller's stack frame.
#[inline(never)]
pub(crate) fn stack_position() -> usize {
    let marker = 0_u8;
    std::ptr::from_ref(&marker).addr()
}

/// An operator token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    AndIf,
    OrIf,
    DSemi,
    SemiAnd,
    DSemiAnd,
    Semi,
    Amp,
    Pipe,
    PipeAmp,
    LParen,
    RParen,
    Less,
    Great,
    DGreat,
    DLess,
    DLessDash,
    TLess,
    LessAnd,
    GreatAnd,
    LessGreat,
    Clobber,
    AndGreat,
    AndDGreat,
}

impl Op {
    pub(crate) fn is_redirect(self) -> bool {
        !matches!(
            self,
            Op::AndIf
                | Op::OrIf
                | Op::DSemi
                | Op::SemiAnd
                | Op::DSemiAnd
                | Op::Semi
                | Op::Amp
                | Op::Pipe
                | Op::PipeAmp
                | Op::LParen
                | Op::RParen
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) enum TokenKind {
    /// A word, and how it splits into an assignment if it has the form of one.
    Word(Word, Option<AssignPrefix>),
    Op(Op),
    /// Digits directly before a redirection operator.
    IoNumber(u32),
    /// `{name}` directly before a redirection operator.
    IoVar(Span),
    Newline,
    Eof,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) span: Span,
}

/// The `name=`, `name+=` or `name[subscript]=` at the start of a word.
#[derive(Debug, Clone)]
pub(crate) struct AssignPrefix {
    /// Empty for the `[key]=` of an array element.
    pub(crate) name: Span,
    pub(crate) subscript: Option<Word>,
    pub(crate) append: bool,
    /// The index of the first word part that belongs to the value.
    pub(crate) value_part: usize,
    /// The offset where the value starts.
    pub(crate) value_start: usize,
}

/// A here-document whose body starts after the next newline.
#[derive(Debug)]
pub(crate) struct PendingHereDoc {
    pub(crate) index: usize,
    pub(crate) strip_tabs: bool,
    /// The delimiter after quote removal.
    pub(crate) delimiter: Vec<u8>,
}

/// Where the next word stands in its command, as far as the lexer can tell without the grammar.
///
/// Like bash, the lexer lets the subscript of an assignment hold blanks, as in `a[i + 1]=x`,
/// only where an assignment can stand. Elsewhere the same text is several words. At the start
/// of a command it can hold any character, and the word goes on to the bracket that closes it
/// also when no assignment follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Position {
    /// Before the command name.
    CommandStart,
    /// Among the arguments of a builtin that takes assignments.
    Declaration,
    /// Among the arguments of any other command.
    Args,
    /// Among the patterns of a `case` clause, where nothing is an assignment.
    Pattern,
}

/// What came before the name of a command, as far as it decides whether the next word can be
/// an alias. In bash a redirection behind an assignment ends that for the whole command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prefixes {
    /// Nothing, or only redirections.
    Open,
    /// An assignment, and no redirection since.
    Assigned,
    /// An assignment and then a redirection.
    Closed,
}

/// What the text after `((` turns out to be.
pub(crate) enum ArithScan {
    /// An arithmetic expression that ends before the `))` at this offset.
    Arith(usize),
    /// Not arithmetic: the parenthesis at this offset closes the expression and no second
    /// one follows. bash reads `((a); b)` as nested subshells.
    Command(usize),
    /// Nothing closes the expression.
    Open,
}

/// What ends a run of word parts and which characters are special in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// An ordinary word, ended by a metacharacter.
    Normal,
    /// The right-hand side of `=~`: parentheses nest and metacharacters are literal.
    Regex,
    /// Inside double quotes.
    DoubleQuote,
    /// Inside double quotes in the operand of an expansion that is itself in double quotes or
    /// in a here-document. As in bash, a backslash quotes any character there.
    OperandQuote,
    /// The operand of a parameter expansion operator, ended by `}` or by `stop`.
    Param {
        quoting: Quoting,
        stop: Option<Stop>,
    },
    /// An arithmetic expression.
    Arith(ArithEnd),
    /// The text of a prompt: as inside double quotes, except that a double quote stands for
    /// itself, and so ended only by the parser's input limit.
    Prompt,
    /// The body of an unquoted here-document, ended by the parser's input limit.
    HereDoc,
}

/// What ends the first of the two operands that some operators of parameter expansions take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// A colon that is not one of a conditional expression.
    Colon,
    /// Any slash.
    Slash,
    /// A slash that is not the first character of the operand.
    LaterSlash,
}

/// What a scan for the end of something does where the text ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AtEnd {
    /// It waits for more of the text, since nothing can be read without what it looks for.
    Wait,
    /// It stops, since the end may be one that does not matter.
    Stop,
}

/// Where the subscript of a parameter expansion ends.
enum SubscriptEnd {
    /// At the bracket at this offset.
    At(usize),
    /// Nowhere: the expansion ends before it.
    Missing,
    /// Nowhere up to the end of the input.
    Endless,
}

/// What quotes mean in the operand of a parameter expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quoting {
    /// They quote, as outside double quotes.
    Open,
    /// The expansion is in double quotes: a single quote stands for itself, and `$'...'` and
    /// `$"..."` quote. A brace between two single quotes does not end the expansion, except in
    /// POSIX mode, where `$'` stands for itself too.
    Double,
    /// The expansion is in the body of a here-document, or between single quotes that stand for
    /// themselves: as `Double`, but `$'` stands for itself.
    Text,
}

/// What single quotes that stand for themselves do to a brace between two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SingleQuotes {
    /// It does not end the expansion.
    Hide,
    /// Nothing: this is how POSIX mode reads them, and apostrophes.
    Ignore,
}

/// What a scan for the end of an expansion is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Around {
    /// The operand of an expansion.
    Operand(Quoting),
    /// Double quotes.
    Quotes,
    /// Two single quotes that stand for themselves and hide what is between them. The first one
    /// is at this offset.
    Hidden(usize),
}

/// A scan for the brace that ends an expansion.
#[derive(Debug, Clone)]
struct BraceScan {
    index: usize,
    /// What is around the place where the scan is, from the outside to the inside.
    outer: Vec<Around>,
    current: Around,
    /// How single quotes are read, or `None` while that is open.
    single_quotes: Option<SingleQuotes>,
    /// Whether a subscript goes on to the end of the input.
    endless: bool,
}

/// Where a [`BraceScan`] stands.
enum BraceStep {
    /// Somewhere before the brace.
    Inside,
    /// At a single quote that could hide something.
    Quote,
    /// Behind the brace, at this offset.
    Closed(usize),
    /// At the end of the text.
    Stuck,
}

/// What reading single quotes as apostrophes has come to.
enum Apostrophes {
    Operand(BraceScan),
    /// The expansion ends at `close`. The string around it goes on at `index`, in this many
    /// expansions.
    Behind {
        close: usize,
        index: usize,
        braces: u32,
        /// Whether the quote that would hide the brace is behind a letter.
        in_word: bool,
    },
    /// Nothing that makes sense.
    Lost,
}

/// Where an expansion ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Brace {
    /// Before this offset, with single quotes read like this if there are any that count.
    Before(usize, Option<SingleQuotes>),
    /// The scan found no end. What reads the expansion may.
    Unknown,
    /// Nowhere.
    Missing,
}

/// What ends an arithmetic expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArithEnd {
    /// An unbalanced `)`.
    Paren,
    /// An unbalanced `]`.
    Bracket,
    /// An unbalanced `]`, or any `}`: the subscript of a parameter expansion, which cannot
    /// reach past the brace that closes the expansion.
    Subscript,
    /// An unbalanced `)` or a `;` outside parentheses, as in the header of a C-style `for`.
    Section,
    /// An unbalanced `]`, or what ends a command: the subscript of an assignment. Quotes
    /// are quotes here, as in `a['x y']=1`.
    Assign(SubscriptText),
}

/// Which characters the subscript of an assignment can hold as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubscriptText {
    /// Those of an ordinary word.
    Word,
    /// Also blanks, parentheses and redirection characters.
    Spaced,
    /// All of them.
    Any,
}

enum Backslash {
    /// Backslash-newline, which is removed.
    Continuation,
    /// A quoted character of this many bytes.
    Escape(usize),
    /// A backslash that stands for itself.
    Literal,
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_name_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_special_param(byte: u8) -> bool {
    matches!(byte, b'@' | b'*' | b'#' | b'?' | b'-' | b'$' | b'!')
}

fn is_meta(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t' | b'\n' | b'|' | b'&' | b';' | b'(' | b')' | b'<' | b'>'
    )
}

fn test_kind(byte: Option<u8>) -> Option<TestKind> {
    match byte? {
        b'-' => Some(TestKind::Default),
        b'=' => Some(TestKind::Assign),
        b'?' => Some(TestKind::Error),
        b'+' => Some(TestKind::Alternative),
        _ => None,
    }
}

/// The length of the UTF-8 sequence that starts with `lead`.
fn char_len(lead: u8) -> usize {
    match lead {
        0x00..=0xbf => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xff => 4,
    }
}

impl<S: Text> Parser<S> {
    pub(crate) fn cur(&self) -> Option<u8> {
        self.at(0)
    }

    pub(crate) fn at(&self, ahead: usize) -> Option<u8> {
        let index = self.pos + ahead;
        (index < self.end).then(|| self.text.byte(index))
    }

    fn byte(&self, index: usize) -> Option<u8> {
        (index < self.end).then(|| self.text.byte(index))
    }

    /// The byte at `index`. Where the text ends, this does what `at_end` says.
    #[inline]
    fn byte_or(&mut self, index: usize, at_end: AtEnd) -> Option<u8> {
        while index >= self.end {
            if at_end == AtEnd::Stop || !self.grow(None) {
                return None;
            }
        }
        Some(self.text.byte(index))
    }

    pub(crate) fn fail<T>(&self, span: Span, kind: ParseErrorKind) -> Result<T> {
        let at_end = span.start as usize >= self.text.len();
        Err(ParseError { span, kind, at_end })
    }

    pub(crate) fn fail_here<T>(&self, expected: &'static str) -> Result<T> {
        let end = (self.pos + self.cur().map_or(0, char_len)).min(self.end);
        self.fail(
            Span::new(self.pos, end),
            ParseErrorKind::Unexpected(expected),
        )
    }

    pub(crate) fn unterminated<T>(&self, start: usize, construct: &'static str) -> Result<T> {
        self.fail(
            Span::new(start, self.end),
            ParseErrorKind::Unterminated(construct),
        )
    }

    /// Runs `parse` one nesting level down, failing when the limit is reached.
    pub(crate) fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let stack_used = self.stack_base.abs_diff(stack_position());
        if self.depth >= MAX_DEPTH || stack_used > MAX_STACK {
            return self.fail(
                Span::new(self.pos, self.pos),
                ParseErrorKind::NestingTooDeep,
            );
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    /// Runs `parse` on the source between `start` and `end` and checks that it consumed all of it.
    pub(crate) fn within<T>(
        &mut self,
        start: usize,
        end: usize,
        parse: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let outer_end = mem::replace(&mut self.end, end);
        self.pos = start;
        let result = parse(self);
        let stopped_early = self.pos != end;
        self.end = outer_end;
        let value = result?;
        if stopped_early {
            return self.fail_here("the end of the expression");
        }
        Ok(value)
    }

    /// Skips the backslash and the line break at the current position, and waits for the line that
    /// is joined there.
    fn skip_continuation(&mut self) {
        self.pos += 2;
        if self.pos == self.end {
            self.grow(None);
        }
    }

    /// Skips blanks, line continuations and a comment.
    pub(crate) fn skip_blanks(&mut self) {
        loop {
            match self.cur() {
                Some(b' ' | b'\t') => self.pos += 1,
                Some(b'\\') if self.at(1) == Some(b'\n') => self.skip_continuation(),
                Some(b'#') => {
                    let rest = self.text.slice(self.pos..self.end);
                    self.pos += memchr(b'\n', rest).unwrap_or(rest.len());
                }
                _ => break,
            }
        }
    }

    pub(crate) fn lex_token(&mut self) -> Result<Token> {
        if self.text.can_grow() {
            self.skip_blanks();
            while self.cur().is_none() && self.grow(None) {
                self.skip_blanks();
            }
        }
        let token = S::lex(self)?;
        self.track_position(&token);
        Ok(token)
    }

    /// Waits for more of the text, as [`Text::grow`] does, if it may go on where the input ends. It
    /// does not go on within a part of it. Returns whether there was any.
    ///
    /// Whoever needs what follows calls this where it is, and goes on from there. Nothing is read
    /// again, so a word that is quoted over many lines takes no more time than many words.
    pub(crate) fn grow(&mut self, closer: Option<u8>) -> bool {
        let grown = self.text.can_grow() && self.end == self.text.len() && self.text.grow(closer);
        if grown {
            self.end = self.text.len();
        }
        grown
    }

    /// Updates what the lexer knows about where the next word stands in its command.
    ///
    /// Only the grammar knows where a reserved word is one: see [`Parser::start_command`].
    fn track_position(&mut self, token: &Token) {
        match &token.kind {
            // The elements of an array and the bracket behind them are a part of the word.
            _ if self.array => {}
            _ if self.position == Position::Pattern => {
                if matches!(token.kind, TokenKind::Op(Op::RParen)) {
                    self.position = Position::CommandStart;
                    self.prefixes = Prefixes::Open;
                }
            }
            TokenKind::Word(word, prefix) => {
                if mem::take(&mut self.redirect_target) {
                    return;
                }
                if self.position != Position::CommandStart {
                    return;
                }
                if prefix.is_none() {
                    let declares = DECLARATION_BUILTINS.contains(&plain_word(word, &self.text));
                    self.position = if declares {
                        Position::Declaration
                    } else {
                        Position::Args
                    };
                } else if self.prefixes == Prefixes::Open {
                    self.prefixes = Prefixes::Assigned;
                }
            }
            TokenKind::Op(op) if op.is_redirect() => {
                self.redirect_target = true;
                if self.prefixes == Prefixes::Assigned {
                    self.prefixes = Prefixes::Closed;
                }
            }
            TokenKind::Op(_) | TokenKind::Newline => {
                self.position = Position::CommandStart;
                self.prefixes = Prefixes::Open;
                self.redirect_target = false;
            }
            TokenKind::IoNumber(_) | TokenKind::IoVar(_) | TokenKind::Eof => {}
        }
    }

    pub(crate) fn lex_untracked(&mut self) -> Result<Token> {
        self.skip_blanks();
        let start = self.pos;
        let token = |parser: &Self, kind| {
            Ok(Token {
                kind,
                span: Span::new(start, parser.pos),
            })
        };
        let Some(byte) = self.cur() else {
            return token(self, TokenKind::Eof);
        };
        if byte == b'\n' {
            self.pos += 1;
            let end = self.pos;
            self.read_heredoc_bodies()?;
            return Ok(Token {
                kind: TokenKind::Newline,
                span: Span::new(start, end),
            });
        }
        if self.regex {
            return self.lex_word();
        }
        if matches!(byte, b'<' | b'>') && self.at(1) == Some(b'(') && !self.cond {
            return self.lex_word();
        }
        if let Some((op, len)) = self.operator() {
            self.pos += len;
            return token(self, TokenKind::Op(op));
        }
        if !self.cond {
            if byte.is_ascii_digit() {
                let digits = self
                    .text
                    .slice(start..self.end)
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count();
                // Digits are text.
                let number = std::str::from_utf8(self.text.slice(start..start + digits))
                    .unwrap_or_default()
                    .parse();
                if let (Some(b'<' | b'>'), Ok(number)) = (self.byte(start + digits), number)
                    && !S::separates(self, start + digits)?
                {
                    self.pos += digits;
                    return token(self, TokenKind::IoNumber(number));
                }
            } else if byte == b'{' {
                let mut name = self.name_len(start + 1);
                // An element of an array can hold the descriptor as well.
                if name > 0 && self.byte(start + 1 + name) == Some(b'[') {
                    let subscript = self
                        .text
                        .slice(start + 2 + name..self.end)
                        .iter()
                        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                        .count();
                    if subscript > 0 && self.byte(start + 2 + name + subscript) == Some(b']') {
                        name += subscript + 2;
                    }
                }
                if name > 0
                    && self.byte(start + 1 + name) == Some(b'}')
                    && matches!(self.byte(start + 2 + name), Some(b'<' | b'>'))
                    && !S::separates(self, start + 2 + name)?
                {
                    self.pos += name + 2;
                    return token(
                        self,
                        TokenKind::IoVar(Span::new(start + 1, start + 1 + name)),
                    );
                }
            }
        }
        self.lex_word()
    }

    /// The operator at the current position and its length.
    fn operator(&self) -> Option<(Op, usize)> {
        let (first, second, third) = (self.cur()?, self.at(1), self.at(2));
        if self.cond {
            // Inside [[ ]] the angle brackets compare strings; they never start a redirection.
            return Some(match (first, second) {
                (b'&', Some(b'&')) => (Op::AndIf, 2),
                (b'|', Some(b'|')) => (Op::OrIf, 2),
                (b'(', _) => (Op::LParen, 1),
                (b')', _) => (Op::RParen, 1),
                (b'<', _) => (Op::Less, 1),
                (b'>', _) => (Op::Great, 1),
                (b'&', _) => (Op::Amp, 1),
                (b'|', _) => (Op::Pipe, 1),
                (b';', _) => (Op::Semi, 1),
                _ => return None,
            });
        }
        Some(match (first, second, third) {
            (b'&', Some(b'&'), _) => (Op::AndIf, 2),
            (b'&', Some(b'>'), Some(b'>')) => (Op::AndDGreat, 3),
            (b'&', Some(b'>'), _) => (Op::AndGreat, 2),
            (b'&', ..) => (Op::Amp, 1),
            (b'|', Some(b'|'), _) => (Op::OrIf, 2),
            (b'|', Some(b'&'), _) => (Op::PipeAmp, 2),
            (b'|', ..) => (Op::Pipe, 1),
            (b';', Some(b';'), Some(b'&')) => (Op::DSemiAnd, 3),
            (b';', Some(b';'), _) => (Op::DSemi, 2),
            (b';', Some(b'&'), _) => (Op::SemiAnd, 2),
            (b';', ..) => (Op::Semi, 1),
            (b'(', ..) => (Op::LParen, 1),
            (b')', ..) => (Op::RParen, 1),
            (b'<', Some(b'<'), Some(b'<')) => (Op::TLess, 3),
            (b'<', Some(b'<'), Some(b'-')) => (Op::DLessDash, 3),
            (b'<', Some(b'<'), _) => (Op::DLess, 2),
            (b'<', Some(b'&'), _) => (Op::LessAnd, 2),
            (b'<', Some(b'>'), _) => (Op::LessGreat, 2),
            (b'<', ..) => (Op::Less, 1),
            (b'>', Some(b'>'), _) => (Op::DGreat, 2),
            (b'>', Some(b'&'), _) => (Op::GreatAnd, 2),
            (b'>', Some(b'|'), _) => (Op::Clobber, 2),
            (b'>', ..) => (Op::Great, 1),
            _ => return None,
        })
    }

    fn lex_word(&mut self) -> Result<Token> {
        let start = self.pos;
        let mut parts = Vec::new();
        let (mode, assign) = if mem::take(&mut self.regex) {
            (Mode::Regex, None)
        } else {
            (Mode::Normal, self.assignment_prefix(&mut parts)?)
        };
        self.word_parts(mode, &mut parts)?;
        if self.pos == start {
            return self.fail_here("a word");
        }
        let span = Span::new(start, self.pos);
        Ok(Token {
            kind: TokenKind::Word(Word { span, parts }, assign),
            span,
        })
    }

    /// The length of the identifier at `index`, or 0.
    fn name_len(&self, index: usize) -> usize {
        match self.byte(index) {
            Some(byte) if is_name_start(byte) => {
                1 + self
                    .text
                    .slice(index + 1..self.end)
                    .iter()
                    .take_while(|byte| is_name_char(**byte))
                    .count()
            }
            _ => 0,
        }
    }

    /// The length of the parameter at `index` inside braces: a name, a number or a special
    /// parameter. Returns 0 when there is none.
    fn param_len(&self, index: usize) -> usize {
        match self.byte(index) {
            Some(byte) if byte.is_ascii_digit() => self
                .text
                .slice(index..self.end)
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count(),
            Some(byte) if is_special_param(byte) => 1,
            _ => self.name_len(index),
        }
    }

    /// Recognizes an assignment prefix at the current position and pushes its word parts.
    ///
    /// Leaves the position untouched when the word does not start like an assignment.
    fn assignment_prefix(&mut self, parts: &mut Vec<WordPart>) -> Result<Option<AssignPrefix>> {
        if self.cond || self.position == Position::Pattern {
            return Ok(None);
        }
        let start = self.pos;
        let name_end = start + self.name_len(start);
        if name_end == start && !(self.array && self.cur() == Some(b'[')) {
            return Ok(None);
        }
        let mut index = name_end;
        let mut brackets = None;
        if self.byte(index) == Some(b'[') {
            // A redirection target is never an assignment.
            let position = if self.redirect_target {
                Position::Args
            } else {
                self.position
            };
            let to_the_bracket = if self.array {
                name_end == start
            } else {
                position == Position::CommandStart
            };
            let (word, close) = if to_the_bracket {
                self.bracketed_subscript(index)?
            } else {
                let text = if self.array || position == Position::Declaration {
                    SubscriptText::Spaced
                } else {
                    SubscriptText::Word
                };
                let Some(subscript) = self.assignment_subscript(index + 1, text)? else {
                    return Ok(None);
                };
                subscript
            };
            if to_the_bracket && !self.assigns_after(close) {
                // The word is an ordinary one, and goes on behind the bracket.
                parts.push(literal(start, index + 1));
                parts.extend(word.parts);
                parts.push(literal(close, close + 1));
                self.pos = close + 1;
                return Ok(None);
            }
            brackets = Some((index + 1, close, word));
            index = close + 1;
        }
        let append = self.byte(index) == Some(b'+');
        index += usize::from(append);
        if self.byte(index) != Some(b'=') || (name_end == start && brackets.is_none()) {
            return Ok(None);
        }
        let value_start = index + 1;

        let subscript = if let Some((open, close, word)) = brackets {
            parts.push(literal(start, open));
            // The word keeps a copy of these parts, for when it turns out to be an argument.
            parts.extend(word.parts.iter().cloned());
            parts.push(literal(close, value_start));
            Some(word)
        } else {
            parts.push(literal(start, value_start));
            None
        };
        self.pos = value_start;
        Ok(Some(AssignPrefix {
            name: Span::new(start, name_end),
            subscript,
            append,
            value_part: parts.len(),
            value_start,
        }))
    }

    /// Whether `=` or `+=` follows the bracket at `close`.
    fn assigns_after(&self, close: usize) -> bool {
        let after = close + 1 + usize::from(self.byte(close + 1) == Some(b'+'));
        self.byte(after) == Some(b'=')
    }

    /// Lexes what is between the bracket at `open` and the one that closes it, for a word
    /// that nothing ends before that. Returns it and the offset of the closing bracket. The
    /// lexer stands where it stood.
    fn bracketed_subscript(&mut self, open: usize) -> Result<(Word, usize)> {
        let start = mem::replace(&mut self.pos, open + 1);
        let word = self.word(Mode::Arith(ArithEnd::Assign(SubscriptText::Any)))?;
        let close = mem::replace(&mut self.pos, start);
        if self.byte(close) != Some(b']') {
            return self.unterminated(open, "subscript");
        }
        Ok((word, close))
    }

    /// Lexes the subscript of an assignment, which opens just before `open`.
    ///
    /// Returns the subscript and the offset of its `]`, or `None` when the text is not the
    /// start of an assignment. The lexer stands where it stood either way.
    ///
    /// The subscript is lexed as it will be read, and not searched for by a simpler scan: a
    /// scan that disagreed with the lexer about a quote would let text far behind the word
    /// decide how the word is read.
    fn assignment_subscript(
        &mut self,
        open: usize,
        text: SubscriptText,
    ) -> Result<Option<(Word, usize)>> {
        if self.failed_subscripts.contains(&open) {
            return Ok(None);
        }
        let start = self.pos;
        let (heredocs, pending) = (self.heredocs.len(), self.pending.len());
        let last_end = self.last_end;
        self.pos = open;
        let result = self.word(Mode::Arith(ArithEnd::Assign(text)));
        let close = self.pos;
        self.pos = start;
        match result {
            Ok(word) if self.byte(close) == Some(b']') => {
                if self.assigns_after(close) {
                    return Ok(Some((word, close)));
                }
            }
            Err(error) if error.kind == ParseErrorKind::NestingTooDeep => return Err(error),
            Ok(_) | Err(_) => {}
        }
        // The text is lexed again as an ordinary word, where it fails again if it is wrong.
        // Remembering the failure keeps nested attempts from doubling the work at each level.
        self.heredocs.truncate(heredocs);
        self.pending.truncate(pending);
        self.peeked = None;
        self.last_end = last_end;
        self.failed_subscripts.insert(open);
        Ok(None)
    }

    /// Returns the index of the quote that closes a `$'` string whose content starts at `from`.
    fn skip_ansi_c(&mut self, from: usize, at_end: AtEnd) -> Option<usize> {
        let mut index = from;
        loop {
            match self.byte_or(index, at_end)? {
                b'\'' => return Some(index),
                b'\\' => index += 2,
                _ => index += 1,
            }
        }
    }

    /// Returns the index of the parenthesis that closes one opened just before `from`.
    fn skip_parens(&mut self, from: usize, at_end: AtEnd) -> Option<usize> {
        let mut depth = 0_u32;
        let mut index = from;
        loop {
            match self.byte_or(index, at_end)? {
                b'(' => depth += 1,
                b')' if depth == 0 => return Some(index),
                b')' => depth -= 1,
                b'\\' => index += 1,
                b'$' if self.byte(index + 1) == Some(b'\'') => {
                    index = self.skip_ansi_c(index + 2, at_end)?;
                }
                quote @ (b'\'' | b'"' | b'`') => {
                    index = self.skip_quoted(index + 1, quote, at_end)?;
                }
                _ => {}
            }
            index += 1;
        }
    }

    /// Returns the index of the `quote` that closes a string whose content starts at `from`.
    fn skip_quoted(&mut self, from: usize, quote: u8, at_end: AtEnd) -> Option<usize> {
        let mut index = from;
        loop {
            match self.byte_or(index, at_end)? {
                byte if byte == quote => return Some(index),
                b'\\' if quote != b'\'' => index += 1,
                _ => {}
            }
            index += 1;
        }
    }

    /// Decides whether the text at `from`, which follows `((`, is an arithmetic expression.
    ///
    /// The answer depends only on the text up to the offset it returns, and one byte more.
    pub(crate) fn arith_scan(&mut self, from: usize) -> ArithScan {
        let mut depth = 0_u32;
        let mut index = from;
        loop {
            let Some(byte) = self.byte_or(index, AtEnd::Wait) else {
                return ArithScan::Open;
            };
            match byte {
                b'(' => depth += 1,
                b')' if depth == 0 && self.byte(index + 1) == Some(b')') => {
                    return ArithScan::Arith(index);
                }
                b')' if depth == 0 => return ArithScan::Command(index),
                b')' => depth -= 1,
                b'\\' => index += 1,
                b'$' if self.byte(index + 1) == Some(b'\'') => {
                    match self.skip_ansi_c(index + 2, AtEnd::Wait) {
                        Some(close) => index = close,
                        None => return ArithScan::Open,
                    }
                }
                quote @ (b'\'' | b'"') => match self.skip_quoted(index + 1, quote, AtEnd::Wait) {
                    Some(close) => index = close,
                    None => return ArithScan::Open,
                },
                _ => {}
            }
            index += 1;
        }
    }

    /// Checks that a construct that began with `((` at `start` and has just been parsed as
    /// commands reaches past the text [`Self::arith_scan`] looked at, up to `seen`.
    ///
    /// The scan does not know comments, backquotes or here-documents, so the commands can end
    /// before the parenthesis it stopped at. The reading of the construct would then hang on
    /// text that follows it, and no reading is safe.
    pub(crate) fn check_scan(&self, start: usize, seen: usize) -> Result<()> {
        if self.pos > seen + 1 {
            Ok(())
        } else {
            let span = Span::new(start, self.pos);
            self.fail(
                span,
                ParseErrorKind::Unexpected("an arithmetic expression or nested commands"),
            )
        }
    }

    /// Lexes word parts in `mode` from the current position into a word.
    pub(crate) fn word(&mut self, mode: Mode) -> Result<Word> {
        let start = self.pos;
        let mut parts = Vec::new();
        self.word_parts(mode, &mut parts)?;
        Ok(Word {
            span: Span::new(start, self.pos),
            parts,
        })
    }

    fn word_parts(&mut self, mode: Mode, parts: &mut Vec<WordPart>) -> Result<()> {
        self.nested(|parser| parser.word_parts_at_depth(mode, parts))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one loop dispatching on the mode and the next byte"
    )]
    fn word_parts_at_depth(&mut self, mode: Mode, parts: &mut Vec<WordPart>) -> Result<()> {
        let word_start = self.pos;
        let mut literal = self.pos;
        // Nesting of parentheses or brackets that belong to the word itself.
        let mut depth = 0_u32;

        let in_double = matches!(
            mode,
            Mode::Param {
                quoting: Quoting::Double,
                ..
            }
        );
        let in_operand = in_double
            || matches!(
                mode,
                Mode::Param {
                    quoting: Quoting::Text,
                    ..
                }
            );
        // In the word of an expansion that is in quotes, also between double quotes there.
        let in_word = in_operand || mode == Mode::OperandQuote;
        let quotes = matches!(
            mode,
            Mode::Normal
                | Mode::Regex
                | Mode::Param {
                    quoting: Quoting::Open,
                    ..
                }
                | Mode::Arith(ArithEnd::Assign(_))
        );

        // The last of the single quotes that stand for themselves and have a partner.
        let mut single_end = 0;
        loop {
            let Some(byte) = self.cur() else {
                // Nothing but what closes them ends these.
                let goes_on = match mode {
                    Mode::DoubleQuote | Mode::OperandQuote | Mode::Arith(_) => true,
                    Mode::Normal | Mode::Regex => depth > 0,
                    Mode::Param { .. } | Mode::Prompt | Mode::HereDoc => false,
                };
                if goes_on && self.grow(None) {
                    continue;
                }
                break;
            };
            let start = self.pos;
            match mode {
                Mode::Normal if depth > 0 => match byte {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                },
                Mode::Normal => {
                    if matches!(byte, b'<' | b'>') && self.at(1) == Some(b'(') {
                        self.flush(mode, parts, literal, start);
                        let direction = if byte == b'<' {
                            ProcessDirection::In
                        } else {
                            ProcessDirection::Out
                        };
                        self.pos += 2;
                        let list = self.nested_list(start, "process substitution")?;
                        parts.push(WordPart {
                            span: Span::new(start, self.pos),
                            kind: WordPartKind::ProcessSubst(direction, list),
                        });
                        literal = self.pos;
                        continue;
                    }
                    if is_meta(byte) {
                        break;
                    }
                    if (self.extglob || self.cond)
                        && matches!(byte, b'?' | b'*' | b'+' | b'@' | b'!')
                        && self.at(1) == Some(b'(')
                        && !S::separates(self, start + 1)?
                    {
                        depth = 1;
                        self.pos += 2;
                        continue;
                    }
                }
                Mode::Regex => match byte {
                    b'(' => depth += 1,
                    b')' | b' ' | b'\t' | b'\n' if depth == 0 => break,
                    b')' => depth -= 1,
                    _ => {}
                },
                Mode::DoubleQuote | Mode::OperandQuote => {
                    if byte == b'"' {
                        break;
                    }
                }
                Mode::Param { stop, quoting } => {
                    // Where quotes stand for themselves, only the scan for the brace knows
                    // whether this is the one.
                    if byte == b'}'
                        && (quoting == Quoting::Open
                            || self.brace.is_none_or(|brace| brace <= start))
                    {
                        break;
                    }
                    match (stop, byte) {
                        // The colon of a conditional expression does not separate the offset
                        // from the length.
                        (Some(Stop::Colon), b'?') => depth += 1,
                        (Some(Stop::Colon), b':') if depth == 0 => break,
                        (Some(Stop::Colon), b':') => depth -= 1,
                        (Some(Stop::Slash), b'/') => break,
                        (Some(Stop::LaterSlash), b'/') if !parts.is_empty() || literal < start => {
                            break;
                        }
                        _ => {}
                    }
                }
                Mode::Arith(end) => {
                    let (open, close) = match end {
                        ArithEnd::Bracket | ArithEnd::Subscript | ArithEnd::Assign(_) => {
                            (b'[', b']')
                        }
                        ArithEnd::Paren | ArithEnd::Section => (b'(', b')'),
                    };
                    let ends = match end {
                        ArithEnd::Assign(SubscriptText::Word) => is_meta(byte),
                        ArithEnd::Assign(SubscriptText::Spaced) => {
                            // The quotes in a comment are none.
                            matches!(byte, b'\n' | b';' | b'&' | b'|')
                                || byte == b'#' && self.is_behind_blank(word_start, start)
                        }
                        _ => false,
                    };
                    if ends {
                        break;
                    }
                    if byte == b'}' && end == ArithEnd::Subscript {
                        break;
                    } else if byte == open {
                        depth += 1;
                    } else if byte == close {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    } else if byte == b';' && depth == 0 && end == ArithEnd::Section {
                        break;
                    }
                }
                Mode::Prompt | Mode::HereDoc => {}
            }

            let kind = match byte {
                // More input always completes this: the next character is quoted, or a line
                // break joins the next line. Printing it back would need that line break.
                b'\\' if mode == Mode::Normal && self.pos + 1 == self.text.len() => {
                    return self.unterminated(start, "backslash escape");
                }
                b'\\' if in_operand && self.at(1) == Some(b'\'') && start + 1 != single_end => {
                    self.pos += 2;
                    continue;
                }
                b'\\' => match self.backslash(mode) {
                    Backslash::Continuation => {
                        self.flush(mode, parts, literal, start);
                        self.skip_continuation();
                        literal = self.pos;
                        continue;
                    }
                    Backslash::Escape(len) => {
                        self.pos = (start + 1 + len).min(self.end);
                        Some(WordPartKind::Escaped)
                    }
                    Backslash::Literal => None,
                },
                b'\'' if quotes => {
                    let mut from = start + 1;
                    let close = loop {
                        if let Some(found) = memchr(b'\'', self.text.slice(from..self.end)) {
                            break from + found;
                        }
                        from = self.end;
                        if !self.grow(Some(b'\'')) {
                            return self.unterminated(start, "single quote");
                        }
                    };
                    self.pos = close + 1;
                    Some(WordPartKind::SingleQuoted)
                }
                b'"' if !matches!(mode, Mode::Prompt | Mode::HereDoc) => {
                    self.pos += 1;
                    let inner = if in_operand {
                        Mode::OperandQuote
                    } else {
                        Mode::DoubleQuote
                    };
                    Some(WordPartKind::DoubleQuoted(
                        self.double_quoted(start, inner)?,
                    ))
                }
                b'\'' if in_operand && start > single_end && self.hides() => {
                    let end = self.brace.unwrap_or(self.end);
                    if let Some(length) = memchr(b'\'', self.text.slice(start + 1..end)) {
                        single_end = start + 1 + length;
                    }
                    None
                }
                b'$' if mode == Mode::Normal
                    && self.at(1) == Some(b'(')
                    && S::separates(self, start + 1)? =>
                {
                    None
                }
                b'$' => {
                    let quoting = match mode {
                        Mode::Prompt => Quoting::Double,
                        Mode::DoubleQuote | Mode::OperandQuote => self.quoting_in_quotes(),
                        Mode::HereDoc => Quoting::Text,
                        // Single quotes hide `$'` too, also if they only come behind the brace.
                        Mode::Param {
                            quoting: Quoting::Double,
                            ..
                        } if start < single_end => Quoting::Text,
                        Mode::Param { quoting, .. } => quoting,
                        Mode::Normal | Mode::Regex | Mode::Arith(_) => Quoting::Open,
                    };
                    let before = (self.heredocs.len(), self.pending.len(), self.last_end);
                    match self.dollar(quoting, quotes || in_double && start >= single_end) {
                        // What a here-document holds matters only once it is expanded.
                        Err(error)
                            if mode == Mode::HereDoc
                                && error.kind != ParseErrorKind::NestingTooDeep =>
                        {
                            self.give_up_to(self.end, before);
                            Some(WordPartKind::BadSubstitution)
                        }
                        // Single quotes can hide the start of an expansion and not its end, as in
                        // `"${x:+'}$x${x:+'}"`. That does not matter either if the word is not used.
                        Err(ParseError {
                            kind: ParseErrorKind::Unterminated(_),
                            ..
                        }) if let (true, Some(brace)) = (in_word, self.brace) => {
                            self.give_up_to(brace, before);
                            Some(WordPartKind::BadSubstitution)
                        }
                        found => found?,
                    }
                }
                b'`' => {
                    let mut index = start + 1;
                    loop {
                        match memchr2(b'`', b'\\', self.text.slice(index.min(self.end)..self.end)) {
                            None => {
                                index = index.max(self.end);
                                if !self.grow(Some(b'`')) {
                                    return self.unterminated(start, "backquote");
                                }
                            }
                            Some(found) if self.text.byte(index + found) == b'`' => {
                                self.pos = index + found + 1;
                                break;
                            }
                            Some(found) => index += found + 2,
                        }
                    }
                    Some(WordPartKind::Backquote)
                }
                _ => None,
            };
            match kind {
                Some(kind) => {
                    self.flush(mode, parts, literal, start);
                    let span = Span::new(start, self.pos);
                    self.text.note(span, &kind, mode);
                    parts.push(WordPart { span, kind });
                    literal = self.pos;
                }
                None => self.pos = start + 1,
            }
        }

        if depth > 0 && mode == Mode::Normal {
            return self.unterminated(word_start, "pattern group");
        }
        self.flush(mode, parts, literal, self.pos);
        Ok(())
    }

    /// Ends the plain text from `from` up to `to`, if there is any.
    fn flush(&mut self, mode: Mode, parts: &mut Vec<WordPart>, from: usize, to: usize) {
        if from < to {
            let part = literal(from, to);
            self.text.note(part.span, &part.kind, mode);
            parts.push(part);
        }
    }

    /// Whether a blank is before `index`, in text that starts at `start`. Line breaks that join
    /// two lines are as good as not there.
    fn is_behind_blank(&self, start: usize, index: usize) -> bool {
        let mut end = index;
        while end >= start + 2 && self.text.slice(end - 2..end) == b"\\\n" {
            end -= 2;
        }
        end > start && matches!(self.text.byte(end - 1), b' ' | b'\t')
    }

    fn backslash(&self, mode: Mode) -> Backslash {
        let Some(next) = self.at(1) else {
            return Backslash::Literal;
        };
        if next == b'\n' {
            return Backslash::Continuation;
        }
        let escapable = match mode {
            Mode::DoubleQuote | Mode::Prompt => matches!(next, b'$' | b'`' | b'"' | b'\\'),
            Mode::HereDoc => matches!(next, b'$' | b'`' | b'\\'),
            Mode::Normal
            | Mode::Regex
            | Mode::OperandQuote
            | Mode::Param {
                quoting: Quoting::Open,
                ..
            }
            | Mode::Arith(_) => true,
            Mode::Param { .. } => matches!(next, b'$' | b'`' | b'"' | b'\\' | b'}'),
        };
        if escapable {
            Backslash::Escape(char_len(next))
        } else {
            Backslash::Literal
        }
    }

    /// Whether single quotes that stand for themselves hide braces.
    fn hides(&self) -> bool {
        !self.posix && self.single_quotes != Some(SingleQuotes::Ignore)
    }

    /// What quotes mean in the operand of an expansion between double quotes.
    fn quoting_in_quotes(&self) -> Quoting {
        if self.in_heredoc {
            Quoting::Text
        } else {
            Quoting::Double
        }
    }

    /// Lexes the content of a double-quoted string and its closing quote, in `mode`, which is
    /// one of the two for that.
    fn double_quoted(&mut self, open: usize, mode: Mode) -> Result<Vec<WordPart>> {
        let mut parts = Vec::new();
        if let (Mode::OperandQuote, Some(brace)) = (mode, self.brace) {
            let outer_end = mem::replace(&mut self.end, brace);
            let result = self.word_parts(mode, &mut parts);
            self.end = outer_end;
            result?;
            // Single quotes can hide that the closing quote is missing, as in `"${x:-'"'}"`. The
            // rest of the operand is quoted then, as in bash.
            self.pos += usize::from(self.pos < brace);
            return Ok(parts);
        }
        self.word_parts(mode, &mut parts)?;
        if self.cur() != Some(b'"') {
            return self.unterminated(open, "double quote");
        }
        self.pos += 1;
        Ok(parts)
    }

    /// Lexes `$(...)` and `$((...))` at the current position.
    fn dollar_paren(&mut self) -> Result<WordPartKind> {
        let start = self.pos;
        let scan = (self.at(2) == Some(b'(')).then(|| self.arith_scan(start + 3));
        match scan {
            Some(ArithScan::Arith(close)) => {
                let word = self.within(start + 3, close, |parser| {
                    parser.word(Mode::Arith(ArithEnd::Paren))
                })?;
                self.pos = close + 2;
                Ok(WordPartKind::Arith(word))
            }
            Some(ArithScan::Open) => self.unterminated(start, "arithmetic expansion"),
            Some(ArithScan::Command(seen)) => {
                self.pos += 2;
                let list = self.nested_list(start, "command substitution")?;
                self.check_scan(start, seen)?;
                Ok(WordPartKind::CommandSubst(list))
            }
            None => {
                self.pos += 2;
                let list = self.nested_list(start, "command substitution")?;
                Ok(WordPartKind::CommandSubst(list))
            }
        }
    }

    /// Lexes what follows a `$`. Returns `None`, without moving, when the dollar is literal.
    fn dollar(&mut self, quoting: Quoting, quotes: bool) -> Result<Option<WordPartKind>> {
        let start = self.pos;
        Ok(Some(match self.at(1) {
            Some(b'\'') if quotes && self.is_ansi_c(quoting) => {
                let mut index = start + 2;
                loop {
                    match memchr2(b'\'', b'\\', self.text.slice(index.min(self.end)..self.end)) {
                        None => {
                            index = index.max(self.end);
                            if !self.grow(Some(b'\'')) {
                                return self.unterminated(start, "single quote");
                            }
                        }
                        Some(found) if self.text.byte(index + found) == b'\'' => {
                            self.pos = index + found + 1;
                            break;
                        }
                        Some(found) => index += found + 2,
                    }
                }
                WordPartKind::AnsiC
            }
            Some(b'"') if quotes => {
                self.pos += 2;
                let inner = if quoting == Quoting::Open {
                    Mode::DoubleQuote
                } else {
                    Mode::OperandQuote
                };
                WordPartKind::Locale(self.double_quoted(start, inner)?)
            }
            Some(b'(') => self.dollar_paren()?,
            Some(b'[') => {
                self.pos += 2;
                let expression = self.word(Mode::Arith(ArithEnd::Bracket))?;
                if self.cur() != Some(b']') {
                    return self.unterminated(start, "arithmetic expansion");
                }
                self.pos += 1;
                WordPartKind::Arith(expression)
            }
            Some(b'{') => {
                let before = (self.heredocs.len(), self.pending.len(), self.last_end);
                // Like bash, find the closing brace first and read the content only up to
                // it, so that nothing behind the brace decides how the expansion is read.
                let brace = self.closing_brace(start + 2, quoting);
                let (close, single_quotes) = match (brace, self.brace) {
                    // The brace of the expansion around this one is not the one of this.
                    (Brace::Before(close, single_quotes), outer)
                        if outer.is_none_or(|outer| close <= outer) =>
                    {
                        (Some(close), single_quotes)
                    }
                    (Brace::Unknown, None) => (None, self.single_quotes),
                    _ => return self.unterminated(start, "parameter expansion"),
                };
                let outer = (self.end, self.brace, self.single_quotes);
                self.end = close.unwrap_or(self.end);
                self.brace = close.map(|close| close - 1);
                self.single_quotes = single_quotes;
                let result = self.braced_param(quoting);
                (self.end, self.brace, self.single_quotes) = outer;
                match (result, close) {
                    (Ok(param), _) => WordPartKind::Param(Box::new(param)),
                    // bash objects to the content only when it expands it.
                    (Err(error), Some(close)) if error.kind != ParseErrorKind::NestingTooDeep => {
                        self.give_up_to(close, before);
                        WordPartKind::BadSubstitution
                    }
                    (Err(error), None) if matches!(error.kind, ParseErrorKind::Unexpected(_)) => {
                        return self.unterminated(start, "parameter expansion");
                    }
                    (Err(error), _) => return Err(error),
                }
            }
            Some(byte) if is_name_start(byte) => {
                self.pos += 1 + self.name_len(start + 1);
                WordPartKind::Param(Box::new(Param {
                    name: Span::new(start + 1, self.pos),
                    indirect: false,
                    subscript: None,
                    op: None,
                }))
            }
            Some(byte) if byte.is_ascii_digit() || is_special_param(byte) => {
                self.pos += 2;
                WordPartKind::Param(Box::new(Param {
                    name: Span::new(start + 1, self.pos),
                    indirect: false,
                    subscript: None,
                    op: None,
                }))
            }
            _ => return Ok(None),
        }))
    }

    /// Goes on at `position` after an expansion could not be read, without what the attempt
    /// left behind. `before` is how many here-documents there were and were pending when it
    /// began, and where the last token had ended.
    fn give_up_to(&mut self, position: usize, before: (usize, usize, usize)) {
        let (heredocs, pending, last_end) = before;
        self.heredocs.truncate(heredocs);
        self.pending.truncate(pending);
        self.peeked = None;
        self.last_end = last_end;
        self.pos = position;
    }

    /// Finds the end of a `${...}` whose content starts at `from` without interpreting it.
    fn closing_brace(&mut self, from: usize, quoting: Quoting) -> Brace {
        let single_quotes = if self.posix {
            Some(SingleQuotes::Ignore)
        } else {
            self.single_quotes
        };
        let start = self.next_special(from);
        if self.byte(start) == Some(b'}') {
            return Brace::Before(start + 1, single_quotes);
        }
        loop {
            let mut endless = false;
            let operand = self.operand_quoting(from, quoting, &mut endless);
            let mut scan = BraceScan {
                index: start,
                outer: Vec::new(),
                current: Around::Operand(operand),
                single_quotes,
                endless,
            };
            let brace = match self.scan_to(&mut scan, usize::MAX) {
                BraceStep::Closed(close) => Brace::Before(close, single_quotes),
                BraceStep::Quote => self.weigh_quotes(&mut scan, quoting),
                BraceStep::Inside | BraceStep::Stuck => Brace::Unknown,
            };
            // Where a subscript ends decides what quotes mean, so all of it is looked at again with
            // more of the text.
            let found = matches!(brace, Brace::Before(..));
            if found || !scan.endless || !self.grow(Some(b'}')) {
                return brace;
            }
        }
    }

    /// Moves `scan` on to `until` at least, if nothing stops it before. This does not wait for more
    /// of the text once a subscript is found to be endless.
    fn scan_to(&mut self, scan: &mut BraceScan, until: usize) -> BraceStep {
        loop {
            scan.index = self.next_special(scan.index);
            let index = scan.index;
            if index >= until {
                return BraceStep::Inside;
            }
            let at_end = if scan.endless {
                AtEnd::Stop
            } else {
                AtEnd::Wait
            };
            let Some(byte) = self.byte_or(index, at_end) else {
                return BraceStep::Stuck;
            };
            // Where what starts here ends, if that is not here.
            let mut end = Some(index);
            match (byte, scan.current) {
                (b'\'', Around::Hidden(_)) | (b'"', Around::Quotes) => {
                    scan.current = scan.outer.pop().unwrap_or(scan.current);
                }
                (_, Around::Hidden(_)) => {}
                (b'}', Around::Operand(_)) => match scan.outer.pop() {
                    Some(around) => scan.current = around,
                    None => return BraceStep::Closed(index + 1),
                },
                (b'$', _) => match (self.byte(index + 1), scan.current) {
                    (Some(b'{'), _) => {
                        scan.outer.push(scan.current);
                        let quoting = match scan.current {
                            Around::Operand(quoting) => quoting,
                            Around::Quotes | Around::Hidden(_) => self.quoting_in_quotes(),
                        };
                        let quoting = self.operand_quoting(index + 2, quoting, &mut scan.endless);
                        scan.current = Around::Operand(quoting);
                        end = Some(index + 1);
                    }
                    (Some(b'('), _) => end = self.skip_parens(index + 2, at_end),
                    (Some(b'$'), _) => end = Some(index + 1),
                    (Some(b'\''), Around::Operand(quoting)) if self.is_ansi_c(quoting) => {
                        end = self.skip_ansi_c(index + 2, at_end);
                    }
                    _ => {}
                },
                (b'\\', _) => end = Some(index + 1),
                (b'"', Around::Operand(_)) => {
                    if let Some(close) = self.simple_string_end(index + 1) {
                        end = Some(close);
                    } else {
                        scan.outer.push(scan.current);
                        scan.current = Around::Quotes;
                    }
                }
                (b'\'', Around::Operand(Quoting::Open)) => {
                    end = self.skip_quoted(index + 1, b'\'', at_end);
                }
                (b'\'', Around::Operand(_)) => match scan.single_quotes {
                    Some(SingleQuotes::Hide) => {
                        scan.outer.push(scan.current);
                        scan.current = Around::Hidden(index);
                    }
                    Some(SingleQuotes::Ignore) => {}
                    None => {
                        // What can be read only one way does not decide anything.
                        let next = self.next_special(index + 1);
                        if self.byte(next) != Some(b'\'') {
                            return BraceStep::Quote;
                        }
                        end = Some(next);
                    }
                },
                (b'`', _) => end = self.skip_quoted(index + 1, b'`', at_end),
                _ => {}
            }
            let Some(end) = end else {
                return BraceStep::Stuck;
            };
            scan.index = end + 1;
        }
    }

    /// The index of the double quote that closes a string whose content starts at `from`, if it is
    /// here and nothing in the string has an end of its own.
    fn simple_string_end(&self, from: usize) -> Option<usize> {
        let mut index = from;
        loop {
            index = self.next_special(index);
            match self.byte(index)? {
                b'"' => return Some(index),
                b'`' => return None,
                b'$' if matches!(self.byte(index + 1), Some(b'{' | b'(')) => return None,
                b'\\' => index += 2,
                _ => index += 1,
            }
        }
    }

    /// The index of the first byte at or after `index` that can matter for where an expansion ends,
    /// or of the end of the input.
    #[inline]
    fn next_special(&self, index: usize) -> usize {
        if index >= self.end {
            return index;
        }
        let special = |byte: &u8| matches!(byte, b'}' | b'$' | b'\\' | b'"' | b'\'' | b'`');
        let rest = self.text.slice(index..self.end);
        index + rest.iter().position(special).unwrap_or(rest.len())
    }

    /// Whether `$'...'` quotes in an operand with `quoting`.
    fn is_ansi_c(&self, quoting: Quoting) -> bool {
        match quoting {
            Quoting::Open => true,
            Quoting::Double => !self.posix,
            Quoting::Text => false,
        }
    }

    /// Goes on with `scan`, which has come to the first single quote that stands for itself, in an
    /// expansion in a place with `quoting`.
    ///
    /// As in bash, a single quote hides braces up to the next one. But in `"${x:-it's}"` that would
    /// leave the string open, and bash fails or joins it with one far behind. So the quotes are
    /// read both ways at once. They are apostrophes if that ends the string, and the word with it,
    /// before the other reading ends the expansion, or if the first quote is behind a letter.
    /// Nothing behind the word decides this: what prints a command may change that.
    fn weigh_quotes(&mut self, scan: &mut BraceScan, quoting: Quoting) -> Brace {
        let mut apostrophes = BraceScan {
            single_quotes: Some(SingleQuotes::Ignore),
            ..scan.clone()
        };
        scan.single_quotes = Some(SingleQuotes::Hide);
        if quoting == Quoting::Text {
            // All there is of a here-document is here.
            for scan in [scan, &mut apostrophes] {
                if let BraceStep::Closed(close) = self.scan_to(scan, usize::MAX) {
                    return Brace::Before(close, scan.single_quotes);
                }
            }
            return Brace::Unknown;
        }

        let mut apostrophes = Apostrophes::Operand(apostrophes);
        let mut stuck = false;
        loop {
            let at = match &apostrophes {
                Apostrophes::Operand(scan) => scan.index,
                Apostrophes::Behind { index, .. } => *index,
                Apostrophes::Lost if stuck => return Brace::Unknown,
                Apostrophes::Lost => usize::MAX,
            };
            if !stuck && scan.index <= at {
                match self.scan_to(scan, scan.index + 1) {
                    BraceStep::Closed(close) => return Brace::Before(close, scan.single_quotes),
                    BraceStep::Stuck => stuck = true,
                    BraceStep::Inside | BraceStep::Quote => {}
                }
                continue;
            }
            match &mut apostrophes {
                Apostrophes::Operand(other) => match self.scan_to(other, at + 1) {
                    BraceStep::Closed(close) => {
                        apostrophes = Apostrophes::Behind {
                            close,
                            index: close,
                            braces: 0,
                            in_word: self.is_in_word(scan.current),
                        };
                    }
                    BraceStep::Stuck => apostrophes = Apostrophes::Lost,
                    BraceStep::Inside | BraceStep::Quote => {}
                },
                Apostrophes::Behind {
                    close,
                    index,
                    braces,
                    in_word,
                } => {
                    let (close, in_word) = (*close, *in_word);
                    let in_string = quoting != Quoting::Open;
                    if in_string && self.string_goes_on(index, braces) {
                        continue;
                    }
                    if in_word || self.word_ends(at + usize::from(in_string)) {
                        return Brace::Before(close, Some(SingleQuotes::Ignore));
                    }
                    // A double quote with more of a word behind it is rather one in single
                    // quotes, as in JSON.
                    return match self.scan_to(scan, usize::MAX) {
                        BraceStep::Closed(close) => Brace::Before(close, scan.single_quotes),
                        _ => Brace::Missing,
                    };
                }
                Apostrophes::Lost => {}
            }
        }
    }

    /// Moves `index` on by one step in a string, in which it is in `braces` expansions. Returns
    /// `false`, without moving, where the string or the text ends.
    fn string_goes_on(&mut self, index: &mut usize, braces: &mut u32) -> bool {
        let at = self.next_special(*index);
        if at > *index {
            *index = at;
            return true;
        }
        let end = match self.byte_or(at, AtEnd::Wait) {
            None => return false,
            Some(b'"') if *braces == 0 => return false,
            Some(b'\\') => Some(at + 1),
            Some(b'$') => match self.byte(at + 1) {
                Some(b'{') => {
                    *braces += 1;
                    Some(at + 1)
                }
                Some(b'(') => self.skip_parens(at + 2, AtEnd::Wait),
                _ => Some(at),
            },
            Some(b'`') => self.skip_quoted(at + 1, b'`', AtEnd::Wait),
            Some(b'}') => {
                *braces = braces.saturating_sub(1);
                Some(at)
            }
            Some(_) => Some(at),
        };
        *index = end.map_or(self.end, |end| end + 1);
        true
    }

    /// Whether a word ends at `index`. Line breaks that join two lines are as good as not there.
    fn word_ends(&mut self, mut index: usize) -> bool {
        while self.byte(index) == Some(b'\\') && self.byte(index + 1) == Some(b'\n') {
            index += 2;
            if index == self.end {
                self.grow(None);
            }
        }
        self.byte(index).is_none_or(is_meta)
    }

    /// Whether the single quote that hides what is at `around` is behind a letter, as an apostrophe
    /// is. One behind the name of a variable is not.
    fn is_in_word(&self, around: Around) -> bool {
        let Around::Hidden(quote) = around else {
            return false;
        };
        let is_letter = |byte: u8| is_name_char(byte) || !byte.is_ascii();
        // The operator of the expansion is in front of the quote.
        let mut start = quote;
        while is_letter(self.text.byte(start - 1)) {
            start -= 1;
        }
        start < quote && self.text.byte(start - 1) != b'$'
    }

    /// What quotes mean in the operand of the `${...}` whose content starts at `from` and
    /// which is itself in a place with `quoting`. Patterns, their replacements and offsets
    /// have quoting of their own even inside double quotes; the words of `:-` and its like
    /// do not.
    ///
    /// Sets `endless` when a subscript goes on to the end of the input. Those within it are
    /// then not looked at: with many of them, that would take time without bound.
    fn operand_quoting(&mut self, from: usize, quoting: Quoting, endless: &mut bool) -> Quoting {
        if quoting == Quoting::Open {
            return quoting;
        }
        let marked = matches!(self.byte(from), Some(b'!')) && self.param_len(from + 1) > 0;
        let name = from + usize::from(marked);
        let length = self.param_len(name);
        let mut operator = name + length;
        if length > 0 && self.byte(operator) == Some(b'[') {
            if *endless {
                return quoting;
            }
            match self.subscript_end(operator + 1) {
                SubscriptEnd::At(close) => operator = close + 1,
                SubscriptEnd::Missing => return quoting,
                SubscriptEnd::Endless => {
                    *endless = true;
                    return quoting;
                }
            }
        }
        match self.byte(operator) {
            Some(b':') if length > 0 && test_kind(self.byte(operator + 1)).is_none() => {
                Quoting::Open
            }
            Some(b'#' | b'%' | b'/' | b'^' | b',' | b'~') if length > 0 => Quoting::Open,
            _ => quoting,
        }
    }

    /// Looks for the end of the subscript of a `${...}` whose content starts at `from`.
    fn subscript_end(&mut self, from: usize) -> SubscriptEnd {
        let mut brackets = 0_u32;
        let mut braces = 0_u32;
        let mut index = from;
        loop {
            let Some(byte) = self.byte(index) else {
                return SubscriptEnd::Endless;
            };
            let next = self.byte(index + 1);
            match byte {
                b'[' => brackets += 1,
                b']' if brackets == 0 => return SubscriptEnd::At(index),
                b']' => brackets -= 1,
                b'$' if next == Some(b'{') => {
                    braces += 1;
                    index += 1;
                }
                b'}' if braces == 0 => return SubscriptEnd::Missing,
                b'}' => braces -= 1,
                b'\\' => index += 1,
                b'$' if next == Some(b'(') => match self.skip_parens(index + 2, AtEnd::Stop) {
                    Some(close) => index = close,
                    None => return SubscriptEnd::Endless,
                },
                b'\'' | b'"' | b'`' => match self.skip_quoted(index + 1, byte, AtEnd::Stop) {
                    Some(close) => index = close,
                    None => return SubscriptEnd::Endless,
                },
                _ => {}
            }
            index += 1;
        }
    }

    /// Parses the commands of a substitution whose opening parenthesis has been consumed, up to
    /// and including the closing one.
    fn nested_list(&mut self, open: usize, construct: &'static str) -> Result<List> {
        debug_assert!(
            self.peeked.is_none(),
            "a substitution starts in the middle of a token"
        );
        let flags = (
            mem::take(&mut self.cond),
            mem::take(&mut self.regex),
            mem::take(&mut self.array),
            mem::take(&mut self.in_heredoc),
        );
        let single_quotes = self.single_quotes.take();
        let brace = self.brace.take();
        let pending = mem::take(&mut self.pending);
        let position = (
            mem::replace(&mut self.position, Position::CommandStart),
            mem::replace(&mut self.prefixes, Prefixes::Open),
            mem::take(&mut self.redirect_target),
        );
        // Aliases are replaced when the commands run, with those that there are then.
        let replacing = self.text.suspend();
        let result = self.nested(|parser| {
            let list = parser.parse_list()?;
            let token = parser.next()?;
            match token.kind {
                TokenKind::Op(Op::RParen) if parser.pending.is_empty() => Ok(list),
                TokenKind::Op(Op::RParen) => parser.unterminated(open, "here-document"),
                TokenKind::Eof => parser.unterminated(open, construct),
                _ => parser.fail(token.span, ParseErrorKind::Unexpected("`)`")),
            }
        });
        (self.cond, self.regex, self.array, self.in_heredoc) = flags;
        self.single_quotes = single_quotes;
        self.brace = brace;
        (self.position, self.prefixes, self.redirect_target) = position;
        self.text.resume(replacing);
        self.pending = pending;
        result
    }

    /// Parses `${...}` at the current position.
    fn braced_param(&mut self, quoting: Quoting) -> Result<Param> {
        let open = self.pos;
        self.pos += 2;

        let mut length = false;
        let mut indirect = false;
        match self.cur() {
            Some(b'#') if self.at(1) != Some(b'}') => {
                let name = self.param_len(self.pos + 1);
                length = name > 0 && matches!(self.byte(self.pos + 1 + name), Some(b'}' | b'['));
            }
            Some(b'!') => indirect = self.param_len(self.pos + 1) > 0,
            _ => {}
        }
        self.pos += usize::from(length || indirect);

        let name_len = self.param_len(self.pos);
        if name_len == 0 {
            return self.fail_here("a parameter name");
        }
        let name = Span::new(self.pos, self.pos + name_len);
        self.pos += name_len;

        let subscript = if self.cur() == Some(b'[') {
            self.pos += 1;
            let subscript = match (self.cur(), self.at(1)) {
                (Some(b'@'), Some(b']')) => {
                    self.pos += 1;
                    Subscript::At
                }
                (Some(b'*'), Some(b']')) => {
                    self.pos += 1;
                    Subscript::Star
                }
                _ => Subscript::Index(self.word(Mode::Arith(ArithEnd::Subscript))?),
            };
            match self.cur() {
                Some(b']') => {}
                Some(_) => return self.fail_here("`]`"),
                None => return self.unterminated(open, "subscript"),
            }
            self.pos += 1;
            Some(subscript)
        } else {
            None
        };

        let op = if length {
            Some(ParamOp::Length)
        } else if indirect
            && subscript.is_none()
            && matches!(self.cur(), Some(b'*' | b'@'))
            && self.at(1) == Some(b'}')
        {
            let at = self.cur() == Some(b'@');
            self.pos += 1;
            indirect = false;
            Some(ParamOp::PrefixNames { at })
        } else {
            self.param_op(quoting)?
        };

        match self.cur() {
            Some(b'}') => self.pos += 1,
            None => return self.unterminated(open, "parameter expansion"),
            Some(_) => return self.fail_here("`}`"),
        }
        Ok(Param {
            name,
            indirect,
            subscript,
            op,
        })
    }

    fn param_op(&mut self, quoting: Quoting) -> Result<Option<ParamOp>> {
        // Patterns, replacements and offsets keep their own quoting even inside double quotes.
        let own = |stop| Mode::Param {
            quoting: Quoting::Open,
            stop,
        };
        let pattern = own(None);
        let Some(byte) = self.cur() else {
            return Ok(None);
        };
        Ok(Some(match byte {
            b'}' => return Ok(None),
            b':' => {
                if let Some(kind) = test_kind(self.at(1)) {
                    self.pos += 2;
                    ParamOp::Test {
                        kind,
                        colon: true,
                        word: self.test_word(kind, quoting)?,
                    }
                } else {
                    self.pos += 1;
                    let offset = self.word(own(Some(Stop::Colon)))?;
                    let length = if self.cur() == Some(b':') {
                        self.pos += 1;
                        Some(self.word(pattern)?)
                    } else {
                        None
                    };
                    ParamOp::Substring { offset, length }
                }
            }
            b'-' | b'=' | b'?' | b'+' => {
                let kind =
                    test_kind(Some(byte)).expect("the byte is one of the four test operators");
                self.pos += 1;
                ParamOp::Test {
                    kind,
                    colon: false,
                    word: self.test_word(kind, quoting)?,
                }
            }
            b'#' | b'%' => {
                let longest = self.at(1) == Some(byte);
                self.pos += 1 + usize::from(longest);
                let side = if byte == b'#' {
                    TrimSide::Prefix
                } else {
                    TrimSide::Suffix
                };
                ParamOp::Trim {
                    side,
                    longest,
                    pattern: self.word(pattern)?,
                }
            }
            b'/' => self.replace_op()?,
            b'^' | b',' | b'~' => {
                let all = self.at(1) == Some(byte);
                self.pos += 1 + usize::from(all);
                let word = self.word(pattern)?;
                ParamOp::Case {
                    change: match byte {
                        b'^' => CaseChange::Upper,
                        b',' => CaseChange::Lower,
                        _ => CaseChange::Toggle,
                    },
                    all,
                    pattern: (!word.parts.is_empty()).then_some(word),
                }
            }
            b'@' if self.at(1).is_some_and(|byte| byte.is_ascii_alphabetic()) => {
                self.pos += 2;
                ParamOp::Transform(Span::new(self.pos - 1, self.pos))
            }
            _ => return self.fail_here("a parameter expansion operator"),
        }))
    }

    /// Parses the word of `${name-word}` and its relatives.
    fn test_word(&mut self, kind: TestKind, quoting: Quoting) -> Result<Word> {
        let mode = |quoting| Mode::Param {
            quoting,
            stop: None,
        };
        // As in bash, quotes are quotes in a message, also inside double quotes.
        let start = self.pos;
        if kind == TestKind::Error
            && quoting != Quoting::Open
            && !self.failed_messages.contains(&start)
        {
            let before = (self.heredocs.len(), self.pending.len(), self.last_end);
            match self.word(mode(Quoting::Open)) {
                Ok(word) if self.brace.is_none_or(|brace| brace == self.pos) => return Ok(word),
                Err(error) if error.kind == ParseErrorKind::NestingTooDeep => return Err(error),
                // An apostrophe. What is around this may be read twice as well. Remembering the
                // failure keeps that from doubling the work at each level.
                Ok(_) | Err(_) => {
                    self.give_up_to(start, before);
                    self.failed_messages.insert(start);
                }
            }
        }
        self.word(mode(quoting))
    }

    /// Parses the operator of `${name/pattern/replacement}` and its like.
    fn replace_op(&mut self) -> Result<ParamOp> {
        let scope = match self.at(1) {
            Some(b'/') => ReplaceScope::All,
            Some(b'#') => ReplaceScope::Prefix,
            Some(b'%') => ReplaceScope::Suffix,
            _ => ReplaceScope::First,
        };
        self.pos += if scope == ReplaceScope::First { 1 } else { 2 };
        // As in bash, a pattern behind `//` can start with a slash.
        let stop = if scope == ReplaceScope::All {
            Stop::LaterSlash
        } else {
            Stop::Slash
        };
        let operand = |stop| Mode::Param {
            quoting: Quoting::Open,
            stop,
        };
        let pattern = self.word(operand(Some(stop)))?;
        let replacement = if self.cur() == Some(b'/') {
            self.pos += 1;
            Some(self.word(operand(None))?)
        } else {
            None
        };
        Ok(ParamOp::Replace {
            scope,
            pattern,
            replacement,
        })
    }

    /// Reads the bodies of the here-documents whose operators were on the line just ended.
    fn read_heredoc_bodies(&mut self) -> Result<()> {
        for pending in mem::take(&mut self.pending) {
            let quoted = self.heredocs[pending.index].quoted;
            let body_start = self.pos;
            let mut line_start = self.pos;
            let (body_end, terminator, next) = loop {
                if line_start >= self.end && !self.grow(None) {
                    let delimiter = self.heredocs[pending.index].delimiter.span;
                    return self.fail(
                        Span::new(delimiter.start as usize, self.end),
                        ParseErrorKind::Unterminated("here-document"),
                    );
                }
                let mut rest = self.text.slice(line_start..self.end);
                let mut length = memchr(b'\n', rest).unwrap_or(rest.len());
                // The next line belongs to this one after a backslash at its end, so it is
                // not the end of the document. Both together may be.
                let mut joined = Vec::new();
                while !quoted && length < rest.len() && ends_in_continuation(&rest[..length]) {
                    let from = length + 1;
                    if from == rest.len() {
                        // The next line may not be here yet.
                        self.grow(None);
                        rest = self.text.slice(line_start..self.end);
                    }
                    let next = memchr(b'\n', &rest[from..]).unwrap_or(rest.len() - from);
                    if joined.is_empty() {
                        joined.extend_from_slice(&rest[..length]);
                    }
                    joined.pop();
                    joined.extend_from_slice(&rest[from..from + next]);
                    length = from + next;
                }
                let line = if joined.is_empty() {
                    &rest[..length]
                } else {
                    joined.as_slice()
                };
                let line_end = line_start + length;
                let tabs = |line: &[u8]| {
                    let tabs = line.iter().take_while(|&&byte| byte == b'\t');
                    if pending.strip_tabs { tabs.count() } else { 0 }
                };
                if line[tabs(line)..] == pending.delimiter {
                    let terminator = Span::new(line_start + tabs(rest), line_end);
                    break (line_start, terminator, (line_end + 1).min(self.end));
                }
                line_start = line_end + 1;
            };

            let body = if quoted {
                let span = Span::new(body_start, body_end);
                let parts = if span.is_empty() {
                    Vec::new()
                } else {
                    vec![WordPart {
                        span,
                        kind: WordPartKind::Literal,
                    }]
                };
                Word { span, parts }
            } else {
                let around = mem::replace(&mut self.in_heredoc, true);
                let body = self.within(body_start, body_end, |parser| parser.word(Mode::HereDoc));
                self.in_heredoc = around;
                body?
            };
            let heredoc = &mut self.heredocs[pending.index];
            heredoc.body = body;
            heredoc.terminator = terminator;
            self.pos = next;
        }
        Ok(())
    }

    /// Registers a here-document whose body follows the current line.
    pub(crate) fn add_heredoc(&mut self, delimiter: Word, strip_tabs: bool) -> usize {
        let mut text = Vec::new();
        let mut quoted = false;
        unquote(&delimiter.parts, &self.text, &mut text, &mut quoted);
        let index = self.heredocs.len();
        self.heredocs.push(HereDoc {
            delimiter,
            quoted,
            body: Word::default(),
            terminator: Span::default(),
        });
        self.pending.push(PendingHereDoc {
            index,
            strip_tabs,
            delimiter: text,
        });
        index
    }
}

/// A part of a word that is plain text.
fn literal(from: usize, to: usize) -> WordPart {
    WordPart {
        span: Span::new(from, to),
        kind: WordPartKind::Literal,
    }
}

/// Returns whether `line` ends in a backslash that no other one quotes.
fn ends_in_continuation(line: &[u8]) -> bool {
    let backslashes = line.iter().rev().take_while(|&&byte| byte == b'\\');
    backslashes.count() % 2 == 1
}

/// Removes the quoting of a here-document delimiter. Expansions in it are not performed, so
/// they contribute their source text.
fn unquote<T: Text>(parts: &[WordPart], source: &T, text: &mut Vec<u8>, quoted: &mut bool) {
    for part in parts {
        let raw = source.slice(part.span.range());
        match &part.kind {
            WordPartKind::Escaped => {
                *quoted = true;
                text.extend_from_slice(&raw[1..]);
            }
            WordPartKind::SingleQuoted => {
                *quoted = true;
                text.extend_from_slice(&raw[1..raw.len() - 1]);
            }
            WordPartKind::DoubleQuoted(inner) => {
                *quoted = true;
                unquote(inner, source, text, &mut false);
            }
            _ => text.extend_from_slice(raw),
        }
    }
}
