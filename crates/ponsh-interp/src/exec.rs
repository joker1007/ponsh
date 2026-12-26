//! Running commands: lists, pipelines, compound commands, simple commands and functions.

use std::ffi::CString;
use std::io;
use std::rc::Rc;
use std::time::Instant;

use ponsh_pattern::Pattern;
use ponsh_syntax::ast::{
    AndOr, AndOrList, Arg, AssignValue, Assignment, CaseTerminator, Command, CommandKind, ListItem,
    Pipe, Pipeline, ProcessDirection, RedirectOp, RedirectTarget, SimpleCommand, TimeFormat,
    WordPartKind,
};
use ponsh_syntax::{ParseOptions, Script};
use ponsh_sys::{Fd, Fork, Who};

use crate::builtins;
use crate::jobs::{Ground, wait_for};
use crate::redirect::FIRST_PRIVATE_FD;
use crate::shell::{Chunk, Exec, Flow, Function, Shell};
use crate::util::{Bytes, c_string, describe, lossy};
use crate::vars::{Value, Var};

/// How deep function calls may nest. The interpreter recurses for each call, so this bounds
/// its stack use.
const MAX_CALL_DEPTH: usize = 5000;

/// How much here-document text is written straight into a pipe. A pipe holds at least this
/// much, so the write cannot block.
const PIPE_CAPACITY: usize = 4096;

/// An assignment with its value expanded.
#[derive(Debug)]
pub(crate) struct Assign<'a> {
    pub(crate) name: &'a str,
    pub(crate) subscript: Option<Bytes>,
    pub(crate) append: bool,
    pub(crate) value: Rhs,
}

/// The expanded right-hand side of an assignment.
#[derive(Debug)]
pub(crate) enum Rhs {
    Scalar(Bytes),
    /// The elements of an array literal, each with its key if it was written `[key]=value`.
    Array(Vec<(Option<Bytes>, Bytes)>),
}

/// A command in which aliases were replaced by what they stand for.
#[derive(Debug, Default)]
pub(crate) struct AliasExpansion {
    /// The source of the command after the replacement.
    text: String,
    /// Where in it the replacements are.
    ranges: Vec<std::ops::Range<usize>>,
    /// The aliases that were replaced, with those that led to them.
    names: Vec<String>,
    /// The line the command is on.
    line: i64,
}

impl AliasExpansion {
    /// How many lines come before the first line of `source`, if it is this command.
    pub(crate) fn lines_before(&self, source: &str) -> i64 {
        if self.text == source {
            self.line - 1
        } else {
            0
        }
    }
}

impl Shell {
    pub(crate) fn parse_options(&self) -> ParseOptions {
        let mut options = ParseOptions::default();
        options.extglob = self.shopts.extglob;
        options
    }

    /// Parses all of `source`. Reports a syntax error and returns `None` if there is one.
    pub(crate) fn parse(&mut self, source: &str) -> Option<(Chunk, Script)> {
        match ponsh_syntax::parse_with(source, self.parse_options()) {
            Ok(mut script) => {
                let chunk = Chunk {
                    source: Rc::from(source),
                    heredocs: Rc::from(std::mem::take(&mut script.heredocs)),
                };
                Some((chunk, script))
            }
            Err(error) => {
                self.report(format_args!("syntax error: {error}"));
                self.status = 2;
                None
            }
        }
    }

    /// Runs `source` the way a script is read: one line of commands is parsed and run before
    /// the next is looked at, so a command can change how what follows it is read.
    ///
    /// At the top level, an error that abandons a command line goes on with the next line.
    pub(crate) fn run_lines(&mut self, source: &str, top_level: bool) -> Exec {
        let source: Rc<str> = Rc::from(source);
        let saved = self.position.replace((Rc::clone(&source), 0));
        let mut offset = 0;
        let mut result = Ok(());
        while offset < source.len() {
            match ponsh_syntax::parse_line(&source, offset, self.parse_options()) {
                Ok((mut script, next)) => {
                    offset = next;
                    let chunk = Chunk {
                        source: Rc::clone(&source),
                        heredocs: Rc::from(std::mem::take(&mut script.heredocs)),
                    };
                    match self.run_list(&chunk, &script.items) {
                        Ok(()) => {}
                        Err(Flow::Abort) if top_level => {}
                        Err(flow) => {
                            result = Err(flow);
                            break;
                        }
                    }
                }
                Err(error) => {
                    self.report(format_args!("syntax error: {error}"));
                    self.status = 2;
                    break;
                }
            }
        }
        self.position = saved;
        result
    }

    /// Runs `source` as part of what the shell is doing: for `eval`, `.` and traps.
    pub(crate) fn run_text(&mut self, source: &str) -> Exec {
        self.run_lines(source, false)
    }

    /// Runs `source` as a script and returns the exit status.
    ///
    /// Call [`Shell::finish`] afterwards to run the `EXIT` trap.
    pub fn run(&mut self, source: &str) -> i32 {
        // Whatever stopped the script, its status is the shell's.
        let _ = self.run_lines(source, true);
        self.status
    }

    /// Runs `source`, the contents of the script `path`, and returns the exit status.
    pub fn run_file(&mut self, path: Vec<u8>, source: &str) -> i32 {
        self.sources.push(path);
        self.run(source)
    }

    /// Runs `source` as the argument of `-c` and returns the exit status.
    ///
    /// bash reports some errors with another status when the commands come from `-c` than
    /// when they come from a file; this is the entry point that does the same.
    pub fn run_command_string(&mut self, source: &str) -> i32 {
        self.command_string = true;
        self.run(source)
    }

    /// Runs the `EXIT` trap, if one is set, and returns the status the shell exits with.
    pub fn finish(&mut self) -> i32 {
        if let Some(command) = self.traps.remove("EXIT") {
            let status = self.status;
            let command = lossy(&command).into_owned();
            if self.run_text(&command) != Err(Flow::Exit) {
                self.status = status;
            }
        }
        self.status & 0xff
    }

