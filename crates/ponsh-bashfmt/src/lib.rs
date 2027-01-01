// Copyright (C) 2026 joker1007
//
// This program is free software: you can redistribute it and/or modify it under the terms
// of the GNU General Public License as published by the Free Software Foundation, either
// version 3 of the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY
// WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A
// PARTICULAR PURPOSE. See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along with this
// program. If not, see <https://www.gnu.org/licenses/>.
//
// This file is a modified version of parts of print_cmd.c of GNU Bash 5.3, which is
// Copyright (C) 1989-2025 Free Software Foundation, Inc. and under the same license.
// It was rewritten in Rust for ponsh on 2026-12-28, and has been changed since; the
// history of the repository has the date of each change. What it takes from print_cmd.c is
// how the text of here-documents is placed, and the tree of joined commands that it is
// placed by. It is not a part of GNU Bash.

//! Writing a tree the way bash writes the commands it has read: what `declare -f` and
//! `type` show of a function, and what `jobs` shows of a job.
//!
//! The layout is that of bash down to its oddities, as scripts and people compare these
//! texts with what bash gave them: a list within a function has a command to a line, each
//! but the last followed by a semicolon; outside a function the commands of a list share a
//! line, though those of an `if`, a loop or a `case` never do; redirections follow the
//! words of a command, with the descriptor they are about where bash writes it; and the
//! text of a here-document comes after the operator that follows its command.
//!
//! Words are copied from the source unchanged.
//!
//! This crate is under the GNU General Public License, version 3 or later, unlike the
//! rest of ponsh: parts of it were written after the source of bash. A shell that is
//! built without it shows these texts in a layout of its own.

use ponsh_syntax::ast::{
    AndOr, AndOrList, Arg, CaseCommand, CaseTerminator, Command, CommandKind, CondExpr, ForCommand,
    FunctionDef, HereDoc, IfBranch, List, ListItem, LoopCommand, Pipe, Pipeline, Redirect,
    RedirectFd, RedirectOp, RedirectTarget, TimeFormat,
};
use ponsh_syntax::{RESERVED_WORDS, Span, plain_text};

/// How much deeper each level is indented.
const STEP: usize = 4;

/// Writes the definition of the function `name` with the body `body` as `declare -f` of
/// bash does. The name and the source need not be text, so the result is bytes.
///
/// # Panics
///
/// Panics if `source` is not what `body` was parsed from, or `heredocs` are not the
/// here-documents of that source.
#[must_use]
pub fn function_as_bash(
    name: &[u8],
    body: &Command,
    heredocs: &[HereDoc],
    source: &[u8],
) -> Vec<u8> {
    let mut printer = Printer::new(source, heredocs);
    if RESERVED_WORDS.iter().any(|word| word.as_bytes() == name) {
        printer.push("function ");
    }
    printer.out.extend_from_slice(name);
    printer.push(" () \n");
    printer.function_body(body);
    printer.push("\n");
    printer.out
}

/// Writes `list`, the pipelines between two separators of a line, as `jobs` of bash shows
/// the job that runs them.
///
/// # Panics
///
/// Panics if `source` is not what `list` was parsed from, or `heredocs` are not the
/// here-documents of that source.
#[must_use]
pub fn and_or_as_bash(list: &AndOrList, heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
    let mut node = and_or_node(list);
    // A job is shown by its commands: whether a pipeline that is all of it was negated
    // is not said.
    if list.rest.is_empty() {
        node.negated = false;
    }
    Printer::new(source, heredocs).whole(&node)
}

/// Writes `pipeline` as `jobs` of bash shows the job that runs it.
///
/// # Panics
///
/// As [`and_or_as_bash`].
#[must_use]
pub fn pipeline_as_bash(pipeline: &Pipeline, heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
    let mut node = pipeline_node(pipeline);
    node.negated = false;
    Printer::new(source, heredocs).whole(&node)
}

/// Writes `command` as `jobs` of bash shows the job that runs it.
///
/// # Panics
///
/// As [`and_or_as_bash`].
#[must_use]
pub fn command_as_bash(command: &Command, heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
    Printer::new(source, heredocs).whole(&Node::leaf(command, Stderr::Apart))
}

