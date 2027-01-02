//! The builtin commands.

#![expect(
    clippy::unnecessary_wraps,
    reason = "every builtin has the one signature, whether or not it can stop the shell"
)]

use ponsh_expand::arith::{self, ArithError};
use ponsh_pattern::Charset;

use crate::escape::{self, Dialect};
use crate::exec::{Assign, Extent, ListKind, Rhs};
use crate::interactive::CommandSearch;
use crate::jobs::Ground;
use crate::shell::{Exec, Flow, Shell, TrapStatus};
use crate::targets::{
    Assigned, Key, Referent, Target, invalid_name, is_plain, is_subscript, no_variable,
    split_subscript,
};
use crate::util::{Bytes, describe, int_bytes, is_name, lossy, os_str, parse_int};
use crate::vars::{Hidden, Value, Var};
use std::borrow::Cow;
use std::fmt::Write as _;

mod complete;
mod dirs;
pub(crate) use dirs::listed as directory_stack;
mod extra;
pub(crate) use extra::ZSH_OPTIONS_ON;
mod fc;
mod help;
mod history;
mod jobs;
mod line;
mod printf;
pub(crate) mod read;
mod ulimit;

/// A builtin command. The first argument is the name it was called by. The result is the
/// exit status.
pub(crate) type Builtin = fn(&mut Shell, &[Bytes]) -> Exec<i32>;

/// The builtin spelled `name`.
pub(crate) fn find(name: &[u8]) -> Option<Builtin> {
    Some(match name {
        b":" | b"true" => |_, _| Ok(0),
        b"false" => |_, _| Ok(1),
        b"echo" => echo,
        b"printf" => printf::printf,
        b"test" | b"[" => crate::test::test,
        b"cd" => |shell, args| dirs::tracked(shell, args, dirs::cd),
        b"pwd" => dirs::pwd,
        b"pushd" => |shell, args| dirs::tracked(shell, args, dirs::pushd),
        b"popd" => |shell, args| dirs::tracked(shell, args, dirs::popd),
        b"dirs" => dirs::dirs,
        b"exit" => exit,
        b"return" => return_,
        b"break" | b"continue" => break_,
        b"shift" => shift,
        b"set" => set,
        b"unset" => unset,
        b"read" => read::read,
        b"mapfile" | b"readarray" => read::mapfile,
        b"eval" => eval,
        b"." | b"source" => source,
        b"trap" => trap,
        b"getopts" => getopts,
        b"wait" => jobs::wait,
        b"jobs" => jobs::jobs,
        b"history" => history::history,
        b"fc" => fc::fc,
        b"complete" => complete::complete,
        b"compgen" => complete::compgen,
        b"compopt" => complete::compopt,
        b"completer" => complete::completer,
        b"bindkey" => line::bindkey,
        b"zle" => line::zle,
        b"defer" | b"zsh-defer" => line::defer,
        b"bind" => line::bind,
        b"abbr" => line::abbr,
        b"hook" => line::hook,
        b"add-zsh-hook" => line::add_zsh_hook,
        b"fg" => jobs::fg,
        b"bg" => jobs::bg,
        b"suspend" => jobs::suspend,
        b"disown" => jobs::disown,
        b"command" => command,
        b"builtin" => builtin,
        b"type" => type_,
        b"let" => let_,
        b"shopt" => shopt,
        b"exec" => exec,
        b"umask" => umask,
        b"alias" => alias,
        b"unalias" => unalias,
        b"caller" => caller,
        b"ulimit" => ulimit::ulimit,
        b"enable" => enable,
        b"setopt" | b"unsetopt" => extra::setopt,
        b"path" => extra::path,
        b"eval-cached" => extra::eval_cached,
        b"hash" => hash,
        b"help" => help::help,
        b"kill" => kill,
        b"times" => times,
        _ => return None,
    })
}

/// The builtin spelled `name`, unless `enable -n` turned it off.
pub(crate) fn enabled(shell: &Shell, name: &[u8]) -> Option<Builtin> {
    find(name).filter(|_| !shell.disabled_builtins.contains(name))
}

/// `enable [-n] [-a] [-p] [name ...]`: turns builtins on or off, so that a program of the
/// name can be run instead, or lists them.
fn enable(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut names = operands(args);
    let (mut disable, mut all) = (false, false);
    while let Some((first, rest)) = names.split_first() {
        let options = first
            .strip_prefix(b"-")
            .filter(|options| !options.is_empty());
        let Some(options) = options else {
            break;
        };
        for option in options {
            match option {
                b'n' => disable = true,
                b'a' => all = true,
                b'p' | b's' => {}
                _ => return usage(shell, args, "invalid option"),
            }
        }
        names = rest;
    }
    if names.is_empty() {
        let mut listing = String::new();
        for name in NAMES {
            let disabled = shell.disabled_builtins.contains(name.as_bytes());
            if all || disabled == disable {
                let flag = if disabled { "-n " } else { "" };
                let _ = writeln!(listing, "enable {flag}{name}");
            }
        }
        return Ok(print(shell, listing.as_bytes()));
    }
    let mut status = 0;
    for name in names {
        if find(name).is_none() && !is_declaration(name) {
            shell.report(format_args!("enable: {}: not a shell builtin", lossy(name)));
            status = 1;
        } else if disable {
            shell.disabled_builtins.insert(name.clone());
        } else {
            shell.disabled_builtins.remove(name);
        }
    }
    Ok(status)
}

/// The names of the builtins, in order.
pub(crate) const NAMES: &[&str] = &[
    ".",
    ":",
    "[",
    "abbr",
    "add-zsh-hook",
    "alias",
    "bg",
    "bind",
    "bindkey",
    "break",
    "builtin",
    "caller",
    "cd",
    "command",
    "compgen",
    "complete",
    "completer",
    "compopt",
    "continue",
    "declare",
    "defer",
    "dirs",
    "disown",
    "echo",
    "enable",
    "eval",
    "eval-cached",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "getopts",
    "hash",
    "help",
    "history",
    "hook",
    "jobs",
    "kill",
    "let",
    "local",
    "mapfile",
    "path",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "return",
    "set",
    "setopt",
    "shift",
    "shopt",
    "source",
    "suspend",
    "test",
    "times",
    "trap",
    "true",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unset",
    "unsetopt",
    "wait",
    "zle",
    "zsh-defer",
];

/// The reserved words.
pub(crate) const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "case", "esac", "for", "select", "while", "until", "do",
    "done", "in", "function", "time", "{", "}", "!", "[[", "]]", "coproc",
];

/// The options of `shopt` that bash has and that are kept without effect, with what they
/// start as.
pub(crate) const OTHER_SHOPTS: &[(&str, bool)] = &[
    ("array_expand_once", false),
    ("assoc_expand_once", false),
    ("bash_source_fullpath", false),
    ("compat31", false),
    ("compat32", false),
    ("compat40", false),
    ("compat41", false),
    ("compat42", false),
    ("compat43", false),
    ("compat44", false),
    ("noexpand_translation", false),
    ("autocd", false),
    ("cdable_vars", false),
    ("cdspell", false),
    ("checkhash", false),
    ("checkjobs", false),
    ("checkwinsize", true),
    ("cmdhist", true),
    ("complete_fullquote", true),
    ("direxpand", false),
    ("dirspell", false),
    ("extdebug", false),
    ("extquote", true),
    ("force_fignore", true),
    ("globasciiranges", true),
    ("globskipdots", true),
    ("gnu_errfmt", false),
    ("histappend", false),
    ("histreedit", false),
    ("histverify", false),
    ("hostcomplete", true),
    ("huponexit", false),
    ("interactive_comments", true),
    ("lithist", false),
    ("localvar_inherit", false),
    ("localvar_unset", false),
    ("login_shell", false),
    ("mailwarn", false),
    ("no_empty_cmd_completion", false),
    ("patsub_replacement", true),
    ("progcomp", true),
    ("progcomp_alias", false),
    ("promptvars", true),
    ("restricted_shell", false),
    ("shift_verbose", false),
    ("sourcepath", true),
    ("varredir_close", false),
    ("xpg_echo", false),
];

/// The names of the options of `set -o`.
pub(crate) fn set_option_names() -> Vec<&'static str> {
    let acting = SET_OPTIONS.iter().map(|(name, _)| *name);
    let others = OTHER_SET_OPTIONS.iter().map(|(name, _)| *name);
    let mut names: Vec<&str> = acting.chain(others).collect();
    names.sort_unstable();
    names
}

/// The names of the options of `shopt`.
pub(crate) fn shopt_names() -> Vec<&'static str> {
    let others = OTHER_SHOPTS.iter().map(|(name, _)| *name);
    let mut names: Vec<&str> = SHOPT_OPTIONS.iter().copied().chain(others).collect();
    names.sort_unstable();
    names
}

/// Returns whether `name` is a builtin whose arguments may be assignments.
pub(crate) fn is_declaration(name: &[u8]) -> bool {
    matches!(
        name,
        b"declare" | b"typeset" | b"local" | b"export" | b"readonly"
    )
}

/// Whether `name` is a builtin whose arguments may be assignments, and `enable -n` did not
/// turn it off.
pub(crate) fn declares(shell: &Shell, name: &[u8]) -> bool {
    is_declaration(name) && !shell.disabled_builtins.contains(name)
}

/// Returns whether `name` is a builtin that POSIX calls special: an assignment in front of it
/// stays in the POSIX mode.
pub(crate) fn is_special(name: &[u8]) -> bool {
    matches!(
        name,
        b":" | b"."
            | b"source"
            | b"break"
            | b"continue"
            | b"eval"
            | b"exec"
            | b"exit"
            | b"export"
            | b"readonly"
            | b"return"
            | b"set"
            | b"shift"
            | b"times"
            | b"trap"
            | b"unset"
    )
}

/// Returns whether what the command `args` assigns goes to the variables behind those of the
/// assignments in front of it. In bash, that is so for builtins that are given the name of a
/// variable as an option or in an expression, and not for `read` and `mapfile`.
pub(crate) fn writes_through(args: &[Bytes]) -> bool {
    let mut words = args.iter().map(Vec::as_slice);
    let through = words.find(|word| !matches!(*word, b"command" | b"builtin" | b"-p" | b"--"));
    matches!(through, Some(b"let" | b"printf" | b"getopts" | b"wait"))
}

/// Returns whether the builtin `args` may be one that runs other commands of the shell.
pub(crate) fn runs_commands(args: &[Bytes]) -> bool {
    matches!(
        args[0].as_slice(),
        b"eval" | b"." | b"source" | b"command" | b"builtin" | b"fc"
    )
}

/// How many words come before the name of a declaration builtin in `args`: `command` and
/// `builtin` with their options, or none. `None` if `args` is another command.
pub(crate) fn words_before_declaration(shell: &Shell, args: &[Bytes]) -> Option<usize> {
    let mut before = 0;
    loop {
        let name = args.get(before)?.as_slice();
        if declares(shell, name) {
            return Some(before);
        }
        let is_command = name == b"command";
        if !is_command && name != b"builtin" || enabled(shell, name).is_none() {
            return None;
        }
        before += 1;
        while is_command && args.get(before).is_some_and(|arg| arg == b"-p") {
            before += 1;
        }
        if args.get(before).is_some_and(|arg| arg == b"--") {
            before += 1;
        }
    }
}

/// Takes the variable `name` out of `hidden`, so that what is in its place stays. Returns its
/// name and what was hidden first, or `None` if there is nothing of that name.
fn take_hidden(hidden: &mut Hidden, name: &str) -> Option<(String, Option<Var>)> {
    let first = hidden.iter().position(|(hidden, _)| hidden == name)?;
    let taken = hidden.remove(first);
    hidden.retain(|(hidden, _)| hidden != name);
    Some(taken)
}

/// Returns whether `name` is a reserved word.
fn is_keyword(name: &[u8]) -> bool {
    KEYWORDS.iter().any(|keyword| keyword.as_bytes() == name)
}

/// Writes `text` to standard output, or to the command substitution that collects it, and
/// returns the exit status of the builtin.
pub(crate) fn print(shell: &Shell, text: &[u8]) -> i32 {
    if let Some(captured) = shell.captured.borrow_mut().as_mut() {
        captured.extend_from_slice(text);
        return 0;
    }
    match ponsh_sys::write_all(ponsh_sys::STDOUT, text) {
        Ok(()) => 0,
        Err(error) => {
            shell.report(format_args!("write error: {}", describe(&error)));
            1
        }
    }
}

/// The text that a builtin adds its output to, for [`print_added`]: what a command substitution
/// has collected so far, or nothing. This way the output is not built and then copied.
fn printed(shell: &Shell) -> Bytes {
    let mut captured = shell.captured.borrow_mut();
    captured.as_mut().map_or_else(Bytes::new, std::mem::take)
}

/// Does what [`print`] does, for a builtin that has added its output to what [`printed`] gave.
fn print_added(shell: &Shell, text: Bytes) -> i32 {
    if let Some(captured) = shell.captured.borrow_mut().as_mut() {
        debug_assert!(captured.is_empty(), "something was printed in between");
        *captured = text;
        return 0;
    }
    print(shell, &text)
}

/// Reports a usage error of the builtin `args[0]` and returns the status for it.
fn usage(shell: &Shell, args: &[Bytes], message: &str) -> Exec<i32> {
    shell.report(format_args!("{}: {message}", lossy(&args[0])));
    Ok(2)
}

/// The operands of `args`: what follows the name, without a leading `--`.
fn operands(args: &[Bytes]) -> &[Bytes] {
    match args.get(1) {
        Some(first) if first == b"--" => &args[2..],
        _ => &args[1..],
    }
}

fn echo(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut newline = true;
    let mut escapes = false;
    let mut words = &args[1..];
    while let Some((first, rest)) = words.split_first() {
        let flags = match first.strip_prefix(b"-") {
            Some(flags) if !flags.is_empty() && flags.iter().all(|flag| b"neE".contains(flag)) => {
                flags
            }
            _ => break,
        };
        for flag in flags {
            match flag {
                b'n' => newline = false,
                b'e' => escapes = true,
                _ => escapes = false,
            }
        }
        words = rest;
    }
    let charset = shell.vars.charset();
    let mut line = printed(shell);
    line.reserve(words.iter().map(|word| word.len() + 1).sum());
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            line.push(b' ');
        }
        if escapes {
            let (text, stopped) = escape::unescape(word, Dialect::Echo, charset);
            line.extend_from_slice(&text);
            if stopped {
                return Ok(print_added(shell, line));
            }
        } else {
            line.extend_from_slice(word);
        }
    }
    if newline {
        line.push(b'\n');
    }
    Ok(print_added(shell, line))
}

