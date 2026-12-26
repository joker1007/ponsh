//! Brace expansion: `a{b,c}d` and `{1..5}`.
//!
//! Brace expansion works on a word before anything else is expanded. The word is given as a
//! sequence of [`Unit`]s: the bytes of its unquoted literal text, in which braces and commas
//! have their meaning, and opaque units for everything else.

/// One unit of a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A byte of unquoted literal text.
    Byte(u8),
    /// Anything else, identified by a number of the caller's choosing: a quoted string, a
    /// substitution, an escaped character.
    Opaque(usize),
}

/// How many words one expansion may produce before it is cut short.
const MAX_WORDS: usize = 1 << 20;

/// Returns the words `word` expands to, or `None` when it has nothing to expand.
#[must_use]
pub fn expand(word: &[Unit]) -> Option<Vec<Vec<Unit>>> {
    let mut words = Vec::new();
    expand_into(word, &mut words).then_some(words)
}

/// Appends the expansions of `word` and returns whether it had anything to expand.
fn expand_into(word: &[Unit], words: &mut Vec<Vec<Unit>>) -> bool {
    let mut search = 0;
    while let Some(open) = find(word, search, b'{') {
        // A brace after a dollar belongs to a parameter expansion the parser did not
        // recognize.
        let dollar = open > 0 && word[open - 1] == Unit::Byte(b'$');
        if !dollar && let Some((bodies, close)) = alternatives(word, open) {
            let (prefix, suffix) = (&word[..open], &word[close + 1..]);
            let mut tails = Vec::new();
            if !expand_into(suffix, &mut tails) {
                tails.push(suffix.to_vec());
            }
            for body in &bodies {
                let mut inner = Vec::new();
                if !expand_into(body, &mut inner) {
                    inner.push(body.clone());
                }
                for middle in &inner {
                    for tail in &tails {
                        if words.len() >= MAX_WORDS {
                            return true;
                        }
                        words.push([prefix, middle, tail].concat());
                    }
                }
            }
            return true;
        }
        search = open + 1;
    }
    false
}

fn find(word: &[Unit], from: usize, byte: u8) -> Option<usize> {
    (from..word.len()).find(|&index| word[index] == Unit::Byte(byte))
}

/// Parses the brace expression that opens at `open`. Returns what it stands for and the
/// index of its closing brace, or `None` if it is not a brace expression.
fn alternatives(word: &[Unit], open: usize) -> Option<(Vec<Vec<Unit>>, usize)> {
    let mut depth = 0_u32;
    let mut commas = Vec::new();
    let mut close = None;
    for (index, unit) in word.iter().enumerate().skip(open + 1) {
        match unit {
            Unit::Byte(b'{') => depth += 1,
            Unit::Byte(b'}') if depth == 0 => {
                close = Some(index);
                break;
            }
            Unit::Byte(b'}') => depth -= 1,
            Unit::Byte(b',') if depth == 0 => commas.push(index),
            _ => {}
        }
    }
    let close = close?;
    if commas.is_empty() {
        let text: Option<Vec<u8>> = word[open + 1..close]
            .iter()
            .map(|unit| match unit {
                Unit::Byte(byte) => Some(*byte),
                Unit::Opaque(_) => None,
            })
            .collect();
        let items = sequence(&text?)?;
        let bodies = items
            .into_iter()
            .map(|item| item.into_iter().map(Unit::Byte).collect())
            .collect();
        return Some((bodies, close));
    }
    let mut bodies = Vec::with_capacity(commas.len() + 1);
    let mut start = open + 1;
    for end in commas.into_iter().chain([close]) {
        bodies.push(word[start..end].to_vec());
        start = end + 1;
    }
    Some((bodies, close))
}

/// The values from `low` to `high` in steps of `step`, counting down if `high` is lower.
fn steps(low: i64, high: i64, step: i64) -> impl Iterator<Item = i64> {
    let mut next = Some(low);
    std::iter::from_fn(move || {
        let value = next?;
        next = if low <= high {
            value.checked_add(step).filter(|&next| next <= high)
        } else {
            value.checked_sub(step).filter(|&next| next >= high)
        };
        Some(value)
    })
}

/// Expands the inside of `{x..y}` or `{x..y..step}`.
fn sequence(text: &[u8]) -> Option<Vec<Vec<u8>>> {
    let text = std::str::from_utf8(text).ok()?;
    let mut parts = text.split("..");
    let (first, last) = (parts.next()?, parts.next()?);
    let step = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let step: i64 = match step {
        Some(step) => step.parse().ok()?,
        None => 1,
    };
    let step = step.checked_abs().filter(|&step| step != 0).unwrap_or(1);
    if let (Ok(low), Ok(high)) = (first.parse::<i64>(), last.parse::<i64>()) {
        let padded = |number: &str| {
            let digits = number.trim_start_matches(['-', '+']);
            digits.len() > 1 && digits.starts_with('0')
        };
        let width = if padded(first) || padded(last) {
            first.len().max(last.len())
        } else {
            0
        };
        let count = (high.abs_diff(low) / step.unsigned_abs()).checked_add(1)?;
        if usize::try_from(count).ok()? > MAX_WORDS {
            return None;
        }
        let item = |value: i64| {
            if value < 0 {
                let width = width.saturating_sub(1);
                format!("-{:0width$}", value.unsigned_abs()).into_bytes()
            } else {
                format!("{value:0width$}").into_bytes()
            }
        };
        return Some(steps(low, high, step).map(item).collect());
    }
    let single = |text: &str| match text.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => Some(i64::from(*letter)),
        _ => None,
    };
    let (low, high) = (single(first)?, single(last)?);
    steps(low, high, step)
        .map(|value| u8::try_from(value).ok().map(|letter| vec![letter]))
        .collect()
}
