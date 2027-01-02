//! Conditions: the tests of `[[ ]]` and of the `test` builtin.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fs::{self, Metadata};
use std::os::unix::fs::{FileTypeExt, MetadataExt};

use ponsh_pattern::{Charset, Pattern};
use ponsh_syntax::ast::{CondExpr, Word, WordPart, WordPartKind};
use ponsh_sys::{Access, Case, Encoding};

use crate::fields::Field;
use crate::regex::compile_for;
use crate::shell::{Chunk, Exec, Flow, Shell};
use crate::targets::{Key, is_subscript, split_subscript};
use crate::util::{Bytes, c_string, lossy, os_str, parse_int};

/// What the expression of `[[ ]]`, or a part of it, comes to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Holds,
    Fails,
    /// A regular expression in it is wrong. It counts as failing, with a status of its own.
    Invalid,
}

impl Verdict {
    /// The status that `[[ ]]` gives for it.
    pub(crate) fn status(self) -> i32 {
        match self {
            Verdict::Holds => 0,
            Verdict::Fails => 1,
            Verdict::Invalid => 2,
        }
    }
}

impl From<bool> for Verdict {
    fn from(holds: bool) -> Self {
        if holds {
            Verdict::Holds
        } else {
            Verdict::Fails
        }
    }
}

/// Returns whether `path` is a regular file this process may execute.
pub(crate) fn is_executable_file(path: &[u8]) -> bool {
    fs::metadata(os_str(path)).is_ok_and(|file| file.is_file())
        && ponsh_sys::can_access(&c_string(path), Access::Execute)
}

/// The result of the file test `-letter path`, or `None` if there is no such test.
fn file_test(letter: u8, path: &[u8]) -> Option<bool> {
    let followed = || fs::metadata(os_str(path)).ok();
    let holds = |test: fn(&Metadata) -> bool| followed().is_some_and(|file| test(&file));
    let access = |access: Access| ponsh_sys::can_access(&c_string(path), access);
    Some(match letter {
        b'e' | b'a' => followed().is_some(),
        b'f' => holds(Metadata::is_file),
        b'd' => holds(Metadata::is_dir),
        b'L' | b'h' => {
            fs::symlink_metadata(os_str(path)).is_ok_and(|file| file.file_type().is_symlink())
        }
        b's' => holds(|file| file.len() > 0),
        b'r' => access(Access::Read),
        b'w' => access(Access::Write),
        b'x' => access(Access::Execute),
        b'b' => holds(|file| file.file_type().is_block_device()),
        b'c' => holds(|file| file.file_type().is_char_device()),
        b'p' => holds(|file| file.file_type().is_fifo()),
        b'S' => holds(|file| file.file_type().is_socket()),
        b'u' => holds(|file| file.mode() & 0o4000 != 0),
        b'g' => holds(|file| file.mode() & 0o2000 != 0),
        b'k' => holds(|file| file.mode() & 0o1000 != 0),
        b'O' => holds(|file| file.uid() == ponsh_sys::user_ids().1),
        b'G' => holds(|file| file.gid() == ponsh_sys::group_ids().1),
        b'N' => holds(|file| file.mtime() > file.atime()),
        _ => return None,
    })
}

/// Returns whether `text` is a unary test operator.
fn is_unary(text: &[u8]) -> bool {
    matches!(text, [b'-', letter] if b"abcdefghknoprstuvwxzGLNORS".contains(letter))
}

/// Returns whether `text` is a binary test operator.
fn is_binary(text: &[u8]) -> bool {
    matches!(
        text,
        b"=" | b"=="
            | b"!="
            | b"<"
            | b">"
            | b"-eq"
            | b"-ne"
            | b"-lt"
            | b"-le"
            | b"-gt"
            | b"-ge"
            | b"-nt"
            | b"-ot"
            | b"-ef"
    )
}

fn compare_numbers(operator: &[u8], left: i64, right: i64) -> bool {
    match operator {
        b"-eq" => left == right,
        b"-ne" => left != right,
        b"-lt" => left < right,
        b"-le" => left <= right,
        b"-gt" => left > right,
        _ => left >= right,
    }
}

