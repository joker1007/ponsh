//! Which candidates fit what was typed. A candidate that starts with it comes before one
//! that only does so without regard to case, then one that holds it, then one that has
//! its characters in order.

/// How well a text fits what was typed; the smaller, the better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// It starts with it.
    Prefix,
    /// It starts with it if capitals and small letters are the same.
    PrefixAnyCase,
    /// It holds it, with capitals and small letters the same.
    Within,
    /// It has its characters in that order, with others between them.
    Scattered,
}

/// How `text` fits `typed`, if it does.
#[must_use]
pub fn fit(text: &str, typed: &str) -> Option<Fit> {
    if text.starts_with(typed) {
        return Some(Fit::Prefix);
    }
    let lower = |text: &str| -> Vec<char> { text.chars().flat_map(char::to_lowercase).collect() };
    let (text, typed) = (lower(text), lower(typed));
    if text.starts_with(&typed) {
        return Some(Fit::PrefixAnyCase);
    }
    if text
        .windows(typed.len().max(1))
        .any(|window| window == typed)
    {
        return Some(Fit::Within);
    }
    let mut wanted = typed.iter().peekable();
    for character in &text {
        if wanted.peek() == Some(&character) {
            wanted.next();
        }
    }
    wanted.peek().is_none().then_some(Fit::Scattered)
}

/// The indices of the texts that fit `typed` in the best way that any of them does: if
/// one starts with it, those that only hold it are left out. Their order is kept.
#[must_use]
pub fn best<'a>(texts: impl Iterator<Item = &'a str>, typed: &str) -> Vec<usize> {
    let fits: Vec<(usize, Fit)> = texts
        .enumerate()
        .filter_map(|(index, text)| Some((index, fit(text, typed)?)))
        .collect();
    let Some(best) = fits.iter().map(|(_, fit)| *fit).min() else {
        return Vec::new();
    };
    // Whether capitals count is a small matter: both kinds of start are kept together.
    let limit = if best == Fit::Prefix {
        Fit::PrefixAnyCase
    } else {
        best
    };
    let kept = fits.iter().filter(|(_, fit)| *fit <= limit);
    kept.map(|(index, _)| *index).collect()
}

/// The indices of the texts that fit `typed` at all, the best first, and in their own
/// order among those that fit equally well.
#[must_use]
pub fn ranked<'a>(texts: impl Iterator<Item = &'a str>, typed: &str) -> Vec<usize> {
    let mut fits: Vec<(Fit, usize)> = texts
        .enumerate()
        .filter_map(|(index, text)| Some((fit(text, typed)?, index)))
        .collect();
    fits.sort();
    fits.into_iter().map(|(_, index)| index).collect()
}
