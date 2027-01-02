//! The syntax tree.
//!
//! Nodes hold [`Span`]s instead of text. Resolve them against the source the tree was parsed
//! from with [`Span::text`].

use crate::Span;

/// A sequence of commands, as found in a script, a function body or a substitution.
pub type List = Vec<ListItem>;

/// A parsed source text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Script {
    /// The commands, in order.
    pub items: List,
    /// Every here-document in the source, including those inside substitutions.
    ///
    /// A [`RedirectTarget::HereDoc`] indexes into this table.
    pub heredocs: Vec<HereDoc>,
}

/// An and-or list and how it is terminated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// The pipelines joined by `&&` and `||`.
    pub list: AndOrList,
    /// Whether the list ends in `&` and so runs without being waited for.
    pub background: bool,
}

/// Pipelines joined by `&&` and `||`, evaluated left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndOrList {
    /// The pipeline that always runs.
    pub first: Pipeline,
    /// The following pipelines, each with the operator before it.
    pub rest: Vec<(AndOr, Pipeline)>,
}

/// The operator between two pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndOr {
    /// `&&`: run the next pipeline if the previous one succeeded.
    And,
    /// `||`: run the next pipeline if the previous one failed.
    Or,
}

/// Commands connected by pipes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    /// Whether the `time` keyword precedes the pipeline, and in which format it reports.
    pub timed: Option<TimeFormat>,
    /// Whether `!` inverts the exit status.
    pub negated: bool,
    /// The first command.
    pub first: Command,
    /// The following commands, each with the pipe before it.
    pub rest: Vec<(Pipe, Command)>,
}

/// The output format of the `time` keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeFormat {
    /// The shell's own format.
    Default,
    /// `time -p`: the format POSIX specifies.
    Posix,
}

/// What a pipe connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pipe {
    /// `|`: standard output.
    Stdout,
    /// `|&`: standard output and standard error.
    StdoutAndStderr,
}

/// A command and the redirections applied to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The source text of the command, redirections included.
    pub span: Span,
    /// What kind of command this is.
    pub kind: CommandKind,
    /// The redirections, in source order. Those of a simple command may have been written
    /// between its words.
    pub redirects: Vec<Redirect>,
}

impl Command {
    /// Whether there is nothing of a command, as where `time` or `!` stand alone.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(&self.kind, CommandKind::Simple(simple)
            if simple.args.is_empty() && simple.assignments.is_empty())
            && self.redirects.is_empty()
    }
}

/// The kinds of command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandKind {
    /// Assignments and words: `x=1 echo hi`.
    Simple(SimpleCommand),
    /// `{ list; }`.
    BraceGroup(List),
    /// `( list )`.
    Subshell(List),
    /// `if` ... `fi`.
    If(IfCommand),
    /// `while` ... `done`.
    While(LoopCommand),
    /// `until` ... `done`.
    Until(LoopCommand),
    /// `for name in words` ... `done`.
    For(ForCommand),
    /// `select name in words` ... `done`.
    Select(ForCommand),
    /// `for (( init; condition; update ))` ... `done`.
    ArithFor(ArithForCommand),
    /// `case` ... `esac`.
    Case(CaseCommand),
    /// `[[ expression ]]`.
    Cond(CondExpr),
    /// `(( expression ))`. The word is the unevaluated expression text.
    Arith(Word),
    /// `name() body` or `function name body`.
    Function(FunctionDef),
    /// `coproc [name] command`.
    Coproc(Coproc),
}

/// A simple command. Without a word, an assignment or a redirection it is what `time` or
/// `!` stands in front of when nothing follows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SimpleCommand {
    /// The assignments before the command name.
    pub assignments: Vec<Assignment>,
    /// The command name and its arguments.
    pub args: Vec<Arg>,
}

/// An argument of a simple command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// An ordinary word.
    Word(Word),
    /// An assignment given to a declaration builtin, as in `local x=1` or `declare -a a=(1 2)`.
    Assignment(Assignment),
}

/// `name=value`, `name+=value`, `name[subscript]=value` or `name=(elements)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    /// The source text of the whole assignment.
    pub span: Span,
    /// The variable name.
    pub name: Span,
    /// The text between `[` and `]`, if any.
    pub subscript: Option<Word>,
    /// Whether the operator is `+=`.
    pub append: bool,
    /// The assigned value.
    pub value: AssignValue,
}

/// The right-hand side of an assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignValue {
    /// A single word, possibly empty.
    Scalar(Word),
    /// `(a b [k]=v)`.
    Array(Vec<ArrayElement>),
}

/// An element of an array literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrayElement {
    /// The subscript of a `[key]=value` element.
    pub key: Option<Word>,
    /// The element's value.
    pub value: Word,
}

