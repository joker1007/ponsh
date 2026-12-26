//! The parts of the editor that need no terminal.

use ponsh_line::buffer::{Buffer, Case};
use ponsh_line::keymap::{Binding, Keymap, Lookup, parse_keys, show_keys};
use ponsh_line::layout::{Position, Prompt};
use ponsh_line::widgets;
use proptest::prelude::*;

fn widget(name: &str) -> Binding {
    Binding::Widget(name.to_owned())
}

#[test]
fn key_sequences_are_read_as_zsh_writes_them() {
    assert_eq!(parse_keys(b"^A^?^["), [0x01, 0x7f, 0x1b]);
    assert_eq!(
        parse_keys(b"\\eg\\C-x\\M-f"),
        [0x1b, b'g', 0x18, 0x1b, b'f']
    );
    assert_eq!(parse_keys(b"^[[1;5C"), b"\x1b[1;5C");
    assert_eq!(parse_keys(b"\\x41\\101\\n\\\\"), b"AA\n\\");
    assert_eq!(show_keys(b"\x1b[A\x01\x7f^"), "^[[A^A^?\\^");
}

#[test]
fn a_keymap_tells_whole_sequences_from_their_beginnings() {
    let mut keymap = Keymap::default();
    keymap.bind(b"\x1b[A", widget("up"));
    keymap.bind(b"\x18", widget("alone"));
    keymap.bind(b"\x18\x05", widget("longer"));
    assert_eq!(keymap.lookup(b"\x1b"), Lookup::Prefix);
    assert_eq!(keymap.lookup(b"\x1b["), Lookup::Prefix);
    assert_eq!(keymap.lookup(b"\x1b[A"), Lookup::Bound(&widget("up")));
    assert_eq!(keymap.lookup(b"\x18"), Lookup::Ambiguous(&widget("alone")));
    assert_eq!(keymap.lookup(b"\x18\x05"), Lookup::Bound(&widget("longer")));
    assert_eq!(keymap.lookup(b"x"), Lookup::Unbound);
    assert_eq!(keymap.lookup(b"\x1b[B"), Lookup::Unbound);
    assert!(keymap.unbind(b"\x18\x05"));
    assert_eq!(keymap.lookup(b"\x18"), Lookup::Bound(&widget("alone")));
}

#[test]
fn the_keys_of_emacs_are_bound() {
    let keymap = Keymap::emacs();
    assert_eq!(keymap.get(b"\x01"), Some(&widget("beginning-of-line")));
    assert_eq!(keymap.get(b"\x1b[3~"), Some(&widget("delete-char")));
    assert_eq!(keymap.get(b"\r"), Some(&widget("accept-line")));
}

#[test]
fn words_are_what_the_user_says_they_are() {
    let mut buffer = Buffer::default();
    buffer.set("cd /usr/local/bin");
    widgets::edit(&mut buffer, "backward-kill-word");
    assert_eq!(buffer.text(), "cd /usr/local/");
    buffer.set_word_chars("/");
    widgets::edit(&mut buffer, "backward-kill-word");
    assert_eq!(buffer.text(), "cd ");
    buffer.set("one two  three");
    buffer.start();
    widgets::edit(&mut buffer, "forward-word");
    assert_eq!(buffer.cursor(), 4);
    widgets::edit(&mut buffer, "emacs-forward-word");
    assert_eq!(buffer.cursor(), 7);
}

#[test]
fn killed_texts_come_back_in_turn() {
    let mut buffer = Buffer::default();
    buffer.set("first second");
    widgets::edit(&mut buffer, "backward-kill-word");
    widgets::edit(&mut buffer, "end-of-line");
    widgets::edit(&mut buffer, "backward-kill-word");
    assert_eq!(buffer.text(), "");
    widgets::edit(&mut buffer, "yank");
    assert_eq!(buffer.text(), "first ");
    widgets::edit(&mut buffer, "yank-pop");
    assert_eq!(buffer.text(), "second");
    widgets::edit(&mut buffer, "yank-pop");
    assert_eq!(buffer.text(), "first ");
    // After something else, there is nothing to replace.
    widgets::edit(&mut buffer, "beginning-of-line");
    widgets::edit(&mut buffer, "yank-pop");
    assert_eq!(buffer.text(), "first ");
}

