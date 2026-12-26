//! Checks that the spans in the tree cover the source text they stand for.

use ponsh_syntax::ast::{
    Arg, AssignValue, CommandKind, RedirectTarget, Script, SimpleCommand, WordPartKind,
};
use ponsh_syntax::parse;

fn simple(script: &Script, index: usize) -> &SimpleCommand {
    match &script.items[index].list.first.first.kind {
        CommandKind::Simple(simple) => simple,
        other => panic!("command {index} is not simple: {other:?}"),
    }
}

#[test]
fn a_command_span_covers_its_words_and_redirections() {
    let source = "  x=1 echo hi > out ; ls -l # trailing\n";
    let script = parse(source).expect("valid source");
    let first = &script.items[0].list.first.first;
    assert_eq!(first.span.text(source), "x=1 echo hi > out");
    assert_eq!(first.redirects[0].span.text(source), "> out");
    assert_eq!(script.items[1].list.first.first.span.text(source), "ls -l");
}

#[test]
fn a_compound_command_span_runs_to_its_last_redirection() {
    let source = "while a; do b; done <in 2>err; c";
    let script = parse(source).expect("valid source");
    let command = &script.items[0].list.first.first;
    assert_eq!(command.span.text(source), "while a; do b; done <in 2>err");
    assert_eq!(command.redirects[1].span.text(source), "2>err");
}

#[test]
fn an_assignment_exposes_its_name_and_value() {
    let source = "name+=val\"ue\" arr=(a b) cmd";
    let script = parse(source).expect("valid source");
    let command = simple(&script, 0);

    let scalar = &command.assignments[0];
    assert_eq!(scalar.span.text(source), "name+=val\"ue\"");
    assert_eq!(scalar.name.text(source), "name");
    assert!(scalar.append);
    let AssignValue::Scalar(value) = &scalar.value else {
        panic!("not a scalar: {:?}", scalar.value);
    };
    assert_eq!(value.span.text(source), "val\"ue\"");
    assert_eq!(value.parts.len(), 2);

    let array = &command.assignments[1];
    assert_eq!(array.span.text(source), "arr=(a b)");
    let AssignValue::Array(elements) = &array.value else {
        panic!("not an array: {:?}", array.value);
    };
    assert_eq!(elements[1].value.span.text(source), "b");
}

#[test]
fn word_parts_tile_the_word() {
    let source = "echo pre\"mid $x\"'post'$(cmd)${y:-z}\\ end";
    let script = parse(source).expect("valid source");
    let Arg::Word(word) = &simple(&script, 0).args[1] else {
        panic!("not a word");
    };
    let mut position = word.span.start;
    for part in &word.parts {
        assert_eq!(
            part.span.start,
            position,
            "part {:?}",
            part.span.text(source)
        );
        position = part.span.end;
    }
    assert_eq!(position, word.span.end);
    assert!(matches!(word.parts[1].kind, WordPartKind::DoubleQuoted(_)));
}

#[test]
fn a_here_document_keeps_its_body_and_terminator() {
    let source = "cat <<-EOF >out\n\tbody $x\n\tEOF\nnext\n";
    let script = parse(source).expect("valid source");
    let command = &script.items[0].list.first.first;
    assert_eq!(command.span.text(source), "cat <<-EOF >out");
    let RedirectTarget::HereDoc(index) = command.redirects[0].target else {
        panic!("not a here-document: {:?}", command.redirects[0]);
    };
    let heredoc = &script.heredocs[index];
    assert!(!heredoc.quoted);
    assert_eq!(heredoc.body.span.text(source), "\tbody $x\n");
    assert_eq!(heredoc.terminator.text(source), "EOF");
    assert_eq!(script.items[1].list.first.first.span.text(source), "next");
}
