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

const USAGE: &str = "usage: ponsh [-i] [--norc] [-c command [name [argument ...]]] [script [argument ...]]\n       ponsh --lint script ...";

/// What the command line asks the shell to run.
struct Invocation {
    /// The name of the shell or of the script, for `$0` and for messages.
    name: Vec<u8>,
    source: Vec<u8>,
    /// Whether the source is the argument of `-c`.
    command_string: bool,
    /// Whether the source is the file that `name` names.
    script: bool,
    args: Vec<Vec<u8>>,
    /// Whether commands are read from the terminal, and with which startup.
    interactive: Option<Startup>,
    /// Whether the shell was started as a login shell.
    login: bool,
}

fn invocation(mut args: impl Iterator<Item = OsString>) -> Result<Invocation, String> {
    let shell_name = args
        .next()
        .map_or_else(|| b"ponsh".to_vec(), OsString::into_vec);
    // The dash is how a program is told that it is a login shell.
    let login = shell_name.starts_with(b"-");
    let mut args = args.map(OsString::into_vec).peekable();
    let mut asked = false;
    let mut startup = Startup::File;
    loop {
        match args.peek().map(Vec::as_slice) {
            Some(b"-i") => asked = true,
            Some(b"--norc") => startup = Startup::Bare,
            _ => break,
        }
        args.next();
    }
    let at_terminal =
        ponsh_sys::is_terminal(ponsh_sys::STDIN) && ponsh_sys::is_terminal(ponsh_sys::STDERR);
    match args.peek().map(Vec::as_slice) {
        // Without a terminal there is nobody to prompt: the commands are read as a script.
        None if at_terminal => Ok(Invocation {
            name: shell_name,
            source: Vec::new(),
            command_string: false,
            script: false,
            args: Vec::new(),
            interactive: Some(startup),
            login,
        }),
        Some(option) if asked && option != b"-c" => Err(format!(
            "{}: -i takes no script\n{USAGE}",
            String::from_utf8_lossy(option)
        )),
        Some(b"-c") => {
            args.next();
            let source = args.next().ok_or("-c: option requires an argument")?;
            Ok(Invocation {
                name: args.next().unwrap_or(shell_name),
                source,
                command_string: true,
                script: false,
                args: args.collect(),
                interactive: None,
                login,
            })
        }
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
                command_string: false,
                script: true,
                args: args.collect(),
                interactive: None,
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
                command_string: false,
                script: false,
                args: Vec::new(),
                interactive: None,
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
    let script = invocation.script.then(|| invocation.name.clone());
    let mut shell = Shell::new(invocation.name, invocation.args);
    if invocation.login {
        shell.set_login();
    }
    if let Some(startup) = invocation.interactive {
        interactive::run(&mut shell, startup);
    } else if invocation.command_string {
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

fn main() -> ExitCode {
    let mut args = env::args_os();
    if args.nth(1).is_some_and(|first| first == "--lint") {
        return lint(args);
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
