//! Where text lands on the screen.

/// How many columns `character` takes. A control character is drawn as a caret and a
/// letter.
#[must_use]
pub fn width(character: char) -> usize {
    use unicode_width::UnicodeWidthChar as _;
    character.width().unwrap_or(2)
}

/// A place on the screen, counted from where the prompt starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Position {
    /// The row, zero for the row the prompt starts in.
    pub row: usize,
    /// The column. It equals the width of the screen after a character that filled the
    /// last column: the terminal moves to the next row only when the next one is written.
    pub col: usize,
}

impl Position {
    /// Moves over `character` on a screen `cols` wide.
    pub fn advance(&mut self, character: char, cols: usize) {
        if character == '\n' {
            self.row += 1;
            self.col = 0;
            return;
        }
        let width = width(character);
        if self.col + width > cols && self.col > 0 {
            self.row += 1;
            self.col = 0;
        }
        self.col += width;
    }

    /// The place where the next character is drawn: the start of the next row if this row
    /// is full.
    #[must_use]
    pub fn settled(self, cols: usize) -> Position {
        if self.col >= cols {
            return Position {
                row: self.row + 1,
                col: 0,
            };
        }
        self
    }
}

/// The prompts around the line that is typed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Prompts {
    /// The prompt before the line. It may take several rows.
    pub left: String,
    /// The prompt at the right end of the row the line starts in. It is shown while the
    /// line leaves room for it; empty if there is none.
    pub right: String,
}

impl Prompts {
    /// Only a prompt before the line.
    #[must_use]
    pub fn left(left: String) -> Self {
        Prompts {
            left,
            right: String::new(),
        }
    }
}

/// A prompt, split into what is sent to the terminal and what takes room on it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// The bytes to write.
    pub written: String,
    /// The characters that move the cursor.
    pub shown: String,
}

impl Prompt {
    /// How many columns the prompt takes, if it stays in one row.
    #[must_use]
    pub fn width(&self) -> Option<usize> {
        (!self.shown.contains('\n')).then(|| self.shown.chars().map(width).sum())
    }

    /// Splits `prompt`. Control sequences take no room, and neither does what stands
    /// between the bytes 1 and 2, with which a prompt marks such text itself.
    #[must_use]
    pub fn new(prompt: &str) -> Self {
        let mut split = Prompt::default();
        let mut characters = prompt.chars().peekable();
        while let Some(character) = characters.next() {
            match character {
                '\u{1}' => {
                    for hidden in characters.by_ref() {
                        if hidden == '\u{2}' {
                            break;
                        }
                        split.written.push(hidden);
                    }
                }
                '\u{2}' => {}
                '\u{1b}' => {
                    split.written.push(character);
                    let Some(kind) = characters.next() else {
                        break;
                    };
                    split.written.push(kind);
                    match kind {
                        '[' => {
                            for part in characters.by_ref() {
                                split.written.push(part);
                                if ('\u{40}'..='\u{7e}').contains(&part) {
                                    break;
                                }
                            }
                        }
                        ']' => {
                            let mut escaped = false;
                            for part in characters.by_ref() {
                                split.written.push(part);
                                if part == '\u{7}' || (escaped && part == '\\') {
                                    break;
                                }
                                escaped = part == '\u{1b}';
                            }
                        }
                        _ => {}
                    }
                }
                '\n' => {
                    // What a longer line left in the row goes.
                    split.written.push_str("\x1b[K\r\n");
                    split.shown.push('\n');
                }
                _ => {
                    split.written.push(character);
                    split.shown.push(character);
                }
            }
        }
        split
    }
}
