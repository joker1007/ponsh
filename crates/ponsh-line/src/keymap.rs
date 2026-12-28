//! Which keys do what: the byte sequences a terminal sends, and the widgets they run.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What a key sequence is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// A widget, by its name.
    Widget(String),
    /// Bytes that are read as if they were typed.
    Text(Vec<u8>),
}

/// What a keymap knows of the bytes read so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup<'a> {
    /// Nothing starts with them.
    Unbound,
    /// A longer sequence starts with them.
    Prefix,
    /// They are bound, and nothing longer starts with them.
    Bound(&'a Binding),
    /// They are bound, and a longer sequence starts with them too.
    Ambiguous(&'a Binding),
}

/// The bindings of key sequences.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    bindings: BTreeMap<Vec<u8>, Binding>,
}

/// The bindings of [`Keymap::emacs`], in the notation of [`parse_keys`].
const EMACS: &[(&str, &str)] = &[
    ("^A", "beginning-of-line"),
    ("^B", "backward-char"),
    ("^C", "send-break"),
    ("^D", "delete-char-or-list"),
    ("^E", "end-of-line"),
    ("^F", "forward-char"),
    ("^G", "send-break"),
    ("^H", "backward-delete-char"),
    ("^?", "backward-delete-char"),
    ("^I", "expand-or-complete"),
    ("^J", "accept-line"),
    ("^M", "accept-line"),
    ("^K", "kill-line"),
    ("^L", "clear-screen"),
    ("^N", "down-line-or-history"),
    ("^P", "up-line-or-history"),
    ("^R", "history-incremental-search-backward"),
    ("^T", "transpose-chars"),
    ("^U", "kill-whole-line"),
    ("^V", "quoted-insert"),
    ("^W", "backward-kill-word"),
    ("^Y", "yank"),
    ("^_", "undo"),
    ("^X^U", "undo"),
    ("^X^E", "edit-command-line"),
    (" ", "magic-space"),
    ("^[b", "backward-word"),
    ("^[f", "forward-word"),
    ("^[d", "kill-word"),
    ("^[^?", "backward-kill-word"),
    ("^[^H", "backward-kill-word"),
    ("^[y", "yank-pop"),
    ("^[c", "capitalize-word"),
    ("^[u", "up-case-word"),
    ("^[l", "down-case-word"),
    ("^[.", "insert-last-word"),
    ("^[_", "insert-last-word"),
    ("^[<", "beginning-of-buffer-or-history"),
    ("^[>", "end-of-buffer-or-history"),
    ("^[^M", "self-insert-unmeta"),
    ("^[[A", "up-line-or-beginning-search"),
    ("^[OA", "up-line-or-beginning-search"),
    ("^[[B", "down-line-or-beginning-search"),
    ("^[OB", "down-line-or-beginning-search"),
    ("^[[C", "forward-char"),
    ("^[OC", "forward-char"),
    ("^[[D", "backward-char"),
    ("^[OD", "backward-char"),
    ("^[[H", "beginning-of-line"),
    ("^[OH", "beginning-of-line"),
    ("^[[1~", "beginning-of-line"),
    ("^[[7~", "beginning-of-line"),
    ("^[[F", "end-of-line"),
    ("^[OF", "end-of-line"),
    ("^[[4~", "end-of-line"),
    ("^[[8~", "end-of-line"),
    ("^[[3~", "delete-char"),
    ("^[[3;5~", "kill-word"),
    ("^[[1;5C", "forward-word"),
    ("^[[1;3C", "forward-word"),
    ("^[[1;5D", "backward-word"),
    ("^[[1;3D", "backward-word"),
    ("^[[Z", "reverse-menu-complete"),
    ("^[", "cancel-completion"),
    ("^[[200~", "bracketed-paste"),
];

impl Keymap {
    /// The bindings of emacs, as zsh has them, with the sequences that terminals send for
    /// the keys that have no letter.
    #[must_use]
    pub fn emacs() -> Self {
        let mut keymap = Keymap::default();
        for (keys, widget) in EMACS {
            let widget = Binding::Widget((*widget).to_owned());
            keymap.bind(&parse_keys(keys.as_bytes()), widget);
        }
        keymap
    }

    /// Binds `keys`. An empty sequence is bound to nothing.
    pub fn bind(&mut self, keys: &[u8], binding: Binding) {
        if !keys.is_empty() {
            self.bindings.insert(keys.to_vec(), binding);
        }
    }

