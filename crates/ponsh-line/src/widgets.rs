//! The widgets that only change the text or move the cursor in it. They need nothing but a
//! [`Buffer`], so that a shell function can run them on the line it was handed.

use std::ops::Range;

use crate::buffer::{Buffer, Case};

/// Runs the widget `name` on `buffer`. Returns whether there is such a widget here.
pub fn edit(buffer: &mut Buffer, name: &str) -> bool {
    if !matches!(name, "yank" | "yank-pop") {
        buffer.end_yank();
    }
    if !is_kill(name) {
        buffer.end_kill();
    }
    match name {
        "backward-char" => {
            buffer.left();
        }
        "forward-char" => {
            buffer.right();
        }
        "beginning-of-line" => buffer.home(),
        "end-of-line" => buffer.end(),
        "beginning-of-buffer" => buffer.start(),
        "end-of-buffer" => buffer.finish(),
        "backward-word" | "emacs-backward-word" => buffer.word_left(),
        "forward-word" => buffer.next_word(),
        "emacs-forward-word" => buffer.word_right(),
        "backward-delete-char" => buffer.delete_back(),
        "delete-char" => buffer.delete_forward(),
        "kill-line" => buffer.kill_to_end(),
        "backward-kill-line" => buffer.kill_to_start(),
        "kill-whole-line" => buffer.kill_line(),
        "kill-buffer" => buffer.kill_all(),
        "backward-kill-word" => buffer.kill_word_back(),
        "unix-word-rubout" => buffer.kill_blank_word_back(),
        "kill-word" => buffer.kill_word_forward(),
        "yank" => buffer.yank(),
        "yank-pop" => buffer.yank_pop(),
        "transpose-chars" => buffer.transpose(),
        "capitalize-word" => buffer.change_case(Case::Capitalized),
        "up-case-word" => buffer.change_case(Case::Upper),
        "down-case-word" => buffer.change_case(Case::Lower),
        "copy-prev-shell-word" => buffer.copy_previous_word(),
        "self-insert-unmeta" => buffer.insert("\n"),
        _ => return false,
    }
    true
}

/// The character that `self-insert` puts into the text for the keys that led to it: the
/// last of them, as a key sequence that is bound to it may start with other keys.
#[must_use]
pub fn typed(keys: &[u8]) -> Option<char> {
    String::from_utf8_lossy(keys).chars().next_back()
}

/// Whether the widget `name` kills text, which goes on a kill before it.
#[must_use]
pub fn is_kill(name: &str) -> bool {
    matches!(
        name,
        "kill-line"
            | "backward-kill-line"
            | "kill-whole-line"
            | "kill-buffer"
            | "backward-kill-word"
            | "unix-word-rubout"
            | "kill-word"
    )
}

/// Where the words of the shell are in `text`: what stands between blanks, with quoted
/// blanks and those after a backslash taken as part of a word.
#[must_use]
pub fn shell_words(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    let mut quote = None;
    let mut characters = text.char_indices();
    while let Some((offset, character)) = characters.next() {
        if quote.is_none() && character.is_whitespace() {
            if let Some(start) = start.take() {
                words.push(start..offset);
            }
            continue;
        }
        start.get_or_insert(offset);
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), _) if open == character => quote = None,
            (None | Some('"'), '\\') => {
                characters.next();
            }
            _ => {}
        }
    }
    if let Some(start) = start {
        words.push(start..text.len());
    }
    words
}
