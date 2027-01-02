//! Where names lead.
//!
//! Builtins are told by a text which variable to assign to, and the value of a name reference is
//! such a text: the name of a variable, or that of an element with its subscript. Everything that
//! takes such a text goes through here, so that all agree on what it stands for.

use std::borrow::Cow;
use std::rc::Rc;

use ponsh_expand::arith::ArithError;
use ponsh_syntax::ParseOptions;
use ponsh_syntax::ast::{
    Arg, AssignValue, Assignment, CommandKind, ParamOp, Subscript, Word, WordPart, WordPartKind,
};

use crate::exec::{ListKind, Rhs};
use crate::shell::{Chunk, Exec, Flow, Shell};
use crate::util::{Bytes, is_name, lossy};
use crate::vars::Value;

/// How many references may lead to each other. It is the limit of bash.
const MOST_REFERENCES: usize = 8;

/// A variable, or an element of one, as a text names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target<'t> {
    pub(crate) name: &'t str,
    /// What is between the brackets. It is not expanded yet.
    pub(crate) subscript: Option<&'t [u8]>,
}

impl<'t> Target<'t> {
    /// Reads `name` or `name[subscript]`. Returns `None` if `text` is neither.
    pub(crate) fn parse(text: &'t [u8]) -> Option<Self> {
        let open = text.iter().position(|&byte| byte == b'[');
        let (name, subscript) = match open {
            Some(open) => (&text[..open], Some(text[open + 1..].strip_suffix(b"]")?)),
            None => (text, None),
        };
        if !is_name(name) || !subscript.is_none_or(is_subscript) {
            return None;
        }
        let name = std::str::from_utf8(name).ok()?;
        Some(Target { name, subscript })
    }
}

/// What a command got between the brackets of an element of an associative array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// Text that is still to be expanded.
    Raw,
    /// The key itself: it was expanded with the word. To expand it again would run what a value
    /// contains.
    Expanded,
}

/// Returns whether `words`, those of a command, are seen to start with `unset`, which may be
/// behind `command`. As in bash, only then are its operands known as elements before they are
/// expanded, and neither options of `command` nor quotes may hide it.
pub(crate) fn is_seen_to_unset(chunk: &Chunk, words: &[Arg]) -> bool {
    for word in words {
        let Arg::Word(word) = word else {
            return false;
        };
        match word.span.bytes(&chunk.source) {
            b"unset" => return true,
            b"command" => {}
            _ => return false,
        }
    }
    false
}

/// Returns whether `word` is seen to be an element, `name[subscript]`: neither the name nor the
/// brackets are quoted or come from an expansion.
pub(crate) fn is_seen_as_element(chunk: &Chunk, word: &Word) -> bool {
    let literal = |part: Option<&WordPart>| {
        part.filter(|part| part.kind == WordPartKind::Literal)
            .map(|part| part.span.bytes(&chunk.source))
    };
    let (Some(first), Some(last)) = (literal(word.parts.first()), literal(word.parts.last()))
    else {
        return false;
    };
    let open = first.iter().position(|&byte| byte == b'[');
    open.is_some_and(|open| is_name(&first[..open])) && last.ends_with(b"]")
}

/// Splits `name[subscript]` at its brackets. Any other text is a name alone. Unlike with
/// [`Target::parse`], neither part needs to be a good one.
pub(crate) fn split_subscript(text: &[u8]) -> (&[u8], Option<&[u8]>) {
    let open = text.iter().position(|&byte| byte == b'[');
    let split = open.and_then(|open| Some((&text[..open], text[open + 1..].strip_suffix(b"]")?)));
    match split {
        Some((name, subscript)) => (name, Some(subscript)),
        None => (text, None),
    }
}

/// Whether `text` can stand between the brackets of an element: its quotes are closed, and the
/// bracket after it is the one that closes the subscript.
pub(crate) fn is_subscript(text: &[u8]) -> bool {
    !text.is_empty() && (is_plain(text) || parse_subscript(text).is_some())
}

/// Whether `text` stands for itself: there is nothing in it to expand, and no bracket or quote.
pub(crate) fn is_plain(text: &[u8]) -> bool {
    !text.starts_with(b"~") && !text.iter().any(|byte| b"[]\\'\"$`".contains(byte))
}

