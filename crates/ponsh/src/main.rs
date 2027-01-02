//! The ponsh shell.

use std::ffi::{OsStr, OsString};
use std::iter::Peekable;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::ExitCode;
use std::{env, fs, io, thread};

use ponsh_interp::{OptionName, Shell, StartOption};

mod complete;
mod files;
mod highlight;
mod interactive;
mod prompt;

use interactive::{Editing, Startup};

/// The stack of the thread that runs the shell. A shell function that calls itself uses
/// stack for every call, and scripts go thousands of calls deep; the memory is only
/// reserved, not used, until they do.
const STACK_SIZE: usize = 1 << 30;

/// How the shell is started, for `--help` and after what is wrong with the command line.
const USAGE: &str = "\
usage: ponsh [option ...] [script [argument ...]]
       ponsh [option ...] -c command [name [argument ...]]
       ponsh [option ...] -s [argument ...]
       ponsh --lint script ...";

/// What follows [`USAGE`] where something is wrong.
const HINT: &str = "`ponsh --help' lists the options.";

/// What `--help` says after that of the options.
const OPTIONS: &str = "
  -c                     run the command that follows the options
  -i                     be interactive: with -c, read the startup files and
                         have aliases and job control
  -l, --login            be a login shell
  -s                     read the commands from the standard input
  -o option, +o option   turn an option of `set -o' on or off
  -O option, +O option   turn an option of `shopt' on or off
  -abefhkmnptuvxBCEHPT   turn options of `set' on, or with + off
  --posix                the same as -o posix
  --verbose              the same as -v
  --norc                 read none of the startup files
  --noprofile            do not read /etc/profile; a shell that is not
                         interactive reads no startup file at all
  --rcfile file          when interactive, read file in the place of the
  --init-file file       startup files of the user
  --noediting            only print on the terminal, as if TERM were dumb
  --lint                 say what in scripts means another thing than in zsh
  --help                 write this
  --version              write the version and the license

The long options other than --lint can have a single dash where they come
before any letters.";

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

/// Why the shell does not start, and the status that it ends with.
struct Failure {
    message: String,
    status: u8,
}

/// Most of them are that the command line makes no sense.
impl<T: Into<String>> From<T> for Failure {
    fn from(message: T) -> Self {
        Failure {
            message: message.into(),
            status: 2,
        }
    }
}

/// What the command line asks for.
enum Request {
    Run(Box<Invocation>),
    /// Something to be written instead of running anything.
    Tell(Notice),
}

/// What the shell can tell about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notice {
    Help,
    Version,
}

/// What the command line asks the shell to run.
struct Invocation {
    /// The name of the shell or of the script, for `$0` and for messages.
    name: Vec<u8>,
    /// The path of the script, which `$0` is not if the script was found in `PATH`.
    script: Option<Vec<u8>>,
    source: Vec<u8>,
    origin: Origin,
    args: Vec<Vec<u8>>,
    startup: Startup,
    editing: Editing,
    /// Whether the shell was started as a login shell.
    login: bool,
    /// The options of `set` and `shopt`, in the order they are given.
    options: Vec<StartOption>,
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
    /// They are a file: the script of the invocation.
    Script,
    /// They are read from the standard input, one line after the other.
    Input,
}

/// The options at the start of the command line.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an option that can be given with any other"
)]
struct Flags {
    /// `-c`: the next argument is what to run.
    command: bool,
    /// `-i`: the shell is an interactive one.
    interactive: bool,
    /// `-s`: the commands come from the standard input, whatever arguments there are.
    input: bool,
    login: bool,
    startup: Startup,
    editing: Editing,
    /// `--help` or `--version`.
    notice: Option<Notice>,
    options: Vec<StartOption>,
}

impl Flags {
    /// Takes the options off the front of `args`.
    fn take(
        args: &mut Peekable<impl Iterator<Item = Vec<u8>>>,
        login: bool,
    ) -> Result<Flags, String> {
        let mut flags = Flags {
            command: false,
            interactive: false,
            input: false,
            login,
            startup: Startup::default(),
            editing: Editing::Lines,
            notice: None,
            options: Vec::new(),
        };
        // As in bash a long option may have a single dash, but only before the letters, some
        // of which spell such a name: `-e -posix pipefail` is `-e -p -o pipefail -s -i -x`.
        let mut before_letters = true;
        while let Some(arg) = args.next_if(|arg| arg.len() > 1 && matches!(arg[0], b'-' | b'+')) {
            match arg.as_slice() {
                b"--" => return Ok(flags),
                [b'-', b'-', name @ ..] => {
                    if !flags.take_long(name, args)? {
                        return Err(invalid_option(&arg));
                    }
                }
                [b'-', name @ ..] if before_letters && flags.take_long(name, args)? => {}
                // Letters that are written together, as in `-lc`.
                [sign, letters @ ..] => {
                    before_letters = false;
                    for &letter in letters {
                        flags.take_letter(*sign, letter, args)?;
                    }
                }
                [] => unreachable!("an option has a sign"),
            }
        }
        // A dash alone ends the options too.
        args.next_if(|arg| arg == b"-");
        Ok(flags)
    }

    /// Takes the long option `name`, with the next of `args` if it needs one. Returns whether
    /// there is such an option.
    fn take_long(
        &mut self,
        name: &[u8],
        args: &mut impl Iterator<Item = Vec<u8>>,
    ) -> Result<bool, String> {
        match name {
            b"login" => self.login = true,
            b"norc" => self.startup = Startup::Bare,
            b"noprofile" => self.startup.skip_system(),
            b"rcfile" | b"init-file" => {
                let file = args.next().ok_or_else(|| {
                    let name = String::from_utf8_lossy(name);
                    format!("--{name}: option requires an argument")
                })?;
                self.startup.read_instead(OsString::from_vec(file).into());
            }
            b"noediting" => self.editing = Editing::Plain,
            b"posix" => self.turn_on(OptionName::Set("posix".to_owned())),
            b"verbose" => self.turn_on(OptionName::Letter(b'v')),
            b"help" => self.notice = Some(Notice::Help),
            // Who asks for both gets the help, which names this one.
            b"version" => self.notice = self.notice.or(Some(Notice::Version)),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn turn_on(&mut self, name: OptionName) {
        self.options.push(StartOption { name, on: true });
    }

    /// Takes one letter after `sign`, with the next of `args` if it is followed by a name.
    fn take_letter(
        &mut self,
        sign: u8,
        letter: u8,
        args: &mut impl Iterator<Item = Vec<u8>>,
    ) -> Result<(), String> {
        let written = || format!("{}{}", char::from(sign), char::from(letter));
        let mut named = || {
            let name = args.next();
            let name = name.ok_or_else(|| format!("{}: option requires an argument", written()))?;
            Ok::<_, String>(String::from_utf8_lossy(&name).into_owned())
        };
        let name = match (sign, letter) {
            (_, b'c') => {
                self.command = true;
                return Ok(());
            }
            (b'-', b'i') => {
                self.interactive = true;
                return Ok(());
            }
            (b'-', b's') => {
                self.input = true;
                return Ok(());
            }
            (b'-', b'l') => {
                self.login = true;
                return Ok(());
            }
            (_, b'o') => OptionName::Set(named()?),
            (_, b'O') => OptionName::Shopt(named()?),
            _ => OptionName::Letter(letter),
        };
        self.options.push(StartOption {
            name,
            on: sign == b'-',
        });
        Ok(())
    }
}

fn invalid_option(option: &[u8]) -> String {
    format!(
        "{}: invalid option\n{USAGE}\n{HINT}",
        String::from_utf8_lossy(option)
    )
}

fn request(mut args: impl Iterator<Item = OsString>) -> Result<Request, Failure> {
    let shell_name = args
        .next()
        .map_or_else(|| b"ponsh".to_vec(), OsString::into_vec);
    // The dash is how a program is told that it is a login shell.
    let login = shell_name.starts_with(b"-");
    let mut args = args.map(OsString::into_vec).peekable();
    let flags = Flags::take(&mut args, login)?;
    if let Some(notice) = flags.notice {
        return Ok(Request::Tell(notice));
    }
    let at_terminal =
        ponsh_sys::is_terminal(ponsh_sys::STDIN) && ponsh_sys::is_terminal(ponsh_sys::STDERR);
    let mut script_path = None;
    let (name, source, origin) = if flags.command {
        let source = args.next().ok_or("-c: option requires an argument")?;
        let origin = if flags.interactive {
            Origin::InteractiveCommandString
        } else {
            Origin::CommandString
        };
        (args.next().unwrap_or(shell_name), source, origin)
    } else {
        match args.next_if(|_| !flags.input) {
            // Without a terminal there is nobody to prompt: the commands are read as a script.
            None if at_terminal => (shell_name, Vec::new(), Origin::Terminal),
            None => (shell_name, Vec::new(), Origin::Input),
            Some(script) if flags.interactive => {
                return Err(format!(
                    "{}: -i takes no script\n{USAGE}\n{HINT}",
                    String::from_utf8_lossy(&script)
                )
                .into());
            }
            Some(script) if is_input(&script) => {
                script_path = Some(script.clone());
                (script, Vec::new(), Origin::Input)
            }
            Some(script) => {
                let (path, source) = read_script(&script)?;
                script_path = Some(path);
                (script, source, Origin::Script)
            }
        }
    };
    Ok(Request::Run(Box::new(Invocation {
        name,
        script: script_path,
        source,
        origin,
        args: args.collect(),
        startup: flags.startup,
        editing: flags.editing,
        login: flags.login,
        options: flags.options,
    })))
}

/// Whether the script `name` is the pipe that is the standard input, as `/dev/stdin` can be. The
/// commands read from the same pipe then. A file that is opened by such a name is read from its
/// start, whatever the commands read.
fn is_input(name: &[u8]) -> bool {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};

    // Nothing is asked of the system for the scripts that there are mostly.
    if !name.starts_with(b"/dev/") && !name.starts_with(b"/proc/") {
        return false;
    }
    fs::metadata(OsStr::from_bytes(name)).is_ok_and(|file| {
        file.file_type().is_fifo()
            && ponsh_sys::identity(ponsh_sys::STDIN)
                .is_ok_and(|pipe| pipe == (file.dev(), file.ino()))
    })
}

/// The script `name`: its path and what is in it. One that is not in the current directory is
/// looked for in `PATH`, if there is no slash in its name; files that cannot be read are passed
/// over there.
fn read_script(name: &[u8]) -> Result<(Vec<u8>, Vec<u8>), Failure> {
    let failure = |error: &io::Error| Failure {
        message: format!("{}: {error}", String::from_utf8_lossy(name)),
        status: if error.kind() == io::ErrorKind::NotFound {
            127
        } else {
            126
        },
    };
    let path = Path::new(OsStr::from_bytes(name));
    let script = |path: Vec<u8>, source: Vec<u8>| {
        // A program has a NUL in what would be the first line of a script.
        let first = source.split(|&byte| byte == b'\n').next();
        if first.is_some_and(|line| line.contains(&0)) {
            return Err(Failure {
                message: format!(
                    "{}: cannot execute binary file",
                    String::from_utf8_lossy(&path)
                ),
                status: 126,
            });
        }
        Ok((path, source))
    };
    let error = match fs::read(path) {
        Ok(source) => return script(name.to_vec(), source),
        Err(error) => error,
    };
    if error.kind() == io::ErrorKind::NotFound
        && !name.contains(&b'/')
        && let Some(search) = std::env::var_os("PATH")
    {
        let found = std::env::split_paths(&search)
            .map(|directory| directory.join(path))
            .filter(|path| path.is_file())
            .find_map(|path| fs::read(&path).ok().map(|source| (path, source)));
        if let Some((found, source)) = found {
            return script(found.into_os_string().into_vec(), source);
        }
    }
    Err(failure(&error))
}

fn run(invocation: Invocation, inherited: &ponsh_sys::SignalMask) -> u8 {
    let interactive = matches!(
        invocation.origin,
        Origin::Terminal | Origin::InteractiveCommandString
    );
    if !interactive {
        let _ = ponsh_sys::set_unless_ignored(ponsh_sys::SIGINT, ponsh_sys::Disposition::Held);
        let _ = ponsh_sys::set_unless_ignored(ponsh_sys::SIGQUIT, ponsh_sys::Disposition::Unheeded);
    }
    // The main thread keeps every signal blocked, so that they all arrive here. What the
    // shell's parent had blocked stays blocked, for the shell and for what it starts.
    ponsh_sys::restore_signals(inherited);
    // Rust starts every program with SIGPIPE ignored, and what is ignored stays so in the
    // programs the shell starts. A writer whose reader is gone must die of it instead.
    if let Some(pipe) = ponsh_sys::signal_number("PIPE") {
        let _ = ponsh_sys::set_disposition(pipe, ponsh_sys::Disposition::Default);
    }
    let mut shell = Shell::new(invocation.name, invocation.args);
    if invocation.login {
        shell.set_login();
    }
    // What such a shell turns on by itself can be turned off on the command line.
    if interactive {
        shell.set_interactive();
    }
    for option in &invocation.options {
        if let Err(error) = shell.start_with(option) {
            if interactive {
                shell.leave_interactive();
            }
            eprintln!("ponsh: {error}\n{USAGE}\n{HINT}");
            return 2;
        }
    }
    if invocation.origin == Origin::Terminal {
        let status = interactive::run(&mut shell, &invocation.startup, invocation.editing);
        return u8::try_from(status).unwrap_or(1);
    }
    if invocation.origin == Origin::InteractiveCommandString {
        let status = interactive::run_command(&mut shell, &invocation.startup, &invocation.source);
        return u8::try_from(status).unwrap_or(1);
    }
    // A login shell that nobody types to still sets up the environment of its session, and
    // so does one that ssh starts for a command: no login shell came before it. The files
    // that do can tell the shell to exit.
    let sets_up = invocation.login
        || invocation.origin == Origin::CommandString && interactive::is_run_by_ssh(&shell);
    if sets_up && interactive::run_environment_files(&mut shell, &invocation.startup).is_break() {
        return u8::try_from(shell.finish()).unwrap_or(1);
    }
    if invocation.origin == Origin::CommandString {
        shell.run_command_string(&invocation.source);
    } else if invocation.origin == Origin::Input {
        shell.run_input(invocation.script);
    } else if let Some(script) = invocation.script {
        shell.run_file(script, &invocation.source);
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
        eprintln!("ponsh: --lint: a script is required\n{USAGE}\n{HINT}");
        return ExitCode::from(2);
    }
    ExitCode::from(status)
}

/// Writes `notice` for `--help` or `--version`. The status is 1 if it cannot be written.
fn tell(notice: Notice) -> ExitCode {
    use std::io::Write as _;

    let mut out = io::stdout();
    let written = match notice {
        Notice::Help => writeln!(out, "{USAGE}\n{OPTIONS}"),
        Notice::Version => {
            let license = if ponsh_interp::HAS_BASH_FORMAT {
                GPL_NOTICE
            } else {
                MIT_NOTICE
            };
            writeln!(out, "ponsh {}\n{license}", env!("PONSH_BUILD_VERSION"))
        }
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os();
    if args.nth(1).is_some_and(|first| first == "--lint") {
        return lint(args);
    }
    let invocation = match request(env::args_os()) {
        Ok(Request::Run(invocation)) => *invocation,
        Ok(Request::Tell(notice)) => return tell(notice),
        Err(failure) => {
            eprintln!("ponsh: {}", failure.message);
            return ExitCode::from(failure.status);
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
