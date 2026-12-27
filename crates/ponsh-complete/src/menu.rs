//! The menu of candidates: which of them are shown for what was typed since it opened,
//! which one is chosen, and the lines it is drawn as.

use std::fmt::Write as _;

use unicode_width::UnicodeWidthChar as _;

use crate::Candidate;
use crate::matcher;

/// The blanks between the columns of a menu.
const GAP: usize = 2;

/// A line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// The name of a group.
    Header(String),
    /// Candidates side by side, as indices into the shown ones.
    Items(Vec<usize>),
}

/// The styles a menu is drawn in, each as the parameters of the control sequence for it;
/// an empty one leaves the text as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MenuStyles {
    /// The candidate that is chosen. With no style here it would not show: it is then
    /// drawn in reverse.
    pub selected: String,
    /// What a candidate is, next to it.
    pub description: String,
    /// The name of a group of candidates, above them.
    pub group: String,
    /// The line that tells where in the list the menu is, and what it is narrowed to.
    pub status: String,
}

/// The style of the candidate that is chosen, unless another is asked for: reverse.
const SELECTED: &str = "7";

impl Default for MenuStyles {
    fn default() -> Self {
        MenuStyles {
            selected: SELECTED.to_owned(),
            description: "90".to_owned(),
            group: "1;90".to_owned(),
            status: "90".to_owned(),
        }
    }
}

/// Writes `text` in `style`.
fn styled(out: &mut String, style: &str, text: &str) {
    if style.is_empty() {
        out.push_str(text);
    } else {
        let _ = write!(out, "\x1b[{style}m{text}\x1b[0m");
    }
}

/// A menu of candidates.
#[derive(Debug, Clone, Default)]
pub struct Menu {
    styles: MenuStyles,
    candidates: Vec<Candidate>,
    /// The candidates that fit the filter, as indices, in the order they are listed.
    shown: Vec<usize>,
    /// Which of the shown ones is chosen.
    chosen: usize,
    filter: String,
    /// How wide the terminal was when the menu was last laid out.
    columns: usize,
}

/// `text` cut to `width` columns, and how many columns it then takes. Control characters
/// are left out.
fn fitted(text: &str, width: usize) -> (String, usize) {
    let mut cut = String::new();
    let mut used = 0;
    for character in text.chars().filter(|character| !character.is_control()) {
        let wide = character.width().unwrap_or(0);
        if used + wide > width {
            break;
        }
        cut.push(character);
        used += wide;
    }
    (cut, used)
}

fn shown_width(text: &str) -> usize {
    text.chars()
        .filter(|character| !character.is_control())
        .map(|character| character.width().unwrap_or(0))
        .sum()
}

impl Menu {
    /// A menu of `candidates`, grouped by their tags in the order the tags first appear.
    #[must_use]
    pub fn new(candidates: Vec<Candidate>) -> Self {
        let mut menu = Menu {
            candidates,
            ..Menu::default()
        };
        menu.set_filter("");
        menu
    }

    /// Sets the styles the menu is drawn in.
    pub fn set_styles(&mut self, styles: MenuStyles) {
        self.styles = styles;
    }