/// The number a builtin was given as its optional argument, or `None` after a report if it
/// is not a number. As in bash, a second argument abandons the command line.
fn count_operand(shell: &mut Shell, args: &[Bytes], default: i64) -> Exec<Option<i64>> {
    let Some((text, more)) = operands(args).split_first() else {
        return Ok(Some(default));
    };
    let Some(number) = parse_int(text) else {
        shell.report(format_args!(
            "{}: {}: numeric argument required",
            lossy(&args[0]),
            lossy(text)
        ));
        return Ok(None);
    };
    if more.is_empty() {
        return Ok(Some(number));
    }
    shell.report(format_args!("{}: too many arguments", lossy(&args[0])));
    // All of the string given to `-c` counts as one command line, but for the end of the
    // shell a trap keeps its status.
    let ending = matches!(shell.trap_status, TrapStatus::Ending(_));
    Err(if shell.command_string && !ending {
        shell.status = 1;
        Flow::Exit
    } else {
        shell.status = 2;
        Flow::AbortAll
    })
}

fn exit(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if shell.interactive && shell.is_typed() && !shell.may_end() {
        return Ok(1);
    }
    let last = match shell.trap_status {
        TrapStatus::None => shell.status,
        TrapStatus::Passing(status) | TrapStatus::Ending(status) => status,
    };
    let Some(status) = count_operand(shell, args, i64::from(last))? else {
        return Ok(2);
    };
    shell.status = (status & 0xff) as i32;
    Err(Flow::Exit)
}

fn return_(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let status = count_operand(shell, args, i64::from(shell.status))?;
    if shell.call_stack.is_empty() && shell.source_depth == 0 {
        shell.report(format_args!(
            "return: can only return from a function or sourced script"
        ));
        return Ok(2);
    }
    let status = status.map_or(2, |status| (status & 0xff) as i32);
    shell.status_before_return = shell.status;
    shell.status = status;
    Err(Flow::Return)
}

fn break_(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if shell.loop_depth == 0 {
        shell.report(format_args!(
            "{}: only meaningful in a loop",
            lossy(&args[0])
        ));
        return Ok(0);
    }
    let levels = match count_operand(shell, args, 1)? {
        Some(levels) if levels >= 1 => u32::try_from(levels).unwrap_or(u32::MAX),
        // As in bash, this leaves all the loops.
        Some(levels) => {
            shell.report(format_args!(
                "{}: {levels}: loop count out of range",
                lossy(&args[0])
            ));
            shell.status = 1;
            // It is a failure still, but the loops are left before anything looks at that.
            let fatal = shell.options.errexit && shell.no_errexit == 0;
            return Err(if fatal {
                Flow::Exit
            } else {
                Flow::Break(shell.loop_depth)
            });
        }
        None => {
            shell.status = 2;
            return Err(if shell.interactive {
                Flow::AbortAll
            } else {
                Flow::Exit
            });
        }
    };
    let levels = levels.min(shell.loop_depth);
    shell.status = 0;
    Err(if args[0] == b"break" {
        Flow::Break(levels)
    } else {
        Flow::Continue(levels)
    })
}

fn shift(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let Some(count) = count_operand(shell, args, 1)? else {
        return Ok(2);
    };
    match usize::try_from(count) {
        Ok(count) if count <= shell.positional.len() => {
            shell.positional.drain(..count);
            Ok(0)
        }
        _ => Ok(1),
    }
}

/// How an option is named when the shell is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionName {
    /// By its letter for `set`, as in `-e`.
    Letter(u8),
    /// By its name for `set -o`, as in `-o pipefail`.
    Set(String),
    /// By its name for `shopt`, as in `-O extglob`.
    Shopt(String),
}

/// An option that is turned on or off when the shell is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartOption {
    /// Which option it is.
    pub name: OptionName,
    /// Whether it is turned on.
    pub on: bool,
}

/// The error for the name of an option that there is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownOption(StartOption);

impl std::fmt::Display for UnknownOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sign = if self.0.on { '-' } else { '+' };
        match &self.0.name {
            OptionName::Letter(letter) => {
                write!(f, "{sign}{}: invalid option", char::from(*letter))
            }
            OptionName::Set(name) => write!(f, "{name}: invalid option name"),
            OptionName::Shopt(name) => write!(f, "{name}: invalid shell option name"),
        }
    }
}

impl std::error::Error for UnknownOption {}

impl Shell {
    /// Turns an option on or off, as the command line of the shell asks.
    ///
    /// # Errors
    ///
    /// If there is no option of the name.
    pub fn start_with(&mut self, option: &StartOption) -> Result<(), UnknownOption> {
        let was_posix = self.is_posix();
        let found = match &option.name {
            OptionName::Letter(letter) => {
                let known = SET_OPTIONS
                    .iter()
                    .find(|(_, known)| *known == Some(*letter));
                match known {
                    Some((name, _)) => self.option_by_name(name),
                    // Letters of bash that have no effect.
                    None if b"hbPkpt".contains(letter) => return Ok(()),
                    None => None,
                }
            }
            OptionName::Set(name) => self.option_by_name(name),
            OptionName::Shopt(name) => self.shopt_by_name(name),
        };
        *found.ok_or_else(|| UnknownOption(option.clone()))? = option.on;
        if matches!(&option.name, OptionName::Set(name) if name == "posix") {
            self.heed_posix(was_posix);
        }
        // Nobody could take that back at a prompt.
        if self.interactive && !self.subshell {
            self.options.noexec = false;
        }
        Ok(())
    }

    /// Whether `set -o posix` is in effect.
    pub(crate) fn is_posix(&self) -> bool {
        self.posix
    }

    /// Does what follows from `set -o posix` or `set +o posix`, if the option `was` not so
    /// before: aliases are expanded in the POSIX mode, and after it as if nobody had asked.
    fn heed_posix(&mut self, was: bool) {
        let is = self.other_options.get("posix") == Some(&true);
        self.posix = is;
        if is != was {
            self.shopts.expand_aliases = is || self.interactive;
        }
    }

    /// The option of `set -o` spelled `name`.
    pub(crate) fn option_by_name(&mut self, name: &str) -> Option<&mut bool> {
        let options = &mut self.options;
        Some(match name {
            "allexport" => &mut options.allexport,
            "braceexpand" => &mut options.braceexpand,
            "errexit" => &mut options.errexit,
            "errtrace" => &mut options.errtrace,
            "functrace" => &mut options.functrace,
            "histexpand" => &mut options.histexpand,
            "history" => &mut options.history,
            "noclobber" => &mut options.noclobber,
            "monitor" => &mut options.monitor,
            "noexec" => &mut options.noexec,
            "noglob" => &mut options.noglob,
            "nounset" => &mut options.nounset,
            "pipefail" => &mut options.pipefail,
            "verbose" => &mut options.verbose,
            "xtrace" => &mut options.xtrace,
            _ => return self.other_options.get_mut(name),
        })
    }

    /// The value of `SHELLOPTS`: the options of `set -o` that are on, in order.
    pub(crate) fn shell_options(&self) -> String {
        let options = &self.options;
        let acting = [
            ("allexport", options.allexport),
            ("braceexpand", options.braceexpand),
            ("errexit", options.errexit),
            ("errtrace", options.errtrace),
            ("functrace", options.functrace),
            ("histexpand", options.histexpand),
            ("history", options.history),
            ("noclobber", options.noclobber),
            ("monitor", options.monitor),
            ("noexec", options.noexec),
            ("noglob", options.noglob),
            ("nounset", options.nounset),
            ("pipefail", options.pipefail),
            ("verbose", options.verbose),
            ("xtrace", options.xtrace),
        ];
        let others = self.other_options.iter().map(|(name, on)| (*name, *on));
        let on = acting.into_iter().chain(others).filter(|(_, on)| *on);
        let mut names: Vec<&str> = on.map(|(name, _)| name).collect();
        names.sort_unstable();
        names.join(":")
    }

    /// The value of `BASHOPTS`: the options of `shopt` that are on, in order.
    pub(crate) fn shopt_options(&self) -> String {
        let options = &self.shopts;
        let acting = [
            ("dotglob", options.dotglob),
            ("extglob", options.extglob),
            ("failglob", options.failglob),
            ("globstar", options.globstar),
            ("nocaseglob", options.nocaseglob),
            ("nocasematch", options.nocasematch),
            ("nullglob", options.nullglob),
            ("expand_aliases", options.expand_aliases),
            ("lastpipe", options.lastpipe),
            ("inherit_errexit", options.inherit_errexit),
            ("execfail", options.execfail),
        ];
        let others = self.other_shopts.iter().map(|(name, on)| (*name, *on));
        let on = acting.into_iter().chain(others).filter(|(_, on)| *on);
        let mut names: Vec<&str> = on.map(|(name, _)| name).collect();
        names.sort_unstable();
        names.join(":")
    }

    /// Turns the option `name` of `shopt` on or off, if there is one.
    pub(crate) fn set_shopt(&mut self, name: &str, on: bool) {
        if let Some(option) = self.shopt_by_name(name) {
            *option = on;
        }
    }

    /// Whether the option `name` of `shopt` is on.
    pub(crate) fn shopt(&mut self, name: &str) -> bool {
        self.shopt_by_name(name).is_some_and(|option| *option)
    }

    /// The option of `shopt` spelled `name`.
    fn shopt_by_name(&mut self, name: &str) -> Option<&mut bool> {
        let options = &mut self.shopts;
        Some(match name {
            "dotglob" => &mut options.dotglob,
            "extglob" => &mut options.extglob,
            "failglob" => &mut options.failglob,
            "globstar" => &mut options.globstar,
            "nocaseglob" => &mut options.nocaseglob,
            "nocasematch" => &mut options.nocasematch,
            "nullglob" => &mut options.nullglob,
            "expand_aliases" => &mut options.expand_aliases,
            "lastpipe" => &mut options.lastpipe,
            "inherit_errexit" => &mut options.inherit_errexit,
            "execfail" => &mut options.execfail,
            _ => return self.other_shopts.get_mut(name),
        })
    }
}

/// The names of the options of `set -o`, with the letter of each that has one.
const SET_OPTIONS: &[(&str, Option<u8>)] = &[
    ("allexport", Some(b'a')),
    ("braceexpand", Some(b'B')),
    ("errexit", Some(b'e')),
    ("errtrace", Some(b'E')),
    ("functrace", Some(b'T')),
    ("histexpand", Some(b'H')),
    ("history", None),
    ("monitor", Some(b'm')),
    ("noclobber", Some(b'C')),
    ("noexec", Some(b'n')),
    ("noglob", Some(b'f')),
    ("nounset", Some(b'u')),
    ("pipefail", None),
    ("verbose", Some(b'v')),
    ("xtrace", Some(b'x')),
];

/// Options of `set` that bash has and that are kept without effect, with how they start.
pub(crate) const OTHER_SET_OPTIONS: &[(&str, bool)] = &[
    ("emacs", false),
    ("hashall", true),
    ("ignoreeof", false),
    ("interactive-comments", true),
    ("keyword", false),
    ("nolog", false),
    ("notify", false),
    ("onecmd", false),
    ("physical", false),
    ("posix", false),
    ("privileged", false),
    ("vi", false),
];

const SHOPT_OPTIONS: &[&str] = &[
    "dotglob",
    "expand_aliases",
    "extglob",
    "failglob",
    "globstar",
    "inherit_errexit",
    "execfail",
    "lastpipe",
    "nocaseglob",
    "nocasematch",
    "nullglob",
];