/// Writes `command` as `BASH_COMMAND` of bash has it: of a `for`, a `select` and a `case` that
/// is what comes before the body, and of other commands all.
///
/// # Panics
///
/// As [`and_or_as_bash`].
#[must_use]
pub fn head_as_bash(command: &Command, heredocs: &[HereDoc], source: &[u8]) -> Vec<u8> {
    let mut printer = Printer::new(source, heredocs);
    match &command.kind {
        CommandKind::For(head) => printer.for_head("for ", head),
        CommandKind::Select(head) => printer.for_head("select ", head),
        CommandKind::Case(head) => printer.case_head(head),
        _ => return command_as_bash(command, heredocs, source),
    }
    printer.out
}

/// What stands between two commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joint {
    Semicolon,
    Background,
    And,
    Or,
    Pipe,
}

/// Whether what a command writes as errors goes into the pipe after it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stderr {
    Apart,
    Piped,
}

/// Commands as bash holds them: two at a time, joined, each of which may be such a pair
/// again. Where the text of a here-document goes follows from how the pairs nest.
struct Node<'a> {
    timed: Option<TimeFormat>,
    negated: bool,
    /// Whether it is two `!` that take each other back, with nothing after them.
    cancelled: bool,
    kind: Kind<'a>,
}

enum Kind<'a> {
    Leaf(&'a Command, Stderr),
    /// The second is missing after the `&` that ends a list.
    Pair(Box<Node<'a>>, Joint, Option<Box<Node<'a>>>),
}

impl<'a> Node<'a> {
    fn leaf(command: &'a Command, stderr: Stderr) -> Self {
        Node {
            timed: None,
            negated: false,
            cancelled: false,
            kind: Kind::Leaf(command, stderr),
        }
    }

    fn pair(first: Node<'a>, joint: Joint, second: Option<Node<'a>>) -> Self {
        Node {
            timed: None,
            negated: false,
            cancelled: false,
            kind: Kind::Pair(Box::new(first), joint, second.map(Box::new)),
        }
    }
}

/// A pipeline pairs its first command with the rest of it.
fn pipeline_node(pipeline: &Pipeline) -> Node<'_> {
    let stderr = |pipe: Option<&(Pipe, Command)>| match pipe {
        Some((Pipe::StdoutAndStderr, _)) => Stderr::Piped,
        _ => Stderr::Apart,
    };
    let last = pipeline
        .rest
        .last()
        .map_or(&pipeline.first, |(_, last)| last);
    let mut node = Node::leaf(last, Stderr::Apart);
    for at in (0..pipeline.rest.len()).rev() {
        let command = match at.checked_sub(1) {
            Some(before) => &pipeline.rest[before].1,
            None => &pipeline.first,
        };
        let first = Node::leaf(command, stderr(pipeline.rest.get(at)));
        node = Node::pair(first, Joint::Pipe, Some(node));
    }
    node.timed = pipeline.timed;
    node.negated = pipeline.negated;
    node.cancelled = pipeline.timed.is_none() && !pipeline.negated && pipeline.first.is_empty();
    node
}

/// A list pairs all that came before with its next part.
fn and_or_node(list: &AndOrList) -> Node<'_> {
    let mut node = pipeline_node(&list.first);
    for (op, pipeline) in &list.rest {
        let joint = match op {
            AndOr::And => Joint::And,
            AndOr::Or => Joint::Or,
        };
        node = Node::pair(node, joint, Some(pipeline_node(pipeline)));
    }
    node
}

fn list_node(list: &[ListItem]) -> Option<Node<'_>> {
    let joint = |item: &ListItem| {
        if item.background {
            Joint::Background
        } else {
            Joint::Semicolon
        }
    };
    let (first, rest) = list.split_first()?;
    let mut node = and_or_node(&first.list);
    let mut before = first;
    for item in rest {
        node = Node::pair(node, joint(before), Some(and_or_node(&item.list)));
        before = item;
    }
    if before.background {
        node = Node::pair(node, Joint::Background, None);
    }
    Some(node)
}

