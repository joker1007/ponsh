//! Writing a tree back as source text.

use std::fmt::Write as _;
use std::mem;

use crate::Span;
use crate::ast::{
    AndOr, AndOrList, Arg, CaseCommand, CaseTerminator, Command, CommandKind, CondExpr, ForCommand,
    FunctionDef, HereDoc, List, ListItem, LoopCommand, Pipe, Pipeline, Redirect, RedirectFd,
    RedirectOp, RedirectTarget, Script, SimpleCommand, TimeFormat, Word,
};
use crate::parser::{RESERVED_WORDS, plain_text};

/// Writes `script` as source text in a canonical layout: one command per line, compound
/// commands spread over several lines and indented by two spaces.
///
/// Words, assignments and arithmetic expressions are copied from `source` unchanged, so a
/// command substitution keeps its original layout, and the redirections of a simple command
/// stay where they stood among its words. Comments are dropped. Parsing the result
/// gives a tree with the same structure, and printing that tree gives the same text again.
///
/// # Panics
///
/// Panics if `source` is not the text `script` was parsed from.
#[must_use]
pub fn print(script: &Script, source: &str) -> String {
    let mut printer = Printer {
        source,
        heredocs: &script.heredocs,
        out: String::with_capacity(source.len()),
        indent: 0,
        pending: Vec::new(),
    };
    for item in &script.items {
        printer.item(item);
        printer.newline();
    }
    printer.out
}

/// Writes the definition of a function called `name` whose body is `body`, the way
/// [`print()`] lays commands out. The result can be read back to define the function again.
///
/// # Panics
///
/// Panics if `source` is not the text `body` was parsed from, or `heredocs` are not the
/// here-documents of that text.
#[must_use]
pub fn print_function(name: &str, body: &Command, heredocs: &[HereDoc], source: &str) -> String {
    let mut printer = Printer {
        source,
        heredocs,
        out: String::new(),
        indent: 0,
        pending: Vec::new(),
    };
    if is_plain_function_name(name) {
        let _ = write!(printer.out, "{name} () ");
    } else {
        let _ = write!(printer.out, "function {name} () ");
    }
    printer.out.push('\n');
    printer.command(body);
    printer.newline();
    printer.out
}

/// Writes the one command `command` the way [`print()`] lays commands out, with the
/// here-documents it reads.
///
/// # Panics
///
/// Panics if `source` is not the text `command` was parsed from, or `heredocs` are not the
/// here-documents of that text.
#[must_use]
pub fn print_command(command: &Command, heredocs: &[HereDoc], source: &str) -> String {
    let mut printer = Printer {
        source,
        heredocs,
        out: String::new(),
        indent: 0,
        pending: Vec::new(),
    };
    printer.command(command);
    printer.newline();
    printer.out
}

struct Printer<'a> {
    source: &'a str,
    heredocs: &'a [HereDoc],
    out: String,
    /// The nesting level of the line being written.
    indent: usize,
    /// The here-documents whose operators are on the line being written. Their bodies follow
    /// the line.
    pending: Vec<usize>,
}

/// How a function definition is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FunctionForm {
    /// `name()`, when the name allows it.
    Short,
    /// `function name ()`.
    Keyword,
}

/// Returns whether a function called `name` can be defined as `name()`, without the
/// `function` keyword.
fn is_plain_function_name(name: &str) -> bool {
    !name.is_empty()
        && !RESERVED_WORDS.contains(&name)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
}