/// Parses `text` as the subscript of an assignment. Returns it with the source it is a part of.
fn parse_subscript(text: &[u8]) -> Option<(Chunk, Word)> {
    // If the text closes the subscript before its end, the rest of it becomes a value, a
    // further word or a further command.
    let source = [b"a[", text, b"]="].concat();
    let (chunk, assignment) = parse_assignment(source, ParseOptions::default())?;
    match assignment.value {
        AssignValue::Scalar(value) if value.parts.is_empty() => {
            Some((chunk, assignment.subscript?))
        }
        _ => None,
    }
}

/// Whether the expansion of `word` runs no commands: neither those written in it, nor those that
/// the value of a variable would bring in by `${name@P}` or `${!name}`. What a reference leads to
/// is not seen here, see [`Shell::without_substitutions`].
///
/// One with single quotes or backslashes counts as if it ran some. Outside of `${…}`, they stay in
/// an expression, as in bash, and are a mistake there. Inside, as in `${h['k']}`, they are none in
/// bash, but this does not tell the two apart.
fn is_harmless(chunk: &Chunk, word: &Word) -> bool {
    word.parts.iter().all(|part| is_harmless_part(chunk, part))
}

fn is_harmless_part(chunk: &Chunk, part: &WordPart) -> bool {
    let word = |word: &Word| is_harmless(chunk, word);
    match &part.kind {
        WordPartKind::Literal => true,
        WordPartKind::DoubleQuoted(parts) | WordPartKind::Locale(parts) => {
            parts.iter().all(|part| is_harmless_part(chunk, part))
        }
        WordPartKind::Arith(expression) => word(expression),
        WordPartKind::Param(param) => {
            let subscript = match &param.subscript {
                None | Some(Subscript::At | Subscript::Star) => true,
                Some(Subscript::Index(index)) => word(index),
            };
            let operator = match &param.op {
                None | Some(ParamOp::Length | ParamOp::PrefixNames { .. }) => true,
                Some(ParamOp::Test { word: operand, .. }) => word(operand),
                Some(ParamOp::Trim { pattern, .. }) => word(pattern),
                Some(ParamOp::Replace {
                    pattern,
                    replacement,
                    ..
                }) => word(pattern) && replacement.as_ref().is_none_or(word),
                Some(ParamOp::Substring { offset, length }) => {
                    word(offset) && length.as_ref().is_none_or(word)
                }
                Some(ParamOp::Case { pattern, .. }) => pattern.as_ref().is_none_or(word),
                Some(ParamOp::Transform(letter)) => letter.bytes(&chunk.source) != b"P",
            };
            !param.indirect && subscript && operator
        }
        WordPartKind::Escaped
        | WordPartKind::SingleQuoted
        | WordPartKind::AnsiC
        | WordPartKind::CommandSubst(_)
        | WordPartKind::Backquote
        | WordPartKind::ProcessSubst(..)
        | WordPartKind::BadSubstitution => false,
    }
}

/// Parses `source`, which has to be one assignment and nothing else.
fn parse_assignment(source: Bytes, options: ParseOptions) -> Option<(Chunk, Assignment)> {
    let mut script = ponsh_syntax::parse_with(&source, options).ok()?;
    let chunk = Chunk::new(
        Rc::from(source),
        &mut script,
        0,
        ponsh_pattern::Charset::Bytes,
    );
    let item = single(script.items)?;
    if item.background || !item.list.rest.is_empty() || !item.list.first.rest.is_empty() {
        return None;
    }
    let command = item.list.first.first;
    let CommandKind::Simple(simple) = command.kind else {
        return None;
    };
    if !simple.args.is_empty() || !command.redirects.is_empty() {
        return None;
    }
    Some((chunk, single(simple.assignments)?))
}

/// The one element of `list`, if it has no other.
fn single<T>(list: Vec<T>) -> Option<T> {
    let mut list = list.into_iter();
    list.next().filter(|_| list.len() == 0)
}

/// What a name stands for once the references are followed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Referent<'n> {
    /// This variable, which is no reference. It need not exist.
    Variable(Cow<'n, str>),
    /// An element of the variable `array`, which may be a reference again. The subscript is the
    /// text that the reference has.
    Element { array: String, subscript: Bytes },
    /// Nothing: this reference has no name of a variable yet.
    Unbound(Cow<'n, str>),
    /// Nothing: the references lead to each other.
    Circle,
}

/// The error for `text`, which names nothing that can be assigned.
pub(crate) fn invalid_name(text: &[u8]) -> ArithError {
    ArithError::name(format!("`{}': not a valid identifier", lossy(text)))
}

/// The error for the element of `array` where only a whole variable will do.
pub(crate) fn no_variable(array: &str, subscript: &[u8]) -> ArithError {
    invalid_name(&[array.as_bytes(), b"[", subscript, b"]"].concat())
}

/// What has become of an assignment that a command was told to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(crate) enum Assigned {
    Done,
    /// The variable cannot have the value, for example because it is read-only.
    Refused,
    /// The name leads to no variable.
    Nowhere,
}

