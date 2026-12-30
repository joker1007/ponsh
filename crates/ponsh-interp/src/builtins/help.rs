//! The `help` builtin: how each builtin is called, and what it does.

use std::fmt::Write as _;

use ponsh_pattern::Pattern;

use super::{print, usage};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, lossy};

/// How each builtin is called, by name and in the order of the names. The lines for the
/// builtins bash has are the ones bash prints, since completion scripts read the options
/// out of them.
const USAGE: &[(&str, &str)] = &[
    (".", ". [-p path] filename [arguments]"),
    (":", ":"),
    ("[", "[ arg... ]"),
    ("abbr", "abbr [-g] name=expansion or abbr erase [-g] name"),
    ("add-zsh-hook", "add-zsh-hook [-d] hook function"),
    ("alias", "alias [-p] [name[=value] ... ]"),
    ("bg", "bg [job_spec ...]"),
    (
        "bind",
        "bind [-lpsvPSVX] [-m keymap] [-f filename] [-q name] [-u name] [-r keyseq] [-x keyseq:shell-command] [keyseq:readline-function or readline-command]",
    ),
    (
        "bindkey",
        "bindkey [-M keymap] [-l] [-e] [-v] [-s] [-r] [key [widget]]",
    ),
    ("break", "break [n]"),
    ("builtin", "builtin [shell-builtin [arg ...]]"),
    ("caller", "caller [expr]"),
    ("cd", "cd [-L|[-P [-e]]] [-@] [dir]"),
    ("command", "command [-pVv] command [arg ...]"),
    (
        "compgen",
        "compgen [-V varname] [-abcdefgjksuv] [-o option] [-A action] [-G globpat] [-W wordlist] [-F function] [-C command] [-X filterpat] [-P prefix] [-S suffix] [word]",
    ),
    (
        "complete",
        "complete [-abcdefgjksuv] [-pr] [-DEI] [-o option] [-A action] [-G globpat] [-W wordlist] [-F function] [-C command] [-X filterpat] [-P prefix] [-S suffix] [name ...]",
    ),
    (
        "completer",
        "completer [carapace | bash | files] name ... or completer -r name ... or completer -e | -d program ...",
    ),
    ("compopt", "compopt [-o|+o option] [-DEI] [name ...]"),
    ("continue", "continue [n]"),
    (
        "declare",
        "declare [-aAfFgiIlnrtux] [name[=value] ...] or declare -p [-aAfFilnrtux] [name ...]",
    ),
    ("defer", "defer [-12] [-c command | name [arg ...]]"),
    ("dirs", "dirs [-clpv] [+N] [-N]"),
    ("disown", "disown [-h] [-ar] [jobspec ... | pid ...]"),
    ("echo", "echo [-neE] [arg ...]"),
    ("enable", "enable [-a] [-dnps] [-f filename] [name ...]"),
    ("eval-cached", "eval-cached [--clear] command [arg ...]"),
    ("eval", "eval [arg ...]"),
    (
        "exec",
        "exec [-cl] [-a name] [command [argument ...]] [redirection ...]",
    ),
    ("exit", "exit [n]"),
    (
        "export",
        "export [-fn] [name[=value] ...] or export -p [-f]",
    ),
    ("false", "false"),
    (
        "fc",
        "fc [-e ename] [-lnr] [first] [last] or fc -s [pat=rep] [command]",
    ),
    ("fg", "fg [job_spec]"),
    ("getopts", "getopts optstring name [arg ...]"),
    ("hash", "hash [-lr] [-p pathname] [-dt] [name ...]"),
    ("help", "help [-dms] [pattern ...]"),
    (
        "history",
        "history [-c] [-d offset] [n] or history -anrw [filename] or history -ps arg [arg...]",
    ),
    ("hook", "hook add|remove event function | hook list [event]"),
    (
        "jobs",
        "jobs [-lnprs] [jobspec ...] or jobs -x command [args]",
    ),
    (
        "kill",
        "kill [-s sigspec | -n signum | -sigspec] pid | jobspec ... or kill -l [sigspec]",
    ),
    ("let", "let arg [arg ...]"),
    ("local", "local [option] name[=value] ..."),
    (
        "mapfile",
        "mapfile [-d delim] [-n count] [-O origin] [-s count] [-t] [-u fd] [-C callback] [-c quantum] [array]",
    ),
    ("path", "path [prepend|append|remove|dedup] [dir ...]"),
    ("popd", "popd [-n] [+N | -N]"),
    ("printf", "printf [-v var] format [arguments]"),
    ("pushd", "pushd [-n] [+N | -N | dir]"),
    ("pwd", "pwd [-LP]"),
    (
        "read",
        "read [-Eers] [-a array] [-d delim] [-i text] [-n nchars] [-N nchars] [-p prompt] [-t timeout] [-u fd] [name ...]",
    ),
    (
        "readarray",
        "readarray [-d delim] [-n count] [-O origin] [-s count] [-t] [-u fd] [-C callback] [-c quantum] [array]",
    ),
    (
        "readonly",
        "readonly [-aAf] [name[=value] ...] or readonly -p",
    ),
    ("return", "return [n]"),
    (
        "set",
        "set [-abefhkmnptuvxBCEHPT] [-o option-name] [--] [-] [arg ...]",
    ),
    ("setopt", "setopt [option ...]"),
    ("shift", "shift [n]"),
    ("shopt", "shopt [-pqsu] [-o] [optname ...]"),
    ("source", "source [-p path] filename [arguments]"),
    ("suspend", "suspend [-f]"),
    ("test", "test [expr]"),
    ("times", "times"),
    ("trap", "trap [-Plp] [[action] signal_spec ...]"),
    ("true", "true"),
    ("type", "type [-afptP] name [name ...]"),
    (
        "typeset",
        "typeset [-aAfFgiIlnrtux] name[=value] ... or typeset -p [-aAfFilnrtux] [name ...]",
    ),
    ("ulimit", "ulimit [-SHabcdefiklmnpqrstuvxPRT] [limit]"),
    ("umask", "umask [-p] [-S] [mode]"),
    ("unalias", "unalias [-a] name [name ...]"),
    ("unsetopt", "unsetopt [option ...]"),
    ("unset", "unset [-f] [-v] [-n] [name ...]"),
    ("wait", "wait [-fn] [-p var] [id ...]"),
    ("zle", "zle [-N widget [function]] [-l] [widget [args]]"),
    ("zsh-defer", "zsh-defer [-12] [-c command | name [arg ...]]"),
];