/// The result of comparing two files with `-nt`, `-ot` or `-ef`.
fn compare_files(operator: &[u8], left: &[u8], right: &[u8]) -> bool {
    let (left, right) = (
        fs::metadata(os_str(left)).ok(),
        fs::metadata(os_str(right)).ok(),
    );
    let modified = |file: &Metadata| (file.mtime(), file.mtime_nsec());
    match (operator, left, right) {
        (b"-ef", Some(left), Some(right)) => left.dev() == right.dev() && left.ino() == right.ino(),
        (b"-nt", Some(left), Some(right)) => modified(&left) > modified(&right),
        (b"-ot", Some(left), Some(right)) => modified(&left) < modified(&right),
        (b"-nt", Some(_), None) | (b"-ot", None, Some(_)) => true,
        _ => false,
    }
}

/// Whether the key of the element that `word`, the operand of `-v` in `[[ ]]`, names is expanded
/// together with the word. As in bash, this is so if the brackets can be seen in the word, both
/// without quotes or both in the same double quotes: `h[$k]` and `"h[$k]"`, but neither
/// `'h[$k]'` nor `$name`. What is expanded there never runs as code.
fn key_of_word(chunk: &Chunk, word: &Word) -> Key {
    let has = |part: &WordPart, bracket: u8| {
        part.kind == WordPartKind::Literal && part.span.bytes(&chunk.source).contains(&bracket)
    };
    // The quotes that a bracket stands in, by the place of their part. It is `None` outside.
    let quotes = |(at, part): (usize, &WordPart), bracket| match &part.kind {
        WordPartKind::DoubleQuoted(inner) | WordPartKind::Locale(inner) => inner
            .iter()
            .any(|part| has(part, bracket))
            .then_some(Some(at)),
        _ => has(part, bracket).then_some(None),
    };
    let parts = word.parts.iter().enumerate();
    let open = parts.clone().find_map(|part| quotes(part, b'['));
    let close = parts.rev().find_map(|part| quotes(part, b']'));
    if open.is_some() && open == close {
        Key::Expanded
    } else {
        Key::Raw
    }
}

impl Shell {
    /// Returns whether the variable or array element that `operand` names is set.
    fn is_set(&mut self, operand: &[u8], key: Key) -> Exec<bool> {
        let (name, subscript) = split_subscript(operand);
        let name = lossy(name);
        let Some(subscript) = subscript else {
            return Ok(self.lookup(&name).is_some());
        };
        if matches!(subscript, b"@" | b"*") {
            return Ok(!self.elements(&name).is_empty());
        }
        if key == Key::Raw && self.is_associative(&name) {
            if !is_subscript(subscript) {
                return Ok(false);
            }
            let key = match self.expand_subscript(subscript) {
                Ok(key) => key,
                Err(error) => return self.fail_for(&error),
            };
            if key.is_empty() {
                self.report(format_args!("{name}: bad array subscript"));
                return Ok(false);
            }
            return Ok(self.element(&name, &key).is_ok_and(|value| value.is_some()));
        }
        let index = if key == Key::Raw {
            if !is_subscript(subscript) {
                return Ok(false);
            }
            match self.expand_index(subscript) {
                Ok(index) => index,
                Err(error) => return self.fail_for(&error),
            }
        } else if subscript.is_empty() {
            return Ok(false);
        } else {
            Cow::Borrowed(subscript)
        };
        match self.element(&name, &index) {
            Ok(value) => Ok(value.is_some()),
            // There is no such element, which is no reason to end the line.
            Err(error) if error.is_refused() => {
                self.report(format_args!("{error}"));
                Ok(false)
            }
            Err(error) => self.fail_for(&error),
        }
    }