impl Assigned {
    pub(crate) fn is_done(self) -> bool {
        self == Assigned::Done
    }
}

impl Shell {
    /// Follows name references from `name` to what they stand for.
    pub(crate) fn follow<'n>(&self, name: &'n str) -> Referent<'n> {
        let mut current = Cow::Borrowed(name);
        for _ in 0..=MOST_REFERENCES {
            let Some(var) = self.vars.get(&current).filter(|var| var.nameref) else {
                return Referent::Variable(current);
            };
            match var.scalar().and_then(Target::parse) {
                Some(Target {
                    name,
                    subscript: None,
                }) => current = Cow::Owned(name.to_owned()),
                Some(Target {
                    name,
                    subscript: Some(subscript),
                }) => {
                    return Referent::Element {
                        array: name.to_owned(),
                        subscript: subscript.to_vec(),
                    };
                }
                None => return Referent::Unbound(current),
            }
        }
        Referent::Circle
    }

    /// The variable that the reference `name` leads to, if it is not an element.
    #[cold]
    pub(crate) fn referred(&self, name: &str) -> Option<String> {
        match self.follow(name) {
            Referent::Variable(target) => Some(target.into_owned()),
            _ => None,
        }
    }

    /// The array and the key of the element that the reference `name` leads to, if it does. This
    /// expands the subscript, so it is asked for once for each use of the reference.
    #[cold]
    pub(crate) fn referred_element(
        &mut self,
        name: &str,
    ) -> Result<Option<(String, Bytes)>, ArithError> {
        match self.follow(name) {
            Referent::Element { array, subscript } => {
                let key = self.expand_subscript(&subscript)?.into_owned();
                Ok(Some((array, key)))
            }
            Referent::Circle => {
                self.warn_of_circle(name);
                Ok(None)
            }
            Referent::Variable(_) | Referent::Unbound(_) => Ok(None),
        }
    }

    /// Expands a subscript that was given as text.
    pub(crate) fn expand_subscript<'t>(
        &mut self,
        text: &'t [u8],
    ) -> Result<Cow<'t, [u8]>, ArithError> {
        self.expand_subscript_by(text, Shell::expand_string)
    }

    /// Expands a subscript that was given as text and is an expression: as in any expression, a
    /// tilde in it is an operator.
    pub(crate) fn expand_index<'t>(&mut self, text: &'t [u8]) -> Result<Cow<'t, [u8]>, ArithError> {
        self.expand_subscript_by(text, Shell::expand_quoted)
    }

    /// Does what [`Shell::expand_index`] does if the expansions in `text` run no commands that it
    /// contains. Returns `None` if they could.
    pub(crate) fn expand_harmless_index(
        &mut self,
        text: &[u8],
    ) -> Result<Option<Bytes>, ArithError> {
        let Some((chunk, word)) = parse_subscript(text) else {
            return Ok(None);
        };
        if !is_harmless(&chunk, &word) {
            return Ok(None);
        }
        self.expand_parsed(chunk, &word, Shell::expand_quoted)
            .map(Some)
    }

    fn expand_subscript_by<'t>(
        &mut self,
        text: &'t [u8],
        expand: fn(&mut Shell, &Chunk, &Word) -> Exec<Bytes>,
    ) -> Result<Cow<'t, [u8]>, ArithError> {
        if is_plain(text) {
            return Ok(Cow::Borrowed(text));
        }
        let Some((chunk, word)) = parse_subscript(text) else {
            return Err(invalid_name(text));
        };
        self.expand_parsed(chunk, &word, expand).map(Cow::Owned)
    }

    /// Expands `word`, a subscript that was parsed from text.
    fn expand_parsed(
        &mut self,
        mut chunk: Chunk,
        word: &Word,
        expand: fn(&mut Shell, &Chunk, &Word) -> Exec<Bytes>,
    ) -> Result<Bytes, ArithError> {
        chunk.charset = self.vars.charset();
        self.within_subscript(|shell| expand(shell, &chunk, word).map_err(|flow| shell.stop(flow)))
    }

    /// Reads `text`, a list in parentheses that was given as text, and expands what is in it, which
    /// is read as `kind` says.
    pub(crate) fn expand_list(&mut self, text: &[u8], kind: ListKind) -> Exec<Rhs> {
        let parsed = parse_assignment([b"a=", text].concat(), self.parse_options());
        let Some((mut chunk, assignment)) =
            parsed.filter(|(_, assignment)| matches!(assignment.value, AssignValue::Array(_)))
        else {
            let error = format!("`{}': syntax error in the list", lossy(text));
            return self.fail_for(&ArithError::new(error));
        };
        chunk.charset = self.vars.charset();
        Ok(self.eval_assignment(&chunk, &assignment, kind)?.value)
    }

    /// Keeps `flow` for [`Shell::fail_for`], which the returned error is to come to.
    pub(crate) fn stop(&mut self, flow: Flow) -> ArithError {
        self.subscripts.stopped = Some(flow);
        ArithError::stopped()
    }

    /// Assigns to what an argument of a builtin names, as [`Shell::assign_or_report`] does.
    pub(crate) fn assign_target(&mut self, target: Target, value: Bytes) -> Exec<Assigned> {
        let Some(subscript) = target.subscript else {
            if self.vars.is_reference(target.name)
                && self.expands_once()
                && let Referent::Element { array, subscript } = self.follow(target.name)
            {
                return self.assign_or_report(&array, Some(&subscript), value);
            }
            return self.assign_or_report(target.name, None, value);
        };
        if self.expands_once() {
            return self.assign_or_report(target.name, Some(subscript), value);
        }
        match self.expand_subscript(subscript) {
            Ok(key) => self.assign_or_report(target.name, Some(&key), value),
            Err(error) => self.fail_for(&error),
        }
    }

    /// Whether a subscript that a builtin gets as text stands for itself: the command line has
    /// expanded it already.
    pub(crate) fn expands_once(&mut self) -> bool {
        // The two names are those of one option, which bash has renamed.
        self.shopt("assoc_expand_once") || self.shopt("array_expand_once")
    }

    /// Assigns through the reference `name`.
    #[cold]
    pub(crate) fn assign_by_reference(
        &mut self,
        name: &str,
        subscript: Option<&[u8]>,
        mut value: Bytes,
        append: bool,
    ) -> Result<(), ArithError> {
        match self.follow(name) {
            Referent::Variable(target) => {
                self.assign_variable(&target, subscript, value, append, Route::Reference)
            }
            Referent::Element {
                array,
                subscript: own,
            } => {
                if subscript.is_some() {
                    return Err(no_variable(&array, &own));
                }
                // Found before the subscript runs any commands.
                if let Referent::Element { array, subscript } = self.follow(&array) {
                    return Err(no_variable(&array, &subscript));
                }
                let key = self.expand_subscript(&own)?;
                if matches!(&*key, b"@" | b"*") {
                    return Err(ArithError::refused(format!(
                        "{array}[{}]: bad array subscript",
                        lossy(&key)
                    )));
                }
                self.try_assign(&array, Some(&key), value, append)
            }
            Referent::Unbound(_) if subscript.is_some() => Err(invalid_name(b"")),
            Referent::Unbound(reference) => {
                if append && let Some(text) = self.vars.get(&reference).and_then(|var| var.scalar())
                {
                    value.splice(0..0, text.iter().copied());
                }
                self.bind(&reference, value)
            }
            // A function that names a reference as what it refers to gets a variable.
            Referent::Circle if subscript.is_some() || self.refers_to_itself(name) => {
                self.warn_of_circle(name);
                self.release_reference(name);
                self.assign_variable(name, subscript, value, append, Route::Direct)
            }
            Referent::Circle => Err(ArithError::name(circle(name))),
        }
    }

    fn refers_to_itself(&self, name: &str) -> bool {
        let value = self.vars.get(name).and_then(|var| var.scalar());
        value == Some(name.as_bytes())
    }

    /// Makes the last of the references that start with `name` stand for what `text` names.
    pub(crate) fn bind_last(&mut self, name: &str, text: Bytes) -> Result<(), ArithError> {
        let mut last = Cow::Borrowed(name);
        for _ in 0..=MOST_REFERENCES {
            let target = self.vars.get(&last).and_then(|var| var.scalar());
            match target.and_then(Target::parse) {
                Some(Target {
                    name,
                    subscript: None,
                }) if self.vars.is_reference(name) => last = Cow::Owned(name.to_owned()),
                _ => return self.bind(&last, text),
            }
        }
        Err(ArithError::name(circle(name)))
    }

    /// Makes the reference `name` stand for what `text` names.
    pub(crate) fn bind(&mut self, name: &str, text: Bytes) -> Result<(), ArithError> {
        let to_itself = match Target::parse(&text) {
            None => return Err(invalid_name(&text)),
            Some(target) => target.name == name,
        };
        // That of a function stands for the global variable.
        if to_itself && !(text == name.as_bytes() && self.vars.hides_global(name)) {
            return Err(ArithError::name(format!(
                "{name}: nameref variable self references not allowed"
            )));
        }
        let var = self.vars.entry(name);
        if var.readonly {
            return Err(ArithError::refused(format!("{name}: readonly variable")));
        }
        var.bare = false;
        var.value = Some(Value::Scalar(text));
        if to_itself {
            self.warn_of_circle(name);
            self.vars.cover_reference(name);
        }
        Ok(())
    }

    /// The name of the variable that takes a list assigned to `name`. A reference that leads
    /// nowhere stops being one, as in bash, and takes the list itself.
    #[inline]
    pub(crate) fn list_target<'n>(&mut self, name: &'n str) -> Result<Cow<'n, str>, ArithError> {
        if self.vars.is_reference(name) {
            self.referred_list_target(name)
        } else {
            Ok(Cow::Borrowed(name))
        }
    }

    #[cold]
    fn referred_list_target<'n>(&mut self, name: &'n str) -> Result<Cow<'n, str>, ArithError> {
        match self.follow(name) {
            Referent::Variable(target) => Ok(target),
            Referent::Element { array, subscript } => Err(no_variable(&array, &subscript)),
            Referent::Unbound(reference) => {
                self.stop_reference(&reference);
                Ok(reference)
            }
            Referent::Circle => {
                self.warn_of_circle(name);
                self.release_reference(name);
                Ok(Cow::Borrowed(name))
            }
        }
    }

    /// The name of the variable that a builtin is to fill with a list, which the argument `text`
    /// names. It is no associative array.
    pub(crate) fn indexed_target<'t>(
        &mut self,
        text: &'t [u8],
    ) -> Result<Cow<'t, str>, ArithError> {
        let Some(Target {
            name,
            subscript: None,
        }) = Target::parse(text)
        else {
            return Err(invalid_name(text));
        };
        let target = self.list_target(name)?;
        let value = self.vars.get(&target).and_then(|var| var.value.as_ref());
        if matches!(value, Some(Value::Assoc(_))) {
            return Err(ArithError::name(format!("{name}: not an indexed array")));
        }
        Ok(target)
    }

    /// Makes the reference `name`, which leads nowhere, a variable like any other, and says so.
    pub(crate) fn stop_reference(&mut self, name: &str) {
        self.report(format_args!("warning: {name}: removing nameref attribute"));
        self.release_reference(name);
    }

    /// Makes the reference `name` a variable like any other, without a value.
    fn release_reference(&mut self, name: &str) {
        let var = self.vars.entry(name);
        var.nameref = false;
        var.value = None;
    }

    fn warn_of_circle(&self, name: &str) {
        self.report(format_args!("{}", circle(name)));
    }
}