/// A value as `declare -p` prints it: inside double quotes, or as `$'...'` if something in it
/// cannot be shown.
pub(crate) fn double_quoted(text: &[u8], charset: Charset) -> Bytes {
    if escape::has_unprintable(text, charset) {
        return escape::quote_bytes(text, charset);
    }
    let mut out = Bytes::with_capacity(text.len() + 2);
    out.push(b'"');
    for &byte in text {
        if matches!(byte, b'"' | b'\\' | b'$' | b'`') {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out.push(b'"');
    out
}

/// The key of an associative array as `declare -p` prints it: quoted only if it has to be.
pub(crate) fn quoted_key(key: &[u8], charset: Charset) -> Bytes {
    let special = |(at, byte): (usize, &u8)| match byte {
        b'#' => at == 0,
        // Here it can stand for a home directory.
        b'~' => at == 0 || matches!(key[at - 1], b':' | b'='),
        byte => b" !\"$&'()*;<>?[\\]^`{|}".contains(byte),
    };
    // A lone @ would stand for all elements.
    if key == b"@" || key.iter().enumerate().any(special) || escape::has_unprintable(key, charset) {
        double_quoted(key, charset)
    } else {
        key.to_vec()
    }
}

/// A value as it can be read back, quoted only if it has to be.
fn shell_quoted(text: &[u8], charset: Charset) -> Bytes {
    let plain = !text.is_empty()
        && text
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./=:,+@%".contains(byte));
    if plain {
        text.to_vec()
    } else {
        escape::quote_value(text, charset)
    }
}

/// Ends what is running if an option has just been set that nothing more is to run. The
/// lines that follow are still read, for the errors in them.
fn heed_noexec(shell: &mut Shell, status: i32) -> Exec<i32> {
    if !shell.options.noexec {
        return Ok(status);
    }
    // Nobody could take it back at a prompt.
    if shell.interactive && !shell.subshell {
        shell.options.noexec = false;
        return Ok(status);
    }
    shell.status = status;
    Err(Flow::Abort)
}

/// Makes `args` the positional parameters, as `set` does.
fn give_positional(shell: &mut Shell, args: &[Bytes]) {
    shell.positional = args.to_vec();
    // Those of a function are its own.
    shell.positional_set |= shell.call_stack.is_empty();
}

fn set(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if args.len() == 1 {
        let charset = shell.vars.charset();
        let mut lines: Vec<Bytes> = Vec::new();
        for (name, var) in shell.vars.iter() {
            if let Some(Value::Scalar(text)) = &shell.listed(name, var).value {
                let mut line = name.as_bytes().to_vec();
                line.push(b'=');
                line.extend_from_slice(&shell_quoted(text, charset));
                line.push(b'\n');
                lines.push(line);
            }
        }
        lines.sort_unstable();
        return Ok(print(shell, &lines.concat()));
    }
    let mut index = 1;
    while let Some(arg) = args.get(index) {
        let (enable, flags) = match arg.split_first() {
            Some((b'-', flags)) => (true, flags),
            Some((b'+', flags)) => (false, flags),
            _ => break,
        };
        index += 1;
        if arg == b"--" {
            give_positional(shell, &args[index..]);
            return heed_noexec(shell, 0);
        }
        if arg == b"-" {
            break;
        }
        for &flag in flags {
            if flag == b'o' {
                let Some(name) = args.get(index) else {
                    let mut listing = String::new();
                    for name in set_option_names() {
                        let on = shell.option_by_name(name).is_some_and(|option| *option);
                        if enable {
                            let _ =
                                writeln!(listing, "{name:<15}\t{}", if on { "on" } else { "off" });
                        } else {
                            let _ = writeln!(listing, "set {}o {name}", if on { '-' } else { '+' });
                        }
                    }
                    return Ok(print(shell, listing.as_bytes()));
                };
                index += 1;
                let name = lossy(name).into_owned();
                let was_posix = shell.is_posix();
                match shell.option_by_name(&name) {
                    Some(option) => *option = enable,
                    None => return usage(shell, args, &format!("{name}: invalid option name")),
                }
                shell.heed_posix(was_posix);
                continue;
            }
            let option = StartOption {
                name: OptionName::Letter(flag),
                on: enable,
            };
            if let Err(error) = shell.start_with(&option) {
                return usage(shell, args, &error.to_string());
            }
        }
    }
    if index < args.len() {
        give_positional(shell, &args[index..]);
    }
    heed_noexec(shell, 0)
}

fn shopt(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut change = None;
    let mut quiet = false;
    let mut reusable = false;
    let mut set_options = false;
    let mut index = 1;
    while let Some(flags) = args.get(index).and_then(|arg| arg.strip_prefix(b"-")) {
        for flag in flags {
            match flag {
                b's' => change = Some(true),
                b'u' => change = Some(false),
                b'q' => quiet = true,
                b'o' => set_options = true,
                b'p' => reusable = true,
                _ => return usage(shell, args, "invalid option"),
            }
        }
        index += 1;
    }
    let names: Vec<String> = args[index..]
        .iter()
        .map(|name| lossy(name).into_owned())
        .collect();
    let all: Vec<String> = if set_options {
        set_option_names().into_iter().map(str::to_owned).collect()
    } else {
        shopt_names().into_iter().map(str::to_owned).collect()
    };
    let listed = names.is_empty();
    let was_posix = shell.is_posix();
    let mut status = 0;
    let mut listing = String::new();
    for name in if listed { &all } else { &names } {
        let option = if set_options {
            shell.option_by_name(name)
        } else {
            shell.shopt_by_name(name)
        };
        let Some(option) = option else {
            if change.is_none() || !listed {
                shell.report(format_args!("shopt: {name}: invalid shell option name"));
                status = 1;
            }
            continue;
        };
        match change {
            Some(value) if !listed => *option = value,
            Some(value) if *option != value => {}
            _ => {
                if !*option && !listed {
                    status = 1;
                }
                let _ = match (reusable, set_options, *option) {
                    (false, _, on) => {
                        // bash lists all of the options of `set -o` the way `set -o` does.
                        let width = if set_options && listed { 15 } else { 20 };
                        let state = if on { "on" } else { "off" };
                        writeln!(listing, "{name:<width$}\t{state}")
                    }
                    (true, false, on) => {
                        writeln!(listing, "shopt -{} {name}", if on { 's' } else { 'u' })
                    }
                    (true, true, on) => {
                        writeln!(listing, "set {}o {name}", if on { '-' } else { '+' })
                    }
                };
            }
        }
    }
    shell.heed_posix(was_posix);
    if !quiet && !listing.is_empty() {
        return Ok(print(shell, listing.as_bytes()).max(status));
    }
    heed_noexec(shell, status)
}

/// Takes the function `name` away. Reports it and returns false if `readonly -f` keeps it.
fn remove_function(shell: &mut Shell, name: &[u8]) -> bool {
    if shell.readonly_functions.contains(name) {
        let name = lossy(name);
        shell.report(format_args!(
            "unset: {name}: cannot unset: readonly function"
        ));
        return false;
    }
    shell.functions.remove(name);
    shell.exported_functions.remove(name);
    true
}

fn unset(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut names = &args[1..];
    let (mut functions, mut variables, mut references) = (false, false, false);
    while let Some((first, rest)) = names.split_first() {
        let Some(flags) = first.strip_prefix(b"-").filter(|flags| !flags.is_empty()) else {
            break;
        };
        names = rest;
        if flags == b"-" {
            break;
        }
        for flag in flags {
            match flag {
                b'f' => functions = true,
                b'v' => variables = true,
                b'n' => references = true,
                _ => return usage(shell, args, "invalid option"),
            }
        }
    }
    if functions && variables {
        shell.report(format_args!(
            "unset: cannot simultaneously unset a function and a variable"
        ));
        return Ok(1);
    }
    let expanded = std::mem::take(&mut shell.expanded_keys);
    let mut status = 0;
    for (at, name) in names.iter().enumerate() {
        if functions {
            if !remove_function(shell, name) {
                status = 1;
            }
            continue;
        }
        let (variable, subscript) = split_subscript(name);
        let Some(variable) = std::str::from_utf8(variable)
            .ok()
            .filter(|name| is_name(name.as_bytes()))
        else {
            shell.report(format_args!(
                "unset: {}: not a valid identifier",
                lossy(name)
            ));
            status = 1;
            continue;
        };
        let key = if expanded.contains(&(names.len() - at)) {
            Key::Expanded
        } else {
            Key::Raw
        };
        // It is the reference that goes, unless the variable that covers it is to stay.
        let uncovered = subscript.is_none()
            && !shell.vars.is_readonly(variable)
            && shell.vars.uncover_reference(variable);
        let var = shell.vars.get(variable);
        let (existed, reference) = (var.is_some(), var.is_some_and(|var| var.nameref));
        let removed = if references {
            // What is no reference stays.
            if reference {
                shell.unset(variable, None)
            } else {
                Ok(())
            }
        } else if reference {
            unset_referent(shell, variable, subscript, key)
        } else {
            unset_named(shell, variable, subscript, key)
        };
        if uncovered {
            shell.vars.cover_reference(variable);
        }
        if let Err(error) = removed {
            if error.is_fatal() {
                return shell.fail_for(&error);
            }
            shell.report(format_args!("unset: {error}"));
            status = 1;
        }
        let may_be_function = !existed && !variables && !references;
        if may_be_function && !remove_function(shell, name) {
            status = 1;
        }
    }
    Ok(status)
}

/// Removes the variable `name`, which is no reference, or its element with the text `subscript`
/// between the brackets.
fn unset_named(
    shell: &mut Shell,
    name: &str,
    subscript: Option<&[u8]>,
    key: Key,
) -> Result<(), ArithError> {
    let Some(text) = subscript else {
        return shell.unset(name, None);
    };
    if text.is_empty() {
        // As in bash, this names nothing, whatever the variable is.
        return Ok(());
    }
    // What is read-only is refused before the subscript runs any commands.
    let is_final = key == Key::Expanded || shell.expands_once();
    if is_final || shell.vars.is_readonly(name) {
        return shell.unset(name, Some(text));
    }
    if !shell.is_associative(name) {
        if !is_plain(text)
            && shell.vars.get(name).is_some()
            && let Some(removed) =
                shell.without_substitutions(|shell| unset_expanded(shell, name, text))
        {
            return removed;
        }
        // With an expansion in it, this is an error in the expression.
        return shell.unset(name, Some(text));
    }
    if !is_subscript(text) {
        // As in bash, this names nothing.
        return Ok(());
    }
    let key = shell.expand_subscript(text)?;
    if key.is_empty() {
        return Err(ArithError::refused(format!(
            "[{}]: bad array subscript",
            lossy(text)
        )));
    }
    shell.unset(name, Some(&key))
}

/// Expands `text`, and removes the element of `name`, which is no associative array, whose
/// subscript this gives.
fn unset_expanded(shell: &mut Shell, name: &str, text: &[u8]) -> Result<(), ArithError> {
    let Some(index) = shell.expand_harmless_index(text)? else {
        return shell.unset(name, Some(text));
    };
    if matches!(index.as_slice(), b"@" | b"*") {
        // What a value brings in is an expression, and does not stand for all elements.
        shell.index(&index)?;
    }
    // Unlike `a[]`, a subscript that expands to nothing is the expression 0.
    let index = if index.is_empty() {
        b"0"
    } else {
        index.as_slice()
    };
    shell.unset(name, Some(index))
}

/// Removes what the reference `name` stands for, or the element `subscript` of it. A
/// reference to nothing is itself removed.
fn unset_referent(
    shell: &mut Shell,
    name: &str,
    subscript: Option<&[u8]>,
    key: Key,
) -> Result<(), ArithError> {
    match shell.follow(name) {
        Referent::Variable(target) => unset_named(shell, &target, subscript, key),
        // An element has none of its own, and neither has what is not there.
        _ if subscript.is_some() => Ok(()),
        Referent::Element { array, subscript } => {
            let Referent::Variable(array) = shell.follow(&array) else {
                return Ok(());
            };
            // The subscript may run commands, so it is left alone if there is nothing to remove.
            let var = shell.vars.get(&array);
            let removes = var.is_some_and(|var| !var.readonly);
            let key = if !removes || shell.expands_once() {
                Cow::Borrowed(subscript.as_slice())
            } else {
                shell.expand_subscript(&subscript)?
            };
            match shell.unset(&array, Some(&key)) {
                // As in bash, it is no error here that the variable is no array.
                Err(error) if error.is_name() => Ok(()),
                result => result,
            }
        }
        Referent::Unbound(reference) => shell.unset(&reference, None),
        Referent::Circle => shell.unset(name, None),
    }
}

fn eval(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let source = operands(args).join(&b' ');
    shell.run_as_builtin(&source)?;
    Ok(shell.status)
}

fn source(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let operands = operands(args);
    let Some(name) = operands.first() else {
        return usage(shell, args, "filename argument required");
    };
    let path = if name.contains(&b'/') {
        Some(name.clone())
    } else {
        let search = shell
            .lookup("PATH")
            .map_or_default(std::borrow::Cow::into_owned);
        let candidates = search.split(|&byte| byte == b':').map(|directory| {
            let mut path = if directory.is_empty() {
                b".".to_vec()
            } else {
                directory.to_vec()
            };
            path.push(b'/');
            path.extend_from_slice(name);
            path
        });
        let is_file =
            |path: &Bytes| std::fs::metadata(os_str(path)).is_ok_and(|file| file.is_file());
        candidates.chain([name.clone()]).find(is_file)
    };
    let text = path.as_ref().map(|path| crate::exec::read_file(path));
    let text = match text {
        Some(Ok(text)) => text,
        Some(Err(error)) => {
            shell.end_if_given_up(&error)?;
            shell.report(format_args!("{}: {}", lossy(name), describe(&error)));
            return Ok(1);
        }
        None => {
            shell.report(format_args!("{}: file not found", lossy(name)));
            return Ok(1);
        }
    };
    let saved = (operands.len() > 1)
        .then(|| std::mem::replace(&mut shell.positional, operands[1..].to_vec()));
    // Only what this file sets counts, or a file that it reads without arguments.
    shell.positional_set = false;
    shell.source_depth += 1;
    shell.enter_source(path.unwrap_or_default());
    // The trap for every command is not for those of the file, unless it sets one itself.
    let debug_trap = (!shell.options.functrace)
        .then(|| shell.traps.remove("DEBUG"))
        .flatten();
    shell.debug_armed = shell.traps.contains_key("DEBUG");
    let ran = shell.nested(|shell| shell.run_any_lines(&text, Extent::Builtin, 0));
    if let Some(command) = debug_trap {
        shell.traps.entry("DEBUG".to_owned()).or_insert(command);
    }
    shell.debug_armed = shell.traps.contains_key("DEBUG");
    // The file is no longer being read when the trap runs.
    shell.sources.pop();
    let result = shell.run_return_trap(ran, None);
    if result == Ok(false) {
        shell.status = 0;
    }
    shell.source_depth -= 1;
    if let Some(positional) = saved {
        // The parameters that the file has set outlive it, but for a file read in a function.
        let kept = std::mem::take(&mut shell.positional_set);
        if !kept || !shell.call_stack.is_empty() {
            shell.positional = positional;
        }
    }
    match result {
        Ok(_) | Err(Flow::Return) => Ok(shell.status),
        Err(flow) => Err(flow),
    }
}

/// The name a trap condition is stored under: `EXIT`, `ERR`, `DEBUG`, `RETURN` or a signal
/// name without `SIG`.
fn condition_name(text: &[u8]) -> Option<String> {
    let text = lossy(text).to_ascii_uppercase();
    let name = text.strip_prefix("SIG").unwrap_or(&text);
    if matches!(name, "EXIT" | "ERR" | "DEBUG" | "RETURN") {
        return Some(name.to_owned());
    }
    if name == "0" {
        return Some("EXIT".to_owned());
    }
    let number = match name.parse::<i32>() {
        Ok(number) => Some(number),
        Err(_) => ponsh_sys::signal_number(name),
    };
    number.and_then(ponsh_sys::signal_name).map(str::to_owned)
}

/// Where `trap` lists the condition `name`: `EXIT`, the signals by their number, and then the
/// others by their name.
fn listing_place(name: &str) -> (i32, String) {
    let number = if name == "EXIT" {
        0
    } else {
        ponsh_sys::signal_number(name).unwrap_or(i32::MAX)
    };
    (number, name.to_owned())
}

fn trap(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = operands(args);
    if operands.first().is_some_and(|first| first == b"-l") {
        let names: Vec<String> = ponsh_sys::signals()
            .map(|(name, number)| format!("{number}) SIG{name}\n"))
            .collect();
        return Ok(print(shell, names.concat().as_bytes()));
    }
    let listing = operands.is_empty() || operands[0] == b"-p";
    if listing {
        // With names after -p, only their traps.
        let mut wanted = Vec::new();
        for condition in operands.iter().skip(1) {
            let Some(name) = condition_name(condition) else {
                shell.report(format_args!(
                    "trap: {}: invalid signal specification",
                    lossy(condition)
                ));
                return Ok(1);
            };
            wanted.push(name);
        }
        let traps = shell.parent_traps.as_ref().unwrap_or(&shell.traps);
        if operands.len() <= 1 {
            wanted.extend(traps.keys().cloned());
            wanted.sort_by_key(|name| listing_place(name));
        }
        let mut text = Bytes::new();
        for name in &wanted {
            let Some(command) = traps.get(name) else {
                continue;
            };
            text.extend_from_slice(b"trap -- ");
            text.extend_from_slice(&escape::quote_literal(command));
            let prefix = if ponsh_sys::signal_number(name).is_some() {
                " SIG"
            } else {
                " "
            };
            text.extend_from_slice(format!("{prefix}{name}\n").as_bytes());
        }
        return Ok(print(shell, &text));
    }
    // A first operand that is a number means every operand is a condition to reset.
    let reset_all = operands[0].iter().all(u8::is_ascii_digit) && !operands[0].is_empty();
    let action = if reset_all || operands.len() == 1 {
        None
    } else {
        let action = &operands[0];
        operands = &operands[1..];
        (action != b"-").then(|| action.clone())
    };
    let mut status = 0;
    shell.parent_traps = None;
    for condition in operands {
        let Some(name) = condition_name(condition) else {
            shell.report(format_args!(
                "trap: {}: invalid signal specification",
                lossy(condition)
            ));
            status = 1;
            continue;
        };
        if name == "EXIT" {
            shell.exit_trap_ran = false;
        }
        let signal = ponsh_sys::signal_number(&name);
        match &action {
            None => {
                shell.traps.remove(&name);
                if let Some(signal) = signal {
                    shell.reset_signal(signal);
                }
            }
            Some(command) => {
                if let Some(signal) = signal {
                    let _ = if command.is_empty() && signal == ponsh_sys::SIGCHLD {
                        // Only programs ignore it: see `ignored_by_programs`.
                        ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Default)
                    } else if command.is_empty() {
                        ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Ignore)
                    } else {
                        shell.traps_armed = true;
                        ponsh_sys::catch_signal(signal)
                    };
                }
                shell.traps.insert(name, command.clone());
            }
        }
    }
    shell.debug_armed = shell.traps.contains_key("DEBUG");
    shell.arm_ending_signals();
    shell.heed_interrupts();
    Ok(status)
}

