//! Checks that aliases are replaced while the source is read.

use ponsh_syntax::ast::{
    Arg, ArrayElement, AssignValue, Assignment, Command, CommandKind, CondExpr, List, Param,
    ParamOp, RedirectFd, RedirectTarget, Subscript, Word, WordPart, WordPartKind,
};
use ponsh_syntax::{
    AliasTable, Aliases, Expanded, Lines, ParseError, ParseErrorKind, ParseOptions, ReservedWords,
    Span, dump, parse_expanding, parse_with, print,
};
use proptest::prelude::*;
use proptest::sample::select;

mod common;
use common::{fragment_soup, many_lines, script};

type Table = AliasTable;

fn table(aliases: &[(&str, &str)]) -> Table {
    let bytes = |text: &str| text.as_bytes().to_vec();
    aliases
        .iter()
        .map(|(name, value)| (bytes(name), bytes(value)))
        .collect()
}

fn expand(source: &str, aliases: &[(&str, &str)]) -> Result<Expanded, ParseError> {
    let table = table(aliases);
    let aliases = Aliases::new(&table, ReservedWords::Replaceable);
    parse_expanding(source, ParseOptions::default(), aliases)
}

/// The text of the line of `source` at `start`, and the offset behind it.
fn line(source: &str, start: usize, table: &Table) -> Result<(String, usize), ParseError> {
    let aliases = Aliases::new(table, ReservedWords::Replaceable);
    let mut lines = Lines::new(source, start);
    let expanded = lines.read(ParseOptions::default(), aliases)?;
    let text = String::from_utf8(expanded.text.to_vec()).expect("the parts are text");
    Ok((text, lines.offset()))
}

/// The text that `source` is read as.
fn text(source: &str, aliases: &[(&str, &str)]) -> String {
    match expand(source, aliases) {
        Ok(expanded) => String::from_utf8(expanded.text.to_vec()).expect("the parts are text"),
        Err(error) => panic!("{source:?} does not parse: {error}"),
    }
}

#[test]
fn a_name_is_replaced_where_a_command_starts() {
    let aliases = [("e", "echo x")];
    for (source, expected) in [
        ("e e; e", "echo x e; echo x"),
        ("e|e&&e||e&e", "echo x|echo x&&echo x||echo x&echo x"),
        (
            "if e; then e; else e; fi",
            "if echo x; then echo x; else echo x; fi",
        ),
        ("case e in e) e;; esac", "case e in e) echo x;; esac"),
        ("for e in e; do e; done", "for e in e; do echo x; done"),
        ("(e); { e; }; ! e", "(echo x); { echo x; }; ! echo x"),
        ("time -p e", "time -p echo x"),
        ("f() { e; }", "f() { echo x; }"),
        ("echo $(e) \"$(e)\" `e`", "echo $(e) \"$(e)\" `e`"),
        ("cat <<E\n$(e) e\nE\n", "cat <<E\n$(e) e\nE\n"),
        ("a=1 >f e", "a=1 >f e"),
        (">f a=1 e", ">f a=1 echo x"),
        ("a=(e) e", "a=(e) echo x"),
        ("declare a=(1) e", "declare a=(1) e"),
        ("echo if e; echo { e", "echo if e; echo { e"),
        ("\\e; 'e'; e\"\"; $e; e$x", "\\e; 'e'; e\"\"; $e; e$x"),
        ("[[ e == e && e ]]", "[[ e == e && e ]]"),
        ("e\\\n x; \\\ne", "echo x x; \\\necho x"),
    ] {
        assert_eq!(text(source, &aliases), expected, "{source:?}");
    }
}

#[test]
fn a_value_can_be_any_part_of_the_text() {
    let aliases = [
        ("begin", "{"),
        ("each", "while read x; do"),
        ("say", "echo \"a b"),
        ("into", "cat >"),
        ("rest", "echo a #"),
        ("doc", "cat <<E\nin\nE\n"),
        ("none", ""),
    ];
    for (source, printed) in [
        ("begin echo a; }", "{\n  echo a\n}\n"),
        ("each echo; done", "while read x; do\n  echo\ndone\n"),
        ("say c  d\"", "echo \"a b c  d\"\n"),
        ("into f", "cat > f\n"),
        ("into>f", "cat >> f\n"),
        ("rest b; c\nd", "echo a\nd\n"),
        ("doc\necho b", "cat <<E\nin\nE\necho b\n"),
        ("none echo b", "echo b\n"),
    ] {
        let expanded = expand(source, &aliases).expect(source);
        assert_eq!(
            String::from_utf8_lossy(&print_bytes(&expanded)),
            printed,
            "{source:?}"
        );
    }
}