/// The page of the manual that says what the builtins do. The descriptions are taken from it
/// when they are asked for, so that there is one text to keep right.
const MANUAL: &str = include_str!("../../../../docs/man/ponshbuiltins.md");

/// What the manual says of the builtin `name`: the text below the lines of usage.
fn manual_entry(name: &str) -> Option<&'static str> {
    let entry = MANUAL.split("\n## ").skip(1).find_map(|entry| {
        let (heading, body) = entry.split_once('\n')?;
        // The code of the heading is what is between every other pair of backticks.
        let mut names = heading.split('`').skip(1).step_by(2);
        names.any(|found| found == name).then_some(body)
    })?;
    // The last entry of a section ends where the next section starts.
    let entry = entry.split("\n# ").next()?;
    let (_, below) = entry.split_once("```\n")?;
    let (_, text) = below.split_once("```\n")?;
    Some(text.trim_matches('\n'))
}

/// Adds a line of the manual to `out` as it reads without its markup.
fn push_plain(out: &mut String, line: &str) {
    for (index, piece) in line.split('`').enumerate() {
        if index % 2 == 1 {
            // Code is as it is written.
            out.push_str(piece);
            continue;
        }
        let mut rest = piece;
        while let Some((before, link)) = rest.split_once("](") {
            out.extend(before.chars().filter(|c| !matches!(c, '*' | '[')));
            rest = link.split_once(')').map_or("", |(_, after)| after);
        }
        out.extend(rest.chars().filter(|&c| c != '*'));
    }
}