fn circle(name: &str) -> String {
    format!("warning: {name}: circular name reference")
}

/// How an assignment got to the variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    Reference,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn subscript(text: &str) -> Option<&[u8]> {
        Target::parse(text.as_bytes()).map(|target| target.subscript.unwrap_or(b"none"))
    }

    #[test]
    fn a_target_is_a_name_or_an_element() {
        assert_eq!(subscript("a"), Some(b"none".as_slice()));
        for text in [
            "0",
            "i++",
            "@",
            "x y",
            "a[2]",
            "$k",
            "$(echo ])",
            "\"]\"",
            "\\]",
            "a;b & (c",
            "a\nb",
        ] {
            assert_eq!(subscript(&format!("a[{text}]")), Some(text.as_bytes()));
        }
    }

    #[test]
    fn what_closes_the_subscript_too_early_is_no_target() {
        for text in [
            "", "1a", "a b", "a[", "a[]", "a]", "a[1]x", "a[b]c]", "a[b[c]", "a[\"]", "a['x]",
            "a[$(]",
        ] {
            assert_eq!(Target::parse(text.as_bytes()), None, "{text}");
        }
        for text in [
            "a[1]=x b[2]",
            "a[1]=$(x)[]",
            "a[1]=\nb[2]",
            "a[1]= b[2]",
            "a[1];b[2]",
            "a[1]= >x[2]",
        ] {
            assert_eq!(Target::parse(text.as_bytes()), None, "{text}");
        }
    }
}