fn print_bytes(expanded: &Expanded) -> Vec<u8> {
    let text = std::str::from_utf8(&expanded.text).expect("the parts are text");
    print(&expanded.script, text).into_bytes()
}

#[test]
fn a_word_ends_where_a_value_does() {
    let aliases = [("two", "echo 2"), ("dollar", "echo $"), ("array", "a=")];
    assert_eq!(text("two>f", &aliases), "echo 2 >f");
    for source in ["dollar(echo a)", "array(1 2)"] {
        let error = expand(source, &aliases).expect_err(source);
        assert!(
            matches!(error.kind(), ParseErrorKind::Unexpected(_)),
            "{source}"
        );
    }
}

#[test]
fn a_brace_that_closes_a_group_is_no_alias() {
    let aliases = [("}", "echo x"), ("b", "{"), ("e", "echo x")];
    for (source, expected) in [
        ("{ e; }", "{ echo x; }"),
        ("f() { e; }; }", "f() { echo x; }; echo x"),
        ("{ { e; }; } | }", "{ { echo x; }; } | echo x"),
        ("b e; }", "{ echo x; }"),
        ("}; { echo $(e); }", "echo x; { echo $(e); }"),
        ("for ((;;)) { e; }; }", "for ((;;)) { echo x; }; echo x"),
    ] {
        assert_eq!(text(source, &aliases), expected, "{source:?}");
    }
    assert!(expand("{ ( }; ); }", &aliases).is_err());
}

#[test]
fn the_word_behind_a_compound_command_is_looked_at() {
    let aliases = [("a", "&& e"), ("p", "| cat"), ("f", ">f"), ("g", ">g ")];
    for (source, expected) in [
        ("{ x; } a", "{ x; } && e"),
        ("{ { x; } p; } a", "{ { x; } | cat; } && e"),
        ("(x) a; ((1)) a", "(x) && e; ((1)) && e"),
        ("if x; then x; fi a", "if x; then x; fi && e"),
        ("while x; do x; done p", "while x; do x; done | cat"),
        ("for i in 1; do x; done p", "for i in 1; do x; done | cat"),
        ("for ((;;)); do x; done p", "for ((;;)); do x; done | cat"),
        ("for ((;;)) { x; } p", "for ((;;)) { x; } | cat"),
        ("case x in esac p", "case x in esac | cat"),
        ("case x in x) x; esac p", "case x in x) x; esac | cat"),
        ("[[ x ]] a", "[[ x ]] && e"),
        ("x() { x; } a", "x() { x; } && e"),
        ("function x { x; } a", "function x { x; } && e"),
        ("{ x; } g a", "{ x; } >g  && e"),
    ] {
        assert_eq!(text(source, &aliases), expected, "{source:?}");
    }
    for source in [
        "{ x; } >f a",
        "(x) >f a",
        "((1)) 2>&1 a",
        "{ x; } f a",
        "x() { x; } >f a",
        "{ x; } x",
        "{ x; } \\a",
        "x a a; )",
    ] {
        let error = expand(source, &aliases).expect_err(source);
        assert!(!error.is_incomplete(), "{source:?}: {error}");
    }
}

#[test]
fn a_name_is_not_replaced_within_its_own_value() {
    let aliases = [
        ("ls", "ls -l"),
        ("a", "b 1"),
        ("b", "a 2"),
        ("e", "echo; e"),
        ("sudo", "sudo "),
    ];
    assert_eq!(text("ls; ls", &aliases), "ls -l; ls -l");
    assert_eq!(text("a; b", &aliases), "a 2 1; b 1 2");
    assert_eq!(text("e", &aliases), "echo; e");
    // The second one is behind the value.
    assert_eq!(text("sudo sudo ls", &aliases), "sudo  sudo  ls -l");
}

