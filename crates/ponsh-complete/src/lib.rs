//! The parts of completion that need no shell: what a candidate is, which candidates fit
//! what was typed, which word of a line is being completed, how the answers of carapace
//! are read, and how a menu of candidates is laid out.

pub mod bash;
pub mod carapace;
pub mod colors;
pub mod json;
pub mod matcher;
pub mod menu;
pub mod parse;

/// What follows a candidate that was put into the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum End {
    /// A blank: the word is finished.
    #[default]
    Space,
    /// Nothing: the word can go on, as after a directory.
    Open,
}

/// Something the word being completed can become.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidate {
    /// The word, as it is meant: without quoting.
    pub value: String,
    /// What the menu shows for it.
    pub display: String,
    /// What it is, in a few words. May be empty.
    pub description: String,
    /// The group it is listed in. May be empty.
    pub tag: String,
    /// The parameters of the control sequence for its color. May be empty.
    pub style: String,
    /// What follows it in the line.
    pub end: End,
}

impl Candidate {
    /// A candidate that is shown as it is spelled.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        Candidate {
            display: value.clone(),
            value,
            ..Candidate::default()
        }
    }

    /// The same candidate with the description `description`.
    #[must_use]
    pub fn described(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// The same candidate in the group `tag`.
    #[must_use]
    pub fn tagged(mut self, tag: impl Into<String>) -> Self {
        self.tag = tag.into();
        self
    }
}

/// How a candidate is written into the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quoting {
    /// So that the shell reads it as one word that says just that.
    #[default]
    Shell,
    /// The same, but a tilde at its start stays the home directory it was typed as.
    ShellAfterTilde,
    /// The same, but this many bytes at its start are a reference to a variable, which
    /// stays the reference it was typed as.
    ShellAfterReference(usize),
    /// As it is: whoever made the candidates has quoted them.
    Plain,
}

/// What the word before the cursor can become.
#[derive(Debug, Clone, Default)]
pub struct Completion {
    /// Where in the line the text starts that a candidate takes the place of.
    pub start: usize,
    /// How a candidate is written into the line.
    pub quoting: Quoting,
    /// The candidates, in the order they are listed.
    pub candidates: Vec<Candidate>,
}

impl Completion {
    /// `value` as it is written into the line.
    #[must_use]
    pub fn written(&self, value: &str) -> String {
        match self.quoting {
            Quoting::Shell => parse::quote(value, parse::Tilde::Literal),
            Quoting::ShellAfterTilde => parse::quote(value, parse::Tilde::Home),
            Quoting::ShellAfterReference(length) => match value.split_at_checked(length) {
                Some((reference, rest)) => {
                    format!("{reference}{}", parse::quote(rest, parse::Tilde::Literal))
                }
                None => parse::quote(value, parse::Tilde::Literal),
            },
            Quoting::Plain => value.to_owned(),
        }
    }
}

/// The longest text that all of `values` start with.
#[must_use]
pub fn common_prefix<'a>(mut values: impl Iterator<Item = &'a str>) -> &'a str {
    let Some(first) = values.next() else {
        return "";
    };
    let mut length = first.len();
    for value in values {
        let same = first
            .char_indices()
            .zip(value.chars())
            .find(|((_, ours), theirs)| ours != theirs)
            .map_or(first.len().min(value.len()), |((offset, _), _)| offset);
        length = length.min(same);
    }
    &first[..length]
}
