//! The ponsh shell.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::process::ExitCode;
use std::{env, fs, io, thread};

use ponsh_interp::Shell;

mod complete;
mod files;
mod highlight;
mod interactive;
mod prompt;

use interactive::Startup;

/// The stack of the thread that runs the shell. A shell function that calls itself uses
/// stack for every call, and scripts go thousands of calls deep; the memory is only
/// reserved, not used, until they do.
const STACK_SIZE: usize = 1 << 30;

const USAGE: &str = "usage: ponsh [-il] [--login] [--norc] [-c command [name [argument ...]]] [script [argument ...]]\n       ponsh --lint script ...\n       ponsh --version";

/// What `--version` says of the license when code that comes from bash is linked in.
const GPL_NOTICE: &str = "\
Copyright (C) 2026 joker1007
Parts are derived from GNU Bash, Copyright (C) 1989-2025 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://www.gnu.org/licenses/gpl.html>

This is free software; you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.";

/// What `--version` says of the license of a shell without that code.
const MIT_NOTICE: &str = "\
Copyright (c) 2026 joker1007
License MIT: <https://opensource.org/license/mit>

This is free software; you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.";

/// What the command line asks the shell to run.
struct Invocation {
    /// The name of the shell or of the script, for `$0` and for messages.
    name: Vec<u8>,
    source: Vec<u8>,
    origin: Origin,
    args: Vec<Vec<u8>>,
    /// Which of the user's startup files the shell reads.
    startup: Startup,
    /// Whether the shell was started as a login shell.
    login: bool,
}

/// Where the commands of the shell come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// They are read from the terminal.
    Terminal,
    /// They are the argument of `-c`.
    CommandString,
    /// They are the argument of `-c`, for a shell that `-i` makes an interactive one.
    InteractiveCommandString,
    /// They are the file that the name of the invocation names.
    Script,
    /// They were read from the standard input.
    Input,
}

/// Whether `letters`, what follows the dash of an argument, are options of one letter
/// each that the shell takes.
fn is_cluster(letters: &[u8]) -> bool {
    !letters.is_empty() && letters.iter().all(|letter| b"ilc".contains(letter))
}

fn invocation(mut args: impl Iterator<Item = OsString>) -> Result<Invocation, String> {
    let shell_name = args
        .next()
        .map_or_else(|| b"ponsh".to_vec(), OsString::into_vec);
    // The dash is how a program is told that it is a login shell.
    let mut login = shell_name.starts_with(b"-");
    let mut command = false;
    let mut args = args.map(OsString::into_vec).peekable();
    let mut asked = false;
    let mut startup = Startup::File;
    loop {
        match args.peek().map(Vec::as_slice) {
            Some(b"--login") => login = true,
            Some(b"--norc") => startup = Startup::Bare,
            // Letters that are written together, as in `-lc`: a `c` ends the options.
            Some([b'-', letters @ ..]) if is_cluster(letters) => {
                asked |= letters.contains(&b'i');
                login |= letters.contains(&b'l');
                if letters.contains(&b'c') {
                    args.next();
                    command = true;
                    break;
                }
            }
            _ => break,
        }
        args.next();
    }
    let at_terminal =
        ponsh_sys::is_terminal(ponsh_sys::STDIN) && ponsh_sys::is_terminal(ponsh_sys::STDERR);
    if command {
        let source = args.next().ok_or("-c: option requires an argument")?;
        return Ok(Invocation {
            name: args.next().unwrap_or(shell_name),
            source,
            origin: if asked {
                Origin::InteractiveCommandString
            } else {
                Origin::CommandString
            },
            args: args.collect(),
            startup,
            login,
        });
    }
    match args.peek().map(Vec::as_slice) {
        // Without a terminal there is nobody to prompt: the commands are read as a script.
        None if at_terminal => Ok(Invocation {
            name: shell_name,
            source: Vec::new(),
            origin: Origin::Terminal,
            args: Vec::new(),
            startup,
            login,
        }),
        Some(option) if asked => Err(format!(
            "{}: -i takes no script\n{USAGE}",
            String::from_utf8_lossy(option)
        )),
        Some(option) if option.starts_with(b"-") && option != b"-" => Err(format!(
            "{}: invalid option\n{USAGE}",
            String::from_utf8_lossy(option)
        )),
        Some(_) => {
            let script = args.next().unwrap_or_default();
            let path = OsString::from_vec(script.clone());
            let source = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(Invocation {
                name: script,
                source,
                origin: Origin::Script,
                args: args.collect(),
                startup,
                login,
            })
        }
        None => {
            use std::io::Read as _;

            let mut source = Vec::new();
            io::stdin()
                .read_to_end(&mut source)
                .map_err(|error| format!("standard input: {error}"))?;
            Ok(Invocation {
                name: shell_name,
                source,
                origin: Origin::Input,
                args: Vec::new(),
                startup,
                login,
            })
        }
    }
}

