//! The builtins of programmable completion: `complete`, `compgen`, `compopt`, and
//! `completer`, which says where the words for a command come from and which programs
//! are asked for them.

use std::fmt::Write as _;

use super::{print, usage};
use crate::complete::{Action, Behavior, Engine, Source, Spec};
use crate::escape;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, is_name, lossy};

/// Which commands a spec is for, besides those that are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Special {
    Default,
    Empty,
    Initial,
}

/// What the options of `complete` and `compgen` ask for.
#[derive(Debug, Default)]
struct Request {
    spec: Spec,
    print: bool,
    remove: bool,
    special: Option<Special>,
    /// `-V`: the array that takes the words.
    variable: Option<Bytes>,
    /// The options that `+o` turns off, for `compopt`.
    off: Vec<Bytes>,
    /// The options that `-o` turns on.
    on: Vec<Bytes>,
}

/// Reads the options at the start of `operands` into a request, and returns it with the
/// operands that follow.
fn options(operands: &[Bytes]) -> Result<(Request, &[Bytes]), String> {
    let mut request = Request::default();
    let mut rest = operands;
    while let Some((first, after)) = rest.split_first() {
        if first == b"--" {
            rest = after;
            break;
        }
        let Some(flags) = first
            .strip_prefix(b"-")
            .or_else(|| first.strip_prefix(b"+"))
        else {
            break;
        };
        if flags.is_empty() {
            break;
        }
        rest = after;
        let turned_off = first.starts_with(b"+");
        for (index, &flag) in flags.iter().enumerate() {
            if !b"oAGWFCXPSV".contains(&flag) {
                match flag {
                    b'p' => request.print = true,
                    b'r' => request.remove = true,
                    b'D' => request.special = Some(Special::Default),
                    b'E' => request.special = Some(Special::Empty),
                    b'I' => request.special = Some(Special::Initial),
                    _ => match Action::by_letter(flag) {
                        Some(action) => request.spec.add(action),
                        None => return Err(format!("-{}: invalid option", char::from(flag))),
                    },
                }
                continue;
            }
            // The argument is the rest of the word, or the next word.
            let attached = &flags[index + 1..];
            let argument = if attached.is_empty() {
                let Some((next, after)) = rest.split_first() else {
                    return Err(format!(
                        "-{}: option requires an argument",
                        char::from(flag)
                    ));
                };
                rest = after;
                next.clone()
            } else {
                attached.to_vec()
            };
            let spec = &mut request.spec;
            match flag {
                b'o' => {
                    if spec.behavior.by_name(&argument).is_none() {
                        return Err(format!("{}: invalid option name", lossy(&argument)));
                    }
                    if turned_off {
                        request.off.push(argument);
                    } else {
                        request.on.push(argument);
                    }
                }
                b'A' => match Action::named(&argument) {
                    Some(action) => spec.add(action),
                    None => return Err(format!("{}: invalid action name", lossy(&argument))),
                },
                b'G' => spec.glob = Some(argument),
                b'W' => spec.words = Some(argument),
                b'F' => spec.function = Some(argument),
                b'C' => spec.command = Some(argument),
                b'X' => spec.filter = Some(argument),
                b'P' => spec.prefix = Some(argument),
                b'S' => spec.suffix = Some(argument),
                _ => request.variable = Some(argument),
            }
            break;
        }
    }
    for name in &request.on {
        if let Some(option) = request.spec.behavior.by_name(name) {
            *option = true;
        }
    }
    Ok((request, rest))
}

/// The command that sets up `spec` again, without the name it is for.
fn shown(spec: &Spec) -> String {
    let mut line = String::from("complete");
    let mut behavior = spec.behavior;
    for name in Behavior::NAMES {
        if behavior.by_name(name.as_bytes()).is_some_and(|on| *on) {
            let _ = write!(line, " -o {name}");
        }
    }
    for action in &spec.actions {
        let _ = write!(line, " {}", action.option());
    }
    let quoted = [
        ('G', &spec.glob),
        ('W', &spec.words),
        ('P', &spec.prefix),
        ('S', &spec.suffix),
        ('X', &spec.filter),
    ];
    for (letter, value) in quoted {
        if let Some(value) = value {
            let _ = write!(line, " -{letter} {}", lossy(&escape::quote_single(value)));
        }
    }
    if let Some(command) = &spec.command {
        let _ = write!(line, " -C {}", lossy(&escape::quote_single(command)));
    }
    if let Some(function) = &spec.function {
        let _ = write!(line, " -F {}", lossy(function));
    }
    line
}

fn special(shell: &mut Shell, which: Special) -> &mut Option<Spec> {
    match which {
        Special::Default => &mut shell.completions.default,
        Special::Empty => &mut shell.completions.empty,
        Special::Initial => &mut shell.completions.initial,
    }
}

fn special_flag(which: Special) -> &'static str {
    match which {
        Special::Default => "-D",
        Special::Empty => "-E",
        Special::Initial => "-I",
    }
}