/// `caller [n]`: the line a running function was called from and the file it is in, with
/// the name of the function that called when `n` is given.
fn caller(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let operands = operands(args);
    let frame = match operands.first().map(|frame| parse_int(frame)) {
        None => 0,
        Some(Some(frame)) => usize::try_from(frame).unwrap_or(usize::MAX),
        Some(None) => return usage(shell, args, "invalid number"),
    };
    let calls = shell.call_stack.len() + shell.sources.len();
    let mut frames = shell
        .frames(|frame| (frame.name.to_vec(), frame.file.to_vec(), frame.line))
        .into_iter()
        .skip(frame);
    let Some((_, _, line)) = frames.next().filter(|_| frame < calls) else {
        // A script file counts as a caller of what is at its top; a command string does not.
        if operands.is_empty() && shell.script.is_some() {
            return Ok(print(shell, b"0 NULL\n"));
        }
        return Ok(1);
    };
    let caller = frames.next();
    let mut text = int_bytes(line);
    text.push(b' ');
    if operands.is_empty() {
        text.extend_from_slice(caller.as_ref().map_or(b"NULL", |(_, file, _)| file));
    } else {
        let Some((name, file, _)) = caller else {
            return Ok(1);
        };
        text.extend_from_slice(&name);
        text.push(b' ');
        text.extend_from_slice(&file);
    }
    text.push(b'\n');
    Ok(print(shell, &text))
}

/// Where `getopts` stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GetoptsState {
    /// The value that `OPTIND` has if nothing has changed it since. It is not `index` if
    /// `OPTIND` could not be set.
    optind: usize,
    /// The word that the next option is in, counted from 1.
    index: usize,
    /// Where in that word it is, or 0 at the start.
    offset: usize,
}

impl Default for GetoptsState {
    fn default() -> Self {
        GetoptsState {
            optind: 1,
            index: 1,
            offset: 0,
        }
    }
}

/// Notes that the next option is at `offset` in the word `index`, which `OPTIND` is to name in
/// the place of `optind`.
fn leave_getopts(shell: &mut Shell, optind: usize, index: usize, offset: usize) -> Exec {
    let value = int_bytes(i64::try_from(index).unwrap_or(i64::MAX));
    let done = shell.assign_or_report("OPTIND", None, value);
    shell.getopts_state = GetoptsState {
        optind: if done == Ok(Assigned::Done) {
            index
        } else {
            optind
        },
        index,
        offset,
    };
    done.map(|_| ())
}

/// Leaves the option `result` in the variable `name`. Returns the status of `getopts`, which is
/// `status` if that worked.
fn leave_option(shell: &mut Shell, name: &[u8], result: Bytes, status: i32) -> Exec<i32> {
    // Unlike other builtins, it takes no element, except through a reference.
    let Some(Target {
        name,
        subscript: None,
    }) = Target::parse(name)
    else {
        return Ok(read::refuse_name(shell, "getopts", name));
    };
    Ok(match shell.assign_or_report(name, None, result)? {
        Assigned::Done => status,
        Assigned::Refused => 2,
        Assigned::Nowhere => 1,
    })
}

fn getopts(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let [_, spec, name, rest @ ..] = args else {
        return usage(shell, args, "usage: getopts optstring name [arg ...]");
    };
    let words: Vec<Bytes> = if rest.is_empty() {
        shell.positional.clone()
    } else {
        rest.to_vec()
    };
    let (silent, spec) = match spec.split_first() {
        Some((b':', spec)) => (true, spec),
        _ => (false, spec.as_slice()),
    };
    let optind = shell
        .lookup("OPTIND")
        .and_then(|value| parse_int(&value))
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(1)
        .max(1);
    // The position inside a word of several options is only valid for the word it was
    // left in.
    let state = shell.getopts_state;
    let (mut index, mut offset) =
        if state.optind == optind && (state.index == optind || shell.vars.is_readonly("OPTIND")) {
            (state.index, state.offset)
        } else {
            (optind, 0)
        };
    let finish = |shell: &mut Shell, index: usize| {
        let _ = shell.unset("OPTARG", None);
        leave_getopts(shell, optind, index, 0)?;
        let _ = leave_option(shell, name, b"?".to_vec(), 1)?;
        Ok(1)
    };
    let Some(word) = words.get(index - 1) else {
        return finish(shell, index);
    };
    if offset >= word.len() {
        // The arguments changed since the last call: start this one afresh.
        offset = 0;
    }
    if offset == 0 {
        if word.len() < 2 || word[0] != b'-' {
            return finish(shell, index);
        }
        if word == b"--" {
            return finish(shell, index + 1);
        }
        offset = 1;
    }
    let option = word[offset];
    offset += 1;
    let known = spec
        .iter()
        .position(|&letter| letter == option && letter != b':');
    let takes_argument = known.is_some_and(|position| spec.get(position + 1) == Some(&b':'));
    let mut result = vec![option];
    // What `OPTARG` becomes. It is set where it is, in a function that made it its own
    // too, and is unset only if it gets no value.
    let mut argument: Option<Bytes> = None;
    if known.is_none() {
        result = b"?".to_vec();
        if silent {
            argument = Some(vec![option]);
        } else {
            shell.report(format_args!("illegal option -- {}", char::from(option)));
        }
    } else if takes_argument {
        if offset < word.len() {
            argument = Some(word[offset..].to_vec());
        } else if let Some(next) = words.get(index) {
            argument = Some(next.clone());
            index += 1;
        } else if silent {
            result = b":".to_vec();
            argument = Some(vec![option]);
        } else {
            result = b"?".to_vec();
            shell.report(format_args!(
                "option requires an argument -- {}",
                char::from(option)
            ));
        }
        offset = word.len();
    }
    match argument {
        Some(argument) => {
            let _ = shell.assign_or_report("OPTARG", None, argument)?;
        }
        None => {
            let _ = shell.unset("OPTARG", None);
        }
    }
    if offset >= word.len() {
        index += 1;
        offset = 0;
    }
    leave_getopts(shell, optind, index, offset)?;
    leave_option(shell, name, result, 0)
}

/// What a command name stands for.
enum Kind {
    Alias(Bytes),
    Keyword,
    Function,
    Builtin,
    File(Bytes),
}

/// Everything `name` stands for where a command is expected, in the order it is looked
/// for, with every program of the name.
fn every_kind(shell: &Shell, name: &[u8]) -> Vec<Kind> {
    let mut kinds = Vec::new();
    if shell.shopts.expand_aliases
        && let Some(value) = shell.aliases.get(name)
    {
        kinds.push(Kind::Alias(value.clone()));
    }
    if is_keyword(name) {
        kinds.push(Kind::Keyword);
    }
    if shell.functions.contains_key(name) {
        kinds.push(Kind::Function);
    }
    if enabled(shell, name).is_some() || declares(shell, name) {
        kinds.push(Kind::Builtin);
    }
    kinds.extend(shell.programs_named(name).into_iter().map(Kind::File));
    kinds
}

fn classify(shell: &mut Shell, name: &[u8]) -> Option<Kind> {
    if let Some(kind) = classify_without_files(shell, name) {
        return Some(kind);
    }
    let path = shell.find_command(name)?;
    crate::test::is_executable_file(&path).then_some(Kind::File(path))
}

/// What `name` stands for if the shell knows that without looking at any file.
fn classify_without_files(shell: &Shell, name: &[u8]) -> Option<Kind> {
    if shell.shopts.expand_aliases
        && let Some(value) = shell.aliases.get(name)
    {
        return Some(Kind::Alias(value.clone()));
    }
    if is_keyword(name) {
        return Some(Kind::Keyword);
    }
    if shell.functions.contains_key(name) {
        return Some(Kind::Function);
    }
    if enabled(shell, name).is_some() || declares(shell, name) {
        return Some(Kind::Builtin);
    }
    None
}

/// What `name` stands for where a command is expected, for the line editor, which must
/// not wait for a file system: either what the shell knows it to be, or the files that
/// would be the program of that name, the first of them that can be run.
pub(crate) fn command_search(shell: &mut Shell, name: &[u8]) -> CommandSearch {
    if let Some(kind) = classify_without_files(shell, name) {
        return CommandSearch::Known(word_of(&kind));
    }
    let path = |path: &[u8]| std::path::PathBuf::from(os_str(path));
    if name.contains(&b'/') {
        return CommandSearch::Programs(vec![path(name)]);
    }
    shell.refresh_command_paths();
    // A program that was run before is looked for where it was found then.
    if let Some(found) = shell.command_paths.get(name) {
        return CommandSearch::Programs(vec![path(found)]);
    }
    // Without the variable no directory is searched, not even the current one.
    let Some(search) = shell.lookup("PATH") else {
        return CommandSearch::Programs(Vec::new());
    };
    let directories = search.split(|&byte| byte == b':');
    let candidates = directories.map(|directory| {
        let directory = if directory.is_empty() {
            b"."
        } else {
            directory
        };
        path(&[directory, b"/", name].concat())
    });
    CommandSearch::Programs(candidates.collect())
}

fn word_of(kind: &Kind) -> crate::interactive::CommandWord {
    use crate::interactive::CommandWord;
    match kind {
        Kind::Alias(_) => CommandWord::Alias,
        Kind::Keyword => CommandWord::Keyword,
        Kind::Function => CommandWord::Function,
        Kind::Builtin => CommandWord::Builtin,
        Kind::File(_) => CommandWord::Program,
    }
}

impl Shell {
    /// Every program called `name` in the directories of `PATH`, in their order.
    fn programs_named(&self, name: &[u8]) -> Vec<Bytes> {
        if name.contains(&b'/') {
            return Vec::new();
        }
        let search = self.lookup("PATH").unwrap_or_default();
        let directories = search.split(|&byte| byte == b':');
        let paths = directories.map(|directory| {
            let directory = if directory.is_empty() {
                b"."
            } else {
                directory
            };
            [directory, b"/", name].concat()
        });
        let mut found: Vec<Bytes> = Vec::new();
        for path in paths {
            if crate::test::is_executable_file(&path) && !found.contains(&path) {
                found.push(path);
            }
        }
        found
    }
}

/// The line `type` or `command -V` prints for `name`.
fn describe_command(shell: &Shell, name: &[u8], kind: &Kind) -> Bytes {
    let mut line = name.to_vec();
    match kind {
        Kind::Alias(value) => {
            line.extend_from_slice(b" is aliased to `");
            line.extend_from_slice(value);
            line.push(b'\'');
        }
        Kind::Keyword => line.extend_from_slice(b" is a shell keyword"),
        Kind::Function => {
            line.extend_from_slice(b" is a function");
            if let Some(definition) = shell.function_text(name) {
                line.push(b'\n');
                line.extend_from_slice(definition.trim_ascii_end());
            }
        }
        Kind::Builtin => line.extend_from_slice(b" is a shell builtin"),
        Kind::File(path) => {
            line.extend_from_slice(b" is ");
            line.extend_from_slice(path);
        }
    }
    line.push(b'\n');
    line
}

fn type_(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut names = &args[1..];
    let (mut kind_only, mut path_only, mut all) = (false, false, false);
    // Whether the name is looked for in `PATH` alone, whatever else it stands for.
    let mut files_only = false;
    while let Some((first, rest)) = names.split_first() {
        if first == b"--" {
            names = rest;
            break;
        }
        let options = first
            .strip_prefix(b"-")
            .filter(|options| !options.is_empty());
        let Some(options) = options else {
            break;
        };
        for option in options {
            match option {
                b't' => kind_only = true,
                b'p' => path_only = true,
                b'P' => files_only = true,
                b'a' => all = true,
                b'f' => {}
                _ => return usage(shell, args, "invalid option"),
            }
        }
        names = rest;
    }
    let mut status = 0;
    let mut text = Bytes::new();
    for name in names {
        let kinds: Vec<Kind> = if files_only && all {
            let paths = shell.programs_named(name);
            paths.into_iter().map(Kind::File).collect()
        } else if files_only {
            let path = shell.find_command(name);
            let path = path.filter(|path| crate::test::is_executable_file(path));
            path.map(Kind::File).into_iter().collect()
        } else if all {
            every_kind(shell, name)
        } else {
            classify(shell, name).into_iter().collect()
        };
        if kinds.is_empty() {
            if !kind_only && !path_only && !files_only {
                // What was found so far comes first, as the names were given.
                print(shell, &std::mem::take(&mut text));
                shell.report(format_args!("type: {}: not found", lossy(name)));
            }
            status = 1;
        }
        for kind in kinds {
            if kind_only && !files_only {
                text.extend_from_slice(match kind {
                    Kind::Alias(_) => b"alias\n",
                    Kind::Keyword => b"keyword\n",
                    Kind::Function => b"function\n",
                    Kind::Builtin => b"builtin\n",
                    Kind::File(_) => b"file\n",
                });
            } else if path_only || files_only {
                if let Kind::File(path) = kind {
                    text.extend_from_slice(&path);
                    text.push(b'\n');
                }
            } else {
                text.extend_from_slice(&describe_command(shell, name, &kind));
            }
        }
    }
    Ok(print(shell, &text).max(status))
}

