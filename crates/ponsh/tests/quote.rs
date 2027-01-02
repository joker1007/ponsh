//! Text that the shell quotes, read back by the shell.
//!
//! That the quoting and the reading fit together is proved in Lean about a model of them
//! (`formal/Ponsh/Quote.lean`). These tests tie the model to the shell: both are asked about the
//! same texts and words, and must agree wherever the model has an answer. They need the program that `lake build` makes in
//! `formal/`, and are skipped where it has not been built; reading back is tested without it.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// What `script`, run from a file, writes to its output.
#[track_caller]
fn output(script: &[u8]) -> Vec<u8> {
    let home = tempfile::tempdir().expect("a scratch directory");
    let path = home.path().join("script");
    std::fs::write(&path, script).expect("the scratch directory can be written");
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .arg(&path)
        .env_clear()
        .env("HOME", "/home/of/somebody")
        .output()
        .expect("ponsh starts");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && errors.is_empty(),
        "{:?}: {errors}",
        output.status
    );
    output.stdout
}

/// Every concatenation of up to `longest` of the `pieces`.
fn strings(pieces: &[&[u8]], longest: usize) -> Vec<Vec<u8>> {
    let mut all = vec![Vec::new()];
    let mut from = 0;
    for _ in 0..longest {
        let until = all.len();
        for index in from..until {
            for piece in pieces {
                all.push([&all[index], *piece].concat());
            }
        }
        from = until;
    }
    all
}

/// Texts to quote: each byte alone and between others, and the troublesome ones combined.
fn texts() -> Vec<Vec<u8>> {
    let pieces: [&[u8]; 16] = [
        b"a",
        b"7",
        b"'",
        b"\\",
        b"~",
        b":",
        b"=",
        b"#",
        b" ",
        b"\n",
        b"\x01",
        b"{",
        b",",
        b"$",
        "é".as_bytes(),
        b"\xff",
    ];
    let mut texts = strings(&pieces, 3);
    for byte in 1..=u8::MAX {
        texts.extend([vec![byte], vec![b'a', byte], vec![byte, b'1']]);
    }
    texts
}

/// `x=...` for `text`, written in a way that has nothing to do with the quoting under test.
fn assignment(text: &[u8]) -> String {
    let mut line = "x=$'".to_owned();
    for byte in text {
        write!(line, "\\{byte:03o}").expect("a string can be written to");
    }
    line.push_str("'\n");
    line
}

fn hex(text: &[u8]) -> String {
    let mut digits = String::with_capacity(text.len() * 2);
    for byte in text {
        write!(digits, "{byte:02x}").expect("a string can be written to");
    }
    digits
}

/// The parts of `output` that each end with a NUL.
fn nul_ended(output: &[u8]) -> Vec<&[u8]> {
    let mut parts: Vec<&[u8]> = output.split(|&byte| byte == 0).collect();
    assert_eq!(parts.pop(), Some(&b""[..]), "the last part ends too");
    parts
}

/// What the model answers to each of the `questions`, a letter and a text. `None` if the
/// model is not built.
fn model(questions: &[(char, &[u8])]) -> Option<Vec<String>> {
    let program =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../formal/.lake/build/bin/quote-model");
    if !program.exists() {
        eprintln!("skipped: {} is not built", program.display());
        return None;
    }
    let mut input = String::new();
    for (letter, text) in questions {
        writeln!(input, "{letter}{}", hex(text)).expect("a string can be written to");
    }
    let mut child = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the model starts");
    let mut stdin = child.stdin.take().expect("the input is a pipe");
    // Written from a thread of its own: the model answers while it reads.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().expect("the model runs");
    writer
        .join()
        .expect("the writer does not panic")
        .expect("the model reads its input");
    assert!(output.status.success(), "{output:?}");
    let output = String::from_utf8(output.stdout).expect("the model writes text");
    let answers: Vec<String> = output.lines().map(str::to_owned).collect();
    assert_eq!(
        answers.len(),
        questions.len(),
        "one answer for each question"
    );
    Some(answers)
}