    /// The result of a unary test, or `None` if `operator` is not one. `key` is about the
    /// operand of `-v`.
    fn unary_test(&mut self, operator: &[u8], operand: &[u8], key: Key) -> Exec<Option<bool>> {
        let &[b'-', letter] = operator else {
            return Ok(None);
        };
        Ok(Some(match letter {
            b'z' => operand.is_empty(),
            b'n' => !operand.is_empty(),
            b't' => parse_int(operand)
                .and_then(|fd| i32::try_from(fd).ok())
                .is_some_and(|fd| {
                    // What a command substitution collects goes to no terminal.
                    let collected = fd == ponsh_sys::STDOUT && self.captured.borrow().is_some();
                    !collected && ponsh_sys::is_terminal(fd)
                }),
            b'v' => self.is_set(operand, key)?,
            b'o' => self
                .option_by_name(&lossy(operand))
                .is_some_and(|option| *option),
            b'R' => self
                .vars
                .declared(&lossy(operand))
                .is_some_and(|var| var.nameref),
            letter => return Ok(file_test(letter, operand)),
        }))
    }

    /// Evaluates the expression of `[[ ]]`.
    pub(crate) fn eval_cond(&mut self, chunk: &Chunk, expression: &CondExpr) -> Exec<Verdict> {
        self.eval_signed(chunk, expression, b"")
    }

    /// Evaluates `expression`. `set -x` shows `sign` in front of it if it is a single test.
    fn eval_signed(&mut self, chunk: &Chunk, expression: &CondExpr, sign: &[u8]) -> Exec<Verdict> {
        let holds = match expression {
            // The part that decides gives the verdict.
            CondExpr::Or(left, right) => {
                return match self.eval_cond(chunk, left)? {
                    Verdict::Holds => Ok(Verdict::Holds),
                    Verdict::Fails | Verdict::Invalid => self.eval_cond(chunk, right),
                };
            }
            CondExpr::And(left, right) => {
                return match self.eval_cond(chunk, left)? {
                    Verdict::Holds => self.eval_cond(chunk, right),
                    failed => Ok(failed),
                };
            }
            CondExpr::Not(inner) => {
                // Two in a row cancel out, and so keep what tells a wrong regular expression
                // from one that does not match.
                if let CondExpr::Not(twice) = &**inner {
                    return self.eval_cond(chunk, twice);
                }
                let sign: &[u8] = match **inner {
                    CondExpr::Word(_) | CondExpr::Unary(..) | CondExpr::Binary(..) => b"! ",
                    _ => b"",
                };
                self.eval_signed(chunk, inner, sign)? != Verdict::Holds
            }
            CondExpr::Group(inner) => return self.eval_cond(chunk, inner),
            CondExpr::Word(word) => {
                let text = self.expand_unsplit(chunk, word)?.text;
                if self.options.xtrace {
                    self.trace_test(sign, &[b"-n", &text]);
                }
                !text.is_empty()
            }
            CondExpr::Unary(operator, word) => {
                let operator = chunk.word(*operator).as_bytes();
                let operand = self.expand_unsplit(chunk, word)?.text;
                if self.options.xtrace {
                    self.trace_test(sign, &[operator, &operand]);
                }
                let key = if operator == b"-v" {
                    key_of_word(chunk, word)
                } else {
                    Key::Raw
                };
                match self.unary_test(operator, &operand, key)? {
                    Some(holds) => holds,
                    None => {
                        return self
                            .fail(format_args!("{}: unknown test operator", lossy(operator)));
                    }
                }
            }
            CondExpr::Binary(left, operator, right) => {
                let operator = chunk.word(*operator).as_bytes();
                let left = self.expand_unsplit(chunk, left)?.text;
                let right = match operator {
                    b"==" | b"=" | b"!=" | b"=~" => self.expand_unsplit(chunk, right)?,
                    _ => Field::plain(self.expand_unsplit(chunk, right)?.text),
                };
                if self.options.xtrace {
                    let right = match operator {
                        b"==" | b"=" | b"!=" => right.escaped(b"!#%()*-.:=?[\\]^|"),
                        b"=~" => right.escaped(b"$()*+.?[\\^{|"),
                        _ => right.text.clone(),
                    };
                    self.trace_test(sign, &[&left, operator, &right]);
                }
                match operator {
                    b"==" | b"=" | b"!=" => {
                        let pattern = right.pattern();
                        let mut options = self.match_options();
                        options.extended = true;
                        options.ignore_case = self.shopts.nocasematch;
                        Pattern::new(&pattern, options).matches(&left) != (operator == b"!=")
                    }
                    b"=~" => {
                        return self.regex_test(&left, &right.regex());
                    }
                    b"<" => left < right.text,
                    b">" => left > right.text,
                    b"-nt" | b"-ot" | b"-ef" => compare_files(operator, &left, &right.text),
                    _ => {
                        // With an error in either the comparison does not hold.
                        let Some(left) = self.try_arith(&left)? else {
                            return Ok(Verdict::Fails);
                        };
                        let Some(right) = self.try_arith(&right.text)? else {
                            return Ok(Verdict::Fails);
                        };
                        compare_numbers(operator, left, right)
                    }
                }
            }
        };
        Ok(holds.into())
    }

