//! A textual rendering of the tree's structure.

use std::fmt::Write as _;
use std::fmt::{self, Display, Formatter};

use crate::Span;
use crate::ast::{
    AndOr, AndOrList, Arg, AssignValue, Assignment, CaseChange, CaseTerminator, Command,
    CommandKind, CondExpr, HereDoc, List, ListItem, Param, ParamOp, Pipe, Pipeline,
    ProcessDirection, Redirect, RedirectFd, RedirectOp, RedirectTarget, ReplaceScope, Script,
    Subscript, TestKind, TimeFormat, TrimSide, Word, WordPart, WordPartKind,
};

/// Renders the structure of `script` as one S-expression per top-level command.
///
/// Source text appears as quoted strings and offsets do not appear at all, so two trees dump
/// alike exactly when they have the same structure and the same text in every node. The format
/// is meant for tests and debugging and may change.
///
/// # Panics
///
/// Panics if `source` is not the text `script` was parsed from.
#[must_use]
pub fn dump(script: &Script, source: &str) -> String {
    let dumper = Dumper {
        source,
        heredocs: &script.heredocs,
    };
    let mut out = String::new();
    for item in &script.items {
        let item = Shown(|f: &mut Formatter<'_>| dumper.item(f, item));
        writeln!(out, "{item}").expect("writing to a string does not fail");
    }
    out
}

/// Adapts a formatting closure to [`Display`].
struct Shown<F>(F);

impl<F: Fn(&mut Formatter<'_>) -> fmt::Result> Display for Shown<F> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        (self.0)(f)
    }
}

struct Dumper<'a> {
    source: &'a str,
    heredocs: &'a [HereDoc],
}

