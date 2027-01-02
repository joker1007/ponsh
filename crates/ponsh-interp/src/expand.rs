//! Word expansion: from the words of the syntax tree to the strings a command gets.

use std::borrow::Cow;
use std::rc::Rc;

use ponsh_expand::arith::{ArithError, Expr};
use ponsh_expand::brace::{self, Unit};
use ponsh_expand::split::Ifs;
use ponsh_pattern::{Charset, GlobOptions, MatchOptions, Pattern};
use ponsh_syntax::ast::{
    CaseChange, HereDoc, Param, ParamOp, ReplaceScope, Subscript, TestKind, TrimSide, Word,
    WordPart, WordPartKind,
};

use crate::computed::Computed;
use crate::escape::{self, Dialect};
use crate::fields::{Field, Fields};
use crate::interactive::Marks;
use crate::shell::{Chunk, Commands, Exec, Flow, Shell};
use crate::targets::Referent;
use crate::util::{Bytes, c_string, char_count, char_len, chars, int_bytes, is_name, lossy};
use crate::vars::{Value, Var};

/// How many parsed arithmetic expressions are kept before the cache starts over.
const ARITH_CACHE_LIMIT: usize = 4096;

/// What the text being expanded is part of.
#[derive(Clone, Copy)]
struct Cx<'a> {
    chunk: &'a Chunk,
    ifs: &'a Ifs,
    /// Inside double quotes, or in a place that behaves that way.
    quoted: bool,
    /// Unquoted literal text is split at `IFS` as if an expansion had produced it: the
    /// case for the word of `${name:-word}`.
    split_literals: bool,
    tildes: Tildes,
}

/// Where unquoted text has tildes that stand for home directories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tildes {
    /// At the start of a word.
    AtStart,
    /// Also after each colon, as in the value of an assignment.
    AfterColons,
    /// After the first `=` and after each colon, as in an argument that looks like an
    /// assignment. Here the `=` of `=~` ends a tilde prefix too, and the tilde behind it starts
    /// the next one.
    InArgument,
    /// At the start of a word in the value of an assignment, when colons do not count there
    /// because the shell follows POSIX.
    AtValueStart,
    /// Nowhere, except in the words of the expansions in the text. The pattern behind `/#`
    /// and `/%` is like this: for bash the mark is the start of it.
    Nowhere,
}

impl Tildes {
    /// Whether a tilde can follow a colon.
    fn after_colons(self) -> bool {
        matches!(self, Tildes::AfterColons | Tildes::InArgument)
    }
}

/// What a word that is not the value of an assignment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// An argument of a command, or what is expanded like one. It may look like an assignment.
    Argument,
    /// A part of the list of an array, where nothing looks like an assignment.
    Element,
}

/// The value of a parameter before it becomes fields.
enum Val {
    /// One string, or `None` if the parameter is unset.
    Scalar(Option<Bytes>),
    /// The elements of `$@`, `$*` or an array with `[@]` or `[*]`.
    List { items: Vec<Bytes>, star: bool },
}

impl Val {
    /// Applies `change` to the string, or to each element.
    fn map(self, mut change: impl FnMut(&[u8]) -> Bytes) -> Val {
        match self {
            Val::Scalar(value) => Val::Scalar(Some(change(value.as_deref().unwrap_or_default()))),
            Val::List { items, star } => Val::List {
                items: items.iter().map(|item| change(item)).collect(),
                star,
            },
        }
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The name in `part` if it is a variable written without braces, as in `$name`.
pub(crate) fn bare_name<'c>(chunk: &'c Chunk, part: &WordPart) -> Option<&'c str> {
    let WordPartKind::Param(param) = &part.kind else {
        return None;
    };
    let written = part.span.bytes(&chunk.source).get(1)?;
    (written.is_ascii_alphabetic() || *written == b'_').then(|| chunk.word(param.name))
}

fn is_literal(part: &WordPart) -> bool {
    matches!(part.kind, WordPartKind::Literal)
}

/// Returns whether expanding literal `text` could give anything but the text itself.
fn is_special_literal(text: &[u8]) -> bool {
    text.iter()
        .any(|byte| matches!(byte, b'~' | b'{' | b'*' | b'?' | b'[' | b'('))
}

/// Returns whether `parts` have a tilde outside quotes.
fn has_tilde(source: &[u8], parts: &[WordPart]) -> bool {
    parts
        .iter()
        .any(|part| is_literal(part) && source[part.span.range()].contains(&b'~'))
}

/// Where the tilde prefix at the start of `text` ends: at a slash, at a colon or, unless it is
/// in the value of an assignment, before `=~`.
fn tilde_prefix_end(text: &[u8], tildes: Tildes) -> Option<usize> {
    text.iter().enumerate().position(|(at, byte)| match byte {
        b'/' | b':' => true,
        b'=' => {
            !matches!(tildes, Tildes::AfterColons | Tildes::AtValueStart)
                && text.get(at + 1) == Some(&b'~')
        }
        _ => false,
    })
}

/// If the word of `parts` looks like an assignment, the part and the place in it that are behind
/// its first `=` outside quotes. As in bash, that `=` may be in the subscript.
#[cold]
fn assignment_value(source: &[u8], parts: &[WordPart]) -> Option<(usize, usize)> {
    let first = parts.first().filter(|part| is_literal(part))?;
    let text = &source[first.span.range()];
    let name_end = text.iter().position(|&byte| !is_name_byte(byte))?;
    if !is_name(&text[..name_end]) {
        return None;
    }
    let literals = || {
        let parts = parts.iter().enumerate();
        parts
            .filter(|(_, part)| is_literal(part))
            .flat_map(|(index, part)| {
                let bytes = source[part.span.range()].iter().enumerate();
                bytes.map(move |(at, &byte)| (index, at, byte))
            })
    };
    // What is behind the name, or behind the bracket that closes the subscript.
    let (mut part, mut at) = (0, name_end);
    if text[name_end] == b'[' {
        let mut depth = 0_usize;
        let (index, close, _) = literals().skip(name_end).find(|&(_, _, byte)| {
            match byte {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        (part, at) = (index, close + 1);
    }
    let behind = &source[parts[part].span.range()][at..];
    if !behind.starts_with(b"=") && !behind.starts_with(b"+=") {
        return None;
    }
    let (part, at, _) = literals().find(|&(_, _, byte)| byte == b'=')?;
    // The parser may have made a part of its own of what is in front of the value.
    let part_ends = at + 1 == parts[part].span.range().len();
    if part_ends && parts.get(part + 1).is_some_and(is_literal) {
        Some((part + 1, 0))
    } else {
        Some((part, at + 1))
    }
}

/// The character that `${name~}` makes of `character`.
fn toggled(character: char) -> char {
    // Only one capital, the dotted I, has a small form of two characters, the first of which
    // is the letter.
    let lower = character.to_lowercase().next().unwrap_or(character);
    if lower != character {
        return lower;
    }
    // A capital form of several characters is none for a single one.
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) => upper,
        _ => character,
    }
}

/// Which characters of a text change their case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaseScope {
    First,
    All,
}

/// Gives the characters of `text` in `scope` that match `pattern` another case.
pub(crate) fn change_case(
    text: &[u8],
    change: CaseChange,
    scope: CaseScope,
    pattern: Option<&Pattern>,
    charset: Charset,
) -> Bytes {
    let mut out = Bytes::with_capacity(text.len());
    for (index, character) in chars(text, charset).enumerate() {
        let selected = (scope == CaseScope::All || index == 0)
            && pattern.is_none_or(|pattern| pattern.matches(character));
        match std::str::from_utf8(character) {
            Ok(character) if selected => {
                let changed = match change {
                    CaseChange::Upper => character.to_uppercase(),
                    CaseChange::Lower => character.to_lowercase(),
                    CaseChange::Toggle => character.chars().map(toggled).collect(),
                };
                out.extend_from_slice(changed.as_bytes());
            }
            _ => out.extend_from_slice(character),
        }
    }
    out
}