fn command(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut words = &args[1..];
    let (mut describe, mut verbose, mut standard) = (false, false, false);
    while let Some((first, rest)) = words.split_first() {
        let Some(options @ [_, ..]) = first.strip_prefix(b"-") else {
            break;
        };
        words = rest;
        if options == b"-" {
            break;
        }
        for option in options {
            match option {
                b'v' => describe = true,
                b'V' => verbose = true,
                b'p' => standard = true,
                _ => {
                    let message = format!("-{}: invalid option", char::from(*option));
                    return usage(shell, args, &message);
                }
            }
        }
    }
    if !describe && !verbose {
        if words.is_empty() {
            return Ok(0);
        }
        // A builtin that starts programs itself looks for them in `PATH`.
        let standard = standard && enabled(shell, &words[0]).is_none();
        let around = std::mem::replace(&mut shell.refusals_pass, true);
        let around_path = std::mem::replace(&mut shell.standard_path, standard);
        let ran = shell.run_argv(words);
        shell.standard_path = around_path;
        shell.refusals_pass = around;
        ran?;
        return Ok(shell.status);
    }
    let mut status = 1;
    let mut text = Bytes::new();
    for name in words {
        let around = std::mem::replace(&mut shell.standard_path, standard);
        let kind = classify(shell, name);
        shell.standard_path = around;
        let Some(kind) = kind else {
            if verbose {
                shell.report(format_args!("command: {}: not found", lossy(name)));
            }
            continue;
        };
        status = 0;
        if verbose {
            text.extend_from_slice(&describe_command(shell, name, &kind));
            continue;
        }
        match kind {
            Kind::Alias(value) => {
                text.extend_from_slice(b"alias ");
                text.extend_from_slice(name);
                text.push(b'=');
                text.extend_from_slice(&escape::quote_single(&value));
            }
            Kind::File(path) => text.extend_from_slice(&path),
            _ => text.extend_from_slice(name),
        }
        text.push(b'\n');
    }
    Ok(print(shell, &text).max(status))
}

fn builtin(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let words = operands(args);
    let Some(name) = words.first() else {
        return Ok(0);
    };
    if declares(shell, name) {
        return declare(shell, words, Vec::new(), &mut Hidden::new());
    }
    if let Some(builtin) = enabled(shell, name) {
        builtin(shell, words)
    } else {
        shell.report(format_args!(
            "builtin: {}: not a shell builtin",
            lossy(name)
        ));
        Ok(1)
    }
}

fn let_(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let literal = shell.expands_once();
    let mut last = 0;
    for expression in &args[1..] {
        let value = if literal {
            shell.with_literal_references(|shell| shell.try_arith(expression))
        } else {
            shell.try_arith(expression)
        };
        // Those after an error are not evaluated.
        let Some(value) = value? else {
            return Ok(1);
        };
        last = value;
    }
    Ok(i32::from(last == 0))
}

/// Whether `args` call `exec`, by itself or through `command`.
pub(crate) fn is_exec(args: &[Bytes]) -> bool {
    let mut words = args.iter().map(Vec::as_slice);
    let through = words.find(|word| !matches!(*word, b"command" | b"-p" | b"--"));
    through == Some(b"exec")
}

/// `exec`: puts a program in the place of the shell. The status is 0 only if none is named,
/// which is how the caller knows that the redirections are there to stay.
fn exec(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut words = &args[1..];
    let mut zeroth = None;
    let (mut bare, mut login) = (false, false);
    while let [flag, rest @ ..] = words {
        if flag == b"--" {
            words = rest;
            break;
        }
        let [b'-', letters @ ..] = flag.as_slice() else {
            break;
        };
        if letters.is_empty() {
            break;
        }
        words = rest;
        for (at, letter) in letters.iter().enumerate() {
            match letter {
                b'c' => bare = true,
                b'l' => login = true,
                b'a' => {
                    // The name is the rest of the word, or the next one.
                    let attached = &letters[at + 1..];
                    zeroth = if attached.is_empty() {
                        let Some((name, rest)) = words.split_first() else {
                            return usage(shell, args, "-a: option requires an argument");
                        };
                        words = rest;
                        Some(name.clone())
                    } else {
                        Some(attached.to_vec())
                    };
                    break;
                }
                _ => {
                    let message = format!("-{}: invalid option", char::from(*letter));
                    return usage(shell, args, &message);
                }
            }
        }
    }
    let Some(name) = words.first() else {
        return Ok(0);
    };
    let Some(path) = shell.find_command(name) else {
        shell.report(format_args!("exec: {}: not found", lossy(name)));
        return exec_failed(shell, 127);
    };
    let mut renamed = words.to_vec();
    if let Some(zeroth) = zeroth {
        renamed[0] = zeroth;
    }
    if login {
        // The dash is how a program is told that it is a login shell.
        renamed[0].insert(0, b'-');
    }
    // The program is no shell: the keys that the shell holds out against are its own.
    // Whoever started the shell gets the terminal back when the program ends.
    if shell.interactive {
        shell.leave_interactive();
        shell.release_signals(crate::jobs::Group::Own);
    }
    let status = if bare {
        shell.exec_with(&path, &renamed, &ponsh_sys::Strings::new())
    } else {
        shell.exec_program(&path, &renamed)
    };
    if shell.interactive {
        shell.hold_signals(crate::jobs::Group::Own);
        if !shell.subshell {
            shell.lead_terminal();
        }
    }
    exec_failed(shell, status)
}

/// What comes of an `exec` whose program did not start: it ends the shell, but not one that
/// somebody types to or that has `execfail` on. A subshell always ends.
fn exec_failed(shell: &mut Shell, status: i32) -> Exec<i32> {
    if !shell.subshell && (shell.interactive || shell.shopts.execfail) {
        return Ok(status);
    }
    shell.status = status;
    Err(Flow::Exit)
}

fn umask(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = operands(args);
    let (mut symbolic, mut reusable) = (false, false);
    while let Some((first, rest)) = operands.split_first() {
        match first.as_slice() {
            b"-S" => symbolic = true,
            b"-p" => reusable = true,
            b"-pS" | b"-Sp" => (symbolic, reusable) = (true, true),
            _ => break,
        }
        operands = rest;
    }
    if let Some(mask) = operands.first() {
        let text = lossy(mask);
        let parsed = if text.starts_with(|first: char| first.is_ascii_digit()) {
            u32::from_str_radix(&text, 8).ok()
        } else {
            let current = ponsh_sys::set_umask(0o022);
            ponsh_sys::set_umask(current);
            symbolic_umask(current, &text)
        };
        return match parsed {
            Some(mask) if mask <= 0o777 => {
                ponsh_sys::set_umask(mask);
                Ok(0)
            }
            _ => {
                shell.report(format_args!(
                    "umask: {}: octal number out of range",
                    lossy(mask)
                ));
                Ok(1)
            }
        };
    }
    let mask = ponsh_sys::set_umask(0o022);
    ponsh_sys::set_umask(mask);
    let text = if symbolic {
        let class = |shift: u32| {
            let allowed = !(mask >> shift) & 7;
            let letters = [(4, 'r'), (2, 'w'), (1, 'x')];
            letters
                .iter()
                .filter(|(bit, _)| allowed & bit != 0)
                .map(|&(_, letter)| letter)
                .collect::<String>()
        };
        let classes = format!("u={},g={},o={}", class(6), class(3), class(0));
        if reusable {
            format!("umask -S {classes}\n")
        } else {
            format!("{classes}\n")
        }
    } else if reusable {
        format!("umask {mask:04o}\n")
    } else {
        format!("{mask:04o}\n")
    };
    Ok(print(shell, text.as_bytes()))
}

/// The mask that `current` becomes by a symbolic mode such as `u=rwx,g=rx,o=`, which names
/// the permissions to allow; `None` if the mode is malformed.
fn symbolic_umask(current: u32, mode: &str) -> Option<u32> {
    let mut allowed = !current & 0o777;
    for clause in mode.split(',') {
        let (who, change) = clause.split_at(clause.find(['=', '+', '-'])?);
        let mut permissions = change.chars();
        let operator = permissions.next()?;
        let mut bits = 0;
        for letter in permissions {
            bits |= match letter {
                'r' => 4,
                'w' => 2,
                'x' => 1,
                _ => return None,
            };
        }
        for class in if who.is_empty() { "a" } else { who }.chars() {
            let shifts: &[u32] = match class {
                'u' => &[6],
                'g' => &[3],
                'o' => &[0],
                'a' => &[6, 3, 0],
                _ => return None,
            };
            for shift in shifts {
                match operator {
                    '=' => allowed = allowed & !(7 << shift) | bits << shift,
                    '+' => allowed |= bits << shift,
                    _ => allowed &= !(bits << shift),
                }
            }
        }
    }
    Some(!allowed & 0o777)
}

fn alias(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let line = |name: &[u8], value: &[u8]| {
        let mut line = [b"alias ", name, b"="].concat();
        line.extend_from_slice(&escape::quote_single(value));
        line.push(b'\n');
        line
    };
    let operands = operands(args);
    let listing = operands.is_empty() || operands == [b"-p".to_vec()];
    if listing {
        let text: Vec<Bytes> = shell
            .aliases
            .iter()
            .map(|(name, value)| line(name, value))
            .collect();
        return Ok(print(shell, &text.concat()));
    }
    let mut status = 0;
    let mut text = Bytes::new();
    for operand in operands {
        // A name and a value are kept as they were written: neither need be text.
        let named = operand.iter().position(|&byte| byte == b'=');
        if let Some(at) = named.filter(|&at| at > 0) {
            shell
                .aliases
                .insert(operand[..at].to_vec(), operand[at + 1..].to_vec());
        } else if let Some(value) = shell.aliases.get(operand).filter(|_| named.is_none()) {
            text.extend_from_slice(&line(operand, value));
        } else {
            let operand_text = lossy(operand);
            shell.report(format_args!("alias: {operand_text}: not found"));
            status = 1;
        }
    }
    Ok(print(shell, &text).max(status))
}

fn unalias(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut status = 0;
    for operand in operands(args) {
        if operand == b"-a" {
            shell.aliases.clear();
        } else if shell.aliases.remove(operand).is_none() {
            shell.report(format_args!("unalias: {}: not found", lossy(operand)));
            status = 1;
        }
    }
    Ok(status)
}

fn hash(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    if operands(args).is_empty() {
        if shell.command_paths.is_empty() {
            return Ok(print(shell, b"hash: hash table empty\n"));
        }
        let mut paths: Vec<&Bytes> = shell.command_paths.values().collect();
        paths.sort_unstable();
        let mut text = b"hits\tcommand\n".to_vec();
        for path in paths {
            text.extend_from_slice(b"   1\t");
            text.extend_from_slice(path);
            text.push(b'\n');
        }
        return Ok(print(shell, &text));
    }
    let mut status = 0;
    let mut words = operands(args);
    let (mut tell, mut forget) = (false, false);
    while let Some((first, rest)) = words.split_first() {
        match first.as_slice() {
            b"-r" => shell.command_paths.clear(),
            b"-t" => tell = true,
            b"-d" => forget = true,
            b"-p" => {
                // The path to remember for the names that follow.
                let [path, names @ ..] = rest else {
                    return usage(shell, args, "-p: option requires an argument");
                };
                // What is remembered for another PATH goes first, not after.
                shell.refresh_command_paths();
                for name in names {
                    shell.command_paths.insert(name.clone(), path.clone());
                }
                return Ok(0);
            }
            _ => break,
        }
        words = rest;
    }
    let mut text = Bytes::new();
    for name in words {
        if forget {
            if shell.command_paths.remove(name).is_none() {
                shell.report(format_args!("hash: {}: not found", lossy(name)));
                status = 1;
            }
            continue;
        }
        // Asked where a command is, only what is remembered counts.
        let path = if tell {
            shell.refresh_command_paths();
            shell.command_paths.get(name).cloned()
        } else {
            shell.find_command(name)
        };
        let Some(path) = path else {
            shell.report(format_args!("hash: {}: not found", lossy(name)));
            status = 1;
            continue;
        };
        if tell {
            if words.len() > 1 {
                text.extend_from_slice(name);
                text.push(b'\t');
            }
            text.extend_from_slice(&path);
            text.push(b'\n');
        }
    }
    if !text.is_empty() {
        status = print(shell, &text).max(status);
    }
    Ok(status)
}