#[test]
fn quoted_text_reads_back_as_an_argument_and_as_a_value() {
    let mut script = String::from(
        r#"check() {
    [[ $# == 1 && $1 == "$x" ]] || printf '%s: %q -> %q\n' "$how" "$x" "$*"
}
try() {
    printf -v q %q "$x"
    how=argument;  eval "check $q";       eval "check ${x@Q}"
    how=value;     eval "y=$q";           check "$y"
    how=value;     eval "y=${x@Q}";  check "$y"
    how=exported;  eval "export y=$q";    check "$y"
    how=path;      eval "y=/bin:$q";      check "${y#/bin:}"
    how=braces;    eval "y=({$q,$q})"; [[ ${#y[@]} == 2 ]] || printf '%s: %q\n' "$how" "$x";    check "${y[0]}"; check "${y[1]}"
}
"#,
    );
    for text in texts() {
        script.push_str(&assignment(&text));
        script.push_str("try\n");
    }
    let wrong = output(script.as_bytes());
    assert!(wrong.is_empty(), "{}", String::from_utf8_lossy(&wrong));
}

#[test]
fn what_completion_writes_reads_back_as_an_argument_and_as_a_value() {
    let mut script = String::from(
        r#"check() {
    [[ $# == 1 && $1 == "$x" ]] || printf '%s: %q -> %q\n' "$how" "$x" "$*"
}
"#,
    );
    for text in texts() {
        // Completion has only names that are text, and none that is empty.
        let Some(name) = std::str::from_utf8(&text)
            .ok()
            .filter(|text| !text.is_empty())
        else {
            continue;
        };
        let written = ponsh_complete::parse::quote(name, &[]);
        script.push_str(&assignment(&text));
        writeln!(script, "how=argument; check {written}").expect("a string can be written to");
        writeln!(script, "how=value; y={written}; check \"$y\"")
            .expect("a string can be written to");
    }
    let wrong = output(script.as_bytes());
    assert!(wrong.is_empty(), "{}", String::from_utf8_lossy(&wrong));
}

#[test]
fn the_shell_quotes_as_the_model_does() {
    let texts = texts();
    let questions: Vec<(char, &[u8])> = texts
        .iter()
        .flat_map(|text| ['q', 'b', 'Q', 'B'].map(|letter| (letter, text.as_slice())))
        .collect();
    let Some(expected) = model(&questions) else {
        return;
    };
    let mut script = String::new();
    for text in &texts {
        script.push_str(&assignment(text));
        for locale in ["C.UTF-8", "C"] {
            writeln!(
                script,
                "LC_ALL={locale}; printf '%s\\0%q\\0' \"${{x@Q}}\" \"$x\""
            )
            .expect("a string can be written to");
        }
    }
    let written = output(script.as_bytes());
    let written = nul_ended(&written);
    assert_eq!(
        written.len(),
        questions.len(),
        "one answer for each question"
    );
    for (((letter, text), expected), written) in questions.iter().zip(expected).zip(written) {
        assert_eq!(
            hex(written),
            expected,
            "{letter}: the shell wrote {} for {}",
            written.escape_ascii(),
            text.escape_ascii()
        );
    }
}

#[test]
fn the_shell_reads_words_as_the_model_does() {
    let pieces: [&[u8]; 17] = [
        b"a",
        b"n",
        b"0",
        b"17",
        b"'",
        b"$'",
        b"\\",
        b"~",
        b":",
        b"#",
        b"=",
        b"{",
        b",",
        b"}",
        b"*",
        b"\"",
        "é".as_bytes(),
    ];
    let words = strings(&pieces, 4);
    let questions: Vec<(char, &[u8])> = words.iter().map(|word| ('r', word.as_slice())).collect();
    let Some(answers) = model(&questions) else {
        return;
    };
    let covered: Vec<(&[u8], String)> = questions
        .iter()
        .map(|(_, word)| *word)
        .zip(answers)
        .filter(|(_, answer)| answer != "-")
        .collect();
    assert!(covered.len() > 5000, "the model covers {}", covered.len());
    let mut script = Vec::new();
    for (word, _) in &covered {
        script.extend_from_slice(b"printf '%s\\0' ");
        script.extend_from_slice(word);
        script.push(b'\n');
    }
    let said = output(&script);
    let said = nul_ended(&said);
    assert_eq!(said.len(), covered.len(), "one argument for each word");
    for ((word, expected), said) in covered.iter().zip(said) {
        assert_eq!(&hex(said), expected, "the word {}", word.escape_ascii());
    }
}