impl Dumper<'_> {
    fn text(&self, f: &mut Formatter<'_>, span: Span) -> fmt::Result {
        write!(f, "{:?}", span.text(self.source))
    }

    fn list(&self, f: &mut Formatter<'_>, list: &List) -> fmt::Result {
        f.write_str("(list")?;
        for item in list {
            f.write_str(" ")?;
            self.item(f, item)?;
        }
        f.write_str(")")
    }

    fn item(&self, f: &mut Formatter<'_>, item: &ListItem) -> fmt::Result {
        if item.background {
            f.write_str("(background ")?;
            self.and_or(f, &item.list)?;
            f.write_str(")")
        } else {
            self.and_or(f, &item.list)
        }
    }

    fn and_or(&self, f: &mut Formatter<'_>, list: &AndOrList) -> fmt::Result {
        if list.rest.is_empty() {
            return self.pipeline(f, &list.first);
        }
        f.write_str("(and-or ")?;
        self.pipeline(f, &list.first)?;
        for (op, pipeline) in &list.rest {
            f.write_str(match op {
                AndOr::And => " && ",
                AndOr::Or => " || ",
            })?;
            self.pipeline(f, pipeline)?;
        }
        f.write_str(")")
    }

    fn pipeline(&self, f: &mut Formatter<'_>, pipeline: &Pipeline) -> fmt::Result {
        if pipeline.timed.is_none() && !pipeline.negated && pipeline.rest.is_empty() {
            return self.command(f, &pipeline.first);
        }
        f.write_str("(pipeline")?;
        match pipeline.timed {
            Some(TimeFormat::Default) => f.write_str(" time")?,
            Some(TimeFormat::Posix) => f.write_str(" time-p")?,
            None => {}
        }
        if pipeline.negated {
            f.write_str(" !")?;
        }
        f.write_str(" ")?;
        self.command(f, &pipeline.first)?;
        for (pipe, command) in &pipeline.rest {
            f.write_str(match pipe {
                Pipe::Stdout => " | ",
                Pipe::StdoutAndStderr => " |& ",
            })?;
            self.command(f, command)?;
        }
        f.write_str(")")
    }

    fn command(&self, f: &mut Formatter<'_>, command: &Command) -> fmt::Result {
        if command.redirects.is_empty() {
            return self.kind(f, &command.kind);
        }
        f.write_str("(redirected ")?;
        self.kind(f, &command.kind)?;
        for redirect in &command.redirects {
            f.write_str(" ")?;
            self.redirect(f, redirect)?;
        }
        f.write_str(")")
    }

    #[expect(clippy::too_many_lines, reason = "one arm per kind of command")]
    fn kind(&self, f: &mut Formatter<'_>, kind: &CommandKind) -> fmt::Result {
        match kind {
            CommandKind::Simple(simple) => {
                f.write_str("(simple")?;
                for assignment in &simple.assignments {
                    f.write_str(" ")?;
                    self.assignment(f, assignment)?;
                }
                for arg in &simple.args {
                    f.write_str(" ")?;
                    match arg {
                        Arg::Word(word) => self.word(f, word)?,
                        Arg::Assignment(assignment) => self.assignment(f, assignment)?,
                    }
                }
            }
            CommandKind::BraceGroup(list) => {
                f.write_str("(brace ")?;
                self.list(f, list)?;
            }
            CommandKind::Subshell(list) => {
                f.write_str("(subshell ")?;
                self.list(f, list)?;
            }
            CommandKind::If(command) => {
                f.write_str("(if")?;
                for branch in &command.branches {
                    f.write_str(" ")?;
                    self.list(f, &branch.condition)?;
                    f.write_str(" ")?;
                    self.list(f, &branch.body)?;
                }
                if let Some(body) = &command.else_body {
                    f.write_str(" else ")?;
                    self.list(f, body)?;
                }
            }
            CommandKind::While(command) | CommandKind::Until(command) => {
                let name = if matches!(kind, CommandKind::While(_)) {
                    "while"
                } else {
                    "until"
                };
                write!(f, "({name} ")?;
                self.list(f, &command.condition)?;
                f.write_str(" ")?;
                self.list(f, &command.body)?;
            }
            CommandKind::For(command) | CommandKind::Select(command) => {
                let name = if matches!(kind, CommandKind::For(_)) {
                    "for"
                } else {
                    "select"
                };
                write!(f, "({name} ")?;
                self.text(f, command.variable)?;
                if let Some(words) = &command.words {
                    f.write_str(" (in")?;
                    for word in words {
                        f.write_str(" ")?;
                        self.word(f, word)?;
                    }
                    f.write_str(")")?;
                }
                f.write_str(" ")?;
                self.list(f, &command.body)?;
            }
            CommandKind::ArithFor(command) => {
                f.write_str("(arith-for")?;
                for expression in [&command.init, &command.condition, &command.update] {
                    f.write_str(" ")?;
                    self.word(f, expression)?;
                }
                f.write_str(" ")?;
                self.list(f, &command.body)?;
            }
            CommandKind::Case(command) => {
                f.write_str("(case ")?;
                self.word(f, &command.subject)?;
                for arm in &command.arms {
                    f.write_str(" (arm (patterns")?;
                    for pattern in &arm.patterns {
                        f.write_str(" ")?;
                        self.word(f, pattern)?;
                    }
                    f.write_str(") ")?;
                    self.list(f, &arm.body)?;
                    f.write_str(match arm.terminator {
                        CaseTerminator::Break => " ;;)",
                        CaseTerminator::FallThrough => " ;&)",
                        CaseTerminator::Continue => " ;;&)",
                    })?;
                }
            }
            CommandKind::Cond(expression) => {
                f.write_str("(cond ")?;
                self.cond(f, expression)?;
            }
            CommandKind::Arith(expression) => {
                f.write_str("(arith ")?;
                self.word(f, expression)?;
            }
            CommandKind::Function(function) => {
                f.write_str("(function ")?;
                self.text(f, function.name)?;
                f.write_str(" ")?;
                self.command(f, &function.body)?;
            }
            CommandKind::Coproc(coproc) => {
                f.write_str("(coproc ")?;
                if let Some(name) = coproc.name {
                    self.text(f, name)?;
                    f.write_str(" ")?;
                }
                self.command(f, &coproc.body)?;
            }
        }
        f.write_str(")")
    }

    fn assignment(&self, f: &mut Formatter<'_>, assignment: &Assignment) -> fmt::Result {
        f.write_str("(assign ")?;
        self.text(f, assignment.name)?;
        if let Some(subscript) = &assignment.subscript {
            f.write_str(" (subscript ")?;
            self.word(f, subscript)?;
            f.write_str(")")?;
        }
        f.write_str(if assignment.append { " += " } else { " = " })?;
        match &assignment.value {
            AssignValue::Scalar(word) => self.word(f, word)?,
            AssignValue::Array(elements) => {
                f.write_str("(array")?;
                for element in elements {
                    f.write_str(" ")?;
                    if let Some(key) = &element.key {
                        f.write_str("(key ")?;
                        self.word(f, key)?;
                        f.write_str(" ")?;
                        self.word(f, &element.value)?;
                        f.write_str(")")?;
                    } else {
                        self.word(f, &element.value)?;
                    }
                }
                f.write_str(")")?;
            }
        }
        f.write_str(")")
    }

    fn cond(&self, f: &mut Formatter<'_>, expression: &CondExpr) -> fmt::Result {
        match expression {
            CondExpr::Or(left, right) | CondExpr::And(left, right) => {
                let name = if matches!(expression, CondExpr::Or(..)) {
                    "or"
                } else {
                    "and"
                };
                write!(f, "({name} ")?;
                self.cond(f, left)?;
                f.write_str(" ")?;
                self.cond(f, right)?;
            }
            CondExpr::Not(inner) | CondExpr::Group(inner) => {
                let name = if matches!(expression, CondExpr::Not(_)) {
                    "not"
                } else {
                    "group"
                };
                write!(f, "({name} ")?;
                self.cond(f, inner)?;
            }
            CondExpr::Unary(op, operand) => {
                f.write_str("(unary ")?;
                self.text(f, *op)?;
                f.write_str(" ")?;
                self.word(f, operand)?;
            }
            CondExpr::Binary(left, op, right) => {
                f.write_str("(binary ")?;
                self.word(f, left)?;
                f.write_str(" ")?;
                self.text(f, *op)?;
                f.write_str(" ")?;
                self.word(f, right)?;
            }
            CondExpr::Word(word) => return self.word(f, word),
        }
        f.write_str(")")
    }

    fn redirect(&self, f: &mut Formatter<'_>, redirect: &Redirect) -> fmt::Result {
        f.write_str("(redirect ")?;
        match redirect.fd {
            Some(RedirectFd::Number(number)) => write!(f, "{number} ")?,
            Some(RedirectFd::Variable(name)) => {
                f.write_str("(var ")?;
                self.text(f, name)?;
                f.write_str(") ")?;
            }
            None => {}
        }
        f.write_str(match redirect.op {
            RedirectOp::Input => "<",
            RedirectOp::Output => ">",
            RedirectOp::Append => ">>",
            RedirectOp::Clobber => ">|",
            RedirectOp::ReadWrite => "<>",
            RedirectOp::DupInput => "<&",
            RedirectOp::DupOutput => ">&",
            RedirectOp::OutputBoth => "&>",
            RedirectOp::AppendBoth => "&>>",
            RedirectOp::HereString => "<<<",
            RedirectOp::HereDoc => "<<",
            RedirectOp::HereDocStripTabs => "<<-",
        })?;
        f.write_str(" ")?;
        match &redirect.target {
            RedirectTarget::Word(word) => self.word(f, word)?,
            RedirectTarget::HereDoc(index) => {
                let heredoc = &self.heredocs[*index];
                f.write_str("(heredoc ")?;
                self.word(f, &heredoc.delimiter)?;
                f.write_str(if heredoc.quoted {
                    " quoted "
                } else {
                    " unquoted "
                })?;
                self.word(f, &heredoc.body)?;
                f.write_str(" ")?;
                self.text(f, heredoc.terminator)?;
                f.write_str(")")?;
            }
        }
        f.write_str(")")
    }

    fn word(&self, f: &mut Formatter<'_>, word: &Word) -> fmt::Result {
        f.write_str("(w")?;
        self.parts(f, &word.parts)?;
        f.write_str(")")
    }

    fn parts(&self, f: &mut Formatter<'_>, parts: &[WordPart]) -> fmt::Result {
        for part in parts {
            f.write_str(" ")?;
            self.part(f, part)?;
        }
        Ok(())
    }

    fn part(&self, f: &mut Formatter<'_>, part: &WordPart) -> fmt::Result {
        let raw = |f: &mut Formatter<'_>, name: &str| {
            write!(f, "({name} ")?;
            self.text(f, part.span)
        };
        match &part.kind {
            WordPartKind::Literal => return self.text(f, part.span),
            WordPartKind::Escaped => raw(f, "escaped")?,
            WordPartKind::SingleQuoted => raw(f, "single-quoted")?,
            WordPartKind::AnsiC => raw(f, "ansi-c")?,
            WordPartKind::Backquote => raw(f, "backquote")?,
            WordPartKind::BadSubstitution => raw(f, "bad-substitution")?,
            WordPartKind::DoubleQuoted(parts) => {
                f.write_str("(double-quoted")?;
                self.parts(f, parts)?;
            }
            WordPartKind::Locale(parts) => {
                f.write_str("(locale")?;
                self.parts(f, parts)?;
            }
            WordPartKind::Param(param) => self.param(f, param)?,
            WordPartKind::CommandSubst(list) => {
                f.write_str("(command ")?;
                self.list(f, list)?;
            }
            WordPartKind::Arith(expression) => {
                f.write_str("(arith ")?;
                self.word(f, expression)?;
            }
            WordPartKind::ProcessSubst(direction, list) => {
                f.write_str(match direction {
                    ProcessDirection::In => "(process-in ",
                    ProcessDirection::Out => "(process-out ",
                })?;
                self.list(f, list)?;
            }
        }
        f.write_str(")")
    }

    fn param(&self, f: &mut Formatter<'_>, param: &Param) -> fmt::Result {
        f.write_str("(param ")?;
        if param.indirect {
            f.write_str("! ")?;
        }
        self.text(f, param.name)?;
        match &param.subscript {
            Some(Subscript::At) => f.write_str(" [@]")?,
            Some(Subscript::Star) => f.write_str(" [*]")?,
            Some(Subscript::Index(index)) => {
                f.write_str(" (subscript ")?;
                self.word(f, index)?;
                f.write_str(")")?;
            }
            None => {}
        }
        match &param.op {
            Some(op) => self.param_op(f, op),
            None => Ok(()),
        }
    }

    fn param_op(&self, f: &mut Formatter<'_>, op: &ParamOp) -> fmt::Result {
        match op {
            ParamOp::Length => f.write_str(" length"),
            ParamOp::Test { kind, colon, word } => {
                let kind = match kind {
                    TestKind::Default => "-",
                    TestKind::Assign => "=",
                    TestKind::Error => "?",
                    TestKind::Alternative => "+",
                };
                write!(f, " (test {}{kind} ", if *colon { ":" } else { "" })?;
                self.word(f, word)?;
                f.write_str(")")
            }
            ParamOp::Trim {
                side,
                longest,
                pattern,
            } => {
                let op = match (side, longest) {
                    (TrimSide::Prefix, false) => "#",
                    (TrimSide::Prefix, true) => "##",
                    (TrimSide::Suffix, false) => "%",
                    (TrimSide::Suffix, true) => "%%",
                };
                write!(f, " (trim {op} ")?;
                self.word(f, pattern)?;
                f.write_str(")")
            }
            ParamOp::Replace {
                scope,
                pattern,
                replacement,
            } => {
                let op = match scope {
                    ReplaceScope::First => "/",
                    ReplaceScope::All => "//",
                    ReplaceScope::Prefix => "/#",
                    ReplaceScope::Suffix => "/%",
                };
                write!(f, " (replace {op} ")?;
                self.word(f, pattern)?;
                if let Some(replacement) = replacement {
                    f.write_str(" ")?;
                    self.word(f, replacement)?;
                }
                f.write_str(")")
            }
            ParamOp::Substring { offset, length } => {
                f.write_str(" (substring ")?;
                self.word(f, offset)?;
                if let Some(length) = length {
                    f.write_str(" ")?;
                    self.word(f, length)?;
                }
                f.write_str(")")
            }
            ParamOp::Case {
                change,
                all,
                pattern,
            } => {
                let op = match (change, all) {
                    (CaseChange::Upper, false) => "^",
                    (CaseChange::Upper, true) => "^^",
                    (CaseChange::Lower, false) => ",",
                    (CaseChange::Lower, true) => ",,",
                    (CaseChange::Toggle, false) => "~",
                    (CaseChange::Toggle, true) => "~~",
                };
                write!(f, " (case {op}")?;
                if let Some(pattern) = pattern {
                    f.write_str(" ")?;
                    self.word(f, pattern)?;
                }
                f.write_str(")")
            }
            ParamOp::Transform(op) => {
                f.write_str(" (transform ")?;
                self.text(f, *op)?;
                f.write_str(")")
            }
            ParamOp::PrefixNames { at } => f.write_str(if *at {
                " (prefix-names @)"
            } else {
                " (prefix-names *)"
            }),
        }
    }
}
