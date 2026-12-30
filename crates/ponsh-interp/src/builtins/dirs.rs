//! The builtins that deal with the current directory.

use std::os::unix::ffi::OsStringExt;

use super::{operands, print, usage};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy, os_str};

/// Joins `path` to the directory `base` and resolves `.` and `..` by the names alone, the
/// way a logical `cd` does. Two slashes at the start, and no more than two, stay two: POSIX
/// leaves it to the system what they mean.
fn logical_path(base: &[u8], path: &[u8]) -> Bytes {
    let mut components: Vec<&[u8]> = Vec::new();
    let absolute = path.starts_with(b"/");
    let parts = if absolute { None } else { Some(base) };
    let start = parts.unwrap_or(path);
    let doubled = start.starts_with(b"//") && start.get(2) != Some(&b'/');
    for component in parts
        .into_iter()
        .chain([path])
        .flat_map(|text| text.split(|&byte| byte == b'/'))
    {
        match component {
            b"" | b"." => {}
            b".." => {
                components.pop();
            }
            name => components.push(name),
        }
    }
    let mut joined = Bytes::new();
    if doubled {
        joined.push(b'/');
    }
    if components.is_empty() {
        joined.push(b'/');
    }
    for component in components {
        joined.push(b'/');
        joined.extend_from_slice(component);
    }
    joined
}

/// The current directory without symbolic links, where `logical` is what it is called. Two
/// slashes at the start of that stay if no link was in it.
fn physical_dir(logical: Bytes) -> Bytes {
    match std::env::current_dir() {
        Ok(path) => {
            let path = path.into_os_string().into_vec();
            if logical.strip_prefix(b"/") == Some(path.as_slice()) {
                logical
            } else {
                path
            }
        }
        Err(_) => logical,
    }
}

fn current_dir(shell: &Shell) -> Bytes {
    match shell.lookup("PWD") {
        Some(pwd) => pwd.into_owned(),
        None => std::env::current_dir()
            .map_or_else(|_| b"/".to_vec(), |path| path.into_os_string().into_vec()),
    }
}

/// Changes to `target`, or if it cannot be entered to the value of the variable of that name
/// where `shopt -s cdable_vars` allows it. Reports an error and returns `None` if there is no
/// directory to enter.
fn change_dir(shell: &mut Shell, target: &[u8], physical: bool) -> Option<Entered> {
    let error = match enter(shell, target, physical) {
        Ok(()) => return Some(Entered::Named),
        Err(error) => error,
    };
    if let Some(value) = cdable_value(shell, target)
        && enter(shell, &value, physical).is_ok()
    {
        return Some(Entered::Variable(value));
    }
    shell.report(format_args!("cd: {}: {}", lossy(target), describe(&error)));
    None
}

/// Which directory [`change_dir`] changed to.
enum Entered {
    /// The one it was given.
    Named,
    /// The value of a variable, which is shown.
    Variable(Bytes),
}

/// The value of the variable `name`, if `cd` may take it for a directory.
fn cdable_value(shell: &mut Shell, name: &[u8]) -> Option<Bytes> {
    if !shell.shopt("cdable_vars") {
        return None;
    }
    let value = shell.lookup(std::str::from_utf8(name).ok()?)?;
    (!value.is_empty()).then(|| value.into_owned())
}

/// Changes to `target` and updates `PWD` and `OLDPWD`.
fn enter(shell: &mut Shell, target: &[u8], physical: bool) -> std::io::Result<()> {
    let old = current_dir(shell);
    let logical = logical_path(&old, target);
    if physical {
        std::env::set_current_dir(os_str(target))?;
    } else {
        // The logical path can be wrong where a symbolic link was followed; the path as
        // given is the fallback.
        std::env::set_current_dir(os_str(&logical))
            .or_else(|_| std::env::set_current_dir(os_str(target)))?;
    }
    let new = if physical {
        physical_dir(logical)
    } else {
        logical
    };
    shell.set("OLDPWD", old);
    // Like bash, so that a program can go back to where the shell was.
    shell.vars.set_exported("OLDPWD", true);
    shell.set("PWD", new);
    Ok(())
}