/// `kill -l`: every signal with its number, or the names of the numbers and the numbers
/// of the names in `wanted`. A number above 128 is read as the exit status of a command
/// that a signal ended.
fn list_signals(shell: &Shell, wanted: &[Bytes]) -> i32 {
    use std::fmt::Write as _;

    /// How many signals `kill -l` puts on a line.
    const PER_LINE: usize = 5;
    let mut out = String::new();
    let mut status = 0;
    if wanted.is_empty() {
        for (index, (name, number)) in ponsh_sys::signals().enumerate() {
            let end = if (index + 1) % PER_LINE == 0 {
                '\n'
            } else {
                '\t'
            };
            let _ = write!(out, "{number:2}) SIG{name}{end}");
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    for spec in wanted {
        let spec = lossy(spec);
        let found = match spec.parse::<i32>() {
            Ok(0) => Some("EXIT".to_owned()),
            Ok(number) => {
                let number = if number > 128 { number - 128 } else { number };
                ponsh_sys::signal_name(number).map(str::to_owned)
            }
            Err(_) if spec.eq_ignore_ascii_case("EXIT") => Some("0".to_owned()),
            Err(_) => ponsh_sys::signal_number(&spec).map(|number| number.to_string()),
        };
        if let Some(found) = found {
            out.push_str(&found);
            out.push('\n');
        } else {
            shell.report(format_args!("kill: {spec}: invalid signal specification"));
            status = 1;
        }
    }
    let printed = print(shell, out.as_bytes());
    if printed == 0 { status } else { printed }
}

fn kill(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let mut signal = 15;
    if let Some((first, rest)) = operands.split_first() {
        let text = lossy(first).into_owned();
        let spelled = |name: &str| {
            name.parse::<i32>()
                .ok()
                .or_else(|| ponsh_sys::signal_number(name))
        };
        if text == "-l" || text == "-L" {
            return Ok(list_signals(shell, rest));
        }
        if text == "-s" || text == "-n" {
            let Some(found) = rest.first().and_then(|name| spelled(&lossy(name))) else {
                return usage(shell, args, "invalid signal specification");
            };
            signal = found;
            operands = self::operands(rest);
        } else if text == "--" {
            operands = rest;
        } else if let Some(name) = text.strip_prefix('-') {
            let Some(found) = spelled(name) else {
                return usage(
                    shell,
                    args,
                    &format!("{name}: invalid signal specification"),
                );
            };
            signal = found;
            operands = self::operands(operands);
        }
    }
    if operands.is_empty() {
        return usage(shell, args, "usage: kill [-s sigspec | -sigspec] pid ...");
    }
    let mut status = 0;
    for operand in operands {
        let pid = parse_int(operand).and_then(|pid| ponsh_sys::Pid::try_from(pid).ok());
        let sent = match pid {
            _ if operand.starts_with(b"%") => shell.signal_job(&lossy(operand), signal),
            Some(pid) => ponsh_sys::kill(pid, signal).map_err(|error| describe(&error)),
            None => Err("arguments must be process or job IDs".to_owned()),
        };
        if let Err(message) = sent {
            shell.report(format_args!("kill: ({}) - {message}", lossy(operand)));
            status = 1;
        }
    }
    Ok(status)
}

fn times(shell: &mut Shell, _args: &[Bytes]) -> Exec<i32> {
    let show = |time: std::time::Duration| {
        format!("{}m{:.3}s", time.as_secs() / 60, time.as_secs_f64() % 60.0)
    };
    let (own, children) = (
        ponsh_sys::cpu_time(ponsh_sys::Who::Own),
        ponsh_sys::cpu_time(ponsh_sys::Who::Children),
    );
    let text = format!(
        "{} {}\n{} {}\n",
        show(own.user),
        show(own.system),
        show(children.user),
        show(children.system)
    );
    Ok(print(shell, text.as_bytes()))
}

/// The attributes `declare` and its relatives set or clear.
#[derive(Debug, Default, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag for each option letter"
)]
struct Attributes {
    indexed: bool,
    associative: bool,
    integer: bool,
    readonly: bool,
    exported: bool,
    lower: bool,
    upper: bool,
    nameref: bool,
    global: bool,
    print: bool,
    functions: bool,
}

/// What `declare -f` and its relatives do about handing functions to other shells.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Export {
    Keep,
    Grant,
    Withdraw,
}

/// What `declare` writes for a function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FunctionListing {
    /// `-f`: the text that defines it.
    Definitions,
    /// `-F`: its name.
    Names,
}

/// `declare -f`, `declare -F`, `export -f` and `readonly -f`: lists functions, or changes
/// whether the named ones are handed to other shells and whether they can be replaced.
fn declare_functions(
    shell: &mut Shell,
    command: &[u8],
    names: &[&[u8]],
    listing: FunctionListing,
    export: Export,
    set: &Attributes,
) -> i32 {
    let mut status = 0;
    let mut text = Bytes::new();
    if names.is_empty() {
        let mut all: Vec<Bytes> = shell.functions.keys().cloned().collect();
        all.sort_unstable();
        let plain = posix_listing(shell, command);
        for name in all {
            let exported = shell.exported_functions.contains(&name);
            let readonly = shell.readonly_functions.contains(&name);
            if export == Export::Grant && !exported || set.readonly && !readonly {
                continue;
            }
            if let Some(command) = plain {
                let line = format!("{command} -f {}\n", lossy(&name));
                text.extend_from_slice(line.as_bytes());
                continue;
            }
            if listing == FunctionListing::Definitions
                && let Some(definition) = shell.function_text(&name)
            {
                text.extend_from_slice(&definition);
            }
            if listing == FunctionListing::Names || exported || readonly {
                let readonly = if readonly { "r" } else { "" };
                let exported = if exported { "x" } else { "" };
                let line = format!("declare -f{readonly}{exported} {}\n", lossy(&name));
                text.extend_from_slice(line.as_bytes());
            }
        }
    }
    for &name in names {
        if !shell.functions.contains_key(name) {
            if matches!(command, b"export" | b"readonly") {
                let command = lossy(command);
                shell.report(format_args!("{command}: {}: not a function", lossy(name)));
            }
            status = 1;
            continue;
        }
        if set.readonly {
            shell.readonly_functions.insert(name.to_vec());
        }
        match export {
            Export::Withdraw => {
                shell.exported_functions.remove(name);
            }
            Export::Grant => {
                shell.exported_functions.insert(name.to_vec());
            }
            Export::Keep if set.readonly => {}
            Export::Keep if listing == FunctionListing::Names => {
                text.extend_from_slice(name);
                text.push(b'\n');
            }
            Export::Keep => {
                if let Some(definition) = shell.function_text(name) {
                    text.extend_from_slice(&definition);
                }
            }
        }
    }
    print(shell, &text).max(status)
}

/// The word that a listing by `export` or `readonly` begins its lines with in POSIX mode,
/// where these do not write `declare` and the attributes. `None` in every other case.
fn posix_listing(shell: &Shell, command: &[u8]) -> Option<&'static str> {
    match command {
        b"export" if shell.is_posix() => Some("export"),
        b"readonly" if shell.is_posix() => Some("readonly"),
        _ => None,
    }
}

/// The line `declare -p` prints for a variable.
pub(crate) fn declaration(name: &str, var: &Var, charset: Charset) -> Bytes {
    let mut flags = lossy(&var.letters()).into_owned();
    if flags.is_empty() {
        flags.push('-');
    }
    declaration_after(&format!("declare -{flags}"), name, var, charset)
}

/// The line that `command`, which is `export` or `readonly`, prints for a variable in POSIX
/// mode. Of the attributes it only names what kind of array the variable is.
fn posix_declaration(command: &str, name: &str, var: &Var, charset: Charset) -> Bytes {
    match &var.value {
        Some(Value::Indexed(_)) => declaration_after(&format!("{command} -a"), name, var, charset),
        Some(Value::Assoc(_)) => declaration_after(&format!("{command} -A"), name, var, charset),
        Some(Value::Scalar(_)) | None => declaration_after(command, name, var, charset),
    }
}

/// `start`, the name of a variable and its value as a declaration takes it.
fn declaration_after(start: &str, name: &str, var: &Var, charset: Charset) -> Bytes {
    let mut line = format!("{start} {name}").into_bytes();
    match &var.value {
        None => {}
        // Only declared: it has no elements, and is not even an empty list.
        Some(Value::Indexed(elements)) if var.bare && elements.is_empty() => {}
        Some(Value::Assoc(elements)) if var.bare && elements.is_empty() => {}
        Some(Value::Scalar(text)) => {
            line.push(b'=');
            line.extend_from_slice(&double_quoted(text, charset));
        }
        Some(Value::Indexed(elements)) => {
            line.extend_from_slice(b"=(");
            for (index, (key, value)) in elements.iter().enumerate() {
                if index > 0 {
                    line.push(b' ');
                }
                line.extend_from_slice(format!("[{key}]=").as_bytes());
                line.extend_from_slice(&double_quoted(value, charset));
            }
            line.push(b')');
        }
        Some(Value::Assoc(elements)) => {
            line.extend_from_slice(b"=(");
            for (key, value) in elements {
                line.push(b'[');
                line.extend_from_slice(&quoted_key(key, charset));
                line.extend_from_slice(b"]=");
                line.extend_from_slice(&double_quoted(value, charset));
                line.push(b' ');
            }
            line.push(b')');
        }
    }
    line.push(b'\n');
    line
}

/// One operand of a declaration: a name, with a value if one is assigned.
struct Operand<'a> {
    name: std::borrow::Cow<'a, str>,
    form: Form,
    subscript: Option<Bytes>,
    /// Whether the subscript is the text of a word, which still has to be expanded.
    raw_subscript: bool,
    append: bool,
    value: Option<Rhs>,
}

/// How an operand was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// The parser took it for an assignment, and its value is ready.
    Assignment,
    /// Any other word.
    Word,
    /// A word whose value is the text of a list, which still has to be read.
    RawList,
}

impl Operand<'_> {
    /// Takes the value of a word for a list if it is the text of one.
    fn take_for_list(&mut self) {
        if self.form == Form::Word
            && matches!(&self.value, Some(Rhs::Scalar(text))
                if text.starts_with(b"(") && text.ends_with(b")"))
        {
            self.form = Form::RawList;
        }
    }
}

/// Reads an operand that came from a word: `name`, `name=value` or `name+=value`.
fn word_operand(word: &[u8]) -> Operand<'static> {
    let text = lossy(word);
    let (target, value) = match text.split_once('=') {
        Some((target, value)) => (target, Some(value)),
        None => (&*text, None),
    };
    let (target, append) = match target.strip_suffix('+') {
        Some(target) if value.is_some() => (target, true),
        _ => (target, false),
    };
    let (name, subscript) = match Target::parse(target.as_bytes()) {
        Some(target) => (target.name, target.subscript),
        // Without a subscript there is an error of its own.
        None => match target.strip_suffix("[]") {
            Some(name) => (name, Some(b"".as_slice())),
            None => (target, None),
        },
    };
    Operand {
        name: std::borrow::Cow::Owned(name.to_owned()),
        form: Form::Word,
        raw_subscript: subscript.is_some(),
        subscript: subscript.map(<[u8]>::to_vec),
        append,
        value: value.map(|value| Rhs::Scalar(value.as_bytes().to_vec())),
    }
}

/// The builtins `declare`, `typeset`, `local`, `export` and `readonly`.
///
/// `assigned` holds the arguments the parser recognized as assignments, each with its index
/// in `args`. `hidden` holds what the assignments in front of the command hide; the caller puts
/// back what is left in it. As in bash, such an assignment stays if the builtin exports the
/// variable, makes it readonly or makes it local.
#[expect(
    clippy::too_many_lines,
    reason = "the options and the steps of a declaration, in order"
)]
pub(crate) fn declare(
    shell: &mut Shell,
    args: &[Bytes],
    assigned: Vec<(usize, Assign)>,
    hidden: &mut Hidden,
) -> Exec<i32> {
    let command = args[0].as_slice();
    let mut set = Attributes::default();
    let mut clear = Attributes::default();
    let mut unexport = false;
    match command {
        b"export" => set.exported = true,
        b"readonly" => set.readonly = true,
        _ => {}
    }
    let mut assigned = assigned.into_iter().peekable();
    let mut operands: Vec<Operand> = Vec::new();
    // The operands as they were written: the name of a function need not be text.
    let mut written: Vec<&[u8]> = Vec::new();
    let mut options_done = false;
    let mut names_only = false;
    for (index, arg) in args.iter().enumerate().skip(1) {
        if let Some((_, assign)) = assigned.next_if(|(position, _)| *position == index) {
            written.push(assign.name.as_bytes());
            operands.push(Operand {
                name: std::borrow::Cow::Borrowed(assign.name),
                form: Form::Assignment,
                subscript: assign.subscript,
                raw_subscript: false,
                append: assign.append,
                value: Some(assign.value),
            });
            continue;
        }
        let option = match arg.split_first() {
            Some((sign @ (b'-' | b'+'), flags)) if !options_done && !flags.is_empty() => {
                Some((*sign == b'-', flags))
            }
            _ => None,
        };
        let Some((enable, flags)) = option else {
            written.push(arg);
            operands.push(word_operand(arg));
            continue;
        };
        if arg == b"--" {
            options_done = true;
            continue;
        }
        let target = if enable { &mut set } else { &mut clear };
        for flag in flags {
            match flag {
                b'a' => target.indexed = true,
                b'A' => target.associative = true,
                b'i' => target.integer = true,
                b'r' => target.readonly = true,
                b'x' => target.exported = true,
                b'l' => target.lower = true,
                b'u' => target.upper = true,
                b'n' if command == b"export" => unexport = true,
                b'n' => target.nameref = true,
                b'g' if !matches!(command, b"export" | b"readonly") => target.global = true,
                b'p' => target.print = true,
                b'f' => target.functions = true,
                b'F' => {
                    target.functions = true;
                    names_only = true;
                }
                _ => {
                    return usage(
                        shell,
                        args,
                        &format!("-{}: invalid option", char::from(*flag)),
                    );
                }
            }
        }
    }
    for (both, letter) in [
        (set.indexed && clear.indexed, 'a'),
        (set.associative && clear.associative, 'A'),
    ] {
        if both {
            return usage(shell, args, &format!("-{letter}: invalid option"));
        }
    }
    if set.functions {
        let export = if unexport || clear.exported {
            Export::Withdraw
        } else if set.exported {
            Export::Grant
        } else {
            Export::Keep
        };
        let listing = if names_only {
            FunctionListing::Names
        } else {
            FunctionListing::Definitions
        };
        return Ok(declare_functions(
            shell, command, &written, listing, export, &set,
        ));
    }
    if operands.is_empty() || set.global {
        // Neither a listing nor `-g` is about what is there for this command only.
        shell.pop_temporary(std::mem::take(hidden));
    }
    // As in bash, `-p` does nothing for `export` and `readonly` if there are names.
    if operands.is_empty() || set.print && !matches!(command, b"export" | b"readonly") {
        let charset = shell.vars.charset();
        let mut lines: Vec<Bytes> = Vec::new();
        let mut status = 0;
        if operands.is_empty() {
            let wanted =
                |var: &Var| (var.readonly || !set.readonly) && (var.exported || !set.exported);
            let only_local = command == b"local";
            let shown = shell
                .vars
                .iter()
                .filter(|(name, var)| wanted(var) && (!only_local || shell.vars.is_local(name)));
            let plain = posix_listing(shell, command);
            lines.extend(shown.map(|(name, var)| {
                let var = shell.listed(name, var);
                match plain {
                    Some(command) => posix_declaration(command, name, &var, charset),
                    None => declaration(name, &var, charset),
                }
            }));
            lines.sort_unstable();
        } else {
            for operand in &operands {
                // For `local` there are only the variables of the function.
                let always_computed = if operand.subscript.is_none() && command != b"local" {
                    shell.always_computed(&operand.name)
                } else {
                    None
                };
                if let Some(var) = always_computed {
                    lines.push(declaration(&operand.name, &var, charset));
                } else if let Some(var) = shell.vars.declared(&operand.name) {
                    lines.push(declaration(&operand.name, var, charset));
                } else if let Some(computed) = shell.computed(&operand.name) {
                    shell.settle_computed(&operand.name, computed);
                    let var = shell.vars.get(&operand.name);
                    lines.extend(var.map(|var| declaration(&operand.name, var, charset)));
                    shell.vars.remove(&operand.name);
                } else {
                    shell.report(format_args!(
                        "{}: {}: not found",
                        lossy(command),
                        operand.name
                    ));
                    status = 1;
                }
            }
        }
        return Ok(print(shell, &lines.concat()).max(status));
    }
    clear.exported |= unexport;
    if command == b"local" && !shell.vars.in_scope() {
        shell.report(format_args!("local: can only be used in a function"));
        return Ok(1);
    }
    // As in bash, `local -g` is `declare -g`.
    let local = matches!(command, b"declare" | b"typeset" | b"local")
        && shell.vars.in_scope()
        && !set.global;
    let declaration = Declaration {
        command,
        set,
        clear,
        unexport,
        local,
    };
    let mut status = 0;
    for operand in operands {
        // What `declare` and `local` say is about the reference itself, also if the global variable
        // of that name covers it. `-g`, `export` and `readonly` mean the variable.
        let uncovered = local && shell.vars.uncover_reference(&operand.name);
        let reference = (uncovered || set.nameref).then(|| operand.name.clone());
        let declared = declare_operand(shell, declaration, operand, hidden);
        if let Some(name) = reference {
            shell.vars.cover_reference(&name);
        }
        status = status.max(declared?);
    }
    Ok(status)
}