fn run(invocation: Invocation, inherited: &ponsh_sys::SignalMask) -> u8 {
    // The main thread keeps every signal blocked, so that they all arrive here. What the
    // shell's parent had blocked stays blocked, for the shell and for what it starts.
    ponsh_sys::restore_signals(inherited);
    // Rust starts every program with SIGPIPE ignored, and what is ignored stays so in the
    // programs the shell starts. A writer whose reader is gone must die of it instead.
    if let Some(pipe) = ponsh_sys::signal_number("PIPE") {
        let _ = ponsh_sys::set_disposition(pipe, ponsh_sys::Disposition::Default);
    }
    let script = (invocation.origin == Origin::Script).then(|| invocation.name.clone());
    let mut shell = Shell::new(invocation.name, invocation.args);
    if invocation.login {
        shell.set_login();
    }
    if invocation.origin == Origin::Terminal {
        let status = interactive::run(&mut shell, invocation.startup);
        return u8::try_from(status).unwrap_or(1);
    }
    if invocation.origin == Origin::InteractiveCommandString {
        let status = interactive::run_command(&mut shell, invocation.startup, &invocation.source);
        return u8::try_from(status).unwrap_or(1);
    }
    // A login shell that nobody types to still sets up the environment of its session, and
    // so does one that ssh starts for a command: no login shell came before it. The files
    // that do can tell the shell to exit.
    let sets_up = invocation.login
        || invocation.origin == Origin::CommandString && interactive::is_run_by_ssh(&shell);
    if sets_up
        && invocation.startup == Startup::File
        && interactive::run_environment_files(&mut shell).is_break()
    {
        return u8::try_from(shell.finish()).unwrap_or(1);
    }
    if invocation.origin == Origin::CommandString {
        shell.run_command_string(&invocation.source);
    } else if let Some(script) = script {
        shell.run_file(script, &invocation.source);
    } else {
        shell.run(&invocation.source);
    }
    u8::try_from(shell.finish()).unwrap_or(1)
}

/// `ponsh --lint script ...`: writes what in the scripts means another thing under the
/// rules of bash than in zsh, a line for each finding. The status is 1 if there is any and
/// 2 if a script cannot be read.
fn lint(scripts: impl Iterator<Item = OsString>) -> ExitCode {
    use std::io::Write as _;

    let mut out = io::stdout().lock();
    let mut status = 0;
    let mut checked = false;
    for script in scripts {
        checked = true;
        // The findings are about what is text; what is not is passed over.
        let source = match fs::read(&script) {
            Ok(source) => String::from_utf8_lossy(&source).into_owned(),
            Err(error) => {
                eprintln!("ponsh: {}: {error}", script.display());
                status = 2;
                continue;
            }
        };
        for finding in ponsh_syntax::lint::lint(&source) {
            status = status.max(1);
            // Whoever read the findings may have seen enough of them.
            if writeln!(out, "{}:{finding}", script.display()).is_err() {
                return ExitCode::from(status);
            }
        }
    }
    if !checked {
        eprintln!("ponsh: --lint: a script is required\n{USAGE}");
        return ExitCode::from(2);
    }
    ExitCode::from(status)
}

/// `ponsh --version`: writes the version and the license of this build. The status is 1 if
/// they cannot be written.
fn version() -> ExitCode {
    use std::io::Write as _;

    let notice = if ponsh_interp::HAS_BASH_FORMAT {
        GPL_NOTICE
    } else {
        MIT_NOTICE
    };
    let version = env!("CARGO_PKG_VERSION");
    match writeln!(io::stdout(), "ponsh {version}\n{notice}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os();
    match args.nth(1) {
        Some(first) if first == "--lint" => return lint(args),
        Some(first) if first == "--version" => return version(),
        _ => {}
    }
    let invocation = match invocation(env::args_os()) {
        Ok(invocation) => invocation,
        Err(message) => {
            eprintln!("ponsh: {message}");
            return ExitCode::from(2);
        }
    };
    // A shell that was started with the signal for its children ignored would have them
    // taken away by the system before it learns how they ended.
    let _ = ponsh_sys::set_disposition(ponsh_sys::SIGCHLD, ponsh_sys::Disposition::Default);
    let inherited = ponsh_sys::block_signals();
    let shell = thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || run(invocation, &inherited));
    match shell.map(thread::JoinHandle::join) {
        Ok(Ok(status)) => ExitCode::from(status),
        Ok(Err(_)) => ExitCode::from(134),
        Err(error) => {
            eprintln!("ponsh: cannot start: {error}");
            ExitCode::from(2)
        }
    }
}