/// Runs a builtin that changes the working directory, and then the functions that want to
/// know of the change if there was one.
pub(super) fn tracked(shell: &mut Shell, args: &[Bytes], builtin: super::Builtin) -> Exec<i32> {
    if shell.line.hooks.is_empty() {
        return builtin(shell, args);
    }
    let before = current_dir(shell);
    let status = builtin(shell, args)?;
    if current_dir(shell) != before {
        shell.run_hook(crate::line::Hook::Chpwd, &[])?;
    }
    Ok(status)
}

/// `cd`, with what `setopt autopushd` and its relatives add to it.
pub(super) fn cd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let before = current_dir(shell);
    let status = match stack_entry(shell, args) {
        Some(Ok(target)) => i32::from(change_dir(shell, &target, false).is_none()),
        Some(Err(status)) => return Ok(status),
        None => cd_plain(shell, args)?,
    };
    let now = current_dir(shell);
    if status == 0 && now != before && shell.zsh_options.contains("autopushd") {
        if shell.zsh_options.contains("pushdignoredups") {
            shell
                .dir_stack
                .retain(|entry| *entry != before && *entry != now);
        }
        shell.dir_stack.push(before);
    }
    Ok(status)
}

/// The directory that `cd +N` or `cd -N` names: the entry `N` of the stack as `dirs -v`
/// numbers it for `+`, and counted from the other end, also from zero, for `-`;
/// `pushdminus` gives the signs each other's meaning, as in zsh. It is taken off the stack. `None` if the operand is not of that form or the shell keeps no
/// stack; the error is the status after a report.
fn stack_entry(shell: &mut Shell, args: &[Bytes]) -> Option<Result<Bytes, i32>> {
    let [word] = operands(args) else {
        return None;
    };
    let (sign, digits) = word.split_first()?;
    if !matches!(sign, b'+' | b'-') || digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if shell.dir_stack.is_empty() && !shell.zsh_options.contains("autopushd") {
        return None;
    }
    let number: usize = lossy(digits).parse().ok()?;
    let length = shell.dir_stack.len();
    let from_top = (*sign == b'-') == shell.zsh_options.contains("pushdminus");
    // Entry zero is the current directory; the stack holds the newest last.
    let at = if from_top {
        length.checked_sub(number)
    } else {
        Some(number).filter(|&at| at <= length)
    };
    match at {
        Some(at) if at == length => Some(Ok(current_dir(shell))),
        Some(at) if at < length => Some(Ok(shell.dir_stack.remove(at))),
        _ => {
            shell.report(format_args!(
                "cd: {}: no such entry in dir stack",
                lossy(word)
            ));
            Some(Err(1))
        }
    }
}