    /// Matches `text` against the extended regular expression `regex` and sets
    /// `BASH_REMATCH` to what matched.
    fn regex_test(&mut self, text: &[u8], regex: &[u8]) -> Exec<Verdict> {
        let case = if self.shopts.nocasematch {
            Case::Insensitive
        } else {
            Case::Sensitive
        };
        // In plain ASCII the characters are the bytes, and matching those is faster.
        let is_ascii = text.is_ascii() && regex.is_ascii();
        let encoding = if is_ascii || self.vars.charset() == Charset::Bytes {
            Encoding::Bytes
        } else {
            Encoding::Utf8
        };
        let Some(compiled) = compile_for(text, regex, case, encoding) else {
            self.report(format_args!("{}: invalid regular expression", lossy(regex)));
            return Ok(Verdict::Invalid);
        };
        let Some(groups) = compiled.captures(&c_string(text)) else {
            self.set_array("BASH_REMATCH", std::iter::empty())?;
            return Ok(Verdict::Fails);
        };
        let matched = groups.into_iter().map(|group| match group {
            Some((start, end)) => text.get(start..end).unwrap_or_default().to_vec(),
            None => Bytes::new(),
        });
        self.set_array("BASH_REMATCH", matched.collect::<Vec<Bytes>>())?;
        Ok(Verdict::Holds)
    }
}

/// The arguments of `test` being evaluated.
struct Test<'a, 's> {
    shell: &'s mut Shell,
    args: &'a [Bytes],
    pos: usize,
}

/// Why the arguments of `test` gave no result.
enum Failure {
    /// They are no expression, for this reason.
    Invalid(String),
    /// The expansion of a subscript ended more than the command.
    Stopped(Flow),
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Failure::Invalid(reason)
    }
}

impl From<&str> for Failure {
    fn from(reason: &str) -> Self {
        Failure::Invalid(reason.to_owned())
    }
}

impl From<Flow> for Failure {
    fn from(flow: Flow) -> Self {
        Failure::Stopped(flow)
    }
}

type TestResult = Result<bool, Failure>;