struct Printer<'a> {
    source: &'a [u8],
    heredocs: &'a [HereDoc],
    out: Vec<u8>,
    /// How many blanks a line starts with.
    indentation: usize,
    /// How many of the commands that come next are not indented, being on a line that
    /// has started.
    unindented: usize,
    /// How many function definitions this is inside of.
    functions: usize,
    /// How many pairs of commands this is inside of: the text of a here-document waits
    /// for what joins the pair.
    pairs: usize,
    /// The here-documents whose text is still to be written, and whether their leading
    /// tabs go.
    deferred: Vec<(usize, Tabs)>,
    /// Whether the text of a here-document was the last thing written, after which no
    /// semicolon follows.
    after_heredoc: bool,
    /// How long the output was when it last ended a command by itself. The bytes cannot
    /// tell: a word may end in a quoted `&` or line break.
    closed: Option<usize>,
}

/// Whether the tabs that lines of a here-document start with are part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tabs {
    Kept,
    Stripped,
}

impl<'a> Printer<'a> {
    fn new(source: &'a [u8], heredocs: &'a [HereDoc]) -> Self {
        Printer {
            source,
            heredocs,
            out: Vec::new(),
            indentation: 0,
            unindented: 0,
            functions: 0,
            pairs: 0,
            deferred: Vec::new(),
            after_heredoc: false,
            closed: None,
        }
    }

    fn whole(mut self, node: &Node) -> Vec<u8> {
        self.node(node);
        self.flush();
        self.out
    }

    fn push(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    fn text(&mut self, span: Span) {
        self.out.extend_from_slice(span.bytes(self.source));
    }

    fn indent(&mut self) {
        self.out.resize(self.out.len() + self.indentation, b' ');
    }

    /// Starts a line with `text`.
    fn line(&mut self, text: &str) {
        self.push("\n");
        self.indent();
        self.push(text);
    }

    /// Ends a command, unless what was written ends one already: the `&` that ends a
    /// list, or the text of a here-document.
    fn semicolon(&mut self) {
        if self.closed != Some(self.out.len()) {
            self.push(";");
        }
    }

    /// Notes that what was written ends a command by itself.
    fn close(&mut self) {
        self.closed = Some(self.out.len());
    }

    /// Writes `joint`, and after it the texts of the here-documents that waited for it.
    fn join(&mut self, joint: &str) {
        let shown = !matches!(joint, "" | ";");
        if shown {
            self.push(joint);
        }
        if self.deferred.is_empty() {
            return;
        }
        self.push("\n");
        for (index, tabs) in std::mem::take(&mut self.deferred) {
            self.heredoc_text(index, tabs);
            self.push("\n");
        }
        if shown {
            self.push(" ");
        } else {
            self.close();
        }
        self.after_heredoc = true;
    }

    /// Writes the texts of the here-documents that still wait.
    fn flush(&mut self) {
        if !self.deferred.is_empty() {
            self.join("");
        }
    }

    fn heredoc_text(&mut self, index: usize, tabs: Tabs) {
        let heredoc = &self.heredocs[index];
        let stripped = |line: &'a [u8]| match tabs {
            Tabs::Kept => line,
            Tabs::Stripped => {
                let tabs = line.iter().take_while(|&&byte| byte == b'\t').count();
                &line[tabs..]
            }
        };
        let body = heredoc.body.span.bytes(self.source);
        let mut continues = false;
        for line in body.split_inclusive(|&byte| byte == b'\n') {
            // The tabs are within a line if the one before goes on in this one.
            self.out
                .extend_from_slice(if continues { line } else { stripped(line) });
            let text = line.strip_suffix(b"\n").unwrap_or(line);
            let backslashes = text.iter().rev().take_while(|&&byte| byte == b'\\');
            continues = !heredoc.quoted && backslashes.count() % 2 == 1;
        }
        self.out
            .extend_from_slice(stripped(heredoc.terminator.bytes(self.source)));
    }

