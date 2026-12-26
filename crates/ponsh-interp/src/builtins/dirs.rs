//! The builtins that deal with the current directory.

use std::os::unix::ffi::OsStringExt;

use super::{operands, print};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy, os_str};

/// Joins `path` to the directory `base` and resolves `.` and `..` by the names alone, the
/// way a logical `cd` does.
fn logical_path(base: &[u8], path: &[u8]) -> Bytes {
    let mut components: Vec<&[u8]> = Vec::new();
    let absolute = path.starts_with(b"/");
    let parts = if absolute { None } else { Some(base) };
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
    for component in components {
        joined.push(b'/');
        joined.extend_from_slice(component);
    }
    if joined.is_empty() {
        joined.push(b'/');
    }
    joined
}

fn current_dir(shell: &Shell) -> Bytes {
    match shell.lookup("PWD") {
        Some(pwd) => pwd.into_owned(),
        None => std::env::current_dir()
            .map_or_else(|_| b"/".to_vec(), |path| path.into_os_string().into_vec()),
    }
}

/// Changes to `target` and updates `PWD` and `OLDPWD`. Reports an error and returns false
/// if the directory cannot be entered.
fn change_dir(shell: &mut Shell, target: &[u8], physical: bool) -> bool {
    let old = current_dir(shell);
    let logical = logical_path(&old, target);
    let entered = if physical {
        std::env::set_current_dir(os_str(target))
    } else {
        // The logical path can be wrong where a symbolic link was followed; the path as
        // given is the fallback.
        std::env::set_current_dir(os_str(&logical))
            .or_else(|_| std::env::set_current_dir(os_str(target)))
    };
    if let Err(error) = entered {
        shell.report(format_args!("cd: {}: {}", lossy(target), describe(&error)));
        return false;
    }
    let new = if physical {
        std::env::current_dir().map_or(logical, |path| path.into_os_string().into_vec())
    } else {
        logical
    };
    shell.set("OLDPWD", old);
    shell.set("PWD", new);
    true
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

pub(super) fn cd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let mut physical = false;
    while let Some((first, rest)) = operands.split_first() {
        match first.as_slice() {
            b"-P" => physical = true,
            b"-L" => physical = false,
            b"--" => {
                operands = rest;
                break;
            }
            _ => break,
        }
        operands = rest;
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
        [target] => target.clone(),
        _ => {
            shell.report(format_args!("cd: too many arguments"));
            return Ok(1);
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
            candidate.push(b'/');
            candidate.extend_from_slice(&target);
            if std::fs::metadata(os_str(&candidate)).is_ok_and(|file| file.is_dir()) {
                if !change_dir(shell, &candidate, physical) {
                    return Ok(1);
                }
                let mut line = current_dir(shell);
                line.push(b'\n');
                return Ok(print(shell, &line));
            }
        }
    }
    if !change_dir(shell, &target, physical) {
        return Ok(1);
    }
    if announce {
        let mut line = current_dir(shell);
        line.push(b'\n');
        return Ok(print(shell, &line));
    }
    Ok(0)
}

pub(super) fn pwd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let physical = args[1..].iter().any(|arg| arg == b"-P");
    let mut line = if physical {
        std::env::current_dir().map_or_else(
            |_| current_dir(shell),
            |path| path.into_os_string().into_vec(),
        )
    } else {
        current_dir(shell)
    };
    line.push(b'\n');
    Ok(print(shell, &line))
}

/// The directory stack as `dirs` shows it: the current directory first, with the home
/// directory shortened to a tilde.
fn stack_line(shell: &Shell) -> Bytes {
    let home = shell.lookup("HOME").map(std::borrow::Cow::into_owned);
    let shorten = |path: &[u8]| -> Bytes {
        match home.as_deref().and_then(|home| path.strip_prefix(home)) {
            Some(rest)
                if home.as_deref() != Some(b"/") && (rest.is_empty() || rest.starts_with(b"/")) =>
            {
                [b"~", rest].concat()
            }
            _ => path.to_vec(),
        }
    };
    let current = current_dir(shell);
    let entries = std::iter::once(&current).chain(shell.dir_stack.iter().rev());
    let mut line = entries
        .map(|path| shorten(path))
        .collect::<Vec<Bytes>>()
        .join(&b' ');
    line.push(b'\n');
    line
}

pub(super) fn dirs(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if args[1..].iter().any(|arg| arg == b"-c") {
        shell.dir_stack.clear();
        return Ok(0);
    }
    Ok(print(shell, &stack_line(shell)))
}

pub(super) fn pushd(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let current = current_dir(shell);
    let target = match operands(args).first() {
        Some(target) => target.clone(),
        // Without an operand, the two directories on top change places.
        None => {
            if let Some(top) = shell.dir_stack.pop() {
                top
            } else {
                shell.report(format_args!("pushd: no other directory"));
                return Ok(1);
            }
        }
    };
    if !change_dir(shell, &target, false) {
        return Ok(1);
    }
    shell.dir_stack.push(current);
    Ok(print(shell, &stack_line(shell)))
}

pub(super) fn popd(shell: &mut Shell, _args: &[Bytes]) -> Exec<i32> {
    let Some(target) = shell.dir_stack.pop() else {
        shell.report(format_args!("popd: directory stack empty"));
        return Ok(1);
    };
    if !change_dir(shell, &target, false) {
        return Ok(1);
    }
    Ok(print(shell, &stack_line(shell)))
}