#[test]
fn the_word_behind_a_blank_is_looked_at() {
    let aliases = [("e", "echo "), ("x", "X"), ("y", "Y "), ("none", "")];
    for (source, expected) in [
        ("e x x", "echo  X x"),
        ("e y x x", "echo  Y  X x"),
        ("e 'q' x x", "echo  'q' X x"),
        ("e q x", "echo  q x"),
        ("e $q x", "echo  $q x"),
        ("e >x x", "echo  >x x"),
        ("e none x", "echo   X"),
        ("e; echo x", "echo ; echo x"),
    ] {
        assert_eq!(text(source, &aliases), expected, "{source:?}");
    }
}

#[test]
fn reserved_words_are_kept_where_that_is_asked_for() {
    let table = table(&[("if", "echo"), ("e", "echo "), ("x", "echo X")]);
    let read = |source: &str, reserved| {
        let aliases = Aliases::new(&table, reserved);
        let expanded = parse_expanding(source, ParseOptions::default(), aliases);
        expanded.map(|expanded| String::from_utf8_lossy(&expanded.text).into_owned())
    };
    assert_eq!(
        read("if x", ReservedWords::Replaceable),
        Ok("echo x".to_owned())
    );
    assert!(read("if x", ReservedWords::Kept).is_err());
    assert_eq!(
        read("e if", ReservedWords::Kept),
        Ok("echo  echo".to_owned())
    );
}

#[test]
fn a_line_ends_at_a_line_break_in_a_value_too() {
    let mut table = table(&[
        ("two", "echo a\nk b"),
        ("open", "if x; then\nk\nfi\nk"),
        ("out", "two\nout"),
        ("end", "echo\n"),
        ("k", "echo"),
        ("doc", "cat <<E; k c\nin"),
    ]);
    let read = |source: &str, table: &Table| {
        let mut lines = Lines::new(source, 0);
        let mut found = Vec::new();
        while !lines.is_at_end() {
            let aliases = Aliases::new(table, ReservedWords::Replaceable);
            let expanded = lines.read(ParseOptions::default(), aliases)?;
            let last = expanded.text.iter().rposition(u8::is_ascii_graphic);
            let place = last.map_or(0, |last| expanded.replacements.written(last));
            let text = String::from_utf8(expanded.text.to_vec()).expect("the parts are text");
            found.push((text, place));
        }
        Ok::<_, ParseError>(found)
    };
    let of = |lines: &[(&str, usize)]| {
        let lines = lines
            .iter()
            .map(|(text, place)| ((*text).to_owned(), *place));
        Ok(lines.collect::<Vec<_>>())
    };
    assert_eq!(
        read("x\ntwo c; x\nx", &table),
        of(&[("x\n", 0), ("echo a\n", 2), ("echo b c; x\n", 9), ("x", 11)])
    );
    assert_eq!(
        read("open 1\n", &table),
        of(&[("if x; then\necho\nfi\n", 0), ("echo 1\n", 5)])
    );
    // The names that led to the rest are no aliases in it.
    assert_eq!(
        read("out; two", &table),
        of(&[
            ("echo a\n", 0),
            ("echo b\n", 0),
            ("out; echo a\n", 5),
            ("echo b", 5)
        ])
    );
    // The here-document goes on behind the value, up to its end.
    assert_eq!(
        read("doc\nmore\nE\nk 3\n", &table),
        of(&[("cat <<E; echo c\nin\nmore\nE\n", 9), ("echo 3\n", 13)])
    );
    // What is behind the value is a line of its own.
    assert!(read("end && x", &table).is_err());
    assert!(read("end | x", &table).is_err());

    // The next line has the aliases of its time.
    let mut lines = Lines::new("two", 0);
    let mut next = |table: &Table| {
        let aliases = Aliases::new(table, ReservedWords::Replaceable);
        let line = lines.read(ParseOptions::default(), aliases);
        let line = line.map(|expanded| expanded.text.to_vec());
        (
            line,
            lines.offset(),
            lines.is_within_value(),
            lines.is_at_end(),
        )
    };
    assert_eq!(next(&table), (Ok(b"echo a\n".to_vec()), 3, true, false));
    table.insert(b"k".to_vec(), b"new".to_vec());
    assert_eq!(next(&table), (Ok(b"new b".to_vec()), 3, false, true));
}