/// `if` with its `elif` and `else` parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfCommand {
    /// The `if` branch followed by the `elif` branches. Never empty.
    pub branches: Vec<IfBranch>,
    /// The `else` body.
    pub else_body: Option<List>,
}

/// A condition and the commands that run when it succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfBranch {
    /// The commands whose exit status is tested.
    pub condition: List,
    /// The commands after `then`.
    pub body: List,
}

/// A `while` or `until` loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopCommand {
    /// The commands whose exit status is tested before each iteration.
    pub condition: List,
    /// The loop body.
    pub body: List,
}

/// A `for` or `select` loop over words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForCommand {
    /// The loop variable.
    pub variable: Span,
    /// The words after `in`, or `None` to loop over the positional parameters.
    pub words: Option<Vec<Word>>,
    /// The loop body.
    pub body: List,
}

/// A C-style `for` loop. The three words are unevaluated arithmetic expressions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArithForCommand {
    /// Evaluated once before the loop.
    pub init: Word,
    /// Evaluated before each iteration; an empty expression counts as true.
    pub condition: Word,
    /// Evaluated after each iteration.
    pub update: Word,
    /// The loop body.
    pub body: List,
}

/// A `case` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseCommand {
    /// The word that is matched.
    pub subject: Word,
    /// The arms, in order.
    pub arms: Vec<CaseArm>,
}

/// One arm of a `case` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseArm {
    /// The alternative patterns. Never empty.
    pub patterns: Vec<Word>,
    /// The commands to run on a match. May be empty.
    pub body: List,
    /// What happens after the body.
    pub terminator: CaseTerminator,
}

/// How a `case` arm ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseTerminator {
    /// `;;`: leave the `case` command.
    Break,
    /// `;&`: run the next arm's body without testing its patterns.
    FallThrough,
    /// `;;&`: go on testing the following arms.
    Continue,
}

/// The expression inside `[[ ]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CondExpr {
    /// `a || b`.
    Or(Box<CondExpr>, Box<CondExpr>),
    /// `a && b`.
    And(Box<CondExpr>, Box<CondExpr>),
    /// `! a`.
    Not(Box<CondExpr>),
    /// `( a )`.
    Group(Box<CondExpr>),
    /// A unary test such as `-f file`. The span is the operator.
    Unary(Span, Word),
    /// A binary test such as `a == b`. The span is the operator.
    Binary(Word, Span, Word),
    /// A lone word, true when it expands to a non-empty string.
    Word(Word),
}

/// A function definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionDef {
    /// The function name.
    pub name: Span,
    /// The body, a compound command with the redirections that apply to every call.
    pub body: Box<Command>,
}

/// A coprocess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coproc {
    /// The name given to the coprocess, if any.
    pub name: Option<Span>,
    /// The command that runs as the coprocess.
    pub body: Box<Command>,
}

/// A redirection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    /// The source text of the redirection. A here-document's body is not part of it.
    pub span: Span,
    /// The file descriptor written before the operator, if any.
    pub fd: Option<RedirectFd>,
    /// The operator.
    pub op: RedirectOp,
    /// What the operator applies to.
    pub target: RedirectTarget,
}

/// The file descriptor a redirection names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectFd {
    /// A descriptor number, as in `2>`.
    Number(u32),
    /// `{name}>`: the shell picks a descriptor and stores it in the variable.
    Variable(Span),
}

/// A redirection operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectOp {
    /// `<`
    Input,
    /// `>`
    Output,
    /// `>>`
    Append,
    /// `>|`
    Clobber,
    /// `<>`
    ReadWrite,
    /// `<&`
    DupInput,
    /// `>&`
    DupOutput,
    /// `&>`
    OutputBoth,
    /// `&>>`
    AppendBoth,
    /// `<<<`
    HereString,
    /// `<<`
    HereDoc,
    /// `<<-`
    HereDocStripTabs,
}

/// The operand of a redirection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedirectTarget {
    /// A file name, a descriptor, or the text of a here-string.
    Word(Word),
    /// An index into [`Script::heredocs`].
    HereDoc(usize),
}

/// A here-document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HereDoc {
    /// The delimiter as written after the operator, quotes included.
    pub delimiter: Word,
    /// Whether any part of the delimiter was quoted, which disables expansion of the body.
    pub quoted: bool,
    /// The body. Leading tabs of a `<<-` document are still present.
    pub body: Word,
    /// The delimiter as it appears on the line that ends the body.
    pub terminator: Span,
}

/// A word: the unit that expansions turn into zero or more arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Word {
    /// The source text of the word.
    pub span: Span,
    /// The parts, in order. Empty for an empty word such as the value in `x=`.
    pub parts: Vec<WordPart>,
}