    fn list(&mut self, list: &List) {
        if let Some(node) = list_node(list) {
            self.node(&node);
        }
    }

    fn node(&mut self, node: &Node) {
        if self.unindented > 0 {
            self.unindented -= 1;
        } else {
            self.indent();
        }
        match node.timed {
            Some(TimeFormat::Default) => self.push("time "),
            Some(TimeFormat::Posix) => self.push("time -p "),
            None => {}
        }
        if node.negated {
            self.push("! ");
        }
        // bash leaves nothing, which cannot be read again.
        if node.cancelled {
            self.push("! ! ");
        }
        match &node.kind {
            Kind::Leaf(command, stderr) => self.command(command, *stderr),
            Kind::Pair(first, joint, second) => {
                self.unindented += 1;
                self.pairs += 1;
                self.node(first);
                self.joint(*joint, second.is_some());
                if let Some(second) = second {
                    self.node(second);
                }
                // Within another pair the texts wait for what joins that one.
                if self.pairs == 1 {
                    self.flush();
                }
                self.pairs -= 1;
            }
        }
    }

    /// Writes what joins a command to the next, which is there or not.
    fn joint(&mut self, joint: Joint, followed: bool) {
        match joint {
            Joint::Pipe | Joint::Background => {
                let bare = self.deferred.is_empty();
                self.join(if joint == Joint::Pipe { " |" } else { " &" });
                if joint == Joint::Background && bare {
                    self.close();
                }
                if joint == Joint::Pipe || followed {
                    self.push(" ");
                    self.unindented += 1;
                }
            }
            Joint::And | Joint::Or => {
                self.join(if joint == Joint::And { " && " } else { " || " });
                if followed {
                    self.unindented += 1;
                }
            }
            Joint::Semicolon => {
                if !self.deferred.is_empty() {
                    self.join(if self.functions > 0 { "" } else { ";" });
                } else if !std::mem::take(&mut self.after_heredoc) {
                    self.push(";");
                }
                if self.functions > 0 {
                    self.push("\n");
                } else {
                    self.push(" ");
                    if followed {
                        self.unindented += 1;
                    }
                }
            }
        }
    }

    fn command(&mut self, command: &Command, stderr: Stderr) {
        match &command.kind {
            CommandKind::Simple(simple) => {
                let assignments = simple.assignments.iter().map(|assignment| assignment.span);
                let args = simple.args.iter().map(|arg| match arg {
                    Arg::Word(word) => word.span,
                    Arg::Assignment(assignment) => assignment.span,
                });
                // With the redirections after the words, a word that followed one of
                // them and was the name of a command for that would be read as the
                // reserved word it looks like.
                let first = simple
                    .args
                    .first()
                    .filter(|_| simple.assignments.is_empty());
                if let Some(Arg::Word(word)) = first
                    && RESERVED_WORDS.contains(&plain_text(word, self.source))
                    && command
                        .redirects
                        .iter()
                        .any(|redirect| redirect.span.start < word.span.start)
                {
                    self.push("\\");
                }
                let mut words = false;
                for word in assignments.chain(args) {
                    if std::mem::replace(&mut words, true) {
                        self.push(" ");
                    }
                    self.text(word);
                }
                if words && (!command.redirects.is_empty() || stderr == Stderr::Piped) {
                    self.push(" ");
                }
                return self.redirects(&command.redirects, stderr);
            }
            CommandKind::BraceGroup(list) => self.group(list),
            CommandKind::Subshell(list) => {
                self.push("( ");
                self.unindented += 1;
                self.list(list);
                self.flush();
                self.push(" )");
                self.after_heredoc = false;
            }
            CommandKind::If(command) => {
                self.if_command(&command.branches, command.else_body.as_ref());
            }
            CommandKind::While(command) => self.loop_command("while ", command),
            CommandKind::Until(command) => self.loop_command("until ", command),
            CommandKind::For(command) => self.for_command("for ", command),
            CommandKind::Select(command) => self.for_command("select ", command),
            CommandKind::ArithFor(command) => {
                self.push("for ((");
                let parts = [&command.init, &command.condition, &command.update];
                for (index, part) in parts.into_iter().enumerate() {
                    if index > 0 {
                        self.push("; ");
                    }
                    // A part that is left out is true, and bash says so.
                    match part.span.bytes(self.source).trim_ascii_start() {
                        [] => self.push("1"),
                        part => self.out.extend_from_slice(part),
                    }
                }
                self.push("))");
                self.body(&command.body);
            }
            CommandKind::Case(command) => self.case_command(command),
            CommandKind::Cond(expression) => {
                self.push("[[ ");
                self.cond(expression);
                self.push(" ]]");
            }
            CommandKind::Arith(expression) => {
                self.push("((");
                self.text(expression.span);
                self.push("))");
            }
            CommandKind::Function(function) => self.function(function),
            CommandKind::Coproc(coproc) => {
                self.push("coproc ");
                match coproc.name {
                    Some(name) => {
                        self.text(name);
                        self.push(" ");
                    }
                    None if !matches!(coproc.body.kind, CommandKind::Simple(_)) => {
                        self.push("COPROC ");
                    }
                    None => {}
                }
                self.unindented += 1;
                self.node(&Node::leaf(&coproc.body, Stderr::Apart));
            }
        }
        if !command.redirects.is_empty() || stderr == Stderr::Piped {
            self.push(" ");
            self.redirects(&command.redirects, stderr);
        }
    }