/// Adds what the builtin `name` does to `out`, on lines that start with four blanks.
fn push_description(out: &mut String, name: &str) {
    let mut code = false;
    for line in manual_entry(name).unwrap_or_default().lines() {
        if line.starts_with("```") {
            code = !code;
        } else if line.is_empty() {
            out.push('\n');
        } else if code {
            let _ = writeln!(out, "        {line}");
        } else {
            out.push_str("    ");
            push_plain(out, line);
            out.push('\n');
        }
    }
}

/// The first sentence of what the builtin `name` does.
fn summary(name: &str) -> String {
    let text = manual_entry(name).unwrap_or_default();
    let paragraph = text.split("\n\n").next().unwrap_or_default();
    let mut plain = String::new();
    push_plain(&mut plain, &paragraph.replace('\n', " "));
    if let Some(end) = plain.find(". ") {
        plain.truncate(end + 1);
    }
    plain
}

/// How `help` writes about a builtin.
#[derive(Clone, Copy)]
enum Form {
    /// The usage and the description.
    Full,
    /// `-d`: the name and one sentence.
    Summary,
    /// `-m`: like a page of a manual.
    Page,
    /// `-s`: the usage alone.
    Usage,
}

/// Adds what `help` writes about the builtin `name` to `out`.
fn push_topic(out: &mut String, name: &str, usage: &str, form: Form) {
    let _ = match form {
        Form::Usage | Form::Full => writeln!(out, "{name}: {usage}"),
        Form::Summary => writeln!(out, "{name} - {}", summary(name)),
        Form::Page => writeln!(
            out,
            "NAME\n    {name} - {}\n\nSYNOPSIS\n    {usage}\n\nDESCRIPTION",
            summary(name)
        ),
    };
    if matches!(form, Form::Full | Form::Page) {
        push_description(out, name);
    }
    if matches!(form, Form::Page) {
        out.push_str("\nSEE ALSO\n    ponshbuiltins(1)\n\n");
    }
}

/// `help [-dms] [pattern ...]`: prints how the builtins that match are called and what they
/// do.
pub(super) fn help(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut form = Form::Full;
    let mut topics = &args[1..];
    while let Some((first, rest)) = topics.split_first() {
        let Some(options) = first.strip_prefix(b"-").filter(|text| !text.is_empty()) else {
            break;
        };
        topics = rest;
        if options == b"-" {
            break;
        }
        for option in options {
            form = match option {
                b'd' => Form::Summary,
                b'm' => Form::Page,
                b's' => Form::Usage,
                _ => return usage(shell, args, "usage: help [-dms] [pattern ...]"),
            };
        }
    }
    let topics: Vec<_> = topics.iter().map(|topic| lossy(topic)).collect();
    let mut out = String::new();
    if topics.is_empty() {
        for (_, usage) in USAGE {
            out.push_str(usage);
            out.push('\n');
        }
    }
    for topic in &topics {
        let exact = USAGE.iter().filter(|(name, _)| *name == topic.as_ref());
        let mut found: Vec<_> = exact.collect();
        if found.is_empty() {
            let starting = USAGE
                .iter()
                .filter(|(name, _)| name.starts_with(topic.as_ref()));
            found = starting.collect();
        }
        if found.is_empty() {
            let pattern = Pattern::new(topic.as_bytes(), shell.match_options());
            let matching = USAGE
                .iter()
                .filter(|(name, _)| pattern.matches(name.as_bytes()));
            found = matching.collect();
        }
        for (name, usage) in found {
            push_topic(&mut out, name, usage, form);
        }
    }
    // One that matches nothing is passed over if another one does.
    if out.is_empty()
        && let Some(topic) = topics.last()
    {
        shell.report(format_args!("help: no help topics match `{topic}'"));
        return Ok(1);
    }
    Ok(print(shell, out.as_bytes()))
}
