//! The builtins that set up the line editor: `bindkey`, `zle`, `bind`, `abbr` and `hook`.

use std::fmt::Write as _;

use ponsh_line::keymap::{Binding, parse_keys, show_keys};
use ponsh_line::{Request, widgets};

use super::{print, usage};
use crate::escape;
use crate::line::{Action, Hook};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, lossy};

fn show_binding(keys: &[u8], binding: &Binding) -> String {
    match binding {
        Binding::Widget(widget) => format!("\"{}\" {widget}\n", show_keys(keys)),
        Binding::Text(text) => format!("-s \"{}\" \"{}\"\n", show_keys(keys), show_keys(text)),
    }
}

pub(super) fn bindkey(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let (mut remove, mut text, mut as_commands) = (false, false, false);
    while let Some((first, rest)) = operands.split_first() {
        match first.as_slice() {
            // The keymap of emacs is the one there is: choosing it changes nothing, and
            // what is bound stays bound, as in zsh.
            b"-e" => return Ok(0),
            b"-l" => return Ok(print(shell, b"emacs\nmain\n")),
            b"-M" => {
                // There is one keymap. What is bound in another is left out.
                let Some((map, rest)) = rest.split_first() else {
                    return usage(shell, args, "-M needs the name of a keymap");
                };
                if !matches!(map.as_slice(), b"emacs" | b"main") {
                    return Ok(0);
                }
                operands = rest;
                continue;
            }
            b"-r" => remove = true,
            b"-s" => text = true,
            b"-L" => as_commands = true,
            b"-v" | b"-a" => {
                shell.report(format_args!("bindkey: only the keys of emacs are there"));
                return Ok(1);
            }
            b"--" => {
                operands = rest;
                break;
            }
            _ => break,
        }
        operands = rest;
    }
    match operands {
        [] => {
            let mut listing = String::new();
            for (keys, binding) in shell.line.keymap.iter() {
                if as_commands {
                    listing.push_str("bindkey ");
                }
                listing.push_str(&show_binding(keys, binding));
            }
            Ok(print(shell, listing.as_bytes()))
        }
        [keys] => {
            let keys = parse_keys(keys);
            if remove {
                shell.line.keymap.unbind(&keys);
                return Ok(0);
            }
            let shown = match shell.line.keymap.get(&keys) {
                Some(binding) => show_binding(&keys, binding),
                None => format!("\"{}\" undefined-key\n", show_keys(&keys)),
            };
            Ok(print(shell, shown.as_bytes()))
        }
        [keys, bound] => {
            let binding = if text {
                Binding::Text(parse_keys(bound))
            } else {
                Binding::Widget(lossy(bound).into_owned())
            };
            shell.line.keymap.bind(&parse_keys(keys), binding);
            Ok(0)
        }
        _ => usage(
            shell,
            args,
            "usage: bindkey [-e | -l | -r | -s] [-M keymap] [keys [widget]]",
        ),
    }
}