#[test]
fn long_lines_and_long_scripts_are_read_like_short_ones() {
    let table = table(&[("say", "echo \"a"), ("e", "echo x"), ("bad", ")")]);
    let read = |source: &str| line(source, 1, &table);
    for length in [10, 1000, 10_000, 100_000] {
        let filling = "word\n".repeat(length);
        let line = format!("\nsay {filling}\"; e y\n");
        for behind in [String::new(), "e z\n".to_owned(), filling.clone()] {
            let expected = format!("echo \"a {filling}\"; echo x y\n");
            let found = read(&format!("{line}{behind}"));
            assert_eq!(found, Ok((expected, line.len())), "{length} lines");
        }
        let line = format!("\nsay {filling}\"; ");
        let error = read(&format!("{line}bad\n{filling}")).expect_err("a parenthesis too many");
        assert_eq!(error.span().range(), line.len()..line.len() + 3);
    }
}

#[test]
fn places_are_those_that_were_written() {
    let aliases = [("two", "echo a\necho b"), ("bad", "echo; )")];
    let source = "x; two c; two; y";
    let expanded = expand(source, &aliases).expect("a script");
    let find = |word: &str| {
        let text = String::from_utf8_lossy(&expanded.text);
        let at = text
            .rfind(word)
            .unwrap_or_else(|| panic!("no {word} in {text:?}"));
        expanded.replacements.written(at)
    };
    assert_eq!(find("x;"), 0);
    assert_eq!(find("b c"), 3);
    assert_eq!(find("c;"), 7);
    assert_eq!(find("echo b;"), 10);
    assert_eq!(find("y"), 15);
    assert_eq!(
        expanded.replacements.written(expanded.text.len()),
        source.len()
    );

    // A blank that keeps two words apart is a part of all the values around it.
    let nested = [("outer", "inner() { :; }"), ("inner", "f$")];
    let expanded = expand("outer; y", &nested).expect("a function");
    assert_eq!(*expanded.text, *b"f$ () { :; }; y");
    let written = |offset| expanded.replacements.written(offset);
    assert_eq!((written(12), written(14), written(15)), (5, 7, 8));

    let error = expand("echo 1; bad x", &aliases).expect_err("a parenthesis too many");
    assert_eq!(error.span(), Span { start: 8, end: 11 });
}

#[test]
fn an_open_value_asks_for_more() {
    let aliases = [("begin", "{"), ("say", "echo \"a")];
    for source in ["begin echo", "say", "say b\necho c"] {
        let error = expand(source, &aliases).expect_err(source);
        assert!(error.is_incomplete(), "{source:?}: {error}");
    }
}

#[test]
fn aliases_that_multiply_are_refused() {
    let names: Vec<String> = (0..40).map(|index| format!("a{index}")).collect();
    let values: Vec<String> = (1..=40)
        .map(|index| format!("a{index} a{index} "))
        .collect();
    let pairs = names.iter().map(String::as_str);
    let pairs: Vec<(&str, &str)> = pairs.zip(values.iter().map(String::as_str)).collect();
    let error = expand("a0", &pairs).expect_err("2^40 words");
    assert_eq!(error.kind(), ParseErrorKind::AliasesTooLong);
    let error = expand("x; a14 y", &pairs).expect_err("2^26 words");
    assert_eq!(error.kind(), ParseErrorKind::AliasesTooLong);
}

#[test]
fn many_aliases_in_a_long_command_are_not_too_many() {
    let line = "  e | grep 'a pattern that is not short' | sort | uniq -c | sort -n; e\n";
    let source = format!("f() {{\n{}}}\n", line.repeat(20_000));
    let aliases = [("e", "echo x"), ("grep", "grep --color=auto")];
    let expected = line.replace("e |", "echo x |").replace("; e", "; echo x");
    let expected = expected
        .replace("grep '", "grep --color=auto '")
        .repeat(20_000);
    let same = text(&source, &aliases) == format!("f() {{\n{expected}}}\n");
    assert!(same, "the text is not what the aliases stand for");
}

/// Checks that the spans of a tree lie within each other.
struct Nesting;

impl Nesting {
    fn inside(child: Span, around: Span) {
        assert!(child.start <= child.end, "{child:?} is reversed");
        assert!(
            around.start <= child.start && child.end <= around.end,
            "{child:?} is not within {around:?}"
        );
    }