fn cd_plain(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let (mut physical, mut checked) = (false, false);
    while let Some((first, rest)) = operands.split_first() {
        let Some(options) = first.strip_prefix(b"-").filter(|text| !text.is_empty()) else {
            break;
        };
        operands = rest;
        if options == b"-" {
            break;
        }
        for option in options {
            match option {
                b'P' => physical = true,
                b'L' => physical = false,
                b'e' => checked = true,
                _ => return usage(shell, args, "usage: cd [-L | -P [-e]] [dir]"),
            }
        }
    }
    let mut announce = false;
    let target = match operands {
        [] => {
            if let Some(home) = shell.lookup("HOME") {
                home.into_owned()
            } else {
                shell.report(format_args!("cd: HOME not set"));
                return Ok(1);
            }
        }
        [target] if target == b"-" => {
            if let Some(old) = shell.lookup("OLDPWD") {
                announce = true;
                old.into_owned()
            } else {
                shell.report(format_args!("cd: OLDPWD not set"));
                return Ok(1);
            }
        }
        // It would be the current directory, which is seldom what an unset variable meant.
        [target] if target.is_empty() => {
            shell.report(format_args!("cd: the name of the directory is empty"));
            return Ok(1);
        }
        [target] => target.clone(),
        _ => {
            return usage(shell, args, "too many arguments");
        }
    };
    // A relative name is also looked for in the directories of CDPATH.
    let relative =
        !target.starts_with(b"/") && !target.starts_with(b"./") && !target.starts_with(b"../");
    if relative && let Some(search) = shell.lookup("CDPATH").map(std::borrow::Cow::into_owned) {
        for directory in search
            .split(|&byte| byte == b':')
            .filter(|directory| !directory.is_empty())
        {
            let mut candidate = directory.to_vec();
            if !candidate.ends_with(b"/") {
                candidate.push(b'/');
            }
            candidate.extend_from_slice(&target);
            if std::fs::metadata(os_str(&candidate)).is_ok_and(|file| file.is_dir()) {
                if change_dir(shell, &candidate, physical).is_none() {
                    return Ok(1);
                }
                let mut line = current_dir(shell);
                line.push(b'\n');
                return Ok(print(shell, &line));
            }
        }
    }
    let Some(entered) = change_dir(shell, &target, physical) else {
        return Ok(1);
    };
    // Where the shell is now may have no name, which only `-e` asks about.
    let unnamed = checked && physical && std::env::current_dir().is_err();
    let mut line = match entered {
        Entered::Variable(value) => value,
        Entered::Named if announce => current_dir(shell),
        Entered::Named => return Ok(i32::from(unnamed)),
    };
    line.push(b'\n');
    Ok(print(shell, &line).max(i32::from(unnamed)))
}

pub(super) fn pwd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let physical = args[1..].iter().any(|arg| arg == b"-P");
    let mut line = if physical {
        physical_dir(current_dir(shell))
    } else {
        current_dir(shell)
    };
    line.push(b'\n');
    Ok(print(shell, &line))
}

/// How `dirs` writes the stack.
#[derive(Clone, Copy, Default)]
struct Listing {
    /// `-l`: the home directory is written in full.
    long: bool,
    /// `-p`: one directory on a line.
    lines: bool,
    /// `-v`: one on a line, each with its place in the stack.
    numbered: bool,
}

/// The directory stack, the current directory first.
fn stack_text(shell: &Shell, listing: Listing) -> Bytes {
    let home = shell.lookup("HOME").map(std::borrow::Cow::into_owned);
    let shorten = |path: &[u8]| -> Bytes {
        match home.as_deref().and_then(|home| path.strip_prefix(home)) {
            Some(rest)
                if !listing.long
                    && home.as_deref() != Some(b"/")
                    && (rest.is_empty() || rest.starts_with(b"/")) =>
            {
                [b"~", rest].concat()
            }
            _ => path.to_vec(),
        }
    };
    let current = current_dir(shell);
    let entries = std::iter::once(&current).chain(shell.dir_stack.iter().rev());
    let entries = entries.map(|path| shorten(path));
    let entries: Vec<Bytes> = if listing.numbered {
        let numbered = entries
            .enumerate()
            .map(|(place, path)| [format!("{place:2}  ").as_bytes(), path.as_slice()].concat());
        numbered.collect()
    } else {
        entries.collect()
    };
    let between: &[u8] = if listing.numbered || listing.lines {
        b"\n"
    } else {
        b" "
    };
    let mut text = entries.join(between);
    text.push(b'\n');
    text
}

/// The directory stack as `dirs` shows it: the current directory first, with the home
/// directory shortened to a tilde.
fn stack_line(shell: &Shell) -> Bytes {
    stack_text(shell, Listing::default())
}

pub(super) fn dirs(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut listing = Listing::default();
    for arg in &args[1..] {
        let Some(options) = arg.strip_prefix(b"-") else {
            return usage(shell, args, "too many arguments");
        };
        for option in options {
            match option {
                b'c' => {
                    shell.dir_stack.clear();
                    return Ok(0);
                }
                b'l' => listing.long = true,
                b'p' => listing.lines = true,
                b'v' => listing.numbered = true,
                _ => return usage(shell, args, "invalid option"),
            }
        }
    }
    Ok(print(shell, &stack_text(shell, listing)))
}

