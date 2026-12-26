//! Pathname expansion.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::parse::{MatchOptions, Pattern, has_special};

/// Settings for [`glob`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct GlobOptions {
    /// How each path component is matched.
    pub matching: MatchOptions,
    /// Whether a pattern may match a name that starts with a dot without naming the dot.
    pub dotfiles: bool,
    /// Whether `**` as a whole component matches any number of directories.
    pub recursive: bool,
}

/// Returns the paths that match `pattern`, sorted by their bytes.
///
/// The result is empty when nothing matches; the caller decides whether the pattern then
/// stands for itself. Directories that cannot be read match nothing.
#[must_use]
pub fn glob(pattern: &[u8], options: GlobOptions) -> Vec<Vec<u8>> {
    let mut components = split(pattern);
    let mut prefix = Vec::new();
    // Leading slashes are kept as written.
    while components
        .first()
        .is_some_and(|component| component.is_empty())
        && components.len() > 1
    {
        components.remove(0);
        prefix.push(b'/');
    }
    let mut found = Vec::new();
    expand(&prefix, &components, options, &mut found);
    found.sort_unstable();
    found
}

/// Splits a pattern at the slashes that are not inside a bracket expression or escaped.
fn split(pattern: &[u8]) -> Vec<&[u8]> {
    let mut components = Vec::new();
    let (mut start, mut index) = (0, 0);
    while index < pattern.len() {
        match pattern[index] {
            b'\\' => index += 1,
            b'/' => {
                components.push(&pattern[start..index]);
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    components.push(&pattern[start..]);
    components
}

/// Removes the backslashes that quote characters in a component without special characters.
fn unescape(component: &[u8]) -> Vec<u8> {
    let mut name = Vec::with_capacity(component.len());
    let mut bytes = component.iter().copied();
    while let Some(byte) = bytes.next() {
        name.push(if byte == b'\\' {
            bytes.next().unwrap_or(byte)
        } else {
            byte
        });
    }
    name
}

fn join(directory: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = directory.to_vec();
    if !path.is_empty() && !path.ends_with(b"/") {
        path.push(b'/');
    }
    path.extend_from_slice(name);
    path
}

fn as_path(bytes: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(if bytes.is_empty() {
        b"."
    } else {
        bytes
    }))
}

fn names(directory: &[u8]) -> Vec<Vec<u8>> {
    let Ok(entries) = fs::read_dir(as_path(directory)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().as_bytes().to_vec())
        .collect()
}

fn expand(directory: &[u8], components: &[&[u8]], options: GlobOptions, found: &mut Vec<Vec<u8>>) {
    let Some((&component, rest)) = components.split_first() else {
        found.push(directory.to_vec());
        return;
    };
    let last = rest.is_empty();
    if component.is_empty() && last {
        // A trailing slash: only directories match.
        if as_path(directory).is_dir() {
            found.push(join(directory, b""));
        }
        return;
    }
    if options.recursive && component == b"**" {
        // Zero directories, then every directory below this one.
        if last {
            if !directory.is_empty() {
                found.push(join(directory, b""));
            }
            descend(directory, options, false, found);
        } else {
            expand(directory, rest, options, found);
            let mut directories = Vec::new();
            descend(directory, options, true, &mut directories);
            for below in directories {
                expand(&below, rest, options, found);
            }
        }
        return;
    }
    if !has_special(component, options.matching) {
        let path = join(directory, &unescape(component));
        if last {
            if as_path(&path).symlink_metadata().is_ok() {
                found.push(path);
            }
        } else if as_path(&path).is_dir() {
            expand(&path, rest, options, found);
        }
        return;
    }
    let pattern = Pattern::new(component, options.matching);
    let explicit_dot = component.starts_with(b".") || component.starts_with(b"\\.");
    for name in names(directory) {
        if name.starts_with(b".") && !explicit_dot && !options.dotfiles {
            continue;
        }
        if !pattern.matches(&name) {
            continue;
        }
        let path = join(directory, &name);
        if last {
            found.push(path);
        } else if as_path(&path).is_dir() {
            expand(&path, rest, options, found);
        }
    }
}

/// Collects everything below `directory`, or only the directories.
fn descend(
    directory: &[u8],
    options: GlobOptions,
    only_directories: bool,
    found: &mut Vec<Vec<u8>>,
) {
    for name in names(directory) {
        if name.starts_with(b".") && !options.dotfiles {
            continue;
        }
        let path = join(directory, &name);
        // A link to a directory is listed and not followed, as in bash.
        let is_directory = as_path(&path)
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir());
        if is_directory || !only_directories {
            found.push(path.clone());
        }
        if is_directory {
            descend(&path, options, only_directories, found);
        }
    }
}