    /// Braces around a list: on lines of their own within a function, on one line
    /// elsewhere.
    fn group(&mut self, list: &List) {
        self.push("{ ");
        if self.functions > 0 {
            self.push("\n");
            self.indentation += STEP;
        } else {
            self.unindented += 1;
        }
        self.list(list);
        self.flush();
        if self.functions > 0 {
            self.indentation -= STEP;
            self.line("}");
        } else {
            self.semicolon();
            self.push(" }");
        }
        self.after_heredoc = false;
    }

    /// Writes the word that follows the condition of an `if` or a loop: on the line of
    /// the condition, or after the text of a here-document on one of its own, which
    /// starts with `blanks` blanks.
    fn after_condition(&mut self, word: &str, blanks: usize) {
        if std::mem::take(&mut self.after_heredoc) {
            self.out.resize(self.out.len() + blanks, b' ');
        } else {
            self.push(" ");
        }
        self.push(word);
    }

    /// A list one level deeper, on lines of its own.
    fn deeper(&mut self, list: &List) {
        self.indentation += STEP;
        self.list(list);
        self.flush();
        self.indentation -= STEP;
    }

    /// An `if` with the branches after its first as bash has them: an `if` of their own
    /// within its `else`.
    fn if_command(&mut self, branches: &[IfBranch], otherwise: Option<&List>) {
        let Some((first, rest)) = branches.split_first() else {
            return;
        };
        self.push("if ");
        self.unindented += 1;
        self.list(&first.condition);
        self.flush();
        self.semicolon();
        // After the text of a here-document the word is on a line of its own, which bash
        // indents by one step however deep the `if` is.
        self.after_condition("then\n", STEP);
        self.deeper(&first.body);
        if !rest.is_empty() {
            self.semicolon();
            self.line("else\n");
            self.indentation += STEP;
            self.indent();
            self.if_command(rest, otherwise);
            self.indentation -= STEP;
        } else if let Some(otherwise) = otherwise {
            self.semicolon();
            self.line("else\n");
            self.deeper(otherwise);
        }
        self.semicolon();
        self.line("fi");
    }

    fn loop_command(&mut self, keyword: &str, command: &LoopCommand) {
        self.push(keyword);
        self.unindented += 1;
        self.list(&command.condition);
        self.flush();
        self.semicolon();
        self.after_condition("do\n", self.indentation);
        self.deeper(&command.body);
        self.semicolon();
        self.line("done");
    }

    fn for_command(&mut self, keyword: &str, command: &ForCommand) {
        self.for_head(keyword, command);
        self.push(";");
        self.body(&command.body);
    }