pub(super) fn zle(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let operands = &args[1..];
    let Some((first, rest)) = operands.split_first() else {
        return Ok(i32::from(shell.line.session.is_none()));
    };
    let message = |shell: &mut Shell, words: &[Bytes]| {
        if let (Some(session), false) = (&mut shell.line.session, words.is_empty()) {
            let text = lossy(&words.join(&b' ')).into_owned();
            session.requests.push(Request::Message(text));
        }
    };
    match first.as_slice() {
        b"-N" => {
            let Some((widget, function)) = rest.split_first() else {
                return usage(shell, args, "usage: zle -N widget [function]");
            };
            let function = function.first().unwrap_or(widget).clone();
            let widget = lossy(widget).into_owned();
            shell
                .line
                .widgets
                .insert(widget, Action::Function(function));
            Ok(0)
        }
        b"-D" => {
            for widget in rest {
                shell.line.widgets.remove(&*lossy(widget));
            }
            Ok(0)
        }
        b"-l" | b"-la" | b"-al" => {
            let mut listing = String::new();
            for (widget, action) in &shell.line.widgets {
                match action {
                    Action::Function(function) if function == widget.as_bytes() => {
                        let _ = writeln!(listing, "{widget}");
                    }
                    Action::Function(function) => {
                        let _ = writeln!(listing, "{widget} ({})", lossy(function));
                    }
                    Action::Command(_) => {}
                }
            }
            Ok(print(shell, listing.as_bytes()))
        }
        b"-M" | b"-R" => {
            message(shell, rest);
            Ok(0)
        }
        b"-I" | b"-U" | b"-K" | b"-F" => Ok(0),
        _ => {
            if shell.line.session.is_none() {
                shell.report(format_args!(
                    "zle: widgets can only be called while a line is edited"
                ));
                return Ok(1);
            }
            let name = lossy(first).into_owned();
            // A dot before the name asks for the widget of the editor, not one that a
            // function was made into under its name. So does a widget that asks for its
            // own name: it would only call itself for ever.
            let running = |shell: &Shell| {
                let session = shell.line.session.as_ref();
                session.is_some_and(|session| session.running.contains(&name))
            };
            if shell.has_widget(&name)
                && !running(shell)
                && let Some(action) = shell.line.widgets.get(&name).cloned()
            {
                shell.absorb_line();
                if let Some(session) = &mut shell.line.session {
                    session.running.push(name.clone());
                }
                let status = shell.run_action(&name, &action, rest.to_vec());
                if let Some(session) = &mut shell.line.session {
                    session.running.pop();
                }
                shell.publish_line();
                return status;
            }
            let name = name.trim_start_matches('.');
            shell.absorb_line();
            if let Some(session) = &mut shell.line.session {
                if name == "self-insert" {
                    // The character goes in now, for the function to go on from there.
                    session.buffer.end_yank();
                    session.buffer.end_kill();
                    if let Some(typed) = widgets::typed(&session.keys) {
                        session.buffer.insert(typed.encode_utf8(&mut [0; 4]));
                    }
                } else if !widgets::edit(&mut session.buffer, name) {
                    // The dot keeps the editor from handing the name back to a function.
                    session.requests.push(Request::Widget(format!(".{name}")));
                }
            }
            shell.publish_line();
            Ok(0)
        }
    }
}

/// The widget that does what the function `name` of readline does.
fn readline_widget(name: &str) -> &str {
    match name {
        "unix-line-discard" => "backward-kill-line",
        "previous-history" => "up-history",
        "next-history" => "down-history",
        "reverse-search-history" => "history-incremental-search-backward",
        "forward-search-history" => "history-incremental-search-forward",
        "complete" => "expand-or-complete",
        "forward-word" => "emacs-forward-word",
        "yank-last-arg" | "insert-last-argument" => "insert-last-word",
        "edit-and-execute-command" => "edit-command-line",
        "upcase-word" => "up-case-word",
        "downcase-word" => "down-case-word",
        "abort" => "send-break",
        "end-of-file" => "delete-char-or-list",
        "beginning-of-history" => "beginning-of-buffer-or-history",
        "end-of-history" => "end-of-buffer-or-history",
        other => other,
    }
}

/// Reads a key sequence as readline writes it, in which a caret is a caret.
fn readline_keys(notation: &str) -> Vec<u8> {
    parse_keys(notation.replace('^', "\\^").as_bytes())
}

/// Writes the keys or the command `text` between quotes in the notation of readline.
fn show_readline(text: &[u8]) -> String {
    let mut shown = String::with_capacity(text.len() + 2);
    shown.push('"');
    for &byte in text {
        let _ = match byte {
            0x1b => write!(shown, "\\e"),
            0x7f => write!(shown, "\\C-?"),
            0..=0x1f => {
                let letter = char::from(byte | 0x40).to_ascii_lowercase();
                write!(shown, "\\C-{letter}")
            }
            b'"' | b'\\' => write!(shown, "\\{}", char::from(byte)),
            0x80.. => write!(shown, "\\{byte:03o}"),
            _ => write!(shown, "{}", char::from(byte)),
        };
    }
    shown.push('"');
    shown
}

