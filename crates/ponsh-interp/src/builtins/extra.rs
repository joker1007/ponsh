//! The builtins that bash does not have: what a configuration moved over from zsh needs.

use std::fmt::Write as _;
use std::io::Write as _;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

use super::{operands, print, usage};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy, os_str};

/// What an option of `setopt` does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// It is the option of `shopt` of this name.
    Shopt(&'static str),
    /// The shell acts on it itself.
    Own,
    /// It is taken and kept, and changes nothing: the shell does what it asks anyway, or
    /// has nothing that it applies to.
    Kept,
}

/// The options of `setopt`, spelled in lower case without underscores.
const ZSH_OPTIONS: &[(&str, Effect)] = &[
    ("alwaystoend", Effect::Kept),
    ("autocd", Effect::Shopt("autocd")),
    ("autopushd", Effect::Own),
    ("completeinword", Effect::Kept),
    ("extendedglob", Effect::Shopt("extglob")),
    ("extendedhistory", Effect::Kept),
    ("flowcontrol", Effect::Kept),
    ("globdots", Effect::Shopt("dotglob")),
    ("histexpiredupsfirst", Effect::Kept),
    ("histignorealldups", Effect::Kept),
    ("histignoredups", Effect::Kept),
    ("histignorespace", Effect::Kept),
    ("histverify", Effect::Kept),
    ("incappendhistory", Effect::Kept),
    ("interactivecomments", Effect::Shopt("interactive_comments")),
    ("longlistjobs", Effect::Kept),
    ("nullglob", Effect::Shopt("nullglob")),
    ("promptsubst", Effect::Kept),
    ("pushdignoredups", Effect::Own),
    ("pushdminus", Effect::Own),
    ("pushdsilent", Effect::Kept),
    ("sharehistory", Effect::Kept),
];

/// The option that `word` names the way zsh reads it, without regard to case and
/// underscores, and whether a `no` before it turns the meaning around.
fn zsh_option(word: &[u8]) -> Option<(&'static str, Effect, bool)> {
    let spelled: String = lossy(word)
        .chars()
        .filter(|&letter| letter != '_')
        .map(|letter| letter.to_ascii_lowercase())
        .collect();
    let find = |name: &str| ZSH_OPTIONS.iter().find(|(known, _)| *known == name);
    if let Some(&(name, effect)) = find(&spelled) {
        return Some((name, effect, false));
    }
    let &(name, effect) = find(spelled.strip_prefix("no")?)?;
    Some((name, effect, true))
}

/// `setopt [option ...]` and `unsetopt [option ...]`: turns on or off the options a
/// configuration for zsh asks for, by their names there. Without operands, lists those
/// that are on.
pub(super) fn setopt(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let on = args[0] == b"setopt";
    let names = operands(args);
    if names.is_empty() {
        let mut listing = String::new();
        for (name, _) in ZSH_OPTIONS {
            if shell.zsh_options.contains(name) == on {
                let _ = writeln!(listing, "{name}");
            }
        }
        return Ok(print(shell, listing.as_bytes()));
    }
    let mut status = 0;
    for word in names {
        let Some((name, effect, negated)) = zsh_option(word) else {
            let command = lossy(&args[0]);
            shell.report(format_args!("{command}: no such option: {}", lossy(word)));
            status = 1;
            continue;
        };
        let wanted = on != negated;
        if wanted {
            shell.zsh_options.insert(name);
        } else {
            shell.zsh_options.remove(name);
        }
        if let Effect::Shopt(shopt) = effect {
            shell.set_shopt(shopt, wanted);
        }
    }
    Ok(status)
}