impl<'a> Test<'a, '_> {
    fn peek(&self) -> Option<&'a [u8]> {
        self.args.get(self.pos).map(Vec::as_slice)
    }

    fn next(&mut self) -> Result<&'a [u8], Failure> {
        let args = self.args;
        let arg = args.get(self.pos).ok_or("argument expected")?;
        self.pos += 1;
        Ok(arg)
    }

    fn remaining(&self) -> usize {
        self.args.len() - self.pos
    }

    fn binary(left: &[u8], operator: &[u8], right: &[u8]) -> TestResult {
        Ok(match operator {
            b"=" | b"==" => left == right,
            b"!=" => left != right,
            b"<" => left.cmp(right) == Ordering::Less,
            b">" => left.cmp(right) == Ordering::Greater,
            b"-nt" | b"-ot" | b"-ef" => compare_files(operator, left, right),
            _ => {
                let number = |text: &[u8]| {
                    parse_int(text)
                        .ok_or_else(|| format!("{}: integer expression expected", lossy(text)))
                };
                compare_numbers(operator, number(left)?, number(right)?)
            }
        })
    }

    fn unary(&mut self, operator: &[u8], operand: &[u8]) -> TestResult {
        let key = if operator == b"-v" && self.shell.expands_once() {
            Key::Expanded
        } else {
            Key::Raw
        };
        self.shell
            .unary_test(operator, operand, key)?
            .ok_or_else(|| format!("{}: unary operator expected", lossy(operator)).into())
    }

    /// Evaluates the next `count` arguments by the rules POSIX gives for up to four.
    fn fixed(&mut self, count: usize) -> TestResult {
        let args = self.args;
        let at = |offset: usize| args[self.pos + offset].as_slice();
        let result = match count {
            0 => false,
            1 => !at(0).is_empty(),
            2 if at(0) == b"!" => at(1).is_empty(),
            2 if is_unary(at(0)) => self.unary(at(0), at(1))?,
            2 => return Err(format!("{}: unary operator expected", lossy(at(0))).into()),
            3 if is_binary(at(1)) => Self::binary(at(0), at(1), at(2))?,
            3 if at(1) == b"-a" => !at(0).is_empty() && !at(2).is_empty(),
            3 if at(1) == b"-o" => !at(0).is_empty() || !at(2).is_empty(),
            3 if at(0) == b"!" => {
                self.pos += 1;
                return Ok(!self.fixed(2)?);
            }
            3 if at(0) == b"(" && at(2) == b")" => !at(1).is_empty(),
            3 => return Err(format!("{}: binary operator expected", lossy(at(1))).into()),
            _ => unreachable!("fixed is called with at most three arguments"),
        };
        self.pos += count;
        Ok(result)
    }

    fn or(&mut self) -> TestResult {
        let mut result = self.and()?;
        while self.peek() == Some(b"-o") {
            self.pos += 1;
            let right = self.and()?;
            result = result || right;
        }
        Ok(result)
    }

    fn and(&mut self) -> TestResult {
        let mut result = self.term()?;
        while self.peek() == Some(b"-a") {
            self.pos += 1;
            let right = self.term()?;
            result = result && right;
        }
        Ok(result)
    }

    fn term(&mut self) -> TestResult {
        let args = self.args;
        let first = self.next()?;
        if first == b"!" && self.remaining() > 0 {
            return Ok(!self.term()?);
        }
        if first == b"(" && self.remaining() > 0 {
            let result = self.or()?;
            if self.next()? != b")" {
                return Err("')' expected".into());
            }
            return Ok(result);
        }
        if let Some(operator) = args.get(self.pos).filter(|operator| is_binary(operator))
            && let Some(right) = args.get(self.pos + 1)
        {
            self.pos += 2;
            return Self::binary(first, operator, right);
        }
        if is_unary(first)
            && let Some(operand) = args.get(self.pos)
        {
            self.pos += 1;
            return self.unary(first, operand);
        }
        Ok(!first.is_empty())
    }
}

/// The `test` and `[` builtins.
pub(crate) fn test(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    if args[0] == b"[" {
        match operands.split_last() {
            Some((last, rest)) if last == b"]" => operands = rest,
            _ => {
                shell.report(format_args!("[: missing ']'"));
                return Ok(2);
            }
        }
    }
    let mut test = Test {
        shell,
        args: operands,
        pos: 0,
    };
    let result = if operands.len() <= 3 {
        test.fixed(operands.len())
    } else if operands.len() == 4 && operands[0] == b"!" {
        test.pos = 1;
        test.fixed(3).map(|result| !result)
    } else {
        test.or()
    };
    let complete = test.pos == operands.len();
    match result {
        Ok(holds) if complete => Ok(i32::from(!holds)),
        Ok(_) => {
            shell.report(format_args!("{}: too many arguments", lossy(&args[0])));
            Ok(2)
        }
        Err(Failure::Stopped(flow)) => Err(flow),
        Err(Failure::Invalid(message)) => {
            shell.report(format_args!("{}: {message}", lossy(&args[0])));
            Ok(2)
        }
    }
}