/// The keys that `bind -x` bound, with their commands, as `bind -X` lists them.
fn command_bindings(shell: &Shell) -> String {
    let mut listing = String::new();
    for (keys, binding) in shell.line.keymap.iter() {
        if let Binding::Widget(widget) = binding
            && widget.starts_with(COMMAND_WIDGET)
            && let Some(Action::Command(command)) = shell.line.widgets.get(widget)
        {
            let command = show_readline(command.as_bytes());
            let _ = writeln!(listing, "{} {command}", show_readline(keys));
        }
    }
    listing
}

/// How the name of a widget starts that `bind -x` makes for a command.
const COMMAND_WIDGET: &str = "bind -x ";

/// What stands between the quotes that `text` starts with, and what comes after them. A
/// backslash protects a quote.
fn split_quoted(text: &str) -> Option<(&str, &str)> {
    let quoted = text.strip_prefix('"')?;
    let mut escaped = false;
    for (offset, character) in quoted.char_indices() {
        match character {
            '"' if !escaped => return Some((&quoted[..offset], &quoted[offset + 1..])),
            '\\' if !escaped => escaped = true,
            _ => escaped = false,
        }
    }
    None
}

/// Splits `"keys" "command"`, which is how `bind -X` lists a command, into the two.
fn split_listed(line: &str) -> Option<(Vec<u8>, String)> {
    let (keys, rest) = split_quoted(line.trim())?;
    let (command, rest) = split_quoted(rest.trim_start())?;
    let command = String::from_utf8(readline_keys(command)).ok()?;
    rest.is_empty().then(|| (readline_keys(keys), command))
}

/// Splits `"keys": what` into the key sequence and what it is bound to.
fn split_binding(line: &str) -> Option<(Vec<u8>, &str)> {
    let line = line.trim();
    let (keys, rest) = if line.starts_with('"') {
        split_quoted(line)?
    } else {
        let (keys, _) = line.split_once(':')?;
        (keys, &line[keys.len()..])
    };
    let rest = rest.trim_start().strip_prefix(':')?.trim();
    Some((readline_keys(keys), rest))
}

/// Binds `keys` to the shell command `command`.
fn bind_command(shell: &mut Shell, keys: &[u8], command: String) {
    let widget = format!("{COMMAND_WIDGET}{}", show_keys(keys));
    let action = Action::Command(command);
    shell.line.widgets.insert(widget.clone(), action);
    shell.line.keymap.bind(keys, Binding::Widget(widget));
}

pub(super) fn bind(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands = &args[1..];
    let (mut command, mut remove) = (false, false);
    while let Some((first, rest)) = operands.split_first() {
        match first.as_slice() {
            b"-x" => command = true,
            b"-r" => remove = true,
            // There is one keymap, and nothing is read from a file of readline.
            b"-m" | b"-f" => {
                operands = rest.get(1..).unwrap_or(&[]);
                continue;
            }
            b"-l" | b"-p" | b"-P" | b"-s" | b"-S" | b"-v" | b"-V" => return Ok(0),
            b"-X" => {
                let listing = command_bindings(shell);
                return Ok(print(shell, listing.as_bytes()));
            }
            _ => break,
        }
        operands = rest;
    }
    for operand in operands {
        let line = lossy(operand);
        if remove {
            shell.line.keymap.unbind(&readline_keys(&line));
            continue;
        }
        // The variables of readline are not those of this editor.
        if line.trim_start().starts_with("set ") {
            continue;
        }
        if command && let Some((keys, bound)) = split_listed(&line) {
            bind_command(shell, &keys, bound);
            continue;
        }
        let Some((keys, bound)) = split_binding(&line) else {
            shell.report(format_args!("bind: {line}: not a key binding"));
            return Ok(1);
        };
        if command {
            bind_command(shell, &keys, bound.to_owned());
            continue;
        }
        let binding = if let Some(text) = bound.strip_prefix('"') {
            Binding::Text(readline_keys(text.strip_suffix('"').unwrap_or(text)))
        } else {
            Binding::Widget(readline_widget(bound).to_owned())
        };
        shell.line.keymap.bind(&keys, binding);
    }
    Ok(0)
}