    /// Removes the binding of `keys`. Returns whether there was one.
    pub fn unbind(&mut self, keys: &[u8]) -> bool {
        self.bindings.remove(keys).is_some()
    }

    /// The binding of exactly `keys`.
    #[must_use]
    pub fn get(&self, keys: &[u8]) -> Option<&Binding> {
        self.bindings.get(keys)
    }

    /// What is known of `keys`, read so far.
    #[must_use]
    pub fn lookup(&self, keys: &[u8]) -> Lookup<'_> {
        let from = (std::ops::Bound::Included(keys), std::ops::Bound::Unbounded);
        let mut from = self.bindings.range::<[u8], _>(from);
        let (bound, next) = match from.next() {
            Some((found, binding)) if found == keys => (Some(binding), from.next()),
            first => (None, first),
        };
        let longer = next.is_some_and(|(found, _)| found.starts_with(keys));
        match (bound, longer) {
            (Some(binding), true) => Lookup::Ambiguous(binding),
            (Some(binding), false) => Lookup::Bound(binding),
            (None, true) => Lookup::Prefix,
            (None, false) => Lookup::Unbound,
        }
    }

    /// The bindings, in the order of their keys.
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &Binding)> {
        self.bindings
            .iter()
            .map(|(keys, binding)| (keys.as_slice(), binding))
    }
}

/// The byte that the control key makes of `byte`.
fn control(byte: u8) -> u8 {
    if byte == b'?' {
        0x7f
    } else {
        byte.to_ascii_uppercase() ^ 0x40
    }
}

/// Reads the digits at the start of `text`, at most `most` of them, in `radix`. Returns the
/// number and how many digits it had.
fn number(text: &[u8], most: usize, radix: u32) -> (u8, usize) {
    let digits = text
        .iter()
        .take(most)
        .take_while(|&&digit| char::from(digit).is_digit(radix))
        .count();
    let value = text[..digits].iter().fold(0_u32, |value, &digit| {
        value * radix + char::from(digit).to_digit(radix).unwrap_or(0)
    });
    (value.to_le_bytes()[0], digits)
}

/// Reads a key sequence as `bindkey` of zsh writes it: `^X` is control-X, `^?` is delete,
/// `\e` or `\E` escape, `\C-x` control-X, `\M-x` escape and then x, and `\n`, `\t`, `\r`,
/// `\\`, `\xHH` and `\NNN` are as in C.
#[must_use]
pub fn parse_keys(notation: &[u8]) -> Vec<u8> {
    let mut keys = Vec::with_capacity(notation.len());
    let mut rest = notation;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match (byte, rest) {
            (b'^', [next, after @ ..]) | (b'\\', [b'C', b'-', next, after @ ..]) => {
                keys.push(control(*next));
                rest = after;
            }
            (b'\\', [b'e' | b'E', after @ ..] | [b'M', b'-', after @ ..]) => {
                keys.push(0x1b);
                rest = after;
            }
            (b'\\', [b'n', after @ ..]) => {
                keys.push(b'\n');
                rest = after;
            }
            (b'\\', [b't', after @ ..]) => {
                keys.push(b'\t');
                rest = after;
            }
            (b'\\', [b'r', after @ ..]) => {
                keys.push(b'\r');
                rest = after;
            }
            (b'\\', [b'x', after @ ..]) => {
                let (value, digits) = number(after, 2, 16);
                keys.push(value);
                rest = &after[digits..];
            }
            (b'\\', [b'0'..=b'7', ..]) => {
                let (value, digits) = number(rest, 3, 8);
                keys.push(value);
                rest = &rest[digits..];
            }
            (b'\\', [next, after @ ..]) => {
                keys.push(*next);
                rest = after;
            }
            _ => keys.push(byte),
        }
    }
    keys
}

/// Writes a key sequence the way [`parse_keys`] reads it.
#[must_use]
pub fn show_keys(keys: &[u8]) -> String {
    let mut shown = String::with_capacity(keys.len() * 2);
    for &byte in keys {
        match byte {
            0x7f => shown.push_str("^?"),
            0..=0x1f => {
                shown.push('^');
                shown.push(char::from(byte ^ 0x40));
            }
            b'^' | b'\\' => {
                shown.push('\\');
                shown.push(char::from(byte));
            }
            0x80.. => {
                let _ = write!(shown, "\\x{byte:02X}");
            }
            _ => shown.push(char::from(byte)),
        }
    }
    shown
}
