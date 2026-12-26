//! Field splitting (POSIX 2.6.5).

/// The field separators in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ifs {
    /// For each byte, what it does when it appears in text being split.
    roles: [Role; 256],
    first: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Text,
    /// A space, tab or line break in `IFS`: runs of them separate fields.
    Blank,
    /// Any other character in `IFS`: each one ends a field.
    Delimiter,
}

/// A piece of split text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'t> {
    /// Text that belongs to the current field.
    Text(&'t [u8]),
    /// Blank separators: the current field ends here, if there is one.
    Gap,
    /// A non-blank separator: the current field ends here, and is a field even if empty.
    Delimiter,
}

impl Default for Ifs {
    /// The separators used when `IFS` is unset: space, tab and line break.
    fn default() -> Self {
        Ifs::new(b" \t\n")
    }
}

impl Ifs {
    /// Creates the separators from the value of `IFS`.
    #[must_use]
    pub fn new(value: &[u8]) -> Self {
        let mut roles = [Role::Text; 256];
        for &byte in value {
            roles[usize::from(byte)] = if matches!(byte, b' ' | b'\t' | b'\n') {
                Role::Blank
            } else {
                Role::Delimiter
            };
        }
        Ifs {
            roles,
            first: value.first().copied(),
        }
    }

    /// The first separator, which joins the words of `"$*"`. `None` when `IFS` is empty.
    #[must_use]
    pub fn first(&self) -> Option<u8> {
        self.first
    }

    /// Returns whether there are no separators, so that nothing is split.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    /// Returns whether `byte` is a separator.
    #[must_use]
    pub fn contains(&self, byte: u8) -> bool {
        self.roles[usize::from(byte)] != Role::Text
    }

    /// Returns whether `byte` is a blank separator.
    #[must_use]
    pub fn is_blank(&self, byte: u8) -> bool {
        self.roles[usize::from(byte)] == Role::Blank
    }

    /// Divides `text` and passes the pieces to `emit`, in order.
    ///
    /// Blanks next to a non-blank separator are part of that separator.
    pub fn split<'t>(&self, text: &'t [u8], mut emit: impl FnMut(Piece<'t>)) {
        let mut index = 0;
        while index < text.len() {
            let start = index;
            while index < text.len() && self.roles[usize::from(text[index])] == Role::Text {
                index += 1;
            }
            if index > start {
                emit(Piece::Text(&text[start..index]));
            }
            if index == text.len() {
                break;
            }
            let mut delimiter = false;
            while index < text.len() {
                match self.roles[usize::from(text[index])] {
                    Role::Blank => {}
                    Role::Delimiter if !delimiter => delimiter = true,
                    // A second non-blank separator ends a field of its own.
                    Role::Text | Role::Delimiter => break,
                }
                index += 1;
            }
            emit(if delimiter {
                Piece::Delimiter
            } else {
                Piece::Gap
            });
        }
    }

    /// Splits `text` into whole fields, as for a word that is one unquoted expansion.
    #[must_use]
    pub fn fields<'t>(&self, text: &'t [u8]) -> Vec<&'t [u8]> {
        let mut fields = Vec::new();
        let mut current: Option<&[u8]> = None;
        self.split(text, |piece| match piece {
            Piece::Text(text) => current = Some(text),
            Piece::Gap => fields.extend(current.take()),
            Piece::Delimiter => fields.push(current.take().unwrap_or_default()),
        });
        fields.extend(current);
        fields
    }
}
