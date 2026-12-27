//! Matching text against compiled patterns.

use crate::parse::{Class, ClassItem, GroupKind, NamedClass, Node, boundaries, decode};

/// Returns whether the whole of `text` matches `nodes`.
pub(crate) fn matches(nodes: &[Node], text: &[u8], ignore_case: bool) -> bool {
    if nodes.iter().any(|node| matches!(node, Node::Group(..))) {
        with_groups(nodes, text, ignore_case)
    } else {
        without_groups(nodes, text, ignore_case)
    }
}

/// Matches a pattern that has no groups, in time proportional to pattern times text.
///
/// When a `*` fails to match the rest, only the latest `*` needs to take one more character:
/// an earlier one taking more could not help, because the latest can take anything it left.
fn without_groups(nodes: &[Node], text: &[u8], ignore_case: bool) -> bool {
    let (mut node, mut offset) = (0, 0);
    // The node after the latest `*` and the offset it was last tried at.
    let mut retry: Option<(usize, usize)> = None;
    loop {
        match nodes.get(node) {
            Some(Node::AnyString) => {
                node += 1;
                if node == nodes.len() {
                    return true;
                }
                retry = Some((node, offset));
                continue;
            }
            Some(single) if offset < text.len() => {
                let (character, length) = decode(&text[offset..]);
                if matches_char(single, character, ignore_case) {
                    node += 1;
                    offset += length;
                    continue;
                }
            }
            None if offset == text.len() => return true,
            _ => {}
        }
        match retry {
            Some((after_star, tried)) if tried < text.len() => {
                let next = tried + decode(&text[tried..]).1;
                retry = Some((after_star, next));
                node = after_star;
                offset = next;
            }
            _ => return false,
        }
    }
}

/// Which of the prefixes of a text that match is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extent {
    Shortest,
    Longest,
}

/// The most nodes of a pattern whose places fit the set that `prefix` keeps.
pub(crate) const MOST_PLACES: usize = 127;

/// The length of a prefix of `text` that matches `nodes`, which have no groups and are at
/// most [`MOST_PLACES`].
///
/// The text is read once, with the set of the places in the pattern that what was read so
/// far can have led to; the prefix read so far matches when the end of the pattern is one
/// of them. It stops where no place is left, so a text that does not start like the
/// pattern costs a character or two.
pub(crate) fn prefix(
    nodes: &[Node],
    text: &[u8],
    ignore_case: bool,
    extent: Extent,
) -> Option<usize> {
    debug_assert!(nodes.len() <= MOST_PLACES, "{} nodes", nodes.len());
    let place = |index: usize| 1_u128 << index;
    let end = place(nodes.len());
    let stars = nodes.iter().enumerate().fold(0, |stars, (index, node)| {
        if matches!(node, Node::AnyString) {
            stars | place(index)
        } else {
            stars
        }
    });
    // A `*` may stand for nothing: the place after it is reached with it.
    let with_empty_stars = |mut places: u128| {
        let mut reached = places & stars;
        while reached != 0 {
            let after = reached << 1;
            reached = after & !places & stars;
            places |= after;
        }
        places
    };
    let mut places = with_empty_stars(place(0));
    let mut offset = 0;
    let mut longest = None;
    loop {
        if places & end != 0 {
            if extent == Extent::Shortest {
                return Some(offset);
            }
            longest = Some(offset);
        }
        if offset == text.len() || places == 0 {
            return longest;
        }
        // A `*` at the end of the pattern takes whatever is left.
        if places & stars & (end >> 1) != 0 {
            return Some(text.len());
        }
        let (character, length) = decode(&text[offset..]);
        // A `*` takes the character and stays; anything else takes it and moves on.
        let mut next = places & stars;
        let mut single = places & !stars & !end;
        while single != 0 {
            let index = single.trailing_zeros() as usize;
            single &= single - 1;
            if matches_char(&nodes[index], character, ignore_case) {
                next |= place(index + 1);
            }
        }
        places = with_empty_stars(next);
        offset += length;
    }
}