/// A piece of a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordPart {
    /// The source text of the part, quotes and delimiters included.
    pub span: Span,
    /// What the part is.
    pub kind: WordPartKind,
}

/// The kinds of word part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordPartKind {
    /// Text without special meaning to the parser. It may still contain tildes, braces and
    /// pattern characters, which expansion handles.
    Literal,
    /// A backslash and the character it quotes.
    Escaped,
    /// `'text'`.
    SingleQuoted,
    /// `$'text'`, with backslash escapes still unprocessed.
    AnsiC,
    /// `"parts"`. The closing quote can be missing at the end of the word of an expansion, as
    /// in `"${x:-'"'}"`.
    DoubleQuoted(Vec<WordPart>),
    /// `$"parts"`, a double-quoted string subject to translation.
    Locale(Vec<WordPart>),
    /// `$name` or `${...}`.
    Param(Box<Param>),
    /// `$(list)`.
    CommandSubst(List),
    /// A backquoted command substitution. The span holds the raw text, backslashes included;
    /// it is parsed when it is expanded.
    Backquote,
    /// `$((expression))`. The word is the unevaluated expression text.
    Arith(Word),
    /// `<(list)` or `>(list)`.
    ProcessSubst(ProcessDirection, List),
    /// A `${...}` that is not a valid parameter expansion.
    ///
    /// Like bash, the parser accepts it, and expanding it is the error. A script may hold such
    /// text for another shell on a path it never takes under this one.
    BadSubstitution,
}

/// Which end of a process substitution the command uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessDirection {
    /// `<(list)`: the command reads the list's output.
    In,
    /// `>(list)`: the command writes to the list's input.
    Out,
}

/// A parameter expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// The parameter: a variable name, a positional number, or one of `@ * # ? - $ ! 0`.
    pub name: Span,
    /// Whether `!` precedes the name, as in `${!name}`.
    pub indirect: bool,
    /// The subscript of an array reference.
    pub subscript: Option<Subscript>,
    /// The operator applied to the value.
    pub op: Option<ParamOp>,
}

/// An array subscript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subscript {
    /// `[@]`
    At,
    /// `[*]`
    Star,
    /// An index expression or an associative key.
    Index(Word),
}

/// An operator inside `${...}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamOp {
    /// `${#name}`
    Length,
    /// `${name-word}` and its relatives.
    Test {
        /// Which of `- = ? +`.
        kind: TestKind,
        /// Whether a colon precedes the operator, making an empty value count as unset.
        colon: bool,
        /// The operand.
        word: Word,
    },
    /// `${name#pattern}`, `##`, `%`, `%%`.
    Trim {
        /// Which end is trimmed.
        side: TrimSide,
        /// Whether the longest match is removed.
        longest: bool,
        /// The pattern.
        pattern: Word,
    },
    /// `${name/pattern/replacement}` and its relatives.
    Replace {
        /// Which matches are replaced.
        scope: ReplaceScope,
        /// The pattern.
        pattern: Word,
        /// The replacement, or `None` when the second slash is absent.
        replacement: Option<Word>,
    },
    /// `${name:offset}` or `${name:offset:length}`.
    Substring {
        /// The offset expression.
        offset: Word,
        /// The length expression.
        length: Option<Word>,
    },
    /// `${name^pattern}`, `^^`, `,`, `,,`, `~`, `~~`.
    Case {
        /// What a character becomes.
        change: CaseChange,
        /// Whether every character is converted, not just the first.
        all: bool,
        /// The pattern a character must match to be converted.
        pattern: Option<Word>,
    },
    /// `${name@operator}`. The span is the operator letter.
    Transform(Span),
    /// `${!prefix*}` or `${!prefix@}`: the names of the variables with this prefix.
    PrefixNames {
        /// Whether the form is `@`, which yields separate words inside double quotes.
        at: bool,
    },
}

/// The test in a [`ParamOp::Test`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestKind {
    /// `-`: use the word when the parameter is unset.
    Default,
    /// `=`: assign the word when the parameter is unset.
    Assign,
    /// `?`: fail with the word as the message when the parameter is unset.
    Error,
    /// `+`: use the word when the parameter is set.
    Alternative,
}

/// The end a [`ParamOp::Trim`] removes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimSide {
    /// `#`
    Prefix,
    /// `%`
    Suffix,
}

/// Which matches a [`ParamOp::Replace`] replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceScope {
    /// `/`: the first match.
    First,
    /// `//`: every match.
    All,
    /// `/#`: a match at the start.
    Prefix,
    /// `/%`: a match at the end.
    Suffix,
}

/// How `${name^pattern}` and its like change the case of a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseChange {
    /// `^`: to upper case.
    Upper,
    /// `,`: to lower case.
    Lower,
    /// `~`: to the other case.
    Toggle,
}