    /// Runs the `ERR` trap, if one is set, for a command that has just failed.
    fn run_err_trap(&mut self) -> Exec {
        // Functions do not inherit the trap: a failure inside one counts once, when the
        // call itself has failed.
        if self.trap_running || !self.call_stack.is_empty() {
            return Ok(());
        }
        let Some(command) = self
            .traps
            .get("ERR")
            .map(|command| lossy(command).into_owned())
        else {
            return Ok(());
        };
        let status = self.status;
        self.trap_running = true;
        let result = self.run_text(&command);
        self.trap_running = false;
        self.status = status;
        result
    }

    /// Runs the traps of the signals that have arrived.
    pub(crate) fn run_pending_traps(&mut self) -> Exec {
        for signal in ponsh_sys::take_pending_signals() {
            let command = ponsh_sys::signal_name(signal).and_then(|name| self.traps.get(name));
            let Some(command) = command.map(|command| lossy(command).into_owned()) else {
                // The interrupt key ends the command line an interactive shell is running.
                if signal == ponsh_sys::SIGINT && self.interactive {
                    self.status = 128 + signal;
                    return Err(Flow::Abort);
                }
                continue;
            };
            let status = self.status;
            self.run_text(&command)?;
            self.status = status;
        }
        Ok(())
    }

    fn pipe(&mut self) -> Exec<(Fd, Fd)> {
        match ponsh_sys::pipe() {
            Ok(ends) => Ok(ends),
            Err(error) => self.fail(format_args!("pipe: {}", describe(&error))),
        }
    }