/// Matches a pattern with groups by trying every way to divide the text.
fn with_groups(nodes: &[Node], text: &[u8], ignore_case: bool) -> bool {
    let Some((first, rest)) = nodes.split_first() else {
        return text.is_empty();
    };
    let rest_matches = |from: usize| with_groups(rest, &text[from..], ignore_case);
    match first {
        Node::AnyString => boundaries(text).any(rest_matches),
        Node::Group(kind, alternatives) => {
            let one = |part: &[u8]| {
                alternatives
                    .iter()
                    .any(|alternative| with_groups(alternative, part, ignore_case))
            };
            // The group again, followed by the rest: for the kinds that repeat.
            let again = |from: usize| {
                let repeat = Node::Group(GroupKind::ZeroOrMore, alternatives.clone());
                let mut repeated = vec![repeat];
                repeated.extend_from_slice(rest);
                with_groups(&repeated, &text[from..], ignore_case)
            };
            match kind {
                GroupKind::One => {
                    boundaries(text).any(|end| one(&text[..end]) && rest_matches(end))
                }
                GroupKind::Optional => {
                    rest_matches(0)
                        || boundaries(text).any(|end| one(&text[..end]) && rest_matches(end))
                }
                GroupKind::ZeroOrMore => {
                    rest_matches(0)
                        || boundaries(text).any(|end| end > 0 && one(&text[..end]) && again(end))
                }
                GroupKind::OneOrMore => boundaries(text)
                    .any(|end| one(&text[..end]) && (rest_matches(end) || end > 0 && again(end))),
                GroupKind::Not => {
                    boundaries(text).any(|end| !one(&text[..end]) && rest_matches(end))
                }
            }
        }
        single => {
            if text.is_empty() {
                return false;
            }
            let (character, length) = decode(text);
            matches_char(single, character, ignore_case) && rest_matches(length)
        }
    }
}

fn fold(character: u32) -> u32 {
    char::from_u32(character).map_or(character, |character| {
        let mut lower = character.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some(single), None) => u32::from(single),
            _ => u32::from(character),
        }
    })
}

fn matches_char(node: &Node, character: u32, ignore_case: bool) -> bool {
    match node {
        Node::Literal(literal) => {
            *literal == character || ignore_case && fold(*literal) == fold(character)
        }
        Node::AnyChar => true,
        Node::Class(class) => {
            let found = in_class(class, character)
                || ignore_case
                    && char::from_u32(character).is_some_and(|c| {
                        c.to_lowercase()
                            .chain(c.to_uppercase())
                            .any(|other| in_class(class, u32::from(other)))
                    });
            found != class.negated
        }
        Node::AnyString | Node::Group(..) => false,
    }
}

fn in_class(class: &Class, character: u32) -> bool {
    class.items.iter().any(|item| match *item {
        ClassItem::Range(low, high) => (low..=high).contains(&character),
        ClassItem::Named(named) => {
            char::from_u32(character).is_some_and(|character| in_named(named, character))
        }
    })
}

fn in_named(class: NamedClass, character: char) -> bool {
    match class {
        NamedClass::Alnum => character.is_alphanumeric(),
        NamedClass::Alpha => character.is_alphabetic(),
        NamedClass::Blank => matches!(character, ' ' | '\t'),
        NamedClass::Cntrl => character.is_control(),
        NamedClass::Digit => character.is_ascii_digit(),
        NamedClass::Graph => !character.is_control() && !character.is_whitespace(),
        NamedClass::Lower => character.is_lowercase(),
        NamedClass::Print => !character.is_control(),
        NamedClass::Punct => character.is_ascii_punctuation(),
        NamedClass::Space => character.is_whitespace(),
        NamedClass::Upper => character.is_uppercase(),
        NamedClass::Word => character.is_alphanumeric() || character == '_',
        NamedClass::Xdigit => character.is_ascii_hexdigit(),
    }
}