    fn list(list: &List, around: Span) {
        for item in list {
            let rest = item.list.rest.iter().map(|(_, pipeline)| pipeline);
            for pipeline in std::iter::once(&item.list.first).chain(rest) {
                Self::command(&pipeline.first, around);
                for (_, command) in &pipeline.rest {
                    Self::command(command, around);
                }
            }
        }
    }

    fn command(command: &Command, around: Span) {
        let span = command.span;
        Self::inside(span, around);
        match &command.kind {
            CommandKind::Simple(simple) => {
                for assignment in &simple.assignments {
                    Self::assignment(assignment, span);
                }
                for arg in &simple.args {
                    match arg {
                        Arg::Word(word) => Self::word(word, span),
                        Arg::Assignment(assignment) => Self::assignment(assignment, span),
                    }
                }
            }
            CommandKind::BraceGroup(list) | CommandKind::Subshell(list) => Self::list(list, span),
            CommandKind::If(command) => {
                for branch in &command.branches {
                    Self::list(&branch.condition, span);
                    Self::list(&branch.body, span);
                }
                if let Some(body) = &command.else_body {
                    Self::list(body, span);
                }
            }
            CommandKind::While(command) | CommandKind::Until(command) => {
                Self::list(&command.condition, span);
                Self::list(&command.body, span);
            }
            CommandKind::For(command) | CommandKind::Select(command) => {
                Self::inside(command.variable, span);
                for word in command.words.iter().flatten() {
                    Self::word(word, span);
                }
                Self::list(&command.body, span);
            }
            CommandKind::ArithFor(command) => {
                for word in [&command.init, &command.condition, &command.update] {
                    Self::word(word, span);
                }
                Self::list(&command.body, span);
            }
            CommandKind::Case(command) => {
                Self::word(&command.subject, span);
                for arm in &command.arms {
                    for pattern in &arm.patterns {
                        Self::word(pattern, span);
                    }
                    Self::list(&arm.body, span);
                }
            }
            CommandKind::Cond(expression) => Self::condition(expression, span),
            CommandKind::Arith(word) => Self::word(word, span),
            CommandKind::Function(function) => {
                Self::inside(function.name, span);
                Self::command(&function.body, span);
            }
            CommandKind::Coproc(coprocess) => {
                if let Some(name) = coprocess.name {
                    Self::inside(name, span);
                }
                Self::command(&coprocess.body, span);
            }
        }
        for redirect in &command.redirects {
            Self::inside(redirect.span, span);
            if let Some(RedirectFd::Variable(name)) = redirect.fd {
                Self::inside(name, redirect.span);
            }
            if let RedirectTarget::Word(word) = &redirect.target {
                Self::word(word, redirect.span);
            }
        }
    }

    fn assignment(assignment: &Assignment, around: Span) {
        let span = assignment.span;
        Self::inside(span, around);
        Self::inside(assignment.name, span);
        if let Some(subscript) = &assignment.subscript {
            Self::word(subscript, span);
        }
        match &assignment.value {
            AssignValue::Scalar(word) => Self::word(word, span),
            AssignValue::Array(elements) => {
                for ArrayElement { key, value } in elements {
                    if let Some(key) = key {
                        Self::word(key, span);
                    }
                    Self::word(value, span);
                }
            }
        }
    }

    fn condition(expression: &CondExpr, around: Span) {
        match expression {
            CondExpr::Or(left, right) | CondExpr::And(left, right) => {
                Self::condition(left, around);
                Self::condition(right, around);
            }
            CondExpr::Not(inner) | CondExpr::Group(inner) => Self::condition(inner, around),
            CondExpr::Unary(operator, word) => {
                Self::inside(*operator, around);
                Self::word(word, around);
            }
            CondExpr::Binary(left, operator, right) => {
                Self::word(left, around);
                Self::inside(*operator, around);
                Self::word(right, around);
            }
            CondExpr::Word(word) => Self::word(word, around),
        }
    }

    fn word(word: &Word, around: Span) {
        Self::inside(word.span, around);
        Self::parts(&word.parts, word.span);
    }

