//! The words of a command line as bash hands them to a completion function in
//! `COMP_WORDS`.

/// A command line cut into the words of `COMP_WORDS`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// The words, with their quoting. The last one is the one being completed, and may be
    /// empty.
    pub words: Vec<String>,
    /// Where in the line the text starts that a reply takes the place of. After
    /// `--color=` that is the end of the line, though the last word is `=`.
    pub start: usize,
}

/// Cuts `line`, a command up to the cursor, into words. Blanks part words, and so does
/// each run of the other characters of `breaks`, which is a word of its own. Quoted text
/// and substitutions are not cut.
#[must_use]
pub fn split(line: &str, breaks: &str) -> Words {
    let is_break = |character: char| {
        !matches!(character, '"' | '\'' | ' ' | '\t' | '\n') && breaks.contains(character)
    };
    let mut words = Vec::new();
    // Where the word being read starts, and whether it is a run of breaking characters.
    let mut word: Option<(usize, bool)> = None;
    let mut characters = line.char_indices().peekable();
    let mut start = line.len();
    while let Some((offset, character)) = characters.next() {
        if matches!(character, ' ' | '\t' | '\n') {
            if let Some((from, _)) = word.take() {
                words.push(line[from..offset].to_owned());
            }
            continue;
        }
        let substitution = character == '$' && matches!(characters.peek(), Some((_, '(' | '{')));
        let breaking = is_break(character) && !substitution;
        match word {
            Some((from, run)) if run != breaking => {
                words.push(line[from..offset].to_owned());
                word = Some((offset, breaking));
            }
            None => word = Some((offset, breaking)),
            Some(_) => {}
        }
        if breaking {
            continue;
        }
        // What is quoted, and what is substituted, goes into the word whole.
        match character {
            '\\' => {
                characters.next();
            }
            '\'' | '"' | '`' => {
                while let Some((_, inner)) = characters.next() {
                    if inner == character {
                        break;
                    }
                    if inner == '\\' && character != '\'' {
                        characters.next();
                    }
                }
            }
            '$' if substitution => {
                let mut depth = 0_usize;
                for (_, inner) in characters.by_ref() {
                    match inner {
                        '(' | '{' => depth += 1,
                        ')' | '}' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    match word {
        // After a run of breaking characters, an empty text is completed.
        Some((from, true)) => words.push(line[from..].to_owned()),
        Some((from, false)) => {
            start = from;
            words.push(line[from..].to_owned());
        }
        None => words.push(String::new()),
    }
    Words { words, start }
}

/// `text` without its quoting: what the shell would read it as, if nothing in it were
/// substituted.
#[must_use]
pub fn dequote(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => plain.extend(characters.next()),
            '\'' => plain.extend(characters.by_ref().take_while(|&inner| inner != '\'')),
            '"' => {
                while let Some(inner) = characters.next() {
                    match inner {
                        '"' => break,
                        '\\' => match characters.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => plain.push(escaped),
                            Some(other) => {
                                plain.push('\\');
                                plain.push(other);
                            }
                            None => plain.push('\\'),
                        },
                        _ => plain.push(inner),
                    }
                }
            }
            _ => plain.push(character),
        }
    }
    plain
}