#[test]
fn swapping_needs_two_characters() {
    let mut buffer = Buffer::default();
    buffer.set("a");
    widgets::edit(&mut buffer, "transpose-chars");
    buffer.insert("b");
    assert_eq!(buffer.text(), "ab");
    widgets::edit(&mut buffer, "transpose-chars");
    assert_eq!(buffer.text(), "ba");
}

#[test]
fn kills_in_a_row_make_one_text() {
    let mut buffer = Buffer::default();
    buffer.set("one two three");
    widgets::edit(&mut buffer, "backward-kill-word");
    widgets::edit(&mut buffer, "backward-kill-word");
    widgets::edit(&mut buffer, "beginning-of-line");
    widgets::edit(&mut buffer, "kill-word");
    assert_eq!(buffer.text(), " ");
    widgets::edit(&mut buffer, "yank");
    assert_eq!(buffer.text(), "one ");
    widgets::edit(&mut buffer, "yank-pop");
    assert_eq!(buffer.text(), "two three ");
}

#[test]
fn letters_change_case_and_words_are_copied() {
    let mut buffer = Buffer::default();
    buffer.set("hello wORLD again");
    buffer.start();
    buffer.change_case(Case::Upper);
    buffer.change_case(Case::Capitalized);
    buffer.change_case(Case::Lower);
    assert_eq!(buffer.text(), "HELLO World again");
    buffer.set("cp 'a file' ");
    widgets::edit(&mut buffer, "copy-prev-shell-word");
    assert_eq!(buffer.text(), "cp 'a file' 'a file'");
    assert_eq!(
        widgets::shell_words("a 'b c' d\\ e \"f g\""),
        [0..1, 2..7, 8..12, 13..18]
    );
    assert!(!widgets::edit(&mut buffer, "no-such-widget"));
}

#[test]
fn the_cursor_moves_and_text_is_killed_and_yanked() {
    let mut buffer = Buffer::default();
    buffer.set("git commit --amend");
    buffer.kill_blank_word_back();
    assert_eq!(buffer.text(), "git commit ");
    buffer.home();
    buffer.yank();
    assert_eq!(buffer.text(), "--amendgit commit ");
    buffer.word_right();
    buffer.kill_to_end();
    assert_eq!(buffer.text(), "--amendgit");
    buffer.kill_word_back();
    assert_eq!(buffer.text(), "--");
    buffer.insert("ab");
    buffer.transpose();
    assert_eq!(buffer.text(), "--ba");
    buffer.left();
    buffer.delete_back();
    buffer.delete_forward();
    assert_eq!(buffer.text(), "--");
}

#[test]
fn the_cursor_moves_between_lines() {
    let mut buffer = Buffer::default();
    buffer.set("for x in a\ndo echo\ndone");
    assert!(buffer.line_up());
    assert_eq!(buffer.cursor(), "for x in a\ndo e".len());
    assert!(buffer.line_up());
    assert!(!buffer.line_up());
    buffer.end();
    assert_eq!(buffer.cursor(), "for x in a".len());
    assert!(buffer.line_down());
    assert!(buffer.line_down());
    assert!(!buffer.line_down());
    assert_eq!(buffer.cursor(), buffer.text().len());
    buffer.home();
    buffer.kill_to_end();
    buffer.delete_back();
    assert_eq!(buffer.text(), "for x in a\ndo echo");
}

#[test]
fn a_mark_drawn_over_a_letter_goes_with_it() {
    let mut buffer = Buffer::default();
    buffer.set("e\u{301}x");
    buffer.left();
    buffer.left();
    assert_eq!(buffer.cursor(), 0);
    buffer.right();
    assert_eq!(buffer.cursor(), "e\u{301}".len());
    buffer.delete_back();
    assert_eq!(buffer.text(), "x");
}

#[test]
fn text_wraps_at_the_width_of_the_screen() {
    let place = |text: &str, cols: usize| {
        let mut position = Position::default();
        for character in text.chars() {
            position.advance(character, cols);
        }
        position
    };
    assert_eq!(place("abc", 10), Position { row: 0, col: 3 });
    // A full row holds the cursor until the next character comes.
    assert_eq!(place("abcde", 5), Position { row: 0, col: 5 });
    assert_eq!(place("abcde", 5).settled(5), Position { row: 1, col: 0 });
    assert_eq!(place("abcdef", 5), Position { row: 1, col: 1 });
    assert_eq!(place("abcde\n", 5), Position { row: 1, col: 0 });
    // A wide character that does not fit goes to the next row whole.
    assert_eq!(place("abcd\u{3042}", 5), Position { row: 1, col: 2 });
    assert_eq!(place("\u{3042}\u{3044}", 80), Position { row: 0, col: 4 });
}

