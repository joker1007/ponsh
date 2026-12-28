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
    /// It is `set -o pipefail`.
    Pipefail,
    /// It is this word of `HISTCONTROL`.
    History(&'static str),
    /// The shell acts on it itself, and keeps whether it is on.
    Own,
    /// The shell does what it asks and cannot do otherwise: it is on, and stays on.
    Always,
    /// The shell cannot do what it asks: it is off, and stays off.
    Never,
}

/// The options of `setopt`, spelled in lower case without underscores.
const ZSH_OPTIONS: &[(&str, Effect)] = &[
    ("alwaystoend", Effect::Own),
    ("autocd", Effect::Shopt("autocd")),
    ("automenu", Effect::Always),
    ("autoparamslash", Effect::Always),
    ("autopushd", Effect::Own),
    ("autoremoveslash", Effect::Never),
    ("completeinword", Effect::Always),
    ("extendedglob", Effect::Shopt("extglob")),
    ("extendedhistory", Effect::Always),
    ("flowcontrol", Effect::Never),
    ("globdots", Effect::Shopt("dotglob")),
    ("histexpiredupsfirst", Effect::Always),
    ("histignorealldups", Effect::History("erasedups")),
    ("histignoredups", Effect::History("ignoredups")),
    ("histignorespace", Effect::History("ignorespace")),
    ("histverify", Effect::Own),
    ("incappendhistory", Effect::Always),
    ("interactivecomments", Effect::Shopt("interactive_comments")),
    ("longlistjobs", Effect::Own),
    ("menucomplete", Effect::Never),
    ("nullglob", Effect::Shopt("nullglob")),
    ("pipefail", Effect::Pipefail),
    ("promptsubst", Effect::Shopt("promptvars")),
    ("pushdignoredups", Effect::Own),
    ("pushdminus", Effect::Own),
    ("pushdsilent", Effect::Own),
    ("sharehistory", Effect::Own),
];

/// The options of the shell's own that are on before a configuration says otherwise: what
/// the shell did before these could be turned off.
pub(crate) const ZSH_OPTIONS_ON: [&str; 2] = ["histverify", "sharehistory"];

/// The words of `HISTCONTROL` that are in effect: those of the variable, or, when it is
/// not set, those the shell goes by then.
fn history_control(shell: &Shell) -> Vec<&'static str> {
    let Some(control) = shell.variable("HISTCONTROL") else {
        return vec!["ignorespace", "erasedups"];
    };
    let mut words = Vec::new();
    for word in control.split(|&byte| byte == b':') {
        let named: &[&'static str] = match word {
            b"ignorespace" => &["ignorespace"],
            b"ignoredups" => &["ignoredups"],
            b"erasedups" => &["erasedups"],
            b"ignoreboth" => &["ignorespace", "ignoredups"],
            _ => &[],
        };
        for name in named {
            if !words.contains(name) {
                words.push(*name);
            }
        }
    }
    words
}

/// Whether the option `name`, which does `effect`, is on.
fn is_on(shell: &mut Shell, name: &str, effect: Effect) -> bool {
    match effect {
        Effect::Shopt(shopt) => shell.shopt(shopt),
        Effect::Pipefail => shell.options.pipefail,
        Effect::History(word) => history_control(shell).contains(&word),
        Effect::Own => shell.zsh_options.contains(name),
        Effect::Always => true,
        Effect::Never => false,
    }
}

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
/// that are on, or off.
///
/// An option that the shell cannot follow is refused, so that a configuration does not
/// count on what does not happen: asking for what the shell does anyway, or against what
/// it cannot do, is taken.
pub(super) fn setopt(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let on = args[0] == b"setopt";
    let names = operands(args);
    if names.is_empty() {
        let mut listing = String::new();
        for &(name, effect) in ZSH_OPTIONS {
            if is_on(shell, name, effect) == on {
                let _ = writeln!(listing, "{name}");
            }
        }
        return Ok(print(shell, listing.as_bytes()));
    }
    let mut status = 0;
    for word in names {
        let command = lossy(&args[0]);
        let Some((name, effect, negated)) = zsh_option(word) else {
            shell.report(format_args!("{command}: no such option: {}", lossy(word)));
            status = 1;
            continue;
        };
        let wanted = on != negated;
        match effect {
            Effect::Shopt(shopt) => shell.set_shopt(shopt, wanted),
            Effect::Pipefail => shell.options.pipefail = wanted,
            Effect::History(control) => {
                let mut words = history_control(shell);
                words.retain(|&word| word != control);
                if wanted {
                    words.push(control);
                }
                shell.assign("HISTCONTROL", None, words.join(":").into_bytes(), false)?;
            }
            Effect::Own if wanted => {
                shell.zsh_options.insert(name);
            }
            Effect::Own => {
                shell.zsh_options.remove(name);
            }
            Effect::Always | Effect::Never => {
                if wanted != (effect == Effect::Always) {
                    let can = if wanted { "on" } else { "off" };
                    shell.report(format_args!("{command}: {name}: cannot be turned {can}"));
                    status = 1;
                }
            }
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
    shell.run_text(&text)?;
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