/// What a declaration says about all of its operands.
#[derive(Debug, Clone, Copy)]
struct Declaration<'a> {
    command: &'a [u8],
    set: Attributes,
    clear: Attributes,
    /// Whether it is `export -n`.
    unexport: bool,
    /// Whether the variables become local to the function that runs.
    local: bool,
}

/// Declares the variable that `operand` names, and returns the status.
#[expect(
    clippy::too_many_lines,
    reason = "the steps of a declaration, in order"
)]
fn declare_operand(
    shell: &mut Shell,
    declaration: Declaration,
    mut operand: Operand,
    hidden: &mut Hidden,
) -> Exec<i32> {
    let Declaration {
        command,
        set,
        clear,
        unexport,
        local,
    } = declaration;
    let written = operand.name.clone();
    let name = &*written;
    if name == "-" && command == b"local" && operand.value.is_none() {
        // The options are put back when the function returns.
        let options = shell.options;
        if let Some(saved) = shell.local_options.last_mut() {
            saved.get_or_insert(options);
        }
        return Ok(0);
    }
    // An element has no attributes of its own.
    if let Some(subscript) = &operand.subscript
        && matches!(command, b"export" | b"readonly")
    {
        shell.report(format_args!(
            "{}: {name}[{}]: not a valid identifier",
            lossy(command),
            lossy(subscript)
        ));
        return Ok(1);
    }
    if !is_name(name.as_bytes()) {
        shell.report(format_args!(
            "{}: {name}: not a valid identifier",
            lossy(command)
        ));
        return Ok(1);
    }
    if set.nameref
        && let Some(subscript) = &operand.subscript
    {
        shell.report(format_args!(
            "{}: {name}[{}]: reference variable cannot be an array",
            lossy(command),
            lossy(subscript)
        ));
        return Ok(1);
    }
    if (set.indexed || set.associative) && !set.nameref {
        operand.take_for_list();
    }
    // With `+n`, a value is for what the reference stands for until then.
    let releases = clear.nameref && !local;
    let follows = if releases {
        operand.value.is_some() && !shell.vars.is_readonly(name)
    } else {
        !clear.nameref
    };
    if !set.nameref && follows {
        let followed = if !local {
            follow_operand(shell, command, &mut operand, set)?
        } else if shell.vars.is_local(name) {
            follow_local(shell, command, &mut operand)
        } else {
            // The function makes a variable of its own, whatever a reference from before it
            // stands for.
            Followed::Declare
        };
        if followed != Followed::Declare {
            return Ok(i32::from(followed == Followed::Refused));
        }
    }
    if operand.form == Form::RawList {
        // As in bash, the list is for the whole variable, and the subscript goes unread.
        operand.subscript = None;
        operand.raw_subscript = false;
    }
    if unexport && operand.value.is_none() && shell.vars.get(&operand.name).is_none() {
        return Ok(0);
    }
    let name = operand.name.clone();
    let name = &*name;
    if matches!(name, "FUNCNAME" | "BASH_SOURCE" | "BASH_LINENO")
        && (local || operand.subscript.is_some())
    {
        if local {
            shell.report(format_args!(
                "{}: {name}: variable may not be assigned value",
                lossy(command)
            ));
            return Ok(1);
        }
        return Ok(0);
    }
    if let Some(computed) = shell.computed(name) {
        if local && !computed.can_be_local() {
            shell.report(format_args!(
                "{}: {name}: variable may not be assigned value",
                lossy(command)
            ));
            return Ok(1);
        }
        if !local && computed.is_constant() && (set.readonly || !computed.is_array()) {
            shell.settle_computed(name, computed);
        } else if !local {
            if clear.indexed && computed.is_array() {
                shell.report(format_args!("{}: {name}: {CANNOT_DESTROY}", lossy(command)));
                return Ok(1);
            }
            if let Some(Rhs::Scalar(value)) = operand.value {
                if computed.takes_elements() {
                    expand_operand(shell, &mut operand.subscript, &mut operand.raw_subscript)?;
                }
                let subscript = operand.subscript.as_deref();
                if let Err(error) =
                    shell.assign_computed(computed, subscript, value, operand.append)
                {
                    return shell.fail_for(&error);
                }
            }
            return Ok(0);
        }
    }
    let keeps = (set.exported || set.readonly) && !unexport;
    let array = matches!(operand.value, Some(Rhs::Array(_)));
    if !local
        && !keeps
        && (array || unexport && operand.value.is_some())
        && let Some(outer) = take_hidden(hidden, name)
    {
        // This value is for the variable itself, not for the one of this command only.
        shell.pop_temporary(vec![outer]);
    }
    if local && shell.vars.is_readonly_global(name) {
        shell.report(format_args!(
            "{}: {name}: readonly variable",
            lossy(command)
        ));
        return Ok(1);
    }
    if local {
        declare_local(shell, hidden, name, set);
    } else if keeps && let Some((_, outer)) = take_hidden(hidden, name) {
        shell.resume_live(name, outer.as_ref());
        if operand.value.is_none() && operand.subscript.is_none() {
            // It is assigned again below: the attributes may ask for another form.
            let value = shell.vars.get(name).and_then(Var::scalar);
            operand.value = value.map(|value| Rhs::Scalar(value.to_vec()));
        } else if matches!(command, b"export" | b"readonly")
            && matches!(operand.value, Some(Rhs::Scalar(_)))
        {
            // Only `declare` appends to it.
            operand.append = false;
        }
    }
    // What `-g` declares is not the variable of a function that has the same name.
    let swapped = set.global && !local && shell.vars.swap_global(name);
    if swapped {
        // Its expressions are, though.
        let var = shell.vars.get(name);
        let integer = (set.integer || var.is_some_and(|var| var.integer)) && !clear.integer;
        let associative =
            set.associative || var.is_some_and(|var| matches!(var.value, Some(Value::Assoc(_))));
        let takes = operand.value.is_some()
            && var.is_none_or(|var| !var.readonly && wrong_kind(var, set).is_none())
            && !destroys_array(shell, &operand, set, clear);
        if takes {
            shell.vars.swap_global(name);
            let expanded =
                expand_operand(shell, &mut operand.subscript, &mut operand.raw_subscript)
                    .and_then(|()| read_list(shell, &mut operand.value, &mut operand.form, set));
            if expanded.is_ok() {
                evaluate_operand(shell, &mut operand, integer, associative);
            }
            expanded?;
            shell.vars.swap_global(name);
        }
    }
    // As in bash, this reads the variable, but `export` and `readonly` assign the value first.
    let assigns_first = operand.value.is_some() && matches!(command, b"export" | b"readonly");
    let is_exported = shell.vars.get(name).is_some_and(|var| var.exported);
    if set.indexed
        || set.associative
        || clear.integer
        || operand.subscript.is_some()
        || matches!(operand.value, Some(Rhs::Array(_)))
        || (set.exported && !is_exported && !assigns_first)
    {
        shell.store_live(name);
    } else if !assigns_first {
        shell.read_live(name);
    }
    let gives_value = operand.value.is_some();
    let declared = declare_variable(shell, command, &mut operand, set, clear);
    if assigns_first {
        shell.read_live(name);
    } else if gives_value
        && shell.options.allexport
        && declared == Ok(true)
        && shell.vars.is_live(name)
    {
        // As in bash, this is for `declare`, and not for a plain assignment.
        shell.vars.set_exported(name, true);
    }
    if swapped {
        shell.vars.swap_global(name);
    }
    if !declared? {
        return Ok(1);
    }
    if releases && name != written {
        let swapped = set.global && shell.vars.swap_global(&written);
        shell.vars.entry(&written).nameref = false;
        if swapped {
            shell.vars.swap_global(&written);
        }
    }
    Ok(0)
}

/// Whether there is something left to declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Followed {
    Declare,
    Done,
    /// It was reported that this cannot be declared.
    Refused,
}

/// Puts the variable that the reference `operand` stands for in its place, if it is one.
fn follow_operand(
    shell: &mut Shell,
    command: &[u8],
    operand: &mut Operand,
    set: Attributes,
) -> Exec<Followed> {
    // With `-g`, a variable of a function may hide the one that is meant.
    let swapped = set.global && shell.vars.swap_global(&operand.name);
    if operand.form == Form::RawList
        && operand.subscript.is_some()
        && shell.vars.is_reference(&operand.name)
    {
        // As in bash, the list is for the reference itself.
        shell.stop_reference(&operand.name);
    }
    let referent = shell
        .vars
        .is_reference(&operand.name)
        .then(|| shell.follow(&operand.name));
    let target = match referent {
        Some(Referent::Variable(target)) => Some((target.into_owned(), None)),
        Some(Referent::Element { array, subscript }) => Some((array, Some(subscript))),
        // The value, if there is one, is what the reference is to stand for.
        Some(Referent::Unbound(_) | Referent::Circle) | None => None,
    };
    if swapped {
        shell.vars.swap_global(&operand.name);
    }
    let Some((target, subscript)) = target else {
        let name = &*operand.name;
        if !set.global
            && (operand.subscript.is_some() || operand.form == Form::RawList)
            && operand.value.is_some()
            && shell.vars.is_reference(name)
            && !shell.vars.is_readonly(name)
        {
            // It becomes the array that the element or the list is for.
            shell.stop_reference(name);
        }
        return Ok(Followed::Declare);
    };
    let changes = !matches!(command, b"export" | b"readonly");
    if let Some(subscript) = subscript.filter(|_| !(changes && operand.form == Form::RawList)) {
        let list = matches!(operand.value, Some(Rhs::Array(_)));
        if list || operand.subscript.is_some() {
            let error = no_variable(&target, &subscript);
            if list && !shell.vars.in_scope() {
                return shell.fail_for(&error);
            }
            shell.report(format_args!("{}: {error}", lossy(command)));
            return Ok(Followed::Refused);
        }
        if operand.value.is_none() && matches!(&*subscript, b"@" | b"*") {
            return Ok(Followed::Done);
        }
        if matches!(command, b"export" | b"readonly") {
            // As in bash, the element gets the value, and the status is not that of a failure.
            let is_array = set.indexed || set.associative;
            if !is_array && let Some(Rhs::Scalar(value)) = operand.value.take() {
                shell.assign(&operand.name, None, value, operand.append)?;
            }
            let element = [target.as_bytes(), b"[", &subscript, b"]"].concat();
            shell.report(format_args!(
                "{}: {}",
                lossy(command),
                invalid_name(&element)
            ));
            return Ok(Followed::Done);
        }
        if operand.value.is_some() {
            operand.subscript = Some(subscript);
            operand.raw_subscript = !shell.expands_once();
        }
    }
    operand.name = std::borrow::Cow::Owned(target);
    Ok(Followed::Declare)
}

/// Does what [`follow_operand`] does for a reference of the function that runs: what it stands
/// for is made local.
fn follow_local(shell: &Shell, command: &[u8], operand: &mut Operand) -> Followed {
    if shell.vars.is_reference(&operand.name) {
        match shell.follow(&operand.name) {
            Referent::Variable(target) => {
                operand.name = std::borrow::Cow::Owned(target.into_owned());
            }
            // An element cannot be local. As in bash, nothing comes of it.
            Referent::Element { .. } => return Followed::Done,
            // The value would be what the reference is to stand for, and an element cannot be one.
            Referent::Unbound(_) | Referent::Circle => {
                if let (Some(_), Some(Rhs::Scalar(value))) = (&operand.subscript, &operand.value) {
                    shell.report(format_args!(
                        "{}: `{}': invalid variable name for name reference",
                        lossy(command),
                        lossy(value)
                    ));
                    return Followed::Refused;
                }
            }
        }
    }
    Followed::Declare
}

/// Expands the subscript of an operand if it is still to be. That may run commands, so it is only
/// done when it is certain that the element gets a value.
fn expand_operand(shell: &mut Shell, subscript: &mut Option<Bytes>, is_raw: &mut bool) -> Exec {
    if std::mem::take(is_raw)
        && let Some(subscript) = subscript
    {
        *subscript = match shell.expand_subscript(subscript) {
            Ok(key) => key.into_owned(),
            Err(error) => return shell.fail_for(&error),
        };
    }
    Ok(())
}

/// Why `var` cannot become the kind of array that `set` asks for, if it is one of the other kind.
fn wrong_kind(var: &Var, set: Attributes) -> Option<&'static str> {
    match &var.value {
        Some(Value::Indexed(_)) if set.associative => {
            Some("cannot convert indexed to associative array")
        }
        Some(Value::Assoc(_)) if set.indexed => Some("cannot convert associative to indexed array"),
        _ => None,
    }
}