    fn parts(parts: &[WordPart], around: Span) {
        let mut end = around.start;
        for part in parts {
            Self::inside(part.span, around);
            assert!(end <= part.span.start, "{part:?} is before {end}");
            end = part.span.end;
            match &part.kind {
                WordPartKind::DoubleQuoted(inner) | WordPartKind::Locale(inner) => {
                    Self::parts(inner, part.span);
                }
                WordPartKind::Param(param) => Self::param(param, part.span),
                WordPartKind::CommandSubst(list) | WordPartKind::ProcessSubst(_, list) => {
                    Self::list(list, part.span);
                }
                WordPartKind::Arith(word) => Self::word(word, part.span),
                _ => {}
            }
        }
    }

    fn param(param: &Param, around: Span) {
        Self::inside(param.name, around);
        if let Some(Subscript::Index(word)) = &param.subscript {
            Self::word(word, around);
        }
        let words = match &param.op {
            Some(ParamOp::Test { word, .. }) => vec![word],
            Some(ParamOp::Trim { pattern, .. }) => vec![pattern],
            Some(ParamOp::Replace {
                pattern,
                replacement,
                ..
            }) => std::iter::once(pattern).chain(replacement).collect(),
            Some(ParamOp::Substring { offset, length }) => {
                std::iter::once(offset).chain(length).collect()
            }
            Some(ParamOp::Case { pattern, .. }) => pattern.iter().collect(),
            _ => Vec::new(),
        };
        for word in words {
            Self::word(word, around);
        }
    }
}

/// Whether an operator in `text` is followed by what can be a value that starts with one.
fn has_operators_that_meet(text: &str, table: &Table) -> bool {
    let is_operator = |byte: &u8| b"&|;<>".contains(byte);
    let starts: Vec<&[u8]> = table
        .iter()
        .map(|(_, value)| {
            let length = value.iter().take_while(|byte| is_operator(byte)).count();
            &value[..length]
        })
        .filter(|start| !start.is_empty())
        .collect();
    let text = text.as_bytes();
    (1..text.len()).any(|at| {
        is_operator(&text[at - 1]) && starts.iter().any(|start| text[at..].starts_with(start))
    })
}

/// Checks what holds for every source and every table of aliases.
fn check(source: &str, table: &Table, options: ParseOptions) {
    let aliases = Aliases::new(table, ReservedWords::Replaceable);
    let check_one = |expanded: &Expanded| {
        let text = std::str::from_utf8(&expanded.text).expect("the parts are text");
        let whole = Span {
            start: 0,
            end: u32::try_from(text.len()).expect("a short text"),
        };
        Nesting::list(&expanded.script.items, whole);
        for document in &expanded.script.heredocs {
            Nesting::word(&document.delimiter, whole);
            Nesting::word(&document.body, whole);
            Nesting::inside(document.terminator, whole);
        }
        // The text says by itself what was read, except where the end of an expression was looked
        // for before the aliases in what are commands were replaced, and where a value starts with
        // an operator just behind another one: the two are not joined.
        if !text.contains("((") && !has_operators_that_meet(text, table) {
            let again = parse_with(text, options)
                .unwrap_or_else(|error| panic!("{text:?} of {source:?} does not parse: {error}"));
            assert_eq!(
                dump(&expanded.script, text),
                dump(&again, text),
                "{source:?}"
            );
        }
        // What was written is in the same order.
        let written = |offset| expanded.replacements.written(offset);
        assert!((1..=text.len()).all(|offset| written(offset - 1) <= written(offset)));
        written(text.len())
    };
    match parse_expanding(source, options, aliases) {
        Ok(expanded) => assert_eq!(check_one(&expanded), source.len(), "{source:?}"),
        Err(error) => assert!(error.span().end as usize <= source.len(), "{error}"),
    }
    let mut lines = Lines::new(source, 0);
    // A few values that hold each other can have very many lines.
    for _ in 0..100 {
        if lines.is_at_end() {
            break;
        }
        let start = lines.clone();
        let Ok(expanded) = lines.read(options, aliases) else {
            break;
        };
        let end = check_one(&expanded);
        if lines.is_within_value() {
            assert!(end < lines.offset(), "{source:?}");
        } else {
            assert_eq!(end, lines.offset(), "{source:?}");
        }
        assert!(start.offset() <= lines.offset());
        // Aliases can stand for nothing at all.
        let progress = !expanded.text.is_empty() || lines.is_at_end();
        assert!(progress, "no progress in {source:?}");
    }
}