    fn for_head(&mut self, keyword: &str, command: &ForCommand) {
        self.push(keyword);
        self.text(command.variable);
        self.push(" in ");
        match &command.words {
            Some(words) => {
                for (index, word) in words.iter().enumerate() {
                    if index > 0 {
                        self.push(" ");
                    }
                    self.text(word.span);
                }
            }
            None => self.push("\"$@\""),
        }
    }

    /// The body of a loop that is counted, from `do` to `done`.
    fn body(&mut self, body: &List) {
        self.line("do\n");
        self.indentation += STEP;
        self.list(body);
        self.flush();
        self.semicolon();
        self.indentation -= STEP;
        self.line("done");
    }

    fn case_head(&mut self, command: &CaseCommand) {
        self.push("case ");
        self.text(command.subject.span);
        self.push(" in ");
    }

    fn case_command(&mut self, command: &CaseCommand) {
        self.case_head(command);
        self.indentation += STEP;
        for arm in &command.arms {
            self.line("");
            // The word that ends the command can only be a pattern after a parenthesis.
            let ends = |word: &ponsh_syntax::ast::Word| plain_text(word, self.source) == "esac";
            if arm.patterns.first().is_some_and(ends) {
                self.push("(");
            }
            for (index, pattern) in arm.patterns.iter().enumerate() {
                if index > 0 {
                    self.push(" | ");
                }
                self.text(pattern.span);
            }
            self.push(")\n");
            self.indentation += STEP;
            self.list(&arm.body);
            self.indentation -= STEP;
            self.flush();
            self.line(match arm.terminator {
                CaseTerminator::Break => ";;",
                CaseTerminator::FallThrough => ";&",
                CaseTerminator::Continue => ";;&",
            });
        }
        self.indentation -= STEP;
        self.line("esac");
    }

    fn cond(&mut self, expression: &CondExpr) {
        match expression {
            CondExpr::Or(left, right) => {
                self.cond(left);
                self.push(" || ");
                self.cond(right);
            }
            CondExpr::And(left, right) => {
                self.cond(left);
                self.push(" && ");
                self.cond(right);
            }
            CondExpr::Not(inner) => {
                self.push("! ");
                self.cond(inner);
            }
            CondExpr::Group(inner) => {
                self.push("( ");
                self.cond(inner);
                self.push(" )");
            }
            CondExpr::Unary(op, operand) => {
                self.text(*op);
                self.push(" ");
                self.text(operand.span);
            }
            CondExpr::Binary(left, op, right) => {
                self.text(left.span);
                self.push(" ");
                self.text(*op);
                self.push(" ");
                self.text(right.span);
            }
            // A word by itself is tested for not being empty, and bash says so.
            CondExpr::Word(word) => {
                self.push("-n ");
                self.text(word.span);
            }
        }
    }

    /// A function that is defined within what is written.
    fn function(&mut self, function: &FunctionDef) {
        self.push("function ");
        self.text(function.name);
        self.push(" () \n");
        self.indent();
        self.function_body(&function.body);
    }

    /// The braces of a function with what is between them, and the redirections of the
    /// function after them. A body that is no list in braces stands between braces
    /// whole.
    fn function_body(&mut self, body: &Command) {
        self.push("{ \n");
        self.functions += 1;
        self.indentation += STEP;
        let redirects: &[Redirect] = if let CommandKind::BraceGroup(list) = &body.kind {
            self.list(list);
            &body.redirects
        } else {
            self.node(&Node::leaf(body, Stderr::Apart));
            &[]
        };
        self.flush();
        self.indentation -= STEP;
        self.functions -= 1;
        self.line("}");
        if redirects.is_empty() {
            self.after_heredoc = false;
        } else {
            self.push(" ");
            self.redirects(redirects, Stderr::Apart);
        }
    }