    /// Shows only the candidates that fit `filter`, the best fit first within each group.
    pub fn set_filter(&mut self, filter: &str) {
        filter.clone_into(&mut self.filter);
        let displays = self
            .candidates
            .iter()
            .map(|candidate| candidate.display.as_str());
        let fitting = if filter.is_empty() {
            (0..self.candidates.len()).collect()
        } else {
            matcher::ranked(displays, filter)
        };
        // Groups stay together, in the order of their first candidate.
        let mut tags: Vec<&str> = Vec::new();
        for &index in &fitting {
            let tag = self.candidates[index].tag.as_str();
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        self.shown = tags
            .iter()
            .flat_map(|tag| {
                fitting
                    .iter()
                    .copied()
                    .filter(|&index| self.candidates[index].tag == *tag)
            })
            .collect();
        self.chosen = 0;
    }

    /// What was typed since the menu opened.
    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// How many candidates are shown.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    /// Whether no candidate fits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The chosen candidate.
    #[must_use]
    pub fn chosen(&self) -> Option<&Candidate> {
        self.shown
            .get(self.chosen)
            .map(|&index| &self.candidates[index])
    }

    /// Chooses the candidate after the chosen one, or the first after the last.
    pub fn next(&mut self) {
        if !self.shown.is_empty() {
            self.chosen = (self.chosen + 1) % self.shown.len();
        }
    }

    /// Chooses the candidate before the chosen one, or the last before the first.
    pub fn previous(&mut self) {
        if !self.shown.is_empty() {
            self.chosen = (self.chosen + self.shown.len() - 1) % self.shown.len();
        }
    }

    /// Chooses the candidate in the line above or below, in the same column if there is
    /// one. `down` is how many lines to go; negative for up.
    pub fn move_lines(&mut self, down: isize) {
        let rows = self.rows(self.columns.max(1));
        let lines: Vec<&Vec<usize>> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Items(items) => Some(items),
                Row::Header(_) => None,
            })
            .collect();
        let Some(line) = lines.iter().position(|items| items.contains(&self.chosen)) else {
            return;
        };
        let column = lines[line]
            .iter()
            .position(|&item| item == self.chosen)
            .unwrap_or(0);
        let count = isize::try_from(lines.len()).unwrap_or(isize::MAX);
        let target = (isize::try_from(line).unwrap_or(0) + down).rem_euclid(count);
        let items = lines[usize::try_from(target).unwrap_or(0)];
        self.chosen = items[column.min(items.len() - 1)];
    }

    fn has_descriptions(&self) -> bool {
        let mut shown = self.shown.iter().map(|&index| &self.candidates[index]);
        shown.any(|candidate| !candidate.description.is_empty())
    }

    /// How wide a column of the grid is.
    fn cell(&self, columns: usize) -> usize {
        let widest = self
            .shown
            .iter()
            .map(|&index| shown_width(&self.candidates[index].display));
        (widest.max().unwrap_or(0) + GAP).min(columns.max(1))
    }

    /// The lines of the menu for a terminal `columns` wide.
    fn rows(&self, columns: usize) -> Vec<Row> {
        let per_line = if self.has_descriptions() {
            1
        } else {
            (columns / self.cell(columns)).max(1)
        };
        let mut rows = Vec::new();
        let mut tag: Option<&str> = None;
        let several = {
            let first = self
                .shown
                .first()
                .map(|&index| self.candidates[index].tag.as_str());
            self.shown
                .iter()
                .any(|&index| Some(self.candidates[index].tag.as_str()) != first)
        };
        for (position, &index) in self.shown.iter().enumerate() {
            let candidate = &self.candidates[index];
            if tag != Some(candidate.tag.as_str()) {
                tag = Some(candidate.tag.as_str());
                if several && !candidate.tag.is_empty() {
                    rows.push(Row::Header(candidate.tag.clone()));
                } else if several {
                    rows.push(Row::Header("other".to_owned()));
                }
                rows.push(Row::Items(Vec::new()));
            }
            match rows.last_mut() {
                Some(Row::Items(items)) if items.len() < per_line => items.push(position),
                _ => rows.push(Row::Items(vec![position])),
            }
        }
        rows
    }

    /// The lines to draw, for a terminal `columns` wide, in at most `height` lines. Each
    /// line is narrower than the terminal and carries its own control sequences for
    /// color. The chosen candidate is always among them.
    pub fn render(&mut self, columns: usize, height: usize) -> Vec<String> {
        // The lines above and below are found again with the same width.
        let width = columns.saturating_sub(1).max(1);
        self.columns = width;
        let rows = self.rows(width);
        let height = height.max(2);
        let at = rows
            .iter()
            .position(|row| matches!(row, Row::Items(items) if items.contains(&self.chosen)))
            .unwrap_or(0);
        // The window of lines that is shown keeps the chosen line in it, and a line is
        // kept free for where in the list it is when not all of it fits.
        let fits = rows.len() <= height;
        let window = if fits { height } else { height - 1 };
        let first = if fits {
            0
        } else {
            at.saturating_sub(window / 2).min(rows.len() - window)
        };
        let cell = self.cell(width);
        let listed = self.has_descriptions();
        let name_width = cell.min(width / 2).max(1);
        let mut lines = Vec::new();
        for row in rows.iter().skip(first).take(window) {
            let mut line = String::new();
            match row {
                Row::Header(tag) => {
                    let (tag, _) = fitted(tag, width);
                    styled(&mut line, &self.styles.group, &tag);
                }
                Row::Items(items) => {
                    for &position in items {
                        let candidate = &self.candidates[self.shown[position]];
                        let room = if listed {
                            name_width.saturating_sub(GAP)
                        } else {
                            cell.saturating_sub(GAP)
                        };
                        let (name, used) = fitted(&candidate.display, room.max(1));
                        let selected = &self.styles.selected;
                        let style = if position != self.chosen {
                            &candidate.style
                        } else if selected.bytes().any(|byte| matches!(byte, b'1'..=b'9')) {
                            selected
                        } else {
                            SELECTED
                        };
                        styled(&mut line, style, &name);
                        let padded = if listed { name_width } else { cell };
                        line.push_str(&" ".repeat(padded.saturating_sub(used)));
                        if listed && !candidate.description.is_empty() {
                            let room = width.saturating_sub(name_width);
                            let (description, _) = fitted(&candidate.description, room);
                            styled(&mut line, &self.styles.description, &description);
                        }
                    }
                }
            }
            lines.push(line);
        }
        if !fits || !self.filter.is_empty() {
            let place = format!(
                "{}/{}",
                (self.chosen + 1).min(self.shown.len()),
                self.shown.len()
            );
            let filter = if self.filter.is_empty() {
                String::new()
            } else {
                format!("  filter: {}", self.filter)
            };
            let (status, _) = fitted(&format!("{place}{filter}"), width);
            let mut line = String::new();
            styled(&mut line, &self.styles.status, &status);
            lines.push(line);
        }
        lines
    }
}

/// How many columns `text` takes when the control sequences for color in it take none.
#[must_use]
pub fn drawn_width(text: &str) -> usize {
    let mut width = 0;
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            for part in characters.by_ref() {
                if part.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            width += character.width().unwrap_or(0);
        }
    }
    width
}
