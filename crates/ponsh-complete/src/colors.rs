//! The colors of files, as the variable `LS_COLORS` gives them.

use std::collections::HashMap;

/// What kind of file a name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// A directory.
    Directory,
    /// A symbolic link.
    Link,
    /// A file that can be run.
    Executable,
    /// Any other file.
    Plain,
}

/// The colors of `LS_COLORS`.
#[derive(Debug, Clone, Default)]
pub struct LsColors {
    kinds: HashMap<String, String>,
    /// The endings of names, with their colors, the longest first.
    endings: Vec<(String, String)>,
}

impl LsColors {
    /// Reads the value of `LS_COLORS`: `di=01;34:*.rs=33`.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        let mut colors = LsColors::default();
        for (key, style) in value.split(':').filter_map(|entry| entry.split_once('=')) {
            // Only digits and semicolons go to the terminal.
            if !style
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b';')
            {
                continue;
            }
            match key.strip_prefix('*') {
                Some(ending) => colors.endings.push((ending.to_owned(), style.to_owned())),
                None => {
                    colors.kinds.insert(key.to_owned(), style.to_owned());
                }
            }
        }
        colors
            .endings
            .sort_by_key(|(ending, _)| std::cmp::Reverse(ending.len()));
        colors
    }

    /// The style of the file `name` of the kind `kind`; empty if it has none.
    #[must_use]
    pub fn style(&self, name: &str, kind: FileKind) -> &str {
        let key = match kind {
            FileKind::Directory => "di",
            FileKind::Link => "ln",
            FileKind::Executable => "ex",
            FileKind::Plain => "",
        };
        if let Some(style) = self.kinds.get(key) {
            return style;
        }
        let ending = self
            .endings
            .iter()
            .find(|(ending, _)| name.ends_with(ending.as_str()));
        ending.map_or("", |(_, style)| style)
    }
}