/// Splits the replacement of `${name/pattern/replacement}` at each `&` that stands for the
/// matched text. Quoting makes the `&` literal, and so does a backslash that came out of an
/// expansion.
fn replacement_pieces(field: &Field) -> Vec<Bytes> {
    let text = &field.text;
    let mut pieces = vec![Bytes::new()];
    let mut current = Bytes::new();
    let mut index = 0;
    while let Some(&byte) = text.get(index) {
        let next = text.get(index + 1).copied();
        if byte == b'\\'
            && matches!(next, Some(b'&' | b'\\'))
            && !field.is_quoted(index)
            && !field.is_quoted(index + 1)
        {
            current.extend(next);
            index += 2;
            continue;
        }
        if byte == b'&' && !field.is_quoted(index) {
            pieces.push(std::mem::take(&mut current));
        } else {
            current.push(byte);
        }
        index += 1;
    }
    pieces.push(current);
    pieces.remove(0);
    pieces
}

/// Appends the replacement to `out`, with `matched` between its pieces.
fn put_replacement(out: &mut Bytes, pieces: &[Bytes], matched: &[u8]) {
    for (index, piece) in pieces.iter().enumerate() {
        if index > 0 {
            out.extend_from_slice(matched);
        }
        out.extend_from_slice(piece);
    }
}

fn replace(
    text: &[u8],
    pattern: &Pattern,
    replacement: &[Bytes],
    scope: ReplaceScope,
    charset: Charset,
) -> Bytes {
    let mut out = Bytes::with_capacity(text.len());
    match scope {
        ReplaceScope::Prefix => match pattern.longest_prefix(text) {
            Some(length) => {
                put_replacement(&mut out, replacement, &text[..length]);
                out.extend_from_slice(&text[length..]);
            }
            None => out.extend_from_slice(text),
        },
        ReplaceScope::Suffix => match pattern.longest_suffix(text) {
            Some(start) => {
                out.extend_from_slice(&text[..start]);
                put_replacement(&mut out, replacement, &text[start..]);
            }
            None => out.extend_from_slice(text),
        },
        ReplaceScope::First | ReplaceScope::All => {
            let mut done = 0;
            while done < text.len() {
                let Some((start, end)) = pattern.find(&text[done..]) else {
                    break;
                };
                let (start, end) = (done + start, done + end);
                out.extend_from_slice(&text[done..start]);
                if start == end {
                    // An empty match replaces nothing; step over one character.
                    if start == text.len() {
                        done = start;
                        break;
                    }
                    let next = start + char_len(&text[start..], charset);
                    out.extend_from_slice(&text[start..next]);
                    done = next;
                    continue;
                }
                put_replacement(&mut out, replacement, &text[start..end]);
                done = end;
                if scope == ReplaceScope::First {
                    break;
                }
            }
            out.extend_from_slice(&text[done..]);
        }
    }
    out
}

/// Removes the tabs at the start of each line of `text`. `at_line_start` tells whether the
/// text begins a line, and is updated to whether what follows it does.
fn strip_tabs(text: &[u8], at_line_start: &mut bool, out: &mut Bytes) {
    for &byte in text {
        if *at_line_start && byte == b'\t' {
            continue;
        }
        out.push(byte);
        *at_line_start = byte == b'\n';
    }
}

/// The part of a list that `${list[@]:offset:length}` selects.
fn slice_list(items: Vec<Bytes>, offset: i64, length: Option<i64>) -> Vec<Bytes> {
    let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let start = if offset < 0 { count + offset } else { offset };
    if start < 0 || start >= count {
        return Vec::new();
    }
    let end = match length {
        Some(length) => start.saturating_add(length.max(0)).min(count),
        None => count,
    };
    let (start, end) = (
        usize::try_from(start).unwrap_or(0),
        usize::try_from(end).unwrap_or(0),
    );
    items.into_iter().skip(start).take(end - start).collect()
}

/// Whether `param` is `${#name[@]}` or `${#name[*]}`.
fn counts_elements(param: &Param) -> bool {
    matches!(param.op, Some(ParamOp::Length))
        && matches!(param.subscript, Some(Subscript::At | Subscript::Star))
}

/// Whether `op` works on each element of `value`, the list that `name` stands for, and there is
/// none.
fn leaves_no_elements(op: &ParamOp, name: &str, value: &Val) -> bool {
    let of_elements = match op {
        ParamOp::Trim { .. } | ParamOp::Replace { .. } | ParamOp::Case { .. } => true,
        // The positional parameters start with $0 here, which is always there.
        ParamOp::Substring { .. } => !matches!(name, "@" | "*"),
        ParamOp::Length
        | ParamOp::Test { .. }
        | ParamOp::Transform(_)
        | ParamOp::PrefixNames { .. } => false,
    };
    of_elements && matches!(value, Val::List { items, .. } if items.is_empty())
}

/// Whether `"${name}$@"` is a word without positional parameters, if `op` makes an empty text of
/// `value`. Bash has no one rule for it; this is what it does.
fn keeps_word(cx: Cx, op: &ParamOp, value: &Val) -> bool {
    let Val::Scalar(value) = value else {
        return false;
    };
    match op {
        ParamOp::Trim { .. } => value.as_ref().is_some_and(|text| !text.is_empty()),
        ParamOp::Replace { .. } | ParamOp::Substring { .. } | ParamOp::Case { .. } => {
            value.is_some()
        }
        ParamOp::Transform(operator) => {
            value.is_some() && !matches!(cx.chunk.word(*operator), "E" | "P" | "a")
        }
        ParamOp::Test { kind, colon, .. } => {
            *kind == TestKind::Assign && value.as_ref().is_none_or(|text| *colon && text.is_empty())
        }
        ParamOp::Length | ParamOp::PrefixNames { .. } => false,
    }
}

/// How the errors of `param` name it: with its subscript, and with the `!` of a reference.
fn shown_parameter(cx: Cx, param: &Param, name: &str) -> String {
    let mark = if param.indirect { "!" } else { "" };
    match &param.subscript {
        Some(Subscript::Index(word)) => {
            let index = lossy(word.span.bytes(&cx.chunk.source));
            format!("{mark}{name}[{index}]")
        }
        _ => format!("{mark}{name}"),
    }
}

impl Shell {
    /// How patterns are matched outside `[[ ]]`.
    pub(crate) fn match_options(&self) -> MatchOptions {
        let mut options = MatchOptions::default();
        options.extended = self.shopts.extglob;
        options.charset = self.vars.charset();
        options
    }