/// Writes `text` so that the shell reads it back as one word.
fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        if matches!(character, '"' | '\\' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

pub(super) fn abbr(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    const USAGE: &str = "usage: abbr [add] [-g] name=expansion | abbr erase [-g] name | \
                         abbr list | abbr expand name | abbr clear";
    let mut global = false;
    let mut words = Vec::new();
    for arg in &args[1..] {
        match arg.as_slice() {
            b"-g" | b"--global" => global = true,
            // Every abbreviation lasts as long as the shell: a file of them is read at its
            // start.
            b"-S" | b"--session" | b"-U" | b"--user" | b"-f" | b"--force" | b"-q" | b"--quiet"
            | b"-qq" | b"--quieter" | b"-r" | b"--regular" => {}
            _ => words.push(lossy(arg).into_owned()),
        }
    }
    let command = match words.first().map(String::as_str) {
        Some("add" | "a" | "erase" | "e" | "list" | "l" | "expand" | "x" | "clear") => {
            words.remove(0)
        }
        Some(_) => "add".to_owned(),
        None => "list".to_owned(),
    };
    let abbreviations = &mut shell.line.abbreviations;
    match command.as_str() {
        "add" | "a" => {
            let joined = words.join(" ");
            let Some((name, expansion)) = joined.split_once('=') else {
                return usage(shell, args, USAGE);
            };
            if name.is_empty() {
                return usage(shell, args, USAGE);
            }
            let table = if global {
                &mut abbreviations.global
            } else {
                &mut abbreviations.regular
            };
            table.insert(name.to_owned(), expansion.to_owned());
            Ok(0)
        }
        "erase" | "e" => {
            let name = words.join(" ");
            let erased = if global {
                abbreviations.global.remove(&name)
            } else {
                abbreviations.regular.remove(&name)
            };
            if erased.is_none() {
                shell.report(format_args!("abbr: {name}: no such abbreviation"));
                return Ok(1);
            }
            Ok(0)
        }
        "expand" | "x" => {
            let name = words.join(" ");
            let found = abbreviations
                .regular
                .get(&name)
                .or_else(|| abbreviations.global.get(&name))
                .cloned();
            match found {
                Some(expansion) => Ok(print(shell, format!("{expansion}\n").as_bytes())),
                None => Ok(1),
            }
        }
        "clear" => {
            abbreviations.regular.clear();
            abbreviations.global.clear();
            Ok(0)
        }
        _ => {
            let mut listing = String::new();
            for (name, expansion) in &abbreviations.regular {
                let _ = writeln!(listing, "abbr {}={}", quoted(name), quoted(expansion));
            }
            for (name, expansion) in &abbreviations.global {
                let _ = writeln!(listing, "abbr -g {}={}", quoted(name), quoted(expansion));
            }
            Ok(print(shell, listing.as_bytes()))
        }
    }
}

pub(super) fn hook(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    const USAGE: &str = "usage: hook add|remove event function | hook list [event]; \
                         the events are precmd, preexec, chpwd and addhistory";
    let operands = &args[1..];
    let event = |shell: &Shell, name: &Bytes| {
        let hook = Hook::named(name);
        if hook.is_none() {
            shell.report(format_args!("hook: {}: no such event", lossy(name)));
        }
        hook
    };
    match operands {
        [command, name, function] if command == b"add" => {
            let Some(hook) = event(shell, name) else {
                return Ok(1);
            };
            let functions = shell.line.hooks.entry(hook).or_default();
            if !functions.contains(function) {
                functions.push(function.clone());
            }
            Ok(0)
        }
        [command, name, function] if command == b"remove" => {
            let Some(hook) = event(shell, name) else {
                return Ok(1);
            };
            if let Some(functions) = shell.line.hooks.get_mut(&hook) {
                functions.retain(|kept| kept != function);
            }
            Ok(0)
        }
        [command, rest @ ..] if command == b"list" && rest.len() <= 1 => {
            let only = match rest.first() {
                Some(name) => match event(shell, name) {
                    Some(hook) => Some(hook),
                    None => return Ok(1),
                },
                None => None,
            };
            let mut listing = String::new();
            for (hook, functions) in &shell.line.hooks {
                if only.is_some_and(|only| only != *hook) {
                    continue;
                }
                for function in functions {
                    let _ = writeln!(listing, "hook add {} {}", hook.name(), lossy(function));
                }
            }
            Ok(print(shell, listing.as_bytes()))
        }
        _ => usage(shell, args, USAGE),
    }
}

/// `defer [-12] [-c command | name [arg ...]]`: puts a command off until the editor has
/// shown the prompt and no key is waiting, so that a slow part of the configuration does
/// not hold up the first prompt. The commands run in the order they were put off, all of
/// them before the next command line runs or a word is completed. One that is put off by a
/// command that was put off itself waits for the next prompt. Their input is empty and
/// their output is dropped, as they run while a line is being typed: `-1` keeps what they
/// write and `-2` what they complain of. A shell that nobody types to runs the command at
/// once. `zsh-defer` is the same, as configuration written for zsh calls it.
pub(super) fn defer(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    const USAGE: &str = "usage: defer [-12] [-c command | name [arg ...]]";
    let mut operands = &args[1..];
    let (mut keep_output, mut keep_errors, mut text) = (false, false, false);
    while let Some((first, rest)) = operands.split_first() {
        let Some(letters) = first
            .strip_prefix(b"-")
            .filter(|letters| !letters.is_empty())
        else {
            break;
        };
        operands = rest;
        if letters == b"-" {
            break;
        }
        for letter in letters {
            match letter {
                b'1' => keep_output = true,
                b'2' => keep_errors = true,
                b'c' => text = true,
                _ => return usage(shell, args, USAGE),
            }
        }
    }
    // Every word is quoted, so that what runs is the command with these arguments and
    // nothing of them is read as syntax again; the text of `-c` is read by `eval`.
    let quoted = |words: &[Bytes]| -> Bytes {
        let words: Vec<Bytes> = words
            .iter()
            .map(|word| escape::quote_single(word))
            .collect();
        words.join(&b' ')
    };
    let body = match operands {
        [] => return usage(shell, args, USAGE),
        [command] if text => [b"eval ".as_slice(), &quoted(std::slice::from_ref(command))].concat(),
        _ if text => return usage(shell, args, USAGE),
        words => quoted(words),
    };
    let mut source = [b"{ ".as_slice(), &body, b"\n} < /dev/null"].concat();
    if !keep_output {
        source.extend_from_slice(b" > /dev/null");
    }
    if !keep_errors {
        source.extend_from_slice(b" 2> /dev/null");
    }
    // Nobody types to a shell that runs the argument of `-c`: there is no time to wait for.
    if shell.is_interactive() && !shell.command_string {
        shell.defer(source);
        return Ok(0);
    }
    shell.run_lines(&source, crate::exec::Extent::Nested)?;
    Ok(shell.status)
}

/// `add-zsh-hook`, as configuration written for zsh calls [`hook`].
pub(super) fn add_zsh_hook(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut operands: Vec<Bytes> = args[1..].to_vec();
    let remove = operands
        .first()
        .is_some_and(|first| first == b"-d" || first == b"-D");
    if remove {
        operands.remove(0);
    }
    let command: &[u8] = if remove { b"remove" } else { b"add" };
    let mut rewritten = vec![b"hook".to_vec(), command.to_vec()];
    rewritten.extend(operands);
    hook(shell, &rewritten)
}