/// Reads the value of an operand if it is the text of a list. As with [`expand_operand`], this is
/// only done when it is certain that the variable gets it. `set` is what the declaration makes of it.
fn read_list(shell: &mut Shell, value: &mut Option<Rhs>, form: &mut Form, set: Attributes) -> Exec {
    if *form == Form::RawList
        && let Some(Rhs::Scalar(text)) = value
    {
        let kind = if set.associative {
            ListKind::Pairs
        } else {
            ListKind::Words
        };
        *value = Some(shell.expand_list(text, kind)?);
        *form = Form::Word;
    }
    Ok(())
}

/// Makes of the values that were read for the variable `name` what its attributes ask for.
fn convert_list(shell: &mut Shell, name: &str, value: &mut Option<Rhs>) -> Exec {
    let Some(Rhs::Array(items)) = value else {
        return Ok(());
    };
    let var = shell.vars.get(name);
    let associative = var.is_some_and(|var| matches!(var.value, Some(Value::Assoc(_))));
    for (index, (key, value)) in items.iter_mut().enumerate() {
        // Without brackets, every other word is a key.
        if associative && key.is_none() && index % 2 == 0 {
            continue;
        }
        *value = match shell.convert(name, std::mem::take(value)) {
            Ok(value) => value,
            Err(error) => return shell.fail_for(&error),
        };
    }
    Ok(())
}

/// Gives the variable `name` the value of an operand with the subscript `subscript`.
fn assign_operand(
    shell: &mut Shell,
    name: &str,
    subscript: Option<&[u8]>,
    value: Option<Rhs>,
    append: bool,
) -> Result<(), ArithError> {
    match value {
        None => Ok(()),
        Some(Rhs::Scalar(value)) if shell.vars.is_reference(name) && subscript.is_none() => {
            // The value of a name reference is the name it stands for, not a value for it.
            shell.vars.entry(name).value = Some(Value::Scalar(value));
            Ok(())
        }
        Some(Rhs::Scalar(_)) if subscript.is_some_and(<[u8]>::is_empty) => Err(
            ArithError::refused(format!("{name}[]: bad array subscript")),
        ),
        Some(Rhs::Scalar(value)) => shell.try_assign(name, subscript, value, append),
        Some(Rhs::Array(items)) => shell.assign_array(name, subscript, items, append),
    }
}

/// What is said about `declare +a` and `declare +A` for an array.
const CANNOT_DESTROY: &str = "cannot destroy array variables in this way";

/// Whether `clear` is to take away the kind of array that the variable of `operand` is, or
/// becomes with the operand.
fn destroys_array(shell: &Shell, operand: &Operand, set: Attributes, clear: Attributes) -> bool {
    let list = matches!(operand.value, Some(Rhs::Array(_)));
    let var = shell.vars.get(&operand.name);
    match var.and_then(|var| var.value.as_ref()) {
        Some(Value::Indexed(_)) => clear.indexed,
        Some(Value::Assoc(_)) => clear.associative,
        _ if !clear.indexed || set.associative => false,
        Some(Value::Scalar(_)) => list,
        None => {
            let is_new = var.is_none() || shell.vars.is_local(&operand.name);
            list || operand.subscript.is_some() && is_new
        }
    }
}

/// Checks what `operand` is to stand for if it is or becomes a reference, and puts the whole name
/// into its value. Returns false after a report if it cannot be a reference to that.
fn check_reference(
    shell: &mut Shell,
    command: &[u8],
    operand: &mut Operand,
    set: Attributes,
    clear: Attributes,
) -> bool {
    let name = &*operand.name;
    let binds = if shell.vars.is_reference(name) {
        !clear.nameref && matches!(operand.value, Some(Rhs::Scalar(_)))
    } else {
        set.nameref
    };
    // One that is read-only is refused for that.
    if !binds || operand.subscript.is_some() || shell.vars.is_readonly(name) {
        return true;
    }
    let var = shell.vars.get(name);
    let old = var.and_then(Var::scalar).unwrap_or_default();
    let is_array = matches!(
        var.and_then(|var| var.value.as_ref()),
        Some(Value::Indexed(_) | Value::Assoc(_))
    );
    let text = match &operand.value {
        Some(Rhs::Scalar(value)) if operand.append => [old, value].concat(),
        Some(Rhs::Scalar(value)) => value.clone(),
        None if !old.is_empty() => old.to_vec(),
        None if !is_array => return true,
        None | Some(Rhs::Array(_)) => Bytes::new(),
    };
    let wrong = match Target::parse(&text) {
        _ if is_array || matches!(operand.value, Some(Rhs::Array(_))) => {
            format!("{name}: reference variable cannot be an array")
        }
        None if text.is_empty() => invalid_name(&text).to_string(),
        None => format!(
            "`{}': invalid variable name for name reference",
            lossy(&text)
        ),
        Some(target) if target.name == name && !shell.vars.in_scope() => {
            format!("{name}: nameref variable self references not allowed")
        }
        Some(target) => {
            if target.name == name {
                shell.report(format_args!(
                    "{}: warning: {name}: circular name reference",
                    lossy(command)
                ));
            }
            if let Some(value) = &mut operand.value {
                *value = Rhs::Scalar(text);
                operand.append = false;
            }
            return true;
        }
    };
    shell.report(format_args!("{}: {wrong}", lossy(command)));
    false
}

/// Makes `name` local to the function that runs. `hidden` is what the assignments in front of the
/// builtin have hidden.
fn declare_local(shell: &mut Shell, hidden: &mut Hidden, name: &str, set: Attributes) {
    shell.read_live(name);
    if let Some((name, outer)) = take_hidden(hidden, name) {
        shell.vars.adopt_local(name, outer);
    } else {
        shell.vars.make_local(name);
    }
    if !(set.indexed || set.associative) {
        return;
    }
    // As in bash, an array of a function does not keep the value from before it was one.
    let var = shell.vars.entry(name);
    if !var.readonly
        && let Some(Value::Scalar(_)) = var.value
    {
        var.value = Some(if set.associative {
            Value::Assoc(std::collections::BTreeMap::new())
        } else {
            Value::Indexed(std::collections::BTreeMap::new())
        });
    }
}

/// Puts numbers in the place of the expressions in `operand`: its values if they are
/// `integer`, and its subscripts unless they are keys of an `associative` array. One with an
/// error stays, and is reported where it is used.
fn evaluate_operand(shell: &mut Shell, operand: &mut Operand, integer: bool, associative: bool) {
    let mut evaluate = |text: &mut Bytes| {
        if let Ok(number) = arith::eval_text(text, shell) {
            *text = int_bytes(number);
        }
    };
    if !associative && let Some(subscript) = &mut operand.subscript {
        evaluate(subscript);
    }
    match &mut operand.value {
        Some(Rhs::Scalar(value)) if integer => evaluate(value),
        Some(Rhs::Array(items)) => {
            for (key, value) in items {
                if !associative && let Some(key) = key {
                    evaluate(key);
                }
                if integer {
                    evaluate(value);
                }
            }
        }
        _ => {}
    }
}

/// Makes `var` an array if it has no value. Then it has no element to count back from, as a
/// variable that is only declared has for a plain assignment.
fn become_array(var: &mut Var) {
    if var.value.is_none() {
        var.value = Some(Value::Indexed(std::collections::BTreeMap::new()));
        var.bare = true;
    }
}

/// Makes `var` the kind of array that `set` asks for, if it asks for one.
fn change_kind(var: &mut Var, set: Attributes) {
    if set.associative && !matches!(var.value, Some(Value::Assoc(_))) {
        var.bare |= var.value.is_none();
        let elements = match var.value.take() {
            Some(Value::Scalar(text)) => std::iter::once((b"0".to_vec(), text)).collect(),
            _ => std::collections::BTreeMap::new(),
        };
        var.value = Some(Value::Assoc(elements));
    } else if set.indexed && !matches!(var.value, Some(Value::Indexed(_))) {
        var.bare |= var.value.is_none();
        let elements = match var.value.take() {
            Some(Value::Scalar(text)) => std::iter::once((0, text)).collect(),
            _ => std::collections::BTreeMap::new(),
        };
        var.value = Some(Value::Indexed(elements));
    }
}

/// Gives `var` the attributes of `set` and takes those of `clear` away, but for its kind and
/// whether it is read-only.
fn change_attributes(var: &mut Var, set: Attributes, clear: Attributes) {
    var.integer = (var.integer || set.integer) && !clear.integer;
    var.lower = (var.lower || set.lower) && !clear.lower && !set.upper;
    var.upper = (var.upper || set.upper) && !clear.upper && !set.lower;
    var.nameref = (var.nameref || set.nameref) && !clear.nameref;
    var.exported = (var.exported || set.exported) && !clear.exported;
}

/// Whether `kind` has an attribute that says what kind of variable it is.
fn alters(kind: Attributes) -> bool {
    kind.indexed || kind.associative || kind.integer || kind.lower || kind.upper || kind.nameref
}

/// Whether no attribute is for the value. As in bash, only then is an assignment to a read-only
/// variable refused like a plain one.
fn leaves_value(set: Attributes, clear: Attributes) -> bool {
    !(set.indexed
        || set.associative
        || set.integer
        || clear.integer
        || set.lower
        || clear.lower
        || set.upper
        || clear.upper)
}

/// Declares `operand` with the attributes of `set` and without those of `clear`, and gives it
/// its value. Returns whether that worked. A value or a subscript with a variable that has no
/// value ends the shell under `set -u`.
fn declare_variable(
    shell: &mut Shell,
    command: &[u8],
    operand: &mut Operand,
    set: Attributes,
    clear: Attributes,
) -> Exec<bool> {
    if !check_reference(shell, command, operand, set, clear) {
        return Ok(false);
    }
    let destroys = destroys_array(shell, operand, set, clear);
    let name = &*operand.name;
    let var = shell.vars.entry(name);
    // Only `declare` and its like change what kind of variable it is.
    let changes = !matches!(command, b"export" | b"readonly");
    let altered = changes && (alters(set) || alters(clear));
    let is_plain = leaves_value(set, clear);
    if var.readonly && (operand.value.is_some() || clear.readonly || altered) {
        if matches!(operand.value, Some(Rhs::Array(_))) {
            shell.report(format_args!("{name}: readonly variable"));
            if is_plain {
                shell.refuse()?;
            }
            shell.status = 1;
            return Err(Flow::Abort);
        }
        shell.report(format_args!(
            "{}: {name}: readonly variable",
            lossy(command)
        ));
        // As in bash, `declare` and its like fail as any other command does.
        if operand.value.is_some() && is_plain && !changes {
            shell.refuse()?;
        }
        return Ok(false);
    }
    let mut list = matches!(operand.value, Some(Rhs::Array(_)));
    let destroys = changes && destroys;
    if destroys {
        if operand.subscript.is_some() {
            become_array(var);
        }
        shell.report(format_args!("{}: {name}: {CANNOT_DESTROY}", lossy(command)));
        // As in bash, a list is assigned all the same.
        if !list {
            return Ok(false);
        }
    }
    let var = shell.vars.entry(name);
    let wrong = wrong_kind(var, set);
    if let Some(wrong) = wrong
        && (changes || list)
    {
        // As in bash, a list ends the line, but not that of a function.
        if list && !shell.vars.in_scope() {
            return shell.fail_for(&ArithError::new(format!("{name}: {wrong}")));
        }
        shell.report(format_args!("{}: {name}: {wrong}", lossy(command)));
        return Ok(false);
    }
    // `readonly` and `export` leave an array of the other kind as it is, and only mark it. Without a
    // value they do so with any variable.
    if wrong.is_none() && (changes || operand.value.is_some()) {
        change_kind(var, set);
    }
    change_attributes(var, set, clear);
    shell.vars.exports_changed();
    let assigned_anew = operand.value.is_some();
    let mut assigns = !destroys;
    if let Some(wrong) = wrong
        && operand.value.take().is_some()
    {
        shell.report(format_args!("{}: {name}: {wrong}", lossy(command)));
        assigns = false;
    }
    if operand.form != Form::Assignment {
        read_list(shell, &mut operand.value, &mut operand.form, set)?;
        convert_list(shell, name, &mut operand.value)?;
        list |= matches!(operand.value, Some(Rhs::Array(_)));
    }
    if matches!(operand.value, Some(Rhs::Scalar(_))) {
        expand_operand(shell, &mut operand.subscript, &mut operand.raw_subscript)?;
        if operand.subscript.is_some() {
            become_array(shell.vars.entry(name));
        }
    }
    let value = operand.value.take();
    let assigned = assign_operand(
        shell,
        name,
        operand.subscript.as_deref(),
        value,
        operand.append,
    );
    if let Err(error) = assigned {
        // One in a list ends the line, as without the builtin.
        if list || error.is_fatal() {
            return shell.fail_for(&error);
        }
        shell.report(format_args!("{}: {error}", lossy(command)));
        if error.is_refused() {
            shell.refuse()?;
        }
        assigns = false;
    }
    if name == "OPTIND" && (assigned_anew || !matches!(command, b"export" | b"readonly")) {
        // `getopts` starts with the word it names, also if that is the one it was at.
        shell.getopts_state = GetoptsState::default();
    }
    if set.readonly {
        shell.vars.entry(name).readonly = true;
    }
    Ok(assigns)
}

impl Shell {
    /// Runs the command `args` without looking for a function of that name: a builtin, or a
    /// program, which is a job of its own like one that is called without `command`.
    pub(crate) fn run_argv(&mut self, args: &[Bytes]) -> Exec {
        if declares(self, &args[0]) {
            self.status = declare(self, args, Vec::new(), &mut Hidden::new())?;
            return Ok(());
        }
        if let Some(builtin) = enabled(self, &args[0]) {
            self.status = builtin(self, args)?;
            return Ok(());
        }
        let path = self.find_command(&args[0]);
        // Only this program is looked for there, and not what a trap runs, which may be the
        // last thing that the shell does.
        self.standard_path = false;
        let Some(path) = path else {
            self.report(format_args!("{}: command not found", lossy(&args[0])));
            self.status = 127;
            return Ok(());
        };
        let environment = self.environment();
        let mut launch = self.launch(Ground::Fore);
        if self.spawn_in(&mut launch, &path, args, &environment)? {
            // Only a job has a text.
            let text = launch.group().map(|_| {
                let text = self.interrupted(None).text(self.parse_options());
                lossy(&text).into_owned()
            });
            let statuses = self.wait_launch(launch, || text.unwrap_or_default())?;
            self.status = statuses.last().copied().unwrap_or(0);
        }
        Ok(())
    }
}