    /// Expands `words` to the arguments of a command: every expansion, field splitting and
    /// pathname expansion.
    pub(crate) fn expand_args<'w>(
        &mut self,
        chunk: &Chunk,
        words: impl IntoIterator<Item = &'w Word>,
    ) -> Exec<Vec<Bytes>> {
        let mut args = Vec::new();
        for word in words {
            self.expand_word_into(chunk, word, &mut args)?;
        }
        Ok(args)
    }

    /// Appends the arguments `word` expands to.
    pub(crate) fn expand_word_into(
        &mut self,
        chunk: &Chunk,
        word: &Word,
        args: &mut Vec<Bytes>,
    ) -> Exec {
        self.expand_into(chunk, word, args, Place::Argument)
    }

    /// Appends the elements that `word`, in the list of an array, expands to.
    pub(crate) fn expand_element_into(
        &mut self,
        chunk: &Chunk,
        word: &Word,
        elements: &mut Vec<Bytes>,
    ) -> Exec {
        self.expand_into(chunk, word, elements, Place::Element)
    }

    fn expand_into(
        &mut self,
        chunk: &Chunk,
        word: &Word,
        args: &mut Vec<Bytes>,
        place: Place,
    ) -> Exec {
        let source: &[u8] = &chunk.source;
        if let [part] = word.parts.as_slice()
            && is_literal(part)
            && !is_special_literal(&source[part.span.range()])
        {
            args.push(source[part.span.range()].to_vec());
            return Ok(());
        }
        let ifs = self.ifs();
        let cx = Cx {
            chunk,
            ifs: &ifs,
            quoted: false,
            split_literals: false,
            tildes: Tildes::AtStart,
        };
        let mut fields = Fields::new(true);
        // One look at the text for both: most words have neither.
        let (mut brace, mut tilde) = (false, false);
        for part in word.parts.iter().filter(|part| is_literal(part)) {
            for &byte in &source[part.span.range()] {
                brace |= byte == b'{';
                tilde |= byte == b'~';
            }
        }
        let alternatives = if brace && self.options.braceexpand {
            Self::brace_words(cx, word)
        } else {
            None
        };
        if let Some(alternatives) = alternatives {
            for units in &alternatives {
                self.units_into(cx, word, units, &mut fields)?;
                fields.end_field();
            }
        } else if tilde && place == Place::Argument {
            self.word_into(cx, &word.parts, &mut fields)?;
        } else {
            self.parts_into(cx, &word.parts, &mut fields)?;
        }
        self.glob_into(fields.finish(), args)
    }

    fn brace_words(cx: Cx, word: &Word) -> Option<Vec<Vec<Unit>>> {
        let source: &[u8] = &cx.chunk.source;
        let mut units = Vec::new();
        for (index, part) in word.parts.iter().enumerate() {
            if is_literal(part) {
                units.extend(
                    source[part.span.range()]
                        .iter()
                        .map(|&byte| Unit::Byte(byte)),
                );
            } else {
                units.push(Unit::Opaque(index));
            }
        }
        brace::expand(&units)
    }

    /// Expands one word that brace expansion produced.
    fn units_into(&mut self, cx: Cx, word: &Word, units: &[Unit], out: &mut Fields) -> Exec {
        let mut text = Bytes::new();
        // Whether nothing of the word precedes the text being collected.
        let mut first = true;
        let mut units = units.iter().copied().peekable();
        while let Some(unit) = units.next() {
            match unit {
                Unit::Byte(byte) => text.push(byte),
                Unit::Opaque(part) => {
                    if !text.is_empty() {
                        self.literal_into(cx, &text, first.then_some(0), false, out);
                        text.clear();
                    }
                    first = false;
                    let part = &word.parts[part];
                    // The braces are gone before names are read: in `$x{1,2}` they are
                    // `x1` and `x2`.
                    if let Some(name) = bare_name(cx.chunk, part)
                        && let Some(&Unit::Byte(byte)) = units.peek()
                        && is_name_byte(byte)
                    {
                        let mut name = name.to_owned();
                        while let Some(Unit::Byte(byte)) = units
                            .next_if(|unit| matches!(unit, Unit::Byte(byte) if is_name_byte(*byte)))
                        {
                            name.push(char::from(byte));
                        }
                        self.variable_into(cx, &name, out)?;
                    } else {
                        self.part_into(cx, part, out)?;
                    }
                }
            }
        }
        if !text.is_empty() {
            self.literal_into(cx, &text, first.then_some(0), true, out);
        }
        Ok(())
    }

    #[inline]
    fn parts_into(&mut self, cx: Cx, parts: &[WordPart], out: &mut Fields) -> Exec {
        for (index, part) in parts.iter().enumerate() {
            if is_literal(part) {
                let text = &cx.chunk.source[part.span.range()];
                let start = (index == 0).then_some(0);
                self.literal_into(cx, text, start, index + 1 == parts.len(), out);
            } else {
                self.part_into(cx, part, out)?;
            }
        }
        Ok(())
    }

    /// Does what [`Shell::parts_into`] does for the parts of a whole word, which has more places
    /// for tildes if it looks like an assignment.
    fn word_into(&mut self, cx: Cx, parts: &[WordPart], out: &mut Fields) -> Exec {
        let source: &[u8] = &cx.chunk.source;
        if has_tilde(source, parts)
            && let Some(value) = assignment_value(source, parts)
            && !self.is_posix()
        {
            return self.argument_into(cx, parts, value, out);
        }
        self.parts_into(cx, parts, out)
    }

    /// Expands a word that looks like an assignment. Its value starts in the part `marked`, at
    /// `start`.
    #[cold]
    fn argument_into(
        &mut self,
        cx: Cx,
        parts: &[WordPart],
        (marked, start): (usize, usize),
        out: &mut Fields,
    ) -> Exec {
        // The words of the expansions in it are like those in any other word.
        let literal = Cx {
            tildes: Tildes::InArgument,
            ..cx
        };
        for (index, part) in parts.iter().enumerate() {
            if is_literal(part) {
                let text = &cx.chunk.source[part.span.range()];
                let start = (index == marked).then_some(start);
                self.literal_into(literal, text, start, index + 1 == parts.len(), out);
            } else {
                self.part_into(cx, part, out)?;
            }
        }
        Ok(())
    }

    /// The directory that a tilde stands for with `name` behind it.
    fn tilde_directory(&self, name: &[u8]) -> Option<Bytes> {
        match name {
            b"" => match self.lookup("HOME") {
                Some(home) => Some(home.into_owned()),
                None => ponsh_sys::own_home_dir(),
            },
            b"+" => Some(self.lookup("PWD")?.into_owned()),
            b"-" => Some(self.lookup("OLDPWD")?.into_owned()),
            user if user.iter().all(|&byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
            }) =>
            {
                ponsh_sys::home_dir(&c_string(user))
            }
            _ => None,
        }
    }

    /// Expands literal text. `start` is a place in it where a tilde can stand, besides those
    /// that `cx` tells of, and `last` tells whether the word ends with the text.
    fn literal_into(
        &mut self,
        cx: Cx,
        text: &[u8],
        start: Option<usize>,
        last: bool,
        out: &mut Fields,
    ) {
        if cx.quoted {
            out.quoted(text);
            return;
        }
        let start = start.filter(|&at| text.get(at) == Some(&b'~') && cx.tildes != Tildes::Nowhere);
        if start.is_some() || cx.tildes.after_colons() && text.contains(&b'~') {
            self.tildes_into(cx, text, start, last, out);
        } else {
            Self::plain_into(cx, text, out);
        }
    }

    /// Adds literal text in which nothing is special any more.
    fn plain_into(cx: Cx, text: &[u8], out: &mut Fields) {
        if text.is_empty() {
            return;
        }
        if cx.split_literals {
            out.expansion(text, cx.ifs);
        } else {
            out.literal(text);
        }
    }

    /// Does what [`Shell::literal_into`] does for text with a tilde that may stand for a
    /// directory. There is one at `start`, if that is a place.
    #[cold]
    fn tildes_into(
        &mut self,
        cx: Cx,
        text: &[u8],
        mut start: Option<usize>,
        last: bool,
        out: &mut Fields,
    ) {
        let after_colons = cx.tildes.after_colons();
        let mut done = 0;
        loop {
            let colon = if after_colons {
                let pair = text[done..].windows(2).position(|pair| pair == b":~");
                pair.map(|pair| done + pair + 1)
            } else {
                None
            };
            let Some(tilde) = start.into_iter().chain(colon).min() else {
                break;
            };
            Self::plain_into(cx, &text[done..tilde], out);
            done = tilde;
            start = start.filter(|&at| at > tilde);
            let behind = &text[tilde..];
            // Without a slash, the prefix runs into a quoted part or an expansion. A colon ends
            // it in every word, but as in bash only where a tilde can follow a colon can there
            // be quotes between the colon and the next slash.
            let run = if after_colons {
                memchr::memchr2(b'/', b':', behind)
            } else {
                memchr::memchr(b'/', behind)
            };
            if run.is_none() && !last {
                continue;
            }
            let run = run.unwrap_or(behind.len());
            let end = tilde_prefix_end(&behind[..run], cx.tildes).unwrap_or(run);
            if cx.tildes == Tildes::InArgument && behind.get(end) == Some(&b'=') {
                start = Some(tilde + end + 1);
            }
            if let Some(directory) = self.tilde_directory(&behind[1..end]) {
                out.quoted(&directory);
                done = tilde + end;
                if !after_colons {
                    // For bash all that is in front of the slash belongs to the prefix, and
                    // is quoted like the directory: in `~:*` the star is no pattern.
                    out.quoted(&behind[end..run]);
                    done = tilde + run;
                }
            }
        }
        Self::plain_into(cx, &text[done..], out);
    }

    fn emit(cx: Cx, text: &[u8], out: &mut Fields) {
        if cx.quoted {
            // Without text it is for the quotes around it to say whether there is a word:
            // next to a `$@` without elements there is none.
            if !text.is_empty() {
                out.quoted(text);
            }
        } else {
            out.expansion(text, cx.ifs);
        }
    }

    fn part_into(&mut self, cx: Cx, part: &WordPart, out: &mut Fields) -> Exec {
        let text = &cx.chunk.source[part.span.range()];
        match &part.kind {
            WordPartKind::Literal => self.literal_into(cx, text, None, false, out),
            WordPartKind::Escaped => out.quoted(&text[1..]),
            WordPartKind::SingleQuoted => out.quoted(&text[1..text.len() - 1]),
            WordPartKind::AnsiC => {
                let (value, _) =
                    escape::unescape(&text[2..text.len() - 1], Dialect::AnsiC, cx.chunk.charset);
                // A value cannot hold a NUL: it ends there, as in bash.
                let end = value.iter().position(|&byte| byte == 0);
                out.quoted(&value[..end.unwrap_or(value.len())]);
            }
            WordPartKind::DoubleQuoted(parts) | WordPartKind::Locale(parts) => {
                let inner = Cx {
                    quoted: true,
                    split_literals: false,
                    ..cx
                };
                out.at_empty = false;
                self.parts_into(inner, parts, out)?;
                if !out.at_empty {
                    out.quoted(b"");
                }
                out.at_empty = false;
            }
            WordPartKind::Param(param) => self.param_into(cx, param, out)?,
            WordPartKind::CommandSubst(list) => {
                let commands = Commands::written(list, part.span);
                let output = self.command_subst(cx.chunk, commands)?;
                Self::emit(cx, &output, out);
            }
            WordPartKind::Backquote => {
                let output = self.backquote(&text[1..text.len() - 1], cx.quoted)?;
                Self::emit(cx, &output, out);
            }
            WordPartKind::Arith(word) => {
                let value = self.expand_arith(cx.chunk, word)?;
                Self::emit(cx, &int_bytes(value), out);
            }
            WordPartKind::ProcessSubst(direction, list) => {
                let commands = Commands::written(list, part.span);
                let path = self.process_subst(cx.chunk, *direction, commands)?;
                out.quoted(&path);
            }
            WordPartKind::BadSubstitution => {
                return self.fail(format_args!("{}: bad substitution", lossy(text)));
            }
        }
        Ok(())
    }

    /// Runs the text of a backquoted command substitution.
    fn backquote(&mut self, raw: &[u8], quoted: bool) -> Exec<Bytes> {
        let mut text = Bytes::with_capacity(raw.len());
        let mut bytes = raw.iter().copied().peekable();
        while let Some(byte) = bytes.next() {
            let escapes = |next: u8| matches!(next, b'$' | b'`' | b'\\') || quoted && next == b'"';
            if byte == b'\\' && bytes.peek().copied().is_some_and(escapes) {
                text.extend(bytes.next());
            } else {
                text.push(byte);
            }
        }
        self.capture(&text)
    }

    fn string_field(
        &mut self,
        chunk: &Chunk,
        word: &Word,
        quoted: bool,
        tildes: Tildes,
    ) -> Exec<Field> {
        let ifs = self.ifs();
        let cx = Cx {
            chunk,
            ifs: &ifs,
            quoted,
            split_literals: false,
            tildes,
        };
        let mut fields = Fields::new(false);
        self.parts_into(cx, &word.parts, &mut fields)?;
        Ok(fields.finish().pop().unwrap_or_default())
    }

    /// Expands `word` to one string: no field splitting and no pathname expansion.
    pub(crate) fn expand_string(&mut self, chunk: &Chunk, word: &Word) -> Exec<Bytes> {
        let source: &[u8] = &chunk.source;
        if let [part] = word.parts.as_slice()
            && is_literal(part)
            && source[part.span.start as usize] != b'~'
        {
            return Ok(source[part.span.range()].to_vec());
        }
        Ok(self.string_field(chunk, word, false, Tildes::AtStart)?.text)
    }

    /// Expands `word`, which stands where a command could have an argument, to one string that
    /// keeps which of its characters were quoted: the subject or a pattern of a `case`, or an
    /// operand in `[[ ]]`. Tildes are expanded as in an argument.
    pub(crate) fn expand_unsplit(&mut self, chunk: &Chunk, word: &Word) -> Exec<Field> {
        let source: &[u8] = &chunk.source;
        if let [part] = word.parts.as_slice()
            && is_literal(part)
            && !source[part.span.range()].contains(&b'~')
        {
            return Ok(Field::plain(source[part.span.range()].to_vec()));
        }
        let ifs = self.ifs();
        let cx = Cx {
            chunk,
            ifs: &ifs,
            quoted: false,
            split_literals: false,
            tildes: Tildes::AtStart,
        };
        let mut fields = Fields::new(false);
        self.word_into(cx, &word.parts, &mut fields)?;
        Ok(fields.finish().pop().unwrap_or_default())
    }

    /// Expands the value of an assignment: one string, with a tilde also expanded after a
    /// colon.
    pub(crate) fn expand_assignment(&mut self, chunk: &Chunk, word: &Word) -> Exec<Bytes> {
        Ok(self
            .string_field(chunk, word, false, Tildes::AfterColons)?
            .text)
    }

    /// Expands `word` as inside double quotes.
    pub(crate) fn expand_quoted(&mut self, chunk: &Chunk, word: &Word) -> Exec<Bytes> {
        Ok(self.string_field(chunk, word, true, Tildes::AtStart)?.text)
    }

    /// Expands `word` to one string that keeps which of its characters were quoted.
    pub(crate) fn expand_field(&mut self, chunk: &Chunk, word: &Word) -> Exec<Field> {
        self.string_field(chunk, word, false, Tildes::AtStart)
    }

    /// Expands `word` to a pattern: what was quoted matches only itself.
    pub(crate) fn expand_pattern(&mut self, chunk: &Chunk, word: &Word) -> Exec<Bytes> {
        Ok(self.expand_field(chunk, word)?.pattern())
    }

    /// The text of a here-document.
    pub(crate) fn expand_heredoc(
        &mut self,
        chunk: &Chunk,
        document: &HereDoc,
        tabs_stripped: bool,
    ) -> Exec<Bytes> {
        let source: &[u8] = &chunk.source;
        let mut at_line_start = true;
        if document.quoted {
            let raw = &source[document.body.span.range()];
            if !tabs_stripped {
                return Ok(raw.to_vec());
            }
            let mut text = Bytes::with_capacity(raw.len());
            strip_tabs(raw, &mut at_line_start, &mut text);
            return Ok(text);
        }
        let ifs = self.ifs();
        let cx = Cx {
            chunk,
            ifs: &ifs,
            quoted: true,
            split_literals: false,
            tildes: Tildes::AtStart,
        };
        let mut fields = Fields::new(false);
        let mut stripped = Bytes::new();
        for part in &document.body.parts {
            if is_literal(part) && tabs_stripped {
                stripped.clear();
                strip_tabs(
                    &source[part.span.range()],
                    &mut at_line_start,
                    &mut stripped,
                );
                fields.quoted(&stripped);
            } else {
                self.part_into(cx, part, &mut fields)?;
                at_line_start = false;
            }
        }
        Ok(fields.finish().pop().unwrap_or_default().text)
    }

    /// The text of a prompt, which `ponsh_syntax::parse_prompt` has read.
    pub(crate) fn expand_prompt_text(&mut self, chunk: &Chunk, text: &Word) -> Exec<Bytes> {
        let ifs = self.ifs();
        let cx = Cx {
            chunk,
            ifs: &ifs,
            quoted: true,
            split_literals: false,
            tildes: Tildes::AtStart,
        };
        let mut fields = Fields::new(false);
        for part in &text.parts {
            if matches!(part.kind, WordPartKind::Backquote) {
                // There are no quotes around it, so a `\"` in it is left to the command.
                let raw = &chunk.source[part.span.range()];
                let output = self.backquote(&raw[1..raw.len() - 1], false)?;
                Self::emit(cx, &output, &mut fields);
            } else {
                self.part_into(cx, part, &mut fields)?;
            }
        }
        Ok(fields.finish().pop().unwrap_or_default().text)
    }

    /// Evaluates `text` as an arithmetic expression, for a command that fails if there is
    /// an error in it: that is reported, and the value is `None` and the status 1.
    pub(crate) fn try_arith(&mut self, text: &[u8]) -> Exec<Option<i64>> {
        let result = match self.parse_arith(text) {
            Ok(expr) => expr.eval(self),
            Err(error) => Err(error),
        };
        result.map(Some).or_else(|error| {
            if error.is_fatal() {
                return self.fail_for(&error);
            }
            self.report(format_args!("{}: {error}", lossy(text).trim()));
            if error.is_refused() {
                self.refuse()?;
            }
            self.status = 1;
            Ok(None)
        })
    }

    fn parse_arith(&mut self, text: &[u8]) -> Result<Rc<Expr>, ArithError> {
        if let Some(expr) = self.arith_cache.get(text) {
            return Ok(Rc::clone(expr));
        }
        let expr = Rc::new(Expr::parse(text)?);
        if self.arith_cache.len() >= ARITH_CACHE_LIMIT {
            self.arith_cache.clear();
        }
        self.arith_cache.insert(text.to_vec(), Rc::clone(&expr));
        Ok(expr)
    }

    /// Expands and evaluates the expression of `$(( ))` or a subscript.
    pub(crate) fn expand_arith(&mut self, chunk: &Chunk, word: &Word) -> Exec<i64> {
        self.try_expand_arith(chunk, word)?.ok_or(Flow::Abort)
    }

    /// Expands and evaluates the expression of `(( ))`, as [`Shell::try_arith`] does.
    pub(crate) fn try_expand_arith(&mut self, chunk: &Chunk, word: &Word) -> Exec<Option<i64>> {
        match word.parts.as_slice() {
            [] => Ok(Some(0)),
            [part] if is_literal(part) => {
                let text = &chunk.source[part.span.range()];
                self.try_arith(text)
            }
            _ => {
                let text = self.expand_quoted(chunk, word)?;
                self.try_arith(&text)
            }
        }
    }

    fn glob_into(&mut self, fields: Vec<Field>, args: &mut Vec<Bytes>) -> Exec {
        for field in fields {
            if field.maybe_pattern && !self.options.noglob {
                let pattern = field.pattern();
                let mut matching = self.match_options();
                if ponsh_pattern::has_special(&pattern, matching) {
                    matching.ignore_case = self.shopts.nocaseglob;
                    let mut options = GlobOptions::default();
                    options.matching = matching;
                    options.dotfiles = self.shopts.dotglob;
                    options.recursive = self.shopts.globstar;
                    let found = ponsh_pattern::glob(&pattern, options);
                    if !found.is_empty() {
                        args.extend(found);
                        continue;
                    }
                    if self.shopts.failglob {
                        return self.fail(format_args!("no match: {}", lossy(&field.text)));
                    }
                    if self.shopts.nullglob {
                        continue;
                    }
                }
            }
            args.push(field.text);
        }
        Ok(())
    }

    /// The text of the subscript of `param`, if it has one that is not `@` or `*`.
    fn subscript_text(&mut self, cx: Cx, param: &Param) -> Exec<Option<Bytes>> {
        match &param.subscript {
            Some(Subscript::Index(word)) => Ok(Some(self.expand_string(cx.chunk, word)?)),
            _ => Ok(None),
        }
    }

    /// The value of the parameter `name` with an optional subscript.
    fn base_value(&mut self, cx: Cx, name: &str, subscript: Option<&Subscript>) -> Exec<Val> {
        let number = |value: i64| Val::Scalar(Some(int_bytes(value)));
        Ok(match name.as_bytes().first().copied().unwrap_or(b' ') {
            b'@' => Val::List {
                items: self.positional.clone(),
                star: false,
            },
            b'*' => Val::List {
                items: self.positional.clone(),
                star: true,
            },
            b'#' => number(i64::try_from(self.positional.len()).unwrap_or(i64::MAX)),
            b'?' => number(i64::from(self.status)),
            b'-' => Val::Scalar(Some(self.option_flags())),
            b'$' => number(i64::from(self.pid)),
            b'!' => Val::Scalar(self.last_background.map(|pid| int_bytes(i64::from(pid)))),
            b'0'..=b'9' => match name.parse::<usize>() {
                Ok(0) => Val::Scalar(Some(self.name.clone())),
                Ok(index) => Val::Scalar(self.positional.get(index - 1).cloned()),
                Err(_) => Val::Scalar(None),
            },
            _ => match subscript {
                None => match self.lookup(name) {
                    Some(value) => Val::Scalar(Some(value.into_owned())),
                    None if self.vars.is_reference(name) => return self.referred_value(cx, name),
                    None => Val::Scalar(None),
                },
                Some(Subscript::At) => Val::List {
                    items: self.elements(name),
                    star: false,
                },
                Some(Subscript::Star) => Val::List {
                    items: self.elements(name),
                    star: true,
                },
                Some(Subscript::Index(word)) => {
                    // The key of an associative array can be written in single quotes,
                    // which are then no part of it.
                    let written = word.span.bytes(&cx.chunk.source);
                    let quoted = written
                        .strip_prefix(b"'")
                        .and_then(|rest| rest.strip_suffix(b"'"))
                        .filter(|inner| !inner.contains(&b'\''));
                    let key = match quoted {
                        Some(inner) if self.is_associative(name) => inner.to_vec(),
                        _ => self.expand_string(cx.chunk, word)?,
                    };
                    match self.element(name, &key) {
                        Ok(value) => Val::Scalar(value),
                        Err(error) => return self.fail_for(&error),
                    }
                }
            },
        })
    }

    /// The value of the element that the reference `name` leads to, or of all of them for the
    /// subscript `@` or `*`. It is unset if the reference leads to something else.
    #[cold]
    fn referred_value(&mut self, cx: Cx, name: &str) -> Exec<Val> {
        let value = match self.referred_element(name) {
            Ok(None) => return Ok(Val::Scalar(None)),
            Ok(Some((array, key))) => match key.as_slice() {
                b"@" => return self.base_value(cx, &array, Some(&Subscript::At)),
                b"*" => return self.base_value(cx, &array, Some(&Subscript::Star)),
                key => self.element(&array, key),
            },
            Err(error) => Err(error),
        };
        match value {
            Ok(value) => Ok(Val::Scalar(value)),
            Err(error) => self.fail_for(&error),
        }
    }

    /// What the reference `name` leads to, for `${!name}`: as in bash, its name and not its value.
    #[cold]
    fn referred_name(&mut self, name: &str) -> Exec<Val> {
        Ok(Val::Scalar(Some(match self.follow(name) {
            Referent::Variable(target) => target.into_owned().into_bytes(),
            Referent::Element { array, subscript } => {
                [array.as_bytes(), b"[", &subscript, b"]"].concat()
            }
            Referent::Unbound(_) | Referent::Circle => {
                return self.fail_refused(format_args!("{name}: invalid indirect expansion"));
            }
        })))
    }

    /// The value of the parameter that the text `reference` names, for `${!name}`.
    fn reference_value(&mut self, cx: Cx, reference: &[u8]) -> Exec<Val> {
        let text = lossy(reference).into_owned();
        let (name, subscript) = match text.split_once('[') {
            Some((name, rest)) if rest.ends_with(']') => (name, Some(&rest[..rest.len() - 1])),
            _ => (text.as_str(), None),
        };
        let special = matches!(name, "@" | "*" | "#" | "?" | "-" | "$" | "!");
        let valid = special
            || is_name(name.as_bytes())
            || !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit());
        if !valid {
            return self.fail_refused(format_args!("{text}: invalid variable name"));
        }
        match subscript {
            None => self.base_value(cx, name, None),
            Some("@") => self.base_value(cx, name, Some(&Subscript::At)),
            Some("*") => self.base_value(cx, name, Some(&Subscript::Star)),
            Some(key) => {
                let value = match self.expand_subscript(key.as_bytes()) {
                    Ok(key) => self.element(name, &key),
                    Err(error) => Err(error),
                };
                match value {
                    Ok(value) => Ok(Val::Scalar(value)),
                    Err(error) => self.fail_for(&error),
                }
            }
        }
    }

    /// Reports that `${!name}` leads to no parameter, or that `${#name[@]}` has nothing to count.
    /// Unlike other mistakes in expansions, these are refusals: see [`Shell::refuse`].
    fn fail_refused<T>(&mut self, message: std::fmt::Arguments<'_>) -> Exec<T> {
        self.report(message);
        self.refuse()?;
        Err(Flow::Abort)
    }

    fn param_value(&mut self, cx: Cx, param: &Param, name: &str) -> Exec<Val> {
        if let Some(ParamOp::PrefixNames { at }) = &param.op {
            let mut names = self.vars.names_with_prefix(name);
            names.extend(self.computed_names(name));
            names.sort_unstable();
            return Ok(Val::List {
                items: names
                    .into_iter()
                    .map(|name| name.as_bytes().to_vec())
                    .collect(),
                star: !at,
            });
        }
        if !param.indirect {
            return self.base_value(cx, name, param.subscript.as_ref());
        }
        if let Some(subscript @ (Subscript::At | Subscript::Star)) = &param.subscript {
            return Ok(Val::List {
                items: self.keys(name),
                star: matches!(subscript, Subscript::Star),
            });
        }
        if param.subscript.is_none() {
            if self.vars.is_covered(name) {
                return self.fail_refused(format_args!("{name}: invalid indirect expansion"));
            }
            if self.vars.is_reference(name) {
                return self.referred_name(name);
            }
        }
        match self.base_value(cx, name, param.subscript.as_ref())? {
            Val::Scalar(Some(target)) => self.reference_value(cx, &target),
            // One that is declared may lack a value; the positional parameters may too.
            Val::Scalar(None) if is_name(name.as_bytes()) && self.vars.get(name).is_none() => {
                let subject = match &param.subscript {
                    Some(Subscript::Index(word)) => {
                        format!("{name}[{}]", lossy(word.span.bytes(&cx.chunk.source)))
                    }
                    _ => name.to_owned(),
                };
                self.fail_refused(format_args!("{subject}: invalid indirect expansion"))
            }
            _ => Ok(Val::Scalar(None)),
        }
    }

    /// Expands the variable `name`, as in `$name`.
    fn variable_into(&mut self, cx: Cx, name: &str, out: &mut Fields) -> Exec {
        if let Some(value) = self.lookup(name) {
            Self::emit(cx, &value, out);
            return Ok(());
        }
        if self.vars.is_reference(name) {
            let value = self.referred_value(cx, name)?;
            if !matches!(value, Val::Scalar(None)) {
                Self::emit_value(cx, value, out);
                return Ok(());
            }
        }
        if self.options.nounset {
            return self.fail_for(&ArithError::unset(name));
        }
        Ok(())
    }

    fn param_into(&mut self, cx: Cx, param: &Param, out: &mut Fields) -> Exec {
        let name = cx.chunk.word(param.name);
        let plain = param.op.is_none() && !param.indirect && param.subscript.is_none();
        if plain
            && name
                .as_bytes()
                .first()
                .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        {
            return self.variable_into(cx, name, out);
        }
        let array = self.array_of_counted(param, name);
        let counts_nothing = array.as_deref().is_some_and(|array| {
            if self.options.nounset {
                // As in bash, a string has no elements then.
                !self.holds_elements(array)
            } else {
                !self.has_value(name)
            }
        });
        let value = if counts_nothing {
            // As in bash, the subscript is not looked at, which may run commands.
            Val::Scalar(None)
        } else {
            self.param_value(cx, param, name)?
        };
        // The length of an element is zero if an array is without it.
        let may_lack = array.is_some() && !counts_nothing;
        if self.options.nounset && !may_lack && self.lacks_value(cx, param, name, &value) {
            let error = ArithError::unset(&shown_parameter(cx, param, name));
            // As in bash, this one costs the line and not the shell.
            if counts_elements(param) {
                return self.fail_refused(format_args!("{error}"));
            }
            return self.fail_for(&error);
        }
        let value = match &param.op {
            None | Some(ParamOp::PrefixNames { .. }) => value,
            // Nothing is there to work on, so what the operator is given is not expanded.
            Some(op) if leaves_no_elements(op, name, &value) => value,
            Some(op) => {
                let keeps_word = cx.quoted && keeps_word(cx, op, &value);
                let Some(value) = self.apply_op(cx, param, name, value, op, out)? else {
                    return Ok(());
                };
                if keeps_word && matches!(&value, Val::Scalar(Some(text)) if text.is_empty()) {
                    out.quoted(b"");
                }
                value
            }
        };
        // The elements that `*` joins are something, also if all of them are empty.
        if cx.quoted
            && matches!(param.op, None | Some(ParamOp::PrefixNames { .. }))
            && matches!(&value, Val::List { items, star: true } if !items.is_empty())
        {
            out.quoted(b"");
        }
        Self::emit_value(cx, value, out);
        Ok(())
    }

    /// The array of the element whose characters `param` counts, be it the one of a reference.
    fn array_of_counted<'n>(&self, param: &Param, name: &'n str) -> Option<Cow<'n, str>> {
        if param.indirect || !matches!(param.op, Some(ParamOp::Length)) {
            return None;
        }
        match &param.subscript {
            Some(Subscript::Index(_)) => Some(Cow::Borrowed(name)),
            Some(_) => None,
            None => match self.follow(name) {
                Referent::Element { array, .. } => Some(Cow::Owned(array)),
                _ => None,
            },
        }
    }

    /// Whether `name` is an array that was given a value, which may be an empty one.
    fn holds_elements(&self, name: &str) -> bool {
        let dynamic = || self.dynamic_array(name);
        self.array(name).is_some_and(|var| !var.bare)
            || dynamic().is_some_and(|items| !items.is_empty())
    }

    /// Whether `set -u` makes an error of expanding `param`, which stands for `value`.
    fn lacks_value(&self, cx: Cx, param: &Param, name: &str, value: &Val) -> bool {
        match (&param.op, &param.subscript) {
            (Some(ParamOp::Test { .. } | ParamOp::PrefixNames { .. }), _) => false,
            // The attributes are those of the array, also of one without an element 0.
            (Some(ParamOp::Transform(operator)), None)
                if !param.indirect && matches!(cx.chunk.word(*operator), "a" | "A") =>
            {
                matches!(value, Val::Scalar(None)) && self.elements(name).is_empty()
            }
            _ if counts_elements(param) => !self.has_value(name),
            // Bash counts no characters if nothing has run in the background.
            (Some(ParamOp::Length), None) if name == "!" => false,
            _ => matches!(value, Val::Scalar(None)),
        }
    }

    /// How a parameter that has to be set and is not ends what runs: with the shell, or with
    /// the line in a shell that somebody types to and in a startup file.
    pub(crate) fn end_for_unset(&mut self) -> Flow {
        self.status = self.unbound_status();
        // Nor does a file that is read at the start keep the shell from what it was started for.
        let recovers = self.is_interactive() || self.startup_file.is_some();
        if recovers && !self.subshell && !self.options.errexit {
            Flow::Abort
        } else {
            Flow::Exit
        }
    }

    fn emit_value(cx: Cx, value: Val, out: &mut Fields) {
        match value {
            Val::Scalar(None) => {}
            Val::Scalar(Some(text)) => Self::emit(cx, &text, out),
            Val::List { items, star } => {
                let joined = |separator: Option<u8>| {
                    let mut text = Bytes::new();
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            text.extend(separator);
                        }
                        text.extend_from_slice(item);
                    }
                    text
                };
                let separator = if star { cx.ifs.first() } else { Some(b' ') };
                if !out.splits() || cx.quoted && star {
                    Self::emit(cx, &joined(separator), out);
                } else if cx.quoted {
                    if items.is_empty() {
                        out.at_empty = true;
                    }
                    for (index, item) in items.iter().enumerate() {
                        if index > 0 {
                            out.end_field();
                        }
                        out.quoted(item);
                    }
                } else {
                    // The items are split as one text with a separator between them. What
                    // comes before it in the word goes with the first field, and what
                    // follows with the last.
                    if cx.ifs.is_empty() {
                        for (index, item) in items.iter().enumerate() {
                            if index > 0 {
                                out.end_field();
                            }
                            out.expansion(item, cx.ifs);
                        }
                    } else {
                        out.expansion(&joined(cx.ifs.first()), cx.ifs);
                    }
                }
            }
        }
    }

    /// Applies `op` to `value`. Returns the new value, or `None` if the result has already
    /// been written to `out`.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each operator of parameter expansion"
    )]
    fn apply_op(
        &mut self,
        cx: Cx,
        param: &Param,
        name: &str,
        value: Val,
        op: &ParamOp,
        out: &mut Fields,
    ) -> Exec<Option<Val>> {
        let count =
            |length: usize| Val::Scalar(Some(int_bytes(i64::try_from(length).unwrap_or(i64::MAX))));
        let charset = self.vars.charset();
        Ok(Some(match op {
            ParamOp::Length => match value {
                Val::Scalar(text) => {
                    count(char_count(text.as_deref().unwrap_or_default(), charset))
                }
                Val::List { items, .. } => count(items.len()),
            },
            ParamOp::Test { kind, colon, word } => {
                let missing = match &value {
                    Val::Scalar(None) => true,
                    Val::Scalar(Some(text)) => *colon && text.is_empty(),
                    Val::List { items, .. } => {
                        // Several empty elements still join to something that is not null.
                        items.is_empty()
                            || *colon && matches!(items.as_slice(), [only] if only.is_empty())
                    }
                };
                match (kind, missing) {
                    (TestKind::Default, true) | (TestKind::Alternative, false) => {
                        let tildes = match cx.tildes {
                            Tildes::AfterColons
                                if has_tilde(&cx.chunk.source, &word.parts) && self.is_posix() =>
                            {
                                Tildes::AtValueStart
                            }
                            Tildes::AfterColons | Tildes::AtValueStart => cx.tildes,
                            _ => Tildes::AtStart,
                        };
                        let inner = Cx {
                            split_literals: !cx.quoted,
                            tildes,
                            ..cx
                        };
                        let at_empty = std::mem::take(&mut out.at_empty);
                        self.parts_into(inner, &word.parts, out)?;
                        // In quotes, a list without elements still makes a word of what it
                        // stands for here.
                        if cx.quoted && out.at_empty {
                            out.quoted(b"");
                        }
                        out.at_empty = at_empty;
                        return Ok(None);
                    }
                    (TestKind::Alternative, true) => {
                        // A list without elements is one here too.
                        out.at_empty |= cx.quoted
                            && matches!(&value, Val::List { items, star: false } if items.is_empty());
                        return Ok(None);
                    }
                    (TestKind::Assign, true) => {
                        let text = self
                            .string_field(cx.chunk, word, cx.quoted, Tildes::AtStart)?
                            .text;
                        let subscript = self.subscript_text(cx, param)?;
                        self.assign(name, subscript.as_deref(), text.clone(), false)?;
                        Val::Scalar(Some(text))
                    }
                    (TestKind::Error, true) => {
                        let message = self
                            .string_field(cx.chunk, word, cx.quoted, Tildes::AtStart)?
                            .text;
                        if message.is_empty() {
                            self.report(format_args!("{name}: parameter null or not set"));
                        } else {
                            self.report(format_args!("{name}: {}", lossy(&message)));
                        }
                        return Err(self.end_for_unset());
                    }
                    (TestKind::Default | TestKind::Assign | TestKind::Error, false) => value,
                }
            }
            ParamOp::Trim {
                side,
                longest,
                pattern,
            } => {
                let pattern = self.expand_pattern(cx.chunk, pattern)?;
                let pattern = Pattern::new(&pattern, self.match_options());
                value.map(|text| match (side, longest) {
                    (TrimSide::Prefix, false) => {
                        text[pattern.shortest_prefix(text).unwrap_or(0)..].to_vec()
                    }
                    (TrimSide::Prefix, true) => {
                        text[pattern.longest_prefix(text).unwrap_or(0)..].to_vec()
                    }
                    (TrimSide::Suffix, false) => {
                        text[..pattern.shortest_suffix(text).unwrap_or(text.len())].to_vec()
                    }
                    (TrimSide::Suffix, true) => {
                        text[..pattern.longest_suffix(text).unwrap_or(text.len())].to_vec()
                    }
                })
            }
            ParamOp::Replace {
                scope,
                pattern,
                replacement,
            } => {
                let anchored = matches!(scope, ReplaceScope::Prefix | ReplaceScope::Suffix);
                let tildes = if anchored {
                    Tildes::Nowhere
                } else {
                    Tildes::AtStart
                };
                let pattern = self.string_field(cx.chunk, pattern, false, tildes)?;
                let pattern = pattern.pattern();
                let replacement = match replacement {
                    Some(word) => {
                        let field = self.string_field(cx.chunk, word, false, Tildes::AtStart)?;
                        replacement_pieces(&field)
                    }
                    None => vec![Bytes::new()],
                };
                // An empty pattern matches where the text starts or ends, and nowhere else.
                if pattern.is_empty() && !anchored || matches!(value, Val::Scalar(None)) {
                    value
                } else {
                    // An empty match replaces nothing, except that a pattern which starts
                    // with a star replaces an empty value.
                    let starred = pattern.starts_with(b"*");
                    let pattern = Pattern::new(&pattern, self.match_options());
                    value.map(|text| {
                        let scope = if text.is_empty() && starred {
                            ReplaceScope::Prefix
                        } else {
                            *scope
                        };
                        replace(text, &pattern, &replacement, scope, charset)
                    })
                }
            }
            ParamOp::Substring { offset, length } => {
                let offset = self.expand_arith(cx.chunk, offset)?;
                let length = match length {
                    Some(length) => Some(self.expand_arith(cx.chunk, length)?),
                    None => None,
                };
                match value {
                    Val::Scalar(text) => {
                        let text = text.unwrap_or_default();
                        let characters: Vec<&[u8]> = chars(&text, charset).collect();
                        let count = i64::try_from(characters.len()).unwrap_or(i64::MAX);
                        let start = if offset < 0 { count + offset } else { offset };
                        let end = match length {
                            None => count,
                            Some(length) if length >= 0 => start.saturating_add(length).min(count),
                            Some(length) => count + length,
                        };
                        if start < 0 || start > count {
                            Val::Scalar(None)
                        } else if end < start {
                            return self.fail(format_args!("{name}: substring expression < 0"));
                        } else {
                            let (start, end) = (
                                usize::try_from(start).unwrap_or(0),
                                usize::try_from(end).unwrap_or(0),
                            );
                            Val::Scalar(Some(characters[start..end].concat()))
                        }
                    }
                    Val::List { mut items, star } => {
                        if matches!(name, "@" | "*") {
                            // The positional parameters are numbered from one; zero is $0.
                            items.insert(0, self.name.clone());
                        }
                        if length.is_some_and(|length| length < 0) {
                            return self.fail(format_args!("{name}: substring expression < 0"));
                        }
                        let items = match self.indexed_keys(name) {
                            // The offset into an indexed array is an index, not a position.
                            Some(keys) => {
                                let top = keys.last().map_or(0, |last| last.saturating_add(1));
                                let from = if offset < 0 { top + offset } else { offset };
                                let skipped = keys.iter().take_while(|&&key| key < from).count();
                                let wanted = length.map_or(usize::MAX, |length| {
                                    usize::try_from(length).unwrap_or(0)
                                });
                                if from < 0 {
                                    Vec::new()
                                } else {
                                    items.into_iter().skip(skipped).take(wanted).collect()
                                }
                            }
                            None => slice_list(items, offset, length),
                        };
                        Val::List { items, star }
                    }
                }
            }
            ParamOp::Case {
                change,
                all,
                pattern,
            } => {
                let pattern = match pattern {
                    Some(word) => {
                        let text = self.expand_pattern(cx.chunk, word)?;
                        (!text.is_empty()).then(|| Pattern::new(&text, self.match_options()))
                    }
                    None => None,
                };
                let scope = if *all {
                    CaseScope::All
                } else {
                    CaseScope::First
                };
                value.map(|text| change_case(text, *change, scope, pattern.as_ref(), charset))
            }
            ParamOp::Transform(operator) => {
                let operator = cx.chunk.word(*operator);
                let change = |value: Val, change: CaseChange, scope: CaseScope| {
                    value.map(|text| change_case(text, change, scope, None, charset))
                };
                let quote = |text: &[u8]| escape::quote_value(text, charset);
                match operator {
                    "Q" => match value {
                        Val::Scalar(None) => Val::Scalar(None),
                        value => value.map(quote),
                    },
                    "U" => change(value, CaseChange::Upper, CaseScope::All),
                    "u" => change(value, CaseChange::Upper, CaseScope::First),
                    "L" => change(value, CaseChange::Lower, CaseScope::All),
                    "E" => value.map(|text| escape::unescape(text, Dialect::AnsiC, charset).0),
                    "P" => value.map(|text| self.expand_prompt(text, Marks::Dropped)),
                    // An element has no attributes of its own.
                    "a" | "A"
                        if !param.indirect
                            && matches!(self.follow(name), Referent::Element { .. }) =>
                    {
                        Val::Scalar(None)
                    }
                    "a" => Val::Scalar(Some(self.attribute_flags(name))),
                    "A" => match value {
                        Val::Scalar(Some(text)) => {
                            let flags = self.attribute_flags(name);
                            let mut statement = if flags.is_empty() {
                                format!("{name}=").into_bytes()
                            } else {
                                format!("declare -{} {name}=", lossy(&flags)).into_bytes()
                            };
                            statement.extend_from_slice(&quote(&text));
                            Val::Scalar(Some(statement))
                        }
                        Val::List { .. } if self.array(name).is_some() => {
                            let var = self.array(name);
                            let declared =
                                var.map(|var| crate::builtins::declaration(name, var, charset));
                            let declared = declared.unwrap_or_default();
                            Val::Scalar(Some(declared.trim_ascii_end().to_vec()))
                        }
                        value => value,
                    },
                    "K" | "k" => match (value, self.array(name)) {
                        (Val::List { star, .. }, Some(var)) => {
                            let quoted = operator == "K";
                            let mut items = Vec::new();
                            let pairs: Vec<(Bytes, Bytes)> = match &var.value {
                                Some(Value::Indexed(elements)) => elements
                                    .iter()
                                    .map(|(key, element)| (int_bytes(*key), element.clone()))
                                    .collect(),
                                Some(Value::Assoc(elements)) => elements
                                    .iter()
                                    .map(|(key, element)| (key.clone(), element.clone()))
                                    .collect(),
                                _ => Vec::new(),
                            };
                            for (key, element) in pairs {
                                items.push(if quoted {
                                    crate::builtins::quoted_key(&key, charset)
                                } else {
                                    key
                                });
                                items.push(if quoted {
                                    crate::builtins::double_quoted(&element, charset)
                                } else {
                                    element
                                });
                            }
                            if quoted {
                                Val::Scalar(Some(items.join(&b' ')))
                            } else {
                                Val::List { items, star }
                            }
                        }
                        (Val::Scalar(None), _) => Val::Scalar(None),
                        (value, _) => value.map(quote),
                    },
                    _ => value,
                }
            }
            ParamOp::PrefixNames { .. } => value,
        }))
    }

    /// The variable `name` if it is an array.
    fn array(&self, name: &str) -> Option<&Var> {
        let var = self.vars.get(name)?;
        if var.nameref {
            return self.array(&self.referred(name)?);
        }
        matches!(var.value, Some(Value::Indexed(_) | Value::Assoc(_))).then_some(var)
    }

    /// Whether `name` is an associative array, or a reference to one.
    pub(crate) fn is_associative(&self, name: &str) -> bool {
        self.array(name)
            .is_some_and(|var| matches!(var.value, Some(Value::Assoc(_))))
    }

    /// The letters of the attributes of `name`, as `declare -p` shows them.
    pub(crate) fn attribute_flags(&self, name: &str) -> Bytes {
        if self.vars.is_reference(name) {
            let target = self.referred(name);
            return target.map_or_else(Bytes::new, |target| self.attribute_flags(&target));
        }
        if let Some(var) = self.always_computed(name) {
            return var.letters();
        }
        let Some(var) = self.vars.get(name) else {
            let array = self.computed(name).is_some_and(Computed::is_array);
            return if array { b"a".to_vec() } else { Bytes::new() };
        };
        var.letters()
    }
}