/// The directories as `dirs` lists them: the current one, then the stack from its top.
pub(crate) fn listed(shell: &Shell) -> Vec<Bytes> {
    let current = current_dir(shell);
    std::iter::once(current)
        .chain(shell.dir_stack.iter().rev().cloned())
        .collect()
}

/// The place in the list of `dirs` that `+N` or `-N` names, the second counted from the
/// end. `None` if `word` is not of that form; the error is a number that is out of range.
fn listed_at(word: &[u8], length: usize) -> Option<Result<usize, ()>> {
    let (sign, digits) = word.split_first()?;
    if !matches!(sign, b'+' | b'-') || digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number: Option<usize> = lossy(digits).parse().ok();
    let at = number.filter(|&number| number < length).map(|number| {
        if *sign == b'+' {
            number
        } else {
            length - 1 - number
        }
    });
    Some(at.ok_or(()))
}

/// Makes `list`, in the order of `dirs`, the current directory and the stack. Returns
/// false after a report, made in the name of `builtin`, if the first of them cannot be
/// entered.
fn enter_listed(shell: &mut Shell, builtin: &str, mut list: Vec<Bytes>) -> bool {
    let first = list.remove(0);
    if first != current_dir(shell) {
        if first.is_empty() {
            shell.report(format_args!(
                "{builtin}: the name of the directory is empty"
            ));
            return false;
        }
        match change_dir(shell, &first, false) {
            None => return false,
            Some(Entered::Named) => {}
            Some(Entered::Variable(mut value)) => {
                value.push(b'\n');
                print(shell, &value);
            }
        }
    }
    list.reverse();
    shell.dir_stack = list;
    true
}

/// Shows the stack after `pushd` or `popd` changed it, unless `setopt pushdsilent` has
/// it left out.
fn show_stack(shell: &mut Shell) -> i32 {
    if shell.zsh_options.contains("pushdsilent") {
        return 0;
    }
    let line = stack_line(shell);
    print(shell, &line)
}

pub(super) fn pushd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut words = operands(args);
    let stay = words.first().is_some_and(|word| word == b"-n");
    if stay {
        words = &words[1..];
    }
    let mut list = listed(shell);
    match words.first() {
        // Without an operand, the two directories on top change places.
        None => {
            if list.len() < 2 {
                shell.report(format_args!("pushd: no other directory"));
                return Ok(1);
            }
            list.swap(0, 1);
        }
        Some(word) => match listed_at(word, list.len()) {
            Some(Ok(at)) => list.rotate_left(at),
            Some(Err(())) => {
                let word = lossy(word);
                shell.report(format_args!(
                    "pushd: {word}: directory stack index out of range"
                ));
                return Ok(1);
            }
            None if stay => list.insert(1, word.clone()),
            None => list.insert(0, word.clone()),
        },
    }
    if stay {
        // Only the stack changes.
        list.remove(0);
        list.reverse();
        shell.dir_stack = list;
    } else if !enter_listed(shell, "pushd", list) {
        return Ok(1);
    }
    Ok(show_stack(shell))
}

pub(super) fn popd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut words = operands(args);
    let stay = words.first().is_some_and(|word| word == b"-n");
    if stay {
        words = &words[1..];
    }
    let mut list = listed(shell);
    if list.len() < 2 {
        shell.report(format_args!("popd: directory stack empty"));
        return Ok(1);
    }
    let at = match words
        .first()
        .map(|word| (word, listed_at(word, list.len())))
    {
        None => usize::from(stay),
        Some((_, Some(Ok(at)))) => at,
        Some((word, Some(Err(())))) => {
            let word = lossy(word);
            shell.report(format_args!(
                "popd: {word}: directory stack index out of range"
            ));
            return Ok(1);
        }
        Some((word, None)) => {
            shell.report(format_args!("popd: {}: invalid argument", lossy(word)));
            return Ok(2);
        }
    };
    list.remove(at);
    if !enter_listed(shell, "popd", list) {
        return Ok(1);
    }
    Ok(show_stack(shell))
}