#[test]
fn colors_in_a_prompt_take_no_room() {
    let prompt = Prompt::new("\u{1}\u{1b}[31m\u{2}red\u{1b}[0m \u{1b}]0;title\u{7}$ \nnext> ");
    assert_eq!(prompt.shown, "red $ \nnext> ");
    assert_eq!(
        prompt.written,
        "\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}$ \u{1b}[K\r\nnext> "
    );
}

#[derive(Debug, Clone)]
enum Edit {
    Insert(String),
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    WordLeft,
    WordRight,
    DeleteBack,
    DeleteForward,
    KillToEnd,
    KillToStart,
    KillBlankWord,
    KillWordBack,
    KillWordForward,
    Yank,
    Transpose,
    Widget(&'static str),
    Cursor(usize),
    Upper,
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        "[a-c \u{3042}\u{301}\n_.]{0,4}".prop_map(Edit::Insert),
        Just(Edit::Left),
        Just(Edit::Right),
        Just(Edit::Home),
        Just(Edit::End),
        Just(Edit::Up),
        Just(Edit::Down),
        Just(Edit::WordLeft),
        Just(Edit::WordRight),
        Just(Edit::DeleteBack),
        Just(Edit::DeleteForward),
        Just(Edit::KillToEnd),
        Just(Edit::KillToStart),
        Just(Edit::KillBlankWord),
        Just(Edit::KillWordBack),
        Just(Edit::KillWordForward),
        Just(Edit::Yank),
        Just(Edit::Transpose),
        prop::sample::select(vec![
            "forward-word",
            "kill-whole-line",
            "kill-buffer",
            "yank-pop",
            "capitalize-word",
            "copy-prev-shell-word",
            "backward-kill-word",
        ])
        .prop_map(Edit::Widget),
        (0_usize..40).prop_map(Edit::Cursor),
        Just(Edit::Upper),
    ]
}

proptest! {
    #[test]
    fn any_notation_of_keys_is_read(notation in proptest::collection::vec(any::<u8>(), 0..24)) {
        let keys = parse_keys(&notation);
        prop_assert_eq!(parse_keys(show_keys(&keys).as_bytes()), keys);
    }

    #[test]
    fn the_cursor_stays_between_characters(edits in proptest::collection::vec(edit(), 0..40)) {
        let mut buffer = Buffer::default();
        for edit in edits {
            match edit {
                Edit::Insert(text) => buffer.insert(&text),
                Edit::Left => { buffer.left(); }
                Edit::Right => { buffer.right(); }
                Edit::Home => buffer.home(),
                Edit::End => buffer.end(),
                Edit::Up => { buffer.line_up(); }
                Edit::Down => { buffer.line_down(); }
                Edit::WordLeft => buffer.word_left(),
                Edit::WordRight => buffer.word_right(),
                Edit::DeleteBack => buffer.delete_back(),
                Edit::DeleteForward => buffer.delete_forward(),
                Edit::KillToEnd => buffer.kill_to_end(),
                Edit::KillToStart => buffer.kill_to_start(),
                Edit::KillBlankWord => buffer.kill_blank_word_back(),
                Edit::KillWordBack => buffer.kill_word_back(),
                Edit::KillWordForward => buffer.kill_word_forward(),
                Edit::Yank => buffer.yank(),
                Edit::Transpose => buffer.transpose(),
                Edit::Widget(name) => { widgets::edit(&mut buffer, name); }
                Edit::Cursor(cursor) => buffer.set_cursor(cursor),
                Edit::Upper => buffer.change_case(Case::Upper),
            }
            prop_assert!(buffer.text().is_char_boundary(buffer.cursor()));
        }
    }

    #[test]
    fn the_column_never_passes_the_width(text in "[a-c\u{3042}\n\u{301}]{0,60}", cols in 2_usize..12) {
        let mut position = Position::default();
        for character in text.chars() {
            position.advance(character, cols);
            prop_assert!(position.col <= cols);
        }
    }
}