impl Printer<'_> {
    fn text(&mut self, span: Span) {
        self.out.push_str(span.text(self.source));
    }

    /// Ends the line and writes the here-document bodies that belong to it.
    fn newline(&mut self) {
        self.out.push('\n');
        for index in mem::take(&mut self.pending) {
            let heredoc = &self.heredocs[index];
            self.text(heredoc.body.span);
            self.text(heredoc.terminator);
            self.out.push('\n');
        }
    }

    fn start_line(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
    }

    /// Writes a list one level deeper, one item per line.
    fn block(&mut self, list: &List) {
        self.indent += 1;
        for item in list {
            self.start_line();
            self.item(item);
            self.newline();
        }
        self.indent -= 1;
    }

    /// Writes a list one level deeper and then `keyword` at the current level.
    fn block_until(&mut self, list: &List, keyword: &str) {
        self.block(list);
        self.start_line();
        self.out.push_str(keyword);
    }

    /// Writes a list on the current line, followed by `keyword` and a line break.
    fn inline(&mut self, list: &List, keyword: &str) {
        for item in list {
            self.and_or(&item.list);
            self.out
                .push_str(if item.background { " & " } else { "; " });
        }
        self.out.push_str(keyword);
        self.newline();
    }

    fn item(&mut self, item: &ListItem) {
        self.and_or(&item.list);
        if item.background {
            self.out.push_str(" &");
        }
    }

    fn and_or(&mut self, list: &AndOrList) {
        self.pipeline(&list.first);
        for (op, pipeline) in &list.rest {
            self.out.push_str(match op {
                AndOr::And => " && ",
                AndOr::Or => " || ",
            });
            self.pipeline(pipeline);
        }
    }

    fn pipeline(&mut self, pipeline: &Pipeline) {
        match pipeline.timed {
            // An argument `-p` right after `time` would read as its option. Two negations
            // cancel out and keep the two apart.
            Some(TimeFormat::Default)
                if !pipeline.negated && self.starts_with_p(&pipeline.first) =>
            {
                self.out.push_str("time ! ! ");
            }
            Some(TimeFormat::Default) => self.out.push_str("time "),
            Some(TimeFormat::Posix) => self.out.push_str("time -p "),
            None => {}
        }
        if pipeline.negated {
            self.out.push_str("! ");
        }
        self.command(&pipeline.first);
        for (pipe, command) in &pipeline.rest {
            self.out.push_str(match pipe {
                Pipe::Stdout => " | ",
                Pipe::StdoutAndStderr => " |& ",
            });
            self.command(command);
        }
    }

    fn command(&mut self, command: &Command) {
        match &command.kind {
            CommandKind::Simple(simple) => return self.simple(simple, &command.redirects),
            CommandKind::BraceGroup(list) => {
                self.out.push('{');
                self.newline();
                self.block_until(list, "}");
            }
            CommandKind::Subshell(list) => {
                self.out.push('(');
                self.newline();
                self.block_until(list, ")");
            }
            CommandKind::If(command) => {
                for (index, branch) in command.branches.iter().enumerate() {
                    if index == 0 {
                        self.out.push_str("if ");
                    } else {
                        self.start_line();
                        self.out.push_str("elif ");
                    }
                    self.inline(&branch.condition, "then");
                    self.block(&branch.body);
                }
                if let Some(body) = &command.else_body {
                    self.start_line();
                    self.out.push_str("else");
                    self.newline();
                    self.block(body);
                }
                self.start_line();
                self.out.push_str("fi");
            }
            CommandKind::While(command) => self.loop_command("while ", command),
            CommandKind::Until(command) => self.loop_command("until ", command),
            CommandKind::For(command) => self.for_command("for ", command),
            CommandKind::Select(command) => self.for_command("select ", command),
            CommandKind::ArithFor(command) => {
                self.out.push_str("for ((");
                self.text(command.init.span);
                self.out.push(';');
                self.text(command.condition.span);
                self.out.push(';');
                self.text(command.update.span);
                self.out.push_str(")); do");
                self.newline();
                self.block_until(&command.body, "done");
            }
            CommandKind::Case(command) => self.case_command(command),
            CommandKind::Cond(expression) => {
                self.out.push_str("[[ ");
                self.cond(expression);
                self.out.push_str(" ]]");
            }
            CommandKind::Arith(expression) => {
                self.out.push_str("((");
                self.text(expression.span);
                self.out.push_str("))");
            }
            CommandKind::Function(function) => self.function(function, FunctionForm::Short),
            CommandKind::Coproc(coproc) => {
                self.out.push_str("coproc ");
                if let Some(name) = coproc.name {
                    self.text(name);
                    self.out.push(' ');
                }
                match &coproc.body.kind {
                    // A name followed by parentheses would read as the coprocess's name and a
                    // subshell.
                    CommandKind::Function(function) => {
                        self.function(function, FunctionForm::Keyword);
                    }
                    _ => self.command(&coproc.body),
                }
            }
        }
        for redirect in &command.redirects {
            self.out.push(' ');
            self.redirect(redirect);
        }
    }

    fn case_command(&mut self, command: &CaseCommand) {
        self.out.push_str("case ");
        self.text(command.subject.span);
        self.out.push_str(" in");
        self.newline();
        self.indent += 1;
        for arm in &command.arms {
            self.start_line();
            // A leading `esac` would otherwise end the command.
            if arm
                .patterns
                .first()
                .is_some_and(|word| self.is_reserved(word))
            {
                self.out.push('(');
            }
            for (index, pattern) in arm.patterns.iter().enumerate() {
                if index > 0 {
                    self.out.push_str(" | ");
                }
                self.text(pattern.span);
            }
            self.out.push(')');
            self.newline();
            self.block(&arm.body);
            self.indent += 1;
            self.start_line();
            self.out.push_str(match arm.terminator {
                CaseTerminator::Break => ";;",
                CaseTerminator::FallThrough => ";&",
                CaseTerminator::Continue => ";;&",
            });
            self.newline();
            self.indent -= 1;
        }
        self.indent -= 1;
        self.start_line();
        self.out.push_str("esac");
    }

    fn function(&mut self, function: &FunctionDef, form: FunctionForm) {
        if form == FunctionForm::Short && is_plain_function_name(function.name.text(self.source)) {
            self.text(function.name);
            self.out.push_str("() ");
        } else {
            // The space keeps a name such as `a+` from reading as a pattern group.
            self.out.push_str("function ");
            self.text(function.name);
            self.out.push_str(" () ");
        }
        self.command(&function.body);
    }

    /// Returns whether the first thing `command` prints is the word `-p`.
    fn starts_with_p(&self, command: &Command) -> bool {
        let CommandKind::Simple(simple) = &command.kind else {
            return false;
        };
        let (Some(Arg::Word(word)), None) = (simple.args.first(), simple.assignments.first())
        else {
            return false;
        };
        plain_text(word, self.source) == "-p"
            && command
                .redirects
                .first()
                .is_none_or(|redirect| word.span.start < redirect.span.start)
    }

    fn is_reserved(&self, word: &Word) -> bool {
        RESERVED_WORDS.contains(&plain_text(word, self.source))
    }

    /// Writes a simple command with its redirections where they stood among its words.
    ///
    /// Moving them would be tidier and is not safe: what a word means can depend on what
    /// stands before it. After a redirection `if` is a command name and not a reserved word.
    fn simple(&mut self, simple: &SimpleCommand, redirects: &[Redirect]) {
        let assignments = simple.assignments.iter().map(|assignment| assignment.span);
        let args = simple.args.iter().map(|arg| match arg {
            Arg::Word(word) => word.span,
            Arg::Assignment(assignment) => assignment.span,
        });
        let mut words = assignments.chain(args).peekable();
        let mut redirects = redirects.iter().peekable();
        let mut written = false;
        loop {
            let word_first = match (words.peek(), redirects.peek()) {
                (Some(word), Some(redirect)) => word.start < redirect.span.start,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if mem::replace(&mut written, true) {
                self.out.push(' ');
            }
            if word_first {
                if let Some(word) = words.next() {
                    self.text(word);
                }
            } else if let Some(redirect) = redirects.next() {
                self.redirect(redirect);
            }
        }
    }

    fn loop_command(&mut self, keyword: &str, command: &LoopCommand) {
        self.out.push_str(keyword);
        self.inline(&command.condition, "do");
        self.block_until(&command.body, "done");
    }

    fn for_command(&mut self, keyword: &str, command: &ForCommand) {
        self.out.push_str(keyword);
        self.text(command.variable);
        if let Some(words) = &command.words {
            self.out.push_str(" in");
            for word in words {
                self.out.push(' ');
                self.text(word.span);
            }
        }
        self.out.push_str("; do");
        self.newline();
        self.block_until(&command.body, "done");
    }

    fn cond(&mut self, expression: &CondExpr) {
        match expression {
            CondExpr::Or(left, right) => {
                self.cond(left);
                self.out.push_str(" || ");
                self.cond(right);
            }
            CondExpr::And(left, right) => {
                self.cond(left);
                self.out.push_str(" && ");
                self.cond(right);
            }
            CondExpr::Not(inner) => {
                self.out.push_str("! ");
                self.cond(inner);
            }
            CondExpr::Group(inner) => {
                self.out.push_str("( ");
                self.cond(inner);
                self.out.push_str(" )");
            }
            CondExpr::Unary(op, operand) => {
                self.text(*op);
                self.out.push(' ');
                self.text(operand.span);
            }
            CondExpr::Binary(left, op, right) => {
                self.text(left.span);
                self.out.push(' ');
                self.text(*op);
                self.out.push(' ');
                self.text(right.span);
            }
            CondExpr::Word(word) => self.text(word.span),
        }
    }

    fn redirect(&mut self, redirect: &Redirect) {
        match redirect.fd {
            Some(RedirectFd::Number(number)) => {
                write!(self.out, "{number}").expect("writing to a string does not fail");
            }
            Some(RedirectFd::Variable(name)) => {
                self.out.push('{');
                self.text(name);
                self.out.push('}');
            }
            None => {}
        }
        let (op, spaced) = match redirect.op {
            RedirectOp::Input => ("<", true),
            RedirectOp::Output => (">", true),
            RedirectOp::Append => (">>", true),
            RedirectOp::Clobber => (">|", true),
            RedirectOp::ReadWrite => ("<>", true),
            RedirectOp::DupInput => ("<&", false),
            RedirectOp::DupOutput => (">&", false),
            RedirectOp::OutputBoth => ("&>", true),
            RedirectOp::AppendBoth => ("&>>", true),
            RedirectOp::HereString => ("<<<", true),
            RedirectOp::HereDoc => ("<<", false),
            RedirectOp::HereDocStripTabs => ("<<-", false),
        };
        self.out.push_str(op);
        let target = match &redirect.target {
            RedirectTarget::Word(word) => word.span,
            RedirectTarget::HereDoc(index) => {
                self.pending.push(*index);
                self.heredocs[*index].delimiter.span
            }
        };
        // An operator directly followed by a process substitution would read as a longer
        // operator, and so would `<<` followed by a delimiter that starts with a dash.
        let first = target.text(self.source).bytes().next();
        if spaced || matches!(first, Some(b'<' | b'>')) || (op == "<<" && first == Some(b'-')) {
            self.out.push(' ');
        }
        self.text(target);
    }
}