/// Names that the scripts made at random have in them, and reserved words.
const NAMES: &[&str] = &[
    "a", "b", "x", "1", "echo", "foo", "if", "do", "in", "{", "!", "a[1]", "-p",
];

fn aliases() -> impl Strategy<Value = Table> {
    let end = select(
        &[
            "", " ", "\t", "\n", "\\", "'", "\"", "$", "$(", "<<a\n", "#", ">",
        ][..],
    );
    let value = prop_oneof![
        select(NAMES).prop_map(str::to_owned),
        fragment_soup(),
        script(),
    ];
    let value = (value, end).prop_map(|(value, end)| value + end);
    prop::collection::vec((select(NAMES), value), 1..5).prop_map(|pairs| {
        let pairs = pairs.into_iter();
        pairs
            .map(|(name, value)| (name.as_bytes().to_vec(), value.into_bytes()))
            .collect()
    })
}

#[test]
fn words_that_go_on_take_only_the_lines_they_are_on() {
    for source in [
        "${x:-\n'}'\n}",
        "${x:-\n\"}\"\n$'}\\'\n'}",
        "\"${x:-\n'}\"",
        "\"${x:-it's}\" # a",
        "\"${x:-it's ${y:-}}.\"",
        "\"${x:-'{\n}'\n}\"",
        "\"${x:-'\"a\": {},\n\"}'\n}\"",
        "\"${x:-\n\"a }\"\n}\"",
        "\"${x#\n'}'\n\"}\"\n}\"",
        "${x:-$(echo ')'\n}\n)\n}",
        "${x:-\n${y:-\n}\n}",
        "${x/\n'}'/\n\"a\n\"}",
        "\"${x[1 +\n'2'\n]#\n'}'\n}\"",
        "\"${x[1 +\n'2'\n]:-\n'}\"",
        "$((1 +\n(2)\n))",
        "$[1\n+ x[1]\n]",
        "$( (a\n) )",
        "$( # '\n)",
        "'a\n'\"'\n'\"$'\n\\'\n'",
        "`a\n\\`\n'`",
        "@(a|\n')'\n|(b)\n)",
        "[[ x =~ (\n')'|\n(a)) ]]",
        "[[ x =~ 'a\n'|b ]]",
        "((1 +\n(2)\n))",
        "((a\n); b\n)",
        "a[1 +\n']'\n]=\"\n\"",
        "declare a[ # it's",
        "declare a[1 \\\n# it's",
        "declare a[1 \\\n\\\n# it's",
        "v=(a[1\t\\\n# it's\n2)",
        "declare a[' \n'",
        "v=(a[ # it's\n[1\n]=2)",
        "for ((i = 0;\ni < (1);\n)); do :\ndone",
        "cat <<E 'a\nb'\nit's\nE",
        "a\\\n\\\nb",
    ] {
        let mut rest = source.split('\n');
        let mut taken = 0;
        let mut options = ParseOptions::default();
        options.extglob = true;
        let mut more = || {
            taken += 1;
            let line = rest.next().or((taken < 100).then_some("behind it"));
            line.map_or(Vec::new(), |line| format!("{line}\n").into_bytes())
        };
        let read = Lines::new("", 0).read_growing(options, Aliases::NONE, &mut more);
        let read = read.unwrap_or_else(|error| panic!("{source:?}: {error}"));
        assert_eq!(*read.text, *format!("{source}\n").as_bytes());
        assert_eq!(taken, source.split('\n').count(), "{source:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn fragments_are_read_as_what_they_stand_for(source in fragment_soup(), table in aliases()) {
        let mut options = ParseOptions::default();
        check(&source, &table, options);
        options.extglob = true;
        check(&source, &table, options);
    }

    #[test]
    fn scripts_are_read_as_what_they_stand_for(source in script(), table in aliases()) {
        check(&source, &table, ParseOptions::default());
    }

    #[test]
    fn what_is_behind_a_line_does_not_change_it(
        source in prop_oneof![fragment_soup(), script()],
        table in aliases(),
    ) {
        let aliases = Aliases::new(&table, ReservedWords::Replaceable);
        let read = |source: &str| {
            let mut lines = Lines::new(source, 0);
            lines.read(ParseOptions::default(), aliases).map(|expanded| {
                let text = String::from_utf8(expanded.text.to_vec()).expect("the parts are text");
                (dump(&expanded.script, &text), text, lines.offset())
            })
        };
        let longer = format!("{source}\n{}", "word '\n".repeat(1000));
        match (read(&source), read(&longer)) {
            (Ok(line), found) if line.2 < source.len() => prop_assert_eq!(found, Ok(line)),
            (Err(error), found) if !error.is_incomplete() => prop_assert!(found.is_err()),
            _ => {}
        }
    }

    #[test]
    fn a_source_that_comes_line_by_line_is_read_no_further_than_needed(
        source in prop_oneof![fragment_soup(), script(), many_lines(), many_lines()],
        table in aliases(),
    ) {
        for (table, extglob) in [(&table, false), (&table, true), (&Table::new(), false), (&Table::new(), true)] {
            let aliases = Aliases::new(table, ReservedWords::Replaceable);
            let mut options = ParseOptions::default();
            options.extglob = extglob;
            let mut whole = Lines::new(&source, 0);
            let mut rest = source.as_bytes();
            let mut growing = Lines::new("", 0);
            while !whole.is_at_end() {
                let start = whole.offset();
                let before = whole.clone();
                let found = growing.read_growing(options, aliases, &mut || {
                    let end = rest.iter().position(|&byte| byte == b'\n');
                    let (line, behind) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
                    rest = behind;
                    line.to_vec()
                });
                let taken = source.len() - rest.len();
                let mut expected = whole.read(options, aliases);
                let same = match (&found, &expected) {
                    (Ok(found), Ok(expected)) => found.text == expected.text,
                    _ => found.is_err() && expected.is_err(),
                };
                if !same && source[start..].contains("${") {
                    // Quotes far behind can decide where the subscript in an expansion ends. What
                    // came is then read as if there were no more.
                    whole = Lines::new(&source[..taken], 0);
                    while !whole.is_at_end()
                        && (whole.offset() < before.offset()
                            || before.is_within_value() && !whole.is_within_value())
                    {
                        if whole.read(options, aliases).is_err() {
                            break;
                        }
                    }
                    expected = whole.read(options, aliases);
                }
                let expected = match expected {
                    Ok(expected) => expected,
                    Err(error) => {
                        // Where it ends can be where the text does, as far as that was read.
                        let place = |error: ParseError| (error.span().start, error.kind());
                        prop_assert_eq!(found.err().map(place), Some(place(error)));
                        break;
                    }
                };
                let found = found.map_err(|error| TestCaseError::fail(error.to_string()))?;
                prop_assert_eq!(&found.text, &expected.text);
                prop_assert_eq!(&found.script, &expected.script);
                prop_assert_eq!(&found.replacements, &expected.replacements);
                if !same {
                    break;
                }
                // A value with a line break ends the command in the middle of a line.
                let (before, behind) = source.split_at(whole.offset());
                let left = match behind.find('\n') {
                    // Only the next line shows that a name which goes on there is over.
                    _ if before.ends_with('\n')
                        && !(whole.is_within_value() && before.ends_with("\\\n")) =>
                    {
                        0
                    }
                    Some(end) => end + 1,
                    None => behind.len(),
                };
                // The scan for the brace that closes an expansion knows less of the language than
                // what reads the expansion then. Quotes and parentheses in it can make it miss the
                // brace and look on to the end. Those that do not are in a test of their own.
                let needed = &source[start..whole.offset()];
                let scanned_on = taken > whole.offset() + left
                    && needed
                        .split_once("${")
                        .is_some_and(|(_, behind)| behind.contains(['\'', '"', '(', '`']));
                if scanned_on {
                    break;
                }
                prop_assert_eq!(taken, whole.offset() + left);
            }
        }
    }

    #[test]
    fn a_source_without_aliases_is_read_as_ever(source in script()) {
        let expanded = expand(&source, &[("no such name", "x")]);
        let expanded = expanded.map_err(|error| TestCaseError::fail(error.to_string()))?;
        for offset in 0..=source.len() {
            prop_assert_eq!(expanded.replacements.written(offset), offset);
        }
        prop_assert_eq!(&*expanded.text, source.as_bytes());
        check(&source, &Table::new(), ParseOptions::default());
    }
}
