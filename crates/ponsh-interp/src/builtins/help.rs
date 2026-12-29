//! The `help` builtin: how each builtin is called.

use super::print;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, lossy};

/// How each builtin is called, by name and in the order of the names. The lines for the
/// builtins bash has are the ones bash prints, since completion scripts read the options
/// out of them.
const USAGE: &[(&str, &str)] = &[
    (".", ". [-p path] filename [arguments]"),
    (":", ":"),
    ("[", "[ arg... ]"),
    ("abbr", "abbr [-g] [name=expansion ...] or abbr -e name ..."),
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

/// `help [-dms] [pattern ...]`: prints how the builtins that match are called.
pub(super) fn help(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut topics = args.iter().skip(1).map(|arg| lossy(arg)).peekable();
    while topics
        .peek()
        .is_some_and(|arg| arg.len() > 1 && arg.starts_with('-') && arg != "--")
    {
        topics.next();
    }
    if topics.peek().is_some_and(|arg| arg == "--") {
        topics.next();
    }
    let topics: Vec<_> = topics.collect();
    let mut out = String::new();
    let mut status = 0;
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
            shell.report(format_args!("help: no help topics match `{topic}'"));
            status = 1;
        }
        for (name, usage) in found {
            out.push_str(name);
            out.push_str(": ");
            out.push_str(usage);
            out.push('\n');
        }
    }
    let printed = print(shell, out.as_bytes());
    Ok(if printed == 0 { status } else { printed })
}