pub(super) fn complete(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let (request, names) = match options(&args[1..]) {
        Ok(parsed) => parsed,
        Err(message) => return usage(shell, args, &message),
    };
    if request.remove {
        if let Some(which) = request.special {
            *special(shell, which) = None;
        } else if names.is_empty() {
            shell.completions.specs.clear();
            shell.completions.default = None;
            shell.completions.empty = None;
            shell.completions.initial = None;
        }
        for name in names {
            shell.completions.specs.remove(name);
        }
        return Ok(0);
    }
    let listing = request.print || (args.len() == 1);
    if listing {
        let mut text = String::new();
        let mut status = 0;
        if names.is_empty() {
            for (name, spec) in &shell.completions.specs {
                let _ = writeln!(text, "{} {}", shown(spec), lossy(name));
            }
            for which in [Special::Default, Special::Initial, Special::Empty] {
                if let Some(spec) = special(shell, which) {
                    let _ = writeln!(text, "{} {}", shown(spec), special_flag(which));
                }
            }
        }
        for name in names {
            if let Some(spec) = shell.completions.specs.get(name) {
                let _ = writeln!(text, "{} {}", shown(spec), lossy(name));
            } else {
                shell.report(format_args!(
                    "complete: {}: no completion specification",
                    lossy(name)
                ));
                status = 1;
            }
        }
        return Ok(print(shell, text.as_bytes()).max(status));
    }
    if names.is_empty() && request.special.is_none() {
        return usage(shell, args, "a command name is needed");
    }
    let mut spec = request.spec;
    // What the files of the bash-completion package set up gives way to other sources.
    spec.packaged = shell.sources.last().is_some_and(|file| {
        let file = lossy(&file.path);
        file.contains("bash-completion") || file.contains("bash_completion")
    });
    if let Some(which) = request.special {
        *special(shell, which) = Some(spec.clone());
    }
    for name in names {
        shell.completions.specs.insert(name.clone(), spec.clone());
    }
    Ok(0)
}

pub(super) fn compgen(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let (request, operands) = match options(&args[1..]) {
        Ok(parsed) => parsed,
        Err(message) => return usage(shell, args, &message),
    };
    let word = operands.first().map_or(b"".as_slice(), Vec::as_slice);
    let reply = shell.completion_words(&request.spec, word, None)?;
    let status = i32::from(reply.words.is_empty());
    if let Some(variable) = request.variable {
        if !is_name(&variable) {
            return usage(shell, args, "not a valid identifier");
        }
        let array = match shell.indexed_target(&variable) {
            Ok(array) => array,
            Err(error) => {
                shell.report(format_args!("compgen: {error}"));
                return Ok(1);
            }
        };
        if !shell.replace_array(&array, reply.words)? {
            return Ok(1);
        }
        return Ok(status);
    }
    let mut text = Bytes::new();
    for word in &reply.words {
        text.extend_from_slice(word);
        text.push(b'\n');
    }
    Ok(print(shell, &text).max(status))
}

pub(super) fn compopt(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let (request, names) = match options(&args[1..]) {
        Ok(parsed) => parsed,
        Err(message) => return usage(shell, args, &message),
    };
    let change = |behavior: &mut Behavior| {
        for (names, value) in [(&request.on, true), (&request.off, false)] {
            for name in names {
                if let Some(option) = behavior.by_name(name) {
                    *option = value;
                }
            }
        }
    };
    if let Some(which) = request.special {
        return Ok(match special(shell, which) {
            Some(spec) => {
                change(&mut spec.behavior);
                0
            }
            None => 1,
        });
    }
    if names.is_empty() {
        let Some(behavior) = &mut shell.completions.running else {
            shell.report(format_args!(
                "compopt: not currently executing completion function"
            ));
            return Ok(1);
        };
        change(behavior);
        return Ok(0);
    }
    let mut status = 0;
    for name in names {
        if let Some(spec) = shell.completions.specs.get_mut(name) {
            change(&mut spec.behavior);
        } else {
            shell.report(format_args!(
                "compopt: {}: no completion specification",
                lossy(name)
            ));
            status = 1;
        }
    }
    Ok(status)
}

/// `completer [carapace | bash | files] name ...` says where the words for the commands
/// `name` come from, and `completer -r name ...` takes that back. `completer -d program ...`
/// turns off a program that completion asks for words, and `completer -e program ...`
/// turns it on again. Without arguments, what was said is listed as the commands that
/// say it.
pub(super) fn completer(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    match &args[1..] {
        [] => {
            let mut text = String::new();
            for engine in Engine::ALL {
                let flag = if shell.completes_with(engine) {
                    "-e"
                } else {
                    "-d"
                };
                let _ = writeln!(text, "completer {flag} {}", engine.name());
            }
            for (name, source) in &shell.completions.sources {
                let _ = writeln!(text, "completer {} {name}", source.name());
            }
            Ok(print(shell, text.as_bytes()))
        }
        [flag, names @ ..] if flag == b"-r" => {
            for name in names {
                shell.completions.sources.remove(&*lossy(name));
            }
            Ok(0)
        }
        [flag, names @ ..] if flag == b"-e" || flag == b"-d" => {
            let mut engines = Vec::with_capacity(names.len());
            for name in names {
                let Some(engine) = Engine::named(name) else {
                    return usage(shell, args, "the program is carapace");
                };
                engines.push(engine);
            }
            let disabled = &mut shell.completions.disabled;
            disabled.retain(|engine| !engines.contains(engine));
            if flag == b"-d" {
                for engine in engines {
                    if !disabled.contains(&engine) {
                        disabled.push(engine);
                    }
                }
            }
            Ok(0)
        }
        [source, names @ ..] => {
            let Some(source) = Source::named(source) else {
                return usage(shell, args, "the source is one of carapace, bash and files");
            };
            for name in names {
                let name = lossy(name).into_owned();
                shell.completions.sources.insert(name, source);
            }
            Ok(0)
        }
    }
}