    /// The redirections of a command, one after the other. The texts of here-documents
    /// follow them, at once or when the command is joined to the next.
    fn redirects(&mut self, redirects: &[Redirect], stderr: Stderr) {
        if redirects.is_empty() && stderr == Stderr::Apart {
            return;
        }
        self.after_heredoc = false;
        let mut texts = Vec::new();
        for (index, redirect) in redirects.iter().enumerate() {
            if index > 0 {
                self.push(" ");
            }
            if let Some(text) = self.redirect(redirect) {
                texts.push(text);
            }
        }
        if stderr == Stderr::Piped {
            if !redirects.is_empty() {
                self.push(" ");
            }
            self.push("2>&1");
        }
        if texts.is_empty() {
            return;
        }
        if self.pairs > 0 {
            self.deferred.extend(texts);
            return;
        }
        self.push("\n");
        for (index, tabs) in texts {
            self.heredoc_text(index, tabs);
            self.push("\n");
        }
        self.close();
        self.after_heredoc = true;
    }

    /// The descriptor before an operator, where it is not `usual`, the one the operator
    /// is about when none is written.
    fn descriptor(&mut self, fd: Option<RedirectFd>, usual: u32) {
        match fd {
            Some(RedirectFd::Number(number)) if number != usual => {
                self.push(&number.to_string());
            }
            Some(RedirectFd::Variable(name)) => {
                self.push("{");
                self.text(name);
                self.push("}");
            }
            Some(RedirectFd::Number(_)) | None => {}
        }
    }

    /// Writes one redirection. Of a here-document that is the operator and the word that
    /// ends it; which text is still to be written is returned.
    fn redirect(&mut self, redirect: &Redirect) -> Option<(usize, Tabs)> {
        let target = match &redirect.target {
            RedirectTarget::Word(word) => word.span,
            RedirectTarget::HereDoc(index) => {
                let tabs = match redirect.op {
                    RedirectOp::HereDocStripTabs => Tabs::Stripped,
                    _ => Tabs::Kept,
                };
                self.descriptor(redirect.fd, 0);
                self.push(if tabs == Tabs::Stripped { "<<-" } else { "<<" });
                let heredoc = &self.heredocs[*index];
                let end = heredoc.terminator.bytes(self.source);
                if heredoc.quoted && !end.contains(&b'\'') {
                    // However the word was quoted, bash shows it in single quotes.
                    self.push("'");
                    let tabs = end.iter().take_while(|&&byte| byte == b'\t').count();
                    self.out
                        .extend_from_slice(if redirect.op == RedirectOp::HereDocStripTabs {
                            &end[tabs..]
                        } else {
                            end
                        });
                    self.push("'");
                } else {
                    self.text(heredoc.delimiter.span);
                }
                return Some((*index, tabs));
            }
        };
        let (usual, op) = match redirect.op {
            RedirectOp::Input => (0, "< "),
            RedirectOp::Output => (1, "> "),
            RedirectOp::Append => (1, ">> "),
            RedirectOp::Clobber => (1, ">| "),
            RedirectOp::ReadWrite => (0, "<> "),
            RedirectOp::HereString | RedirectOp::HereDoc | RedirectOp::HereDocStripTabs => {
                (0, "<<< ")
            }
            RedirectOp::OutputBoth => (1, "&> "),
            RedirectOp::AppendBoth => (1, "&>> "),
            RedirectOp::DupInput => (0, "<&"),
            RedirectOp::DupOutput => (1, ">&"),
        };
        let both = matches!(redirect.op, RedirectOp::OutputBoth | RedirectOp::AppendBoth);
        let copies = matches!(redirect.op, RedirectOp::DupInput | RedirectOp::DupOutput);
        let text = target.bytes(self.source);
        let numbered = text.strip_suffix(b"-").unwrap_or(text);
        let written = match redirect.fd {
            Some(RedirectFd::Number(number)) => Some(number),
            Some(RedirectFd::Variable(_)) => None,
            None => Some(usual),
        };
        if let Some(number) = written
            && copies
            && numbered.iter().all(u8::is_ascii_digit)
        {
            // A copy of a descriptor, or its end, is written with the descriptor it is
            // made at.
            self.push(&number.to_string());
        } else if !both {
            self.descriptor(redirect.fd, usual);
        }
        // The end of a descriptor is written one way, whichever way it was opened.
        self.push(if copies && text == b"-" { ">&" } else { op });
        self.text(target);
        None
    }
}