    /// Makes this process, a fresh copy of the shell, a subshell.
    pub(crate) fn enter_subshell(&mut self) {
        self.subshell = true;
        // The jobs can still be listed and signalled, though no longer waited for.
        self.finished.clear();
        self.unreaped = 0;
        // Traps are not inherited, except that ignored signals stay ignored.
        let caught: Vec<String> = self
            .traps
            .iter()
            .filter(|(_, command)| !command.is_empty())
            .map(|(name, _)| name.clone())
            .collect();
        for name in caught {
            self.traps.remove(&name);
            if let Some(signal) = ponsh_sys::signal_number(&name) {
                let _ = ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Default);
            }
        }
        self.traps_armed = false;
    }

    /// Ends a subshell with the status of what it ran.
    pub(crate) fn leave_subshell(&mut self, _result: Exec) -> ! {
        let status = self.finish();
        ponsh_sys::exit(status)
    }

    /// Runs the commands of `list` in order.
    pub(crate) fn run_list(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec {
        for item in list {
            if item.background {
                self.run_background(chunk, &item.list)?;
            } else {
                self.run_and_or(chunk, &item.list)?;
            }
            if self.traps_armed {
                self.run_pending_traps()?;
            }
        }
        Ok(())
    }

    fn run_background(&mut self, chunk: &Chunk, list: &AndOrList) -> Exec {
        let mut launch = self.launch(Ground::Back);
        match self.fork_in(&mut launch)? {
            Fork::Child => {
                self.enter_subshell();
                // A background command does not read the terminal the shell reads, unless
                // job control is there to stop it when it tries.
                if launch.group().is_none()
                    && let Ok(null) = ponsh_sys::open(c"/dev/null", ponsh_sys::OpenMode::Read)
                {
                    let _ = ponsh_sys::dup2(null, ponsh_sys::STDIN);
                    ponsh_sys::close(null);
                }
                let lone = list.rest.is_empty() && is_plain(&list.first);
                self.replace_next = lone;
                let result = self.run_and_or(chunk, list);
                self.leave_subshell(result)
            }
            Fork::Parent(_) => {
                self.add_background(&launch, list_text(chunk, list));
                self.status = 0;
                Ok(())
            }
        }
    }

    /// Runs `run` with `set -e` suspended, as for a command whose status is tested.
    fn tested(&mut self, run: impl FnOnce(&mut Self) -> Exec) -> Exec {
        self.no_errexit += 1;
        let result = run(self);
        self.no_errexit -= 1;
        result
    }

    fn run_and_or(&mut self, chunk: &Chunk, list: &AndOrList) -> Exec {
        self.reap();
        let Some(final_index) = list.rest.len().checked_sub(1) else {
            return self.run_pipeline(chunk, &list.first);
        };
        self.tested(|shell| shell.run_pipeline(chunk, &list.first))?;
        for (index, (operator, pipeline)) in list.rest.iter().enumerate() {
            let wanted = match operator {
                AndOr::And => self.status == 0,
                AndOr::Or => self.status != 0,
            };
            if !wanted {
                continue;
            }
            if index < final_index {
                self.tested(|shell| shell.run_pipeline(chunk, pipeline))?;
            } else {
                self.run_pipeline(chunk, pipeline)?;
            }
        }
        Ok(())
    }

    fn run_pipeline(&mut self, chunk: &Chunk, pipeline: &Pipeline) -> Exec {
        let started = pipeline.timed.map(|format| {
            let (own, children) = (
                ponsh_sys::cpu_time(Who::Own),
                ponsh_sys::cpu_time(Who::Children),
            );
            (format, Instant::now(), own, children)
        });
        let run = |shell: &mut Self| {
            if pipeline.rest.is_empty() {
                let result = shell.run_command(chunk, &pipeline.first);
                // PIPESTATUS is then the status of this one command.
                shell.pipestatus.clear();
                result
            } else {
                shell.run_pipes(chunk, pipeline)
            }
        };
        let result = if pipeline.negated {
            self.tested(run)
        } else {
            run(self)
        };
        if let Some((format, start, own, children)) = started {
            let real = start.elapsed();
            let (own_now, children_now) = (
                ponsh_sys::cpu_time(Who::Own),
                ponsh_sys::cpu_time(Who::Children),
            );
            let user = (own_now.user + children_now.user).saturating_sub(own.user + children.user);
            let system =
                (own_now.system + children_now.system).saturating_sub(own.system + children.system);
            let report = match format {
                TimeFormat::Posix => format!(
                    "real {:.2}\nuser {:.2}\nsys {:.2}\n",
                    real.as_secs_f64(),
                    user.as_secs_f64(),
                    system.as_secs_f64()
                ),
                TimeFormat::Default => {
                    let line = |label: &str, time: std::time::Duration| {
                        let seconds = time.as_secs_f64() % 60.0;
                        format!("{label}\t{}m{seconds:.3}s\n", time.as_secs() / 60)
                    };
                    format!(
                        "\n{}{}{}",
                        line("real", real),
                        line("user", user),
                        line("sys", system)
                    )
                }
            };
            let _ = ponsh_sys::write_all(ponsh_sys::STDERR, report.as_bytes());
        }
        result?;
        if pipeline.negated {
            self.status = i32::from(self.status == 0);
        } else if self.status != 0 && self.no_errexit == 0 {
            self.run_err_trap()?;
            if self.options.errexit {
                return Err(Flow::Exit);
            }
        }
        Ok(())
    }

    fn run_pipes(&mut self, chunk: &Chunk, pipeline: &Pipeline) -> Exec {
        let commands = std::iter::once(&pipeline.first)
            .chain(pipeline.rest.iter().map(|(_, command)| command));
        let mut launch = self.launch(Ground::Fore);
        let mut input: Option<Fd> = None;
        for (index, command) in commands.enumerate() {
            let pipe_kind = pipeline.rest.get(index).map(|(kind, _)| *kind);
            let output = match pipe_kind.map(|kind| self.pipe().map(|ends| (kind, ends))) {
                Some(Ok(output)) => Some(output),
                Some(Err(flow)) => {
                    if let Some(input) = input {
                        ponsh_sys::close(input);
                    }
                    launch.abandon();
                    self.reclaim_terminal();
                    return Err(flow);
                }
                None => None,
            };
            let fork = match self.fork_in(&mut launch) {
                Ok(fork) => fork,
                Err(flow) => {
                    // The commands that run already would wait for input that never comes.
                    if let Some(input) = input {
                        ponsh_sys::close(input);
                    }
                    if let Some((_, (read, write))) = output {
                        ponsh_sys::close(read);
                        ponsh_sys::close(write);
                    }
                    launch.abandon();
                    self.reclaim_terminal();
                    return Err(flow);
                }
            };
            match fork {
                Fork::Child => {
                    if let Some(input) = input {
                        let _ = ponsh_sys::dup2(input, ponsh_sys::STDIN);
                        ponsh_sys::close(input);
                    }
                    if let Some((kind, (read, write))) = output {
                        ponsh_sys::close(read);
                        let _ = ponsh_sys::dup2(write, ponsh_sys::STDOUT);
                        if kind == Pipe::StdoutAndStderr {
                            let _ = ponsh_sys::dup2(write, ponsh_sys::STDERR);
                        }
                        ponsh_sys::close(write);
                    }
                    self.enter_subshell();
                    self.replace_next = matches!(command.kind, CommandKind::Simple(_));
                    let result = self.run_command(chunk, command);
                    self.leave_subshell(result)
                }
                Fork::Parent(_) => {
                    if let Some(input) = input.take() {
                        ponsh_sys::close(input);
                    }
                    if let Some((_, (read, write))) = output {
                        ponsh_sys::close(write);
                        input = Some(read);
                    }
                }
            }
        }
        let statuses = self.wait_launch(launch, || pipeline_text(chunk, pipeline))?;
        let last = statuses.last().copied().unwrap_or(0);
        self.status = if self.options.pipefail {
            statuses
                .iter()
                .rev()
                .copied()
                .find(|&status| status != 0)
                .unwrap_or(0)
        } else {
            last
        };
        self.pipestatus = statuses;
        Ok(())
    }

    /// Runs one command with its redirections.
    pub(crate) fn run_command(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        // The pipes of the process substitutions in this command are its own to close.
        let process_fds = self.process_fds.len();
        let result = self.run_redirected(chunk, command);
        for fd in self.process_fds.drain(process_fds..) {
            ponsh_sys::close(fd);
        }
        result
    }

    fn run_redirected(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        if let CommandKind::Simple(simple) = &command.kind {
            return self.run_simple(chunk, command, simple);
        }
        if command.redirects.is_empty() {
            return self.run_compound(chunk, command);
        }
        let mut saved = Vec::new();
        let result = match self.redirect(chunk, &command.redirects, Some(&mut saved)) {
            Ok(true) => self.run_compound(chunk, command),
            Ok(false) => Ok(()),
            Err(flow) => Err(flow),
        };
        self.restore(saved);
        result
    }

    /// Runs a loop: `step` runs the condition and the body of one iteration and returns
    /// `Ok(false)` when the loop is over. A break or continue for this loop is handled here.
    fn run_loop(&mut self, mut step: impl FnMut(&mut Self) -> Exec<bool>) -> Exec {
        self.loop_depth += 1;
        let mut status = 0;
        let result = loop {
            match step(self) {
                Ok(true) | Err(Flow::Continue(0 | 1)) => status = self.status,
                Ok(false) => break Ok(()),
                Err(Flow::Break(0 | 1)) => {
                    status = self.status;
                    break Ok(());
                }
                Err(Flow::Break(levels)) => break Err(Flow::Break(levels - 1)),
                Err(Flow::Continue(levels)) => break Err(Flow::Continue(levels - 1)),
                Err(flow) => break Err(flow),
            }
        };
        self.loop_depth -= 1;
        if result.is_ok() {
            self.status = status;
        }
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each kind of compound command"
    )]
    fn run_compound(&mut self, chunk: &Chunk, command: &Command) -> Exec {
        match &command.kind {
            CommandKind::Simple(simple) => self.run_simple(chunk, command, simple),
            CommandKind::BraceGroup(list) => self.run_list(chunk, list),
            CommandKind::Subshell(list) => {
                let mut launch = self.launch(Ground::Fore);
                match self.fork_in(&mut launch)? {
                    Fork::Child => {
                        self.enter_subshell();
                        let result = self.run_list(chunk, list);
                        self.leave_subshell(result)
                    }
                    Fork::Parent(_) => {
                        let text = || command.span.text(&chunk.source).to_owned();
                        let statuses = self.wait_launch(launch, text)?;
                        self.status = statuses.last().copied().unwrap_or(0);
                        Ok(())
                    }
                }
            }
            CommandKind::If(command) => {
                for branch in &command.branches {
                    self.tested(|shell| shell.run_list(chunk, &branch.condition))?;
                    if self.status == 0 {
                        return self.run_list(chunk, &branch.body);
                    }
                }
                if let Some(body) = &command.else_body {
                    self.run_list(chunk, body)
                } else {
                    self.status = 0;
                    Ok(())
                }
            }
            CommandKind::While(body) | CommandKind::Until(body) => {
                let until = matches!(&command.kind, CommandKind::Until(_));
                let command = body;
                let mut ran = false;
                let result = self.run_loop(|shell| {
                    shell.tested(|shell| shell.run_list(chunk, &command.condition))?;
                    if (shell.status == 0) == until {
                        if !ran {
                            shell.status = 0;
                        }
                        return Ok(false);
                    }
                    ran = true;
                    shell.run_list(chunk, &command.body)?;
                    Ok(true)
                });
                if !ran && result.is_ok() {
                    self.status = 0;
                }
                result
            }
            CommandKind::For(command) => {
                let values = match &command.words {
                    Some(words) => self.expand_args(chunk, words)?,
                    None => self.positional.clone(),
                };
                let variable = command.variable.text(&chunk.source);
                let mut values = values.into_iter();
                self.status = 0;
                self.run_loop(|shell| {
                    let Some(value) = values.next() else {
                        return Ok(false);
                    };
                    shell.assign(variable, None, value, false)?;
                    shell.run_list(chunk, &command.body)?;
                    Ok(true)
                })
            }
            CommandKind::ArithFor(command) => {
                self.expand_arith(chunk, &command.init)?;
                self.status = 0;
                let mut first = true;
                self.run_loop(|shell| {
                    if !first {
                        let status = shell.status;
                        shell.expand_arith(chunk, &command.update)?;
                        shell.status = status;
                    }
                    first = false;
                    let status = shell.status;
                    let wanted = command.condition.parts.is_empty()
                        || shell.expand_arith(chunk, &command.condition)? != 0;
                    shell.status = status;
                    if !wanted {
                        return Ok(false);
                    }
                    shell.run_list(chunk, &command.body)?;
                    Ok(true)
                })
            }
            CommandKind::Case(command) => {
                let subject = self.expand_string(chunk, &command.subject)?;
                let mut options = self.match_options();
                options.ignore_case = self.shopts.nocasematch;
                self.status = 0;
                let mut fall_through = false;
                for arm in &command.arms {
                    let mut matched = fall_through;
                    for pattern in &arm.patterns {
                        if matched {
                            break;
                        }
                        let pattern = self.expand_pattern(chunk, pattern)?;
                        matched = Pattern::new(&pattern, options).matches(&subject);
                    }
                    if !matched {
                        continue;
                    }
                    self.run_list(chunk, &arm.body)?;
                    match arm.terminator {
                        CaseTerminator::Break => break,
                        CaseTerminator::FallThrough => fall_through = true,
                        CaseTerminator::Continue => fall_through = false,
                    }
                }
                Ok(())
            }
            CommandKind::Cond(expression) => {
                let holds = self.eval_cond(chunk, expression)?;
                self.status = i32::from(!holds);
                Ok(())
            }
            CommandKind::Arith(expression) => {
                let value = self.expand_arith(chunk, expression)?;
                self.status = i32::from(value == 0);
                Ok(())
            }
            CommandKind::Function(definition) => {
                let name = definition.name.text(&chunk.source).as_bytes().to_vec();
                let function = Function {
                    name: name.clone(),
                    chunk: chunk.clone(),
                    body: (*definition.body).clone(),
                    file: self.sources.last().cloned().unwrap_or_default(),
                };
                self.functions.insert(name, Rc::new(function));
                self.status = 0;
                Ok(())
            }
            CommandKind::Select(_) | CommandKind::Coproc(_) => {
                self.report(format_args!("select and coproc are not supported yet"));
                self.status = 2;
                Ok(())
            }
        }
    }

    /// Expands the value of `assignment`.
    pub(crate) fn eval_assignment<'a>(
        &mut self,
        chunk: &'a Chunk,
        assignment: &Assignment,
    ) -> Exec<Assign<'a>> {
        let subscript = match &assignment.subscript {
            Some(word) => Some(self.expand_string(chunk, word)?),
            None => None,
        };
        let value = match &assignment.value {
            AssignValue::Scalar(word) => Rhs::Scalar(self.expand_assignment(chunk, word)?),
            AssignValue::Array(elements) => {
                let mut items = Vec::with_capacity(elements.len());
                for element in elements {
                    if let Some(key) = &element.key {
                        let key = self.expand_string(chunk, key)?;
                        items.push((Some(key), self.expand_assignment(chunk, &element.value)?));
                    } else {
                        let mut values = Vec::new();
                        self.expand_word_into(chunk, &element.value, &mut values)?;
                        items.extend(values.into_iter().map(|value| (None, value)));
                    }
                }
                Rhs::Array(items)
            }
        };
        Ok(Assign {
            name: assignment.name.text(&chunk.source),
            subscript,
            append: assignment.append,
            value,
        })
    }

    /// Performs an assignment. Returns the message of the error if it is not allowed.
    pub(crate) fn apply_assign(&mut self, assign: Assign) -> Result<(), String> {
        match assign.value {
            Rhs::Scalar(value) => self.try_assign(
                assign.name,
                assign.subscript.as_deref(),
                value,
                assign.append,
            ),
            Rhs::Array(items) => self.assign_array(assign.name, items, assign.append),
        }
    }

    /// Performs the assignments before a command name for the duration of the command, and
    /// returns what to put back afterwards.
    fn push_temporary(
        &mut self,
        chunk: &Chunk,
        assignments: &[Assignment],
    ) -> Exec<Vec<(String, Option<Var>)>> {
        let mut hidden = Vec::with_capacity(assignments.len());
        for assignment in assignments {
            let assign = self.eval_assignment(chunk, assignment)?;
            let name = assign.name;
            hidden.push((name.to_owned(), self.vars.get(name).cloned()));
            if let Err(message) = self.apply_assign(assign) {
                self.report(format_args!("{message}"));
            }
            self.vars.entry(name).exported = true;
        }
        Ok(hidden)
    }

    fn pop_temporary(&mut self, hidden: Vec<(String, Option<Var>)>) {
        for (name, var) in hidden.into_iter().rev() {
            match var {
                Some(var) => *self.vars.entry(&name) = var,
                None => {
                    self.vars.remove(&name);
                }
            }
        }
    }

    fn trace(&mut self, args: &[Bytes]) {
        let mut line = self
            .lookup("PS4")
            .map_or_else(|| b"+ ".to_vec(), std::borrow::Cow::into_owned);
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                line.push(b' ');
            }
            let plain = !arg.is_empty()
                && arg
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-./=:,+@%".contains(byte));
            if plain {
                line.extend_from_slice(arg);
            } else {
                line.extend_from_slice(&crate::escape::quote_single(arg));
            }
        }
        line.push(b'\n');
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, &line);
    }

    fn run_simple(&mut self, chunk: &Chunk, command: &Command, simple: &SimpleCommand) -> Exec {
        if let Some(position) = &mut self.position {
            position.1 = command.span.start;
        }
        self.substitution_status = None;
        // Only this command may take the place of the process, not one that it runs.
        let spawn = if std::mem::take(&mut self.replace_next) {
            Spawn::Replace
        } else {
            Spawn::Fork
        };
        if self.shopts.expand_aliases
            && !self.aliases.is_empty()
            && let Some(mut expansion) = self.aliased(chunk, command, simple)
        {
            expansion.line = self.line_number();
            // The commands of an alias are read in its place.
            let source = expansion.text.clone();
            self.expanding.push(expansion);
            let result = self.run_text(&source);
            self.expanding.pop();
            return result;
        }
        self.run_simple_inner(chunk, command, simple, spawn)
    }

    /// The source of `command` with what its aliases stand for in their place; `None` if
    /// its first word is no alias. After an alias that ends in a blank, the next word is
    /// looked at too.
    fn aliased(
        &self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
    ) -> Option<AliasExpansion> {
        let source: &str = &chunk.source;
        // In what an alias stands for, its name is the command of that name.
        let around = self
            .expanding
            .iter()
            .rev()
            .find(|around| around.text == source);
        let mut expansion = AliasExpansion::default();
        let mut copied = command.span.start as usize;
        for arg in &simple.args {
            let Arg::Word(word) = arg else {
                break;
            };
            let [part] = word.parts.as_slice() else {
                break;
            };
            let name = &source[word.span.range()];
            let inside = around.filter(|around| {
                let start = word.span.start as usize;
                around.ranges.iter().any(|range| range.contains(&start))
            });
            let known = |seen: &String| seen == name;
            let barred = inside.is_some_and(|around| around.names.iter().any(known));
            if !matches!(part.kind, WordPartKind::Literal) || barred {
                break;
            }
            if expansion.names.iter().any(known) {
                break;
            }
            let Some(value) = self.aliases.get(name) else {
                break;
            };
            let value = lossy(value);
            expansion
                .text
                .push_str(&source[copied..word.span.start as usize]);
            let start = expansion.text.len();
            expansion.text.push_str(&value);
            expansion.ranges.push(start..expansion.text.len());
            copied = word.span.end as usize;
            expansion.names.push(name.to_owned());
            if let Some(around) = inside {
                expansion.names.extend(around.names.iter().cloned());
            }
            if !value.ends_with([' ', '\t']) {
                break;
            }
        }
        if expansion.names.is_empty() {
            return None;
        }
        expansion
            .text
            .push_str(&source[copied..command.span.end as usize]);
        // The text of a here-document is not part of the command's own text.
        for redirect in &command.redirects {
            let RedirectTarget::HereDoc(index) = redirect.target else {
                continue;
            };
            let Some(document) = chunk.heredocs.get(index) else {
                continue;
            };
            let body = document.body.span.start as usize..document.terminator.end as usize;
            expansion.text.push('\n');
            expansion
                .text
                .push_str(source.get(body).unwrap_or_default());
            expansion.text.push('\n');
        }
        Some(expansion)
    }

    fn run_simple_inner(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
        spawn: Spawn,
    ) -> Exec {
        let mut args = Vec::with_capacity(simple.args.len());
        let mut declared = Vec::new();
        for arg in &simple.args {
            match arg {
                Arg::Word(word) => self.expand_word_into(chunk, word, &mut args)?,
                Arg::Assignment(assignment) => {
                    let assign = self.eval_assignment(chunk, assignment)?;
                    declared.push((args.len(), assign));
                    args.push(chunk.source.as_bytes()[assignment.span.range()].to_vec());
                }
            }
        }
        if args.is_empty() {
            return self.run_assignments(chunk, command, simple);
        }
        if self.options.xtrace {
            self.trace(&args);
        }
        if let Some(function) = self.functions.get(&args[0]).map(Rc::clone) {
            let hidden = self.push_temporary(chunk, &simple.assignments)?;
            let mut saved = Vec::new();
            let result = match self.redirect(chunk, &command.redirects, Some(&mut saved)) {
                Ok(true) => {
                    args.remove(0);
                    self.call_function(&function, args)
                }
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            self.pop_temporary(hidden);
            return result;
        }
        if builtins::is_declaration(&args[0]) {
            let mut saved = Vec::new();
            let result = match self.redirect(chunk, &command.redirects, Some(&mut saved)) {
                Ok(true) => {
                    builtins::declare(self, &args, declared).map(|status| self.status = status)
                }
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            return result;
        }
        if let Some(builtin) = builtins::find(&args[0]) {
            let hidden = self.push_temporary(chunk, &simple.assignments)?;
            // The redirections of exec without a command stay in effect.
            let permanent = args[0] == b"exec";
            let mut saved = Vec::new();
            let redirected = self.redirect(
                chunk,
                &command.redirects,
                (!permanent).then_some(&mut saved),
            );
            let result = match redirected {
                Ok(true) => builtin(self, &args).map(|status| self.status = status),
                Ok(false) => Ok(()),
                Err(flow) => Err(flow),
            };
            self.restore(saved);
            self.pop_temporary(hidden);
            return result;
        }
        self.run_external(chunk, command, simple, &args, spawn)
    }

    /// Runs a command that has no words: its assignments and redirections.
    fn run_assignments(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
    ) -> Exec {
        for assignment in &simple.assignments {
            let assign = self.eval_assignment(chunk, assignment)?;
            if self.options.xtrace {
                self.trace(&[chunk.source.as_bytes()[assignment.span.range()].to_vec()]);
            }
            if let Err(message) = self.apply_assign(assign) {
                return self.fail(format_args!("{message}"));
            }
        }
        if !command.redirects.is_empty() {
            let mut saved = Vec::new();
            let redirected = self.redirect(chunk, &command.redirects, Some(&mut saved));
            self.restore(saved);
            if !redirected? {
                return Ok(());
            }
        }
        self.status = self.substitution_status.unwrap_or(0);
        Ok(())
    }

    fn run_external(
        &mut self,
        chunk: &Chunk,
        command: &Command,
        simple: &SimpleCommand,
        args: &[Bytes],
        spawn: Spawn,
    ) -> Exec {
        let Some(path) = self.find_command(&args[0]) else {
            let mut saved = Vec::new();
            let redirected = self.redirect(chunk, &command.redirects, Some(&mut saved));
            if redirected == Ok(true) {
                self.report(format_args!("{}: command not found", lossy(&args[0])));
                self.status = 127;
            }
            self.restore(saved);
            return redirected.map(|_| ());
        };
        let mut launch = self.launch(Ground::Fore);
        let fork = match spawn {
            Spawn::Replace => Fork::Child,
            Spawn::Fork => self.fork_in(&mut launch)?,
        };
        match fork {
            Fork::Child => {
                let ready = self
                    .redirect(chunk, &command.redirects, None)
                    .and_then(|redirected| {
                        self.push_temporary(chunk, &simple.assignments)
                            .map(|_| redirected)
                    });
                if ready != Ok(true) {
                    ponsh_sys::exit(1);
                }
                let status = self.exec_program(&path, args);
                ponsh_sys::exit(status)
            }
            Fork::Parent(_) => {
                let text = || command.span.text(&chunk.source).to_owned();
                let statuses = self.wait_launch(launch, text)?;
                self.status = statuses.last().copied().unwrap_or(0);
                Ok(())
            }
        }
    }

    /// The path of the program `name`: itself if it has a slash, else where `PATH` has it.
    pub(crate) fn find_command(&mut self, name: &[u8]) -> Option<Bytes> {
        if name.contains(&b'/') {
            return Some(name.to_vec());
        }
        self.refresh_command_paths();
        if let Some(path) = self.command_paths.get(name) {
            return Some(path.clone());
        }
        let search = self.lookup("PATH")?.into_owned();
        for directory in search.split(|&byte| byte == b':') {
            let mut path = if directory.is_empty() {
                b".".to_vec()
            } else {
                directory.to_vec()
            };
            path.push(b'/');
            path.extend_from_slice(name);
            if crate::test::is_executable_file(&path) {
                self.command_paths.insert(name.to_vec(), path.clone());
                return Some(path);
            }
        }
        None
    }

    /// The environment a program started now gets: the exported variables.
    fn environment(&self) -> Vec<CString> {
        let exported = self.vars.iter().filter(|(_, var)| var.exported);
        exported
            .filter_map(|(name, var)| {
                let mut entry = name.as_bytes().to_vec();
                entry.push(b'=');
                entry.extend_from_slice(var.scalar()?);
                Some(c_string(&entry))
            })
            .collect()
    }

    /// Replaces the process with the program at `path`. Returns the exit status to use when
    /// that fails, after reporting why.
    pub(crate) fn exec_program(&mut self, path: &[u8], args: &[Bytes]) -> i32 {
        let environment = self.environment();
        let environment: Vec<&std::ffi::CStr> = environment.iter().map(CString::as_c_str).collect();
        let path_c = c_string(path);
        let args_c: Vec<CString> = args.iter().map(|arg| c_string(arg)).collect();
        let mut arguments: Vec<&std::ffi::CStr> = args_c.iter().map(CString::as_c_str).collect();
        let mut error = ponsh_sys::exec(&path_c, &arguments, &environment);
        if error.raw_os_error() == Some(8) {
            // ENOEXEC: a script without an interpreter line is run by a shell.
            arguments[0] = &path_c;
            arguments.insert(0, c"sh");
            error = ponsh_sys::exec(c"/bin/sh", &arguments, &environment);
        }
        self.report(format_args!("{}: {}", lossy(path), describe(&error)));
        match error.kind() {
            io::ErrorKind::NotFound => 127,
            _ => 126,
        }
    }

    /// Calls `function` with `args` as its positional parameters.
    pub(crate) fn call_function(&mut self, function: &Rc<Function>, args: Vec<Bytes>) -> Exec {
        if self.call_stack.len() >= MAX_CALL_DEPTH {
            return self.fail(format_args!(
                "{}: maximum function nesting level exceeded ({MAX_CALL_DEPTH})",
                lossy(&function.name)
            ));
        }
        let args = std::mem::replace(&mut self.positional, args);
        let loop_depth = std::mem::replace(&mut self.loop_depth, 0);
        let position = self
            .position
            .replace((Rc::clone(&function.chunk.source), function.body.span.start));
        self.vars.push_scope();
        self.call_stack.push(Rc::clone(function));
        let result = self.run_command(&function.chunk, &function.body);
        self.call_stack.pop();
        self.vars.pop_scope();
        self.position = position;
        self.loop_depth = loop_depth;
        self.positional = args;
        match result {
            Err(Flow::Return) => Ok(()),
            other => other,
        }
    }

    /// Runs `list` in a subshell and returns what it wrote, without the line breaks at the
    /// end.
    pub(crate) fn command_subst(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec<Bytes> {
        if let Some(output) = self.read_file_subst(chunk, list)? {
            return Ok(output);
        }
        let (read, write) = self.pipe()?;
        match self.fork()? {
            Fork::Child => {
                ponsh_sys::close(read);
                let _ = ponsh_sys::dup2(write, ponsh_sys::STDOUT);
                ponsh_sys::close(write);
                self.enter_subshell();
                if !self.shopts.inherit_errexit {
                    self.options.errexit = false;
                }
                let result = self.run_list(chunk, list);
                self.leave_subshell(result)
            }
            Fork::Parent(pid) => {
                ponsh_sys::close(write);
                let mut output = read_to_end(read);
                ponsh_sys::close(read);
                let status = wait_for(pid);
                self.status = status;
                self.substitution_status = Some(status);
                finish_substitution(&mut output);
                Ok(output)
            }
        }
    }

    /// What the commands of `source` write to standard output, without the line breaks at
    /// its end.
    pub(crate) fn capture(&mut self, source: &str) -> Exec<Bytes> {
        let Some((chunk, script)) = self.parse(source) else {
            return Ok(Bytes::new());
        };
        self.command_subst(&chunk, &script.items)
    }

    /// The contents of the file for `$(< file)`, if `list` has that form.
    fn read_file_subst(&mut self, chunk: &Chunk, list: &[ListItem]) -> Exec<Option<Bytes>> {
        let [item] = list else {
            return Ok(None);
        };
        let pipeline = &item.list.first;
        let lone = !item.background
            && item.list.rest.is_empty()
            && pipeline.rest.is_empty()
            && !pipeline.negated;
        let (CommandKind::Simple(simple), [redirect]) =
            (&pipeline.first.kind, pipeline.first.redirects.as_slice())
        else {
            return Ok(None);
        };
        let (RedirectOp::Input, RedirectTarget::Word(word)) = (redirect.op, &redirect.target)
        else {
            return Ok(None);
        };
        if !lone
            || !simple.args.is_empty()
            || !simple.assignments.is_empty()
            || redirect.fd.is_some()
        {
            return Ok(None);
        }
        let path = self.expand_string(chunk, word)?;
        match ponsh_sys::open(&c_string(&path), ponsh_sys::OpenMode::Read) {
            Ok(fd) => {
                let mut output = read_to_end(fd);
                ponsh_sys::close(fd);
                finish_substitution(&mut output);
                self.status = 0;
                self.substitution_status = Some(0);
                Ok(Some(output))
            }
            Err(error) => {
                self.report(format_args!("{}: {}", lossy(&path), describe(&error)));
                self.status = 1;
                self.substitution_status = Some(1);
                Ok(Some(Bytes::new()))
            }
        }
    }

    /// Starts `list` with a pipe to or from it and returns the path that names the shell's
    /// end of the pipe.
    pub(crate) fn process_subst(
        &mut self,
        chunk: &Chunk,
        direction: ProcessDirection,
        list: &[ListItem],
    ) -> Exec<Bytes> {
        let (read, write) = self.pipe()?;
        let (ours, theirs, their_target) = match direction {
            ProcessDirection::In => (read, write, ponsh_sys::STDOUT),
            ProcessDirection::Out => (write, read, ponsh_sys::STDIN),
        };
        match self.fork()? {
            Fork::Child => {
                ponsh_sys::close(ours);
                let _ = ponsh_sys::dup2(theirs, their_target);
                ponsh_sys::close(theirs);
                self.enter_subshell();
                let result = self.run_list(chunk, list);
                self.leave_subshell(result)
            }
            Fork::Parent(_) => {
                ponsh_sys::close(theirs);
                self.unreaped += 1;
                // The low descriptors belong to the script: `cat <(echo a) 3</dev/null`.
                let moved = ponsh_sys::dup_above(ours, FIRST_PRIVATE_FD);
                ponsh_sys::close(ours);
                let ours = match moved {
                    Ok(ours) => ours,
                    Err(error) => return self.fail(format_args!("{}", describe(&error))),
                };
                // The command that gets the path must inherit the descriptor.
                let _ = ponsh_sys::dup2(ours, ours);
                self.process_fds.push(ours);
                Ok(format!("/dev/fd/{ours}").into_bytes())
            }
        }
    }

    /// A descriptor from which `text` can be read.
    pub(crate) fn text_fd(&mut self, text: &[u8]) -> Exec<Fd> {
        let (read, write) = self.pipe()?;
        if text.len() <= PIPE_CAPACITY {
            let _ = ponsh_sys::write_all(write, text);
            ponsh_sys::close(write);
            return Ok(read);
        }
        // More than a pipe is sure to hold: a child writes it while the command reads.
        match self.fork() {
            Ok(Fork::Child) => {
                ponsh_sys::close(read);
                let _ = ponsh_sys::set_disposition(13, ponsh_sys::Disposition::Default);
                let _ = ponsh_sys::write_all(write, text);
                ponsh_sys::exit(0)
            }
            Ok(Fork::Parent(_)) => {
                ponsh_sys::close(write);
                self.unreaped += 1;
                Ok(read)
            }
            Err(flow) => {
                ponsh_sys::close(read);
                ponsh_sys::close(write);
                Err(flow)
            }
        }
    }

    /// Replaces the array `name` with `items`, or appends them.
    pub(crate) fn assign_array(
        &mut self,
        name: &str,
        items: Vec<(Option<Bytes>, Bytes)>,
        append: bool,
    ) -> Result<(), String> {
        let name = self.resolve(name).into_owned();
        if self.vars.get(&name).is_some_and(|var| var.readonly) {
            return Err(format!("{name}: readonly variable"));
        }
        let associative = matches!(
            self.vars.get(&name).and_then(|var| var.value.as_ref()),
            Some(Value::Assoc(_))
        );
        if associative {
            let mut pairs = Vec::with_capacity(items.len());
            let keyed = items.iter().any(|(key, _)| key.is_some());
            let mut items = items.into_iter();
            while let Some((key, value)) = items.next() {
                match key {
                    Some(key) => pairs.push((key, value)),
                    // Without keys, the words are keys and values in turn.
                    None if !keyed => {
                        pairs.push((value, items.next().map_or_default(|(_, value)| value)));
                    }
                    None => {
                        return Err(format!(
                            "{name}: {}: must use subscript when assigning associative array",
                            lossy(&value)
                        ));
                    }
                }
            }
            if let Some(Value::Assoc(elements)) = &mut self.vars.entry(&name).value {
                if !append {
                    elements.clear();
                }
                elements.extend(pairs);
            }
            return Ok(());
        }
        let mut indexed = Vec::with_capacity(items.len());
        let mut keys = Vec::with_capacity(items.len());
        for (key, value) in items {
            keys.push(match key {
                Some(key) => Some(
                    ponsh_expand::arith::eval_text(&key, self)
                        .map_err(|error| error.to_string())?,
                ),
                None => None,
            });
            indexed.push(value);
        }
        let var = self.vars.entry(&name);
        let mut elements = match var.value.take() {
            Some(Value::Indexed(elements)) if append => elements,
            Some(Value::Scalar(text)) if append => std::iter::once((0, text)).collect(),
            _ => std::collections::BTreeMap::new(),
        };
        let mut next = elements
            .keys()
            .next_back()
            .map_or(0, |&top| top.saturating_add(1));
        for (key, value) in keys.into_iter().zip(indexed) {
            let index = key.unwrap_or(next);
            elements.insert(index, value);
            next = index.saturating_add(1);
        }
        var.value = Some(Value::Indexed(elements));
        Ok(())
    }
}

/// Reads `fd` to its end.
/// Whether a program is started in a new process or takes the place of this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spawn {
    Fork,
    Replace,
}

/// Whether `pipeline` is one simple command and nothing else, so that a subshell made to
/// run it has nothing to do once the command has started.
fn is_plain(pipeline: &Pipeline) -> bool {
    pipeline.rest.is_empty()
        && !pipeline.negated
        && pipeline.timed.is_none()
        && matches!(pipeline.first.kind, CommandKind::Simple(_))
}

/// The source text of `pipeline`.
fn pipeline_text(chunk: &Chunk, pipeline: &Pipeline) -> String {
    let last = pipeline
        .rest
        .last()
        .map_or(&pipeline.first, |(_, command)| command);
    let range = pipeline.first.span.start as usize..last.span.end as usize;
    chunk.source.get(range).unwrap_or_default().to_owned()
}

/// The source text of `list`.
fn list_text(chunk: &Chunk, and_or: &AndOrList) -> String {
    let pipeline = and_or
        .rest
        .last()
        .map_or(&and_or.first, |(_, pipeline)| pipeline);
    let end = pipeline
        .rest
        .last()
        .map_or(&pipeline.first, |(_, command)| command);
    let range = and_or.first.first.span.start as usize..end.span.end as usize;
    chunk.source.get(range).unwrap_or_default().to_owned()
}

pub(crate) fn read_to_end(fd: Fd) -> Bytes {
    let mut output = Bytes::new();
    let mut buffer = [0_u8; 8192];
    while let Ok(count) = ponsh_sys::read(fd, &mut buffer) {
        if count == 0 {
            break;
        }
        output.extend_from_slice(&buffer[..count]);
    }
    output
}

/// Turns the output of a command into the result of a substitution: NUL bytes cannot be in
/// a value, and the line breaks at the end are dropped.
fn finish_substitution(output: &mut Bytes) {
    if output.contains(&0) {
        output.retain(|&byte| byte != 0);
    }
    let end = output
        .iter()
        .rposition(|&byte| byte != b'\n')
        .map_or(0, |last| last + 1);
    output.truncate(end);
}
