//! The parts of the editor that need no terminal.

use ponsh_line::buffer::Buffer;
use ponsh_line::keys::{Decoder, Key};
use ponsh_line::layout::{Position, Prompt};
use proptest::prelude::*;

fn keys(bytes: &[u8]) -> Vec<Key> {
    Decoder::default().feed(bytes)
}

#[test]
fn plain_bytes_are_characters() {
    assert_eq!(keys(b"a"), [Key::Char('a')]);
    assert_eq!(
        keys("\u{3042}x".as_bytes()),
        [Key::Char('\u{3042}'), Key::Char('x')]
    );
    assert_eq!(
        keys(b"\r\t\x7f\x01\x1f"),
        [
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Ctrl('a'),
            Key::Ctrl('_')
        ]
    );
}

#[test]
fn control_sequences_are_keys() {
    assert_eq!(
        keys(b"\x1b[A\x1b[B\x1b[C\x1b[D"),
        [Key::Up, Key::Down, Key::Right, Key::Left]
    );
    assert_eq!(
        keys(b"\x1bOA\x1b[H\x1b[F\x1b[3~\x1b[1~"),
        [Key::Up, Key::Home, Key::End, Key::Delete, Key::Home]
    );
    assert_eq!(keys(b"\x1b[1;5C\x1b[1;3D"), [Key::WordRight, Key::WordLeft]);
    assert_eq!(keys(b"\x1bb\x1b\x7f"), [Key::Alt('b'), Key::AltBackspace]);
    // A sequence that means nothing is dropped whole.
    assert_eq!(keys(b"\x1b[99~x"), [Key::Char('x')]);
}

#[test]
fn a_key_split_over_two_reads_is_one_key() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.feed(b"\x1b["), []);
    assert_eq!(decoder.feed(b"A"), [Key::Up]);
    let wide = "\u{3042}".as_bytes();
    assert_eq!(decoder.feed(&wide[..1]), []);
    assert_eq!(decoder.feed(&wide[1..]), [Key::Char('\u{3042}')]);
}

#[test]
fn pasted_text_is_one_key_with_line_feeds() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.feed(b"\x1b[200~echo a\recho"), []);
    assert_eq!(
        decoder.feed(b" b\x1b[201~z"),
        [Key::Paste("echo a\necho b".to_owned()), Key::Char('z')]
    );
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
        "\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}$ \r\nnext> "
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
    ]
}

proptest! {
    #[test]
    fn no_bytes_make_the_decoder_panic(chunks in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..12), 0..8)) {
        let mut decoder = Decoder::default();
        for chunk in &chunks {
            decoder.feed(chunk);
        }
    }

    #[test]
    fn typed_text_arrives_whole_however_it_is_split(text in "[^\\p{Cc}]{0,20}", cut in 0_usize..64) {
        let bytes = text.as_bytes();
        let cut = cut.min(bytes.len());
        let mut decoder = Decoder::default();
        let mut keys = decoder.feed(&bytes[..cut]);
        keys.extend(decoder.feed(&bytes[cut..]));
        let typed: Vec<Key> = text.chars().map(Key::Char).collect();
        prop_assert_eq!(keys, typed);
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