/// The directories of `PATH`.
fn path_entries(shell: &Shell) -> Vec<Bytes> {
    let path = shell.lookup("PATH").unwrap_or_default();
    let entries = path.split(|&byte| byte == b':');
    entries
        .filter(|entry| !entry.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Leaves the first of the entries that are the same.
fn without_repeats(entries: Vec<Bytes>) -> Vec<Bytes> {
    let mut kept: Vec<Bytes> = Vec::with_capacity(entries.len());
    for entry in entries {
        if !kept.contains(&entry) {
            kept.push(entry);
        }
    }
    kept
}

/// `path [prepend|append|remove|dedup] [directory ...]`: shows or changes `PATH`.
///
/// `prepend` and `append` take only the directories that exist, and a directory is never in
/// `PATH` twice afterwards: what `typeset -U path` and `path=(dir(N-/) $path)` do in zsh.
/// Without operands, lists the directories, one on a line.
pub(super) fn path(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let Some((action, directories)) = operands(args).split_first() else {
        let mut listing = path_entries(shell).join(&b'\n');
        if !listing.is_empty() {
            listing.push(b'\n');
        }
        return Ok(print(shell, &listing));
    };
    let existing = || {
        let is_directory = |directory: &&Bytes| {
            std::fs::metadata(os_str(directory)).is_ok_and(|file| file.is_dir())
        };
        directories.iter().filter(is_directory).cloned()
    };
    let current = path_entries(shell);
    let entries: Vec<Bytes> = match action.as_slice() {
        b"prepend" => existing().chain(current).collect(),
        b"append" => {
            // A directory that is there already keeps its place.
            current.into_iter().chain(existing()).collect()
        }
        b"remove" => {
            let kept = current.into_iter();
            kept.filter(|entry| !directories.contains(entry)).collect()
        }
        b"dedup" => current,
        _ => {
            return usage(
                shell,
                args,
                "usage: path [prepend|append|remove|dedup] [dir ...]",
            );
        }
    };
    let entries = without_repeats(entries);
    Ok(
        match shell.assign("PATH", None, entries.join(&b':'), false) {
            Ok(()) => 0,
            Err(_) => 1,
        },
    )
}

/// FNV-1a: a hash that stays the same from one build of the shell to the next, which the
/// one of the standard library does not promise.
fn stable_hash(parts: &[&[u8]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &byte in part.iter().chain(&[0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// Where `eval-cached` keeps what commands wrote.
fn cache_directory(shell: &Shell) -> Option<PathBuf> {
    let given = shell
        .lookup("XDG_CACHE_HOME")
        .filter(|path| !path.is_empty());
    let base = match given {
        Some(path) => PathBuf::from(os_str(&path)),
        None => PathBuf::from(os_str(&shell.lookup("HOME")?)).join(".cache"),
    };
    Some(base.join("ponsh/eval-cached"))
}

/// `eval-cached command [argument ...]`: runs the program and reads what it writes as
/// commands, like `eval "$(command argument ...)"`, but keeps the output, and reads it from
/// there the next time, until the program's file changes. For the lines that tools such as
/// rbenv or zoxide print to set themselves up, which are the same every time.
///
/// What is kept is read back only from a directory and a file that belong to the user and
/// that nobody else can write to. The environment is no part of the key: a command whose
/// output depends on it is not one to keep.
///
/// `eval-cached --clear` forgets everything kept.
pub(super) fn eval_cached(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let words = operands(args);
    let Some(directory) = cache_directory(shell) else {
        return usage(shell, args, "HOME not set");
    };
    if words.first().is_some_and(|word| word == b"--clear") {
        // Nothing kept is nothing to forget.
        let _ = std::fs::remove_dir_all(&directory);
        return Ok(0);
    }
    let Some(name) = words.first() else {
        return usage(shell, args, "usage: eval-cached command [argument ...]");
    };
    let Some(program) = shell.find_command(name) else {
        shell.report(format_args!(
            "eval-cached: {}: command not found",
            lossy(name)
        ));
        return Ok(127);
    };
    let program = PathBuf::from(os_str(&program));
    // The file the name leads to is what changes when the tool is updated.
    let resolved = std::fs::canonicalize(&program).unwrap_or_else(|_| program.clone());
    let stamp = std::fs::metadata(&resolved).map_or_else(
        |_| String::new(),
        |file| format!("{}.{} {}", file.mtime(), file.mtime_nsec(), file.len()),
    );
    let header = format!("# {} {stamp}\n", resolved.display());
    let mut parts: Vec<&[u8]> = vec![resolved.as_os_str().as_bytes()];
    parts.extend(words[1..].iter().map(Vec::as_slice));
    let file = directory.join(format!(
        "{}-{:016x}.sh",
        lossy(name.rsplit(|&byte| byte == b'/').next().unwrap_or(name)),
        stable_hash(&parts)
    ));
    // Only what this user wrote, where nobody else can write, is read back as commands.
    let own = |path: &std::path::Path| {
        std::fs::metadata(path)
            .is_ok_and(|entry| entry.uid() == ponsh_sys::user_ids().1 && entry.mode() & 0o022 == 0)
    };
    let kept = (own(&directory) && own(&file)).then(|| std::fs::read(&file).ok());
    let kept = kept.flatten();
    let kept = kept.and_then(|text| text.strip_prefix(header.as_bytes()).map(<[u8]>::to_vec));
    let text = if let Some(text) = kept {
        text
    } else {
        let mut command = std::process::Command::new(&program);
        command.args(words[1..].iter().map(|word| os_str(word)));
        command.env_clear().envs(shell.exported());
        command.stderr(std::process::Stdio::inherit());
        let output = match ponsh_sys::with_default_signals(&mut command).output() {
            Ok(output) => output,
            Err(error) => {
                let name = lossy(name);
                shell.report(format_args!("eval-cached: {name}: {}", describe(&error)));
                return Ok(126);
            }
        };
        if !output.status.success() {
            // What a failed command wrote is not kept, and not read either.
            return Ok(output.status.code().unwrap_or(1));
        }
        // Without the file the command just runs again the next time.
        let _ = keep(&file, header.as_bytes(), &output.stdout);
        output.stdout
    };
    shell.status = 0;
    shell.run_text(&lossy(&text))?;
    Ok(shell.status)
}

/// Writes `header` and `text` to `file` so that another shell sees all of it or none.
fn keep(file: &std::path::Path, header: &[u8], text: &[u8]) -> std::io::Result<()> {
    if let Some(directory) = file.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700).create(directory)?;
    }
    let mut partial = file.as_os_str().to_owned().into_vec();
    partial.extend_from_slice(format!(".{}", ponsh_sys::pid()).as_bytes());
    let partial = PathBuf::from(std::ffi::OsString::from_vec(partial));
    let mut options = std::fs::File::options();
    options.write(true).create_new(true).mode(0o600);
    let written = options
        .open(&partial)
        .and_then(|mut partial| partial.write_all(&[header, text].concat()));
    if let Err(error) = written.and_then(|()| std::fs::rename(&partial, file)) {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    Ok(())
}
