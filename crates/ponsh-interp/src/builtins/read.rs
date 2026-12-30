//! The builtins that read input: `read` and `mapfile`.

use ponsh_expand::split::Ifs;
use ponsh_sys::Fd;

use std::io::{self, ErrorKind};
use std::time::{Duration, Instant};

use super::usage;
use crate::escape;
use crate::exec::read_into;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, char_width, describe, lossy, parse_int};

/// Splits a line that `read` took into at most `count` fields. `escaped` marks the bytes
/// that a backslash protected, which never separate fields. The last field gets what is
/// left of the line.
fn split_line(line: &[u8], escaped: &[bool], ifs: &Ifs, count: usize) -> Vec<Bytes> {
    let blank = |index: usize| !escaped[index] && ifs.is_blank(line[index]);
    let separator = |index: usize| !escaped[index] && ifs.contains(line[index]);
    let mut fields = Vec::new();
    let mut end = line.len();
    while end > 0 && blank(end - 1) {
        end -= 1;
    }
    let mut pos = 0;
    while pos < end && blank(pos) {
        pos += 1;
    }
    while pos < end && fields.len() + 1 < count {
        let start = pos;
        while pos < end && !separator(pos) {
            pos += 1;
        }
        fields.push(line[start..pos].to_vec());
        // One separator ends the field: blanks, with at most one other separator in them.
        while pos < end && blank(pos) {
            pos += 1;
        }
        if pos < end && separator(pos) {
            pos += 1;
            while pos < end && blank(pos) {
                pos += 1;
            }
        }
    }
    if pos < end {
        // A single separator at the very end of the last field is dropped with the blanks
        // before it.
        let single = separator(end - 1) && !(pos..end - 1).any(separator);
        if single {
            end -= 1;
            while end > pos && blank(end - 1) {
                end -= 1;
            }
        }
        fields.push(line[pos..end].to_vec());
    }
    fields
}

/// How much of a file is read at once. A line is seldom longer, and reading more costs
/// little: the pages are in memory already.
const AHEAD: usize = 4096;

/// The input of `read`, which takes no more of it than its line: what follows belongs to
/// the next reader, which may be another program.
///
/// From a pipe or a terminal that means reading a byte at a time. A file is read ahead,
/// and its position moved back to where the line ended.
struct Input {
    fd: Fd,
    chunk: [u8; AHEAD],
    /// The bytes of the chunk that were read and not taken.
    ahead: std::ops::Range<usize>,
    /// How many bytes are asked for at once.
    step: usize,
    /// When to stop waiting for more.
    deadline: Option<Instant>,
}

impl Input {
    fn of(fd: Fd, deadline: Option<Instant>) -> Self {
        Input {
            fd,
            chunk: [0; AHEAD],
            ahead: 0..0,
            step: if ponsh_sys::is_stored_file(fd) {
                AHEAD
            } else {
                1
            },
            deadline,
        }
    }

    /// The next byte, or `None` at the end of the input. An error of the kind `TimedOut`
    /// means that the deadline came first.
    #[inline]
    fn next(&mut self) -> io::Result<Option<u8>> {
        if self.ahead.is_empty() {
            self.fill()?;
        }
        Ok(self.ahead.next().map(|index| self.chunk[index]))
    }

    /// Waits for more input and reads it. Kept apart from [`Input::next`], which runs for
    /// every byte and is to stay small.
    #[inline(never)]
    fn fill(&mut self) -> io::Result<()> {
        if let Some(deadline) = self.deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !has_input(self.fd, left)? {
                return Err(ErrorKind::TimedOut.into());
            }
        }
        let chunk = &mut self.chunk[..self.step];
        let count = if self.step == AHEAD {
            ponsh_sys::read_stored(self.fd, chunk)?
        } else {
            ponsh_sys::read_once(self.fd, chunk)?
        };
        self.ahead = 0..count;
        Ok(())
    }

    /// Returns what was read ahead to the file.
    fn give_back(&mut self) {
        if !self.ahead.is_empty() {
            // Only a file is read ahead, and the position of a file can be moved.
            let _ = ponsh_sys::unread(self.fd, self.ahead.len());
            self.ahead = 0..0;
        }
    }
}

/// Whether `fd` can be read without waiting, now or once at most `wait` has passed.
fn has_input(fd: Fd, wait: Duration) -> io::Result<bool> {
    Ok(ponsh_sys::wait_readable(&[fd], Some(wait))?.contains(&true))
}

/// A number of seconds, which may have a fraction.
fn parse_seconds(text: &[u8]) -> Option<Duration> {
    let text = std::str::from_utf8(text).ok()?;
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if !(whole.bytes().chain(fraction.bytes())).all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let nanoseconds = format!("{fraction:0<9.9}").parse().ok()?;
    Some(Duration::new(whole, nanoseconds))
}

/// The signals that end a shell that has not arranged anything else.
const DEADLY: [&str; 9] = [
    "HUP", "INT", "QUIT", "TERM", "ALRM", "USR1", "USR2", "PIPE", "XCPU",
];

/// A terminal that `read` has changed the modes of. They are put back when this is dropped,
/// and before a signal ends the shell, which would leave its user with a terminal that
/// does not show what is typed.
struct Typing {
    fd: Fd,
    modes: ponsh_sys::TerminalModes,
    /// The signals that are held off meanwhile.
    held: Vec<i32>,
}

impl Typing {
    /// Changes the modes as `options` ask for, if they do and the input is a terminal.
    fn begin(options: &ReadOptions) -> Option<Self> {
        // The end of the line is not what such a `read` waits for.
        let by_key = options.limit.is_some() || options.delimiter != b'\n';
        if !options.silent && !by_key {
            return None;
        }
        let modes = ponsh_sys::terminal_modes(options.fd).ok()?;
        let mut wanted = modes;
        if options.silent {
            wanted = wanted.without_echo();
        }
        if by_key {
            wanted = wanted.key_by_key();
        }
        let mut typing = Typing {
            fd: options.fd,
            modes,
            held: Vec::new(),
        };
        typing.hold();
        let _ = ponsh_sys::set_terminal_modes(options.fd, &wanted);
        Some(typing)
    }

    /// Holds off the signals that would end the shell as things are.
    fn hold(&mut self) {
        let signals = DEADLY.into_iter().filter_map(ponsh_sys::signal_number);
        self.held = signals
            .filter(|&signal| {
                ponsh_sys::has_default_action(signal) && ponsh_sys::catch_signal(signal).is_ok()
            })
            .collect();
    }

    /// Lets the signals act again. One that has come meanwhile ends the shell now.
    fn release(&mut self) {
        for signal in std::mem::take(&mut self.held) {
            let _ = ponsh_sys::set_disposition(signal, ponsh_sys::Disposition::Default);
            if ponsh_sys::is_pending(signal) {
                let _ = ponsh_sys::set_terminal_modes(self.fd, &self.modes);
                let _ = ponsh_sys::kill(ponsh_sys::pid(), signal);
            }
        }
    }

    /// Whether a signal has come that ends the shell.
    fn is_over(&self) -> bool {
        self.held
            .iter()
            .any(|&signal| ponsh_sys::is_pending(signal))
    }
}

impl Drop for Typing {
    fn drop(&mut self) {
        let _ = ponsh_sys::set_terminal_modes(self.fd, &self.modes);
        self.release();
    }
}

/// What `read` has taken of its line.
#[derive(Default)]
struct Line {
    bytes: Bytes,
    /// For each byte, whether a backslash protected it.
    escaped: Vec<bool>,
    /// How many characters the bytes are, the last of which may not be complete. They are
    /// counted only if there is a limit.
    chars: usize,
    /// How many bytes the last character lacks.
    owed: usize,
}

impl Line {
    fn push(&mut self, byte: u8, escaped: bool) {
        self.bytes.push(byte);
        self.escaped.push(escaped);
    }

    /// Counts the characters, now that `byte` has been added.
    fn count(&mut self, byte: u8) {
        if self.owed == 0 {
            self.chars += 1;
            self.owed = char_width(byte) - 1;
        } else if matches!(byte, 0x80..=0xbf) {
            self.owed -= 1;
        } else {
            // The character was broken, and as in bash this byte is the end of it.
            self.owed = 0;
        }
    }

    /// Whether the line has `limit` characters, all of them complete.
    fn is_full(&self, limit: usize) -> bool {
        self.owed == 0 && self.chars >= limit
    }
}

/// Reports that `value`, given to the builtin `args[0]` with `-u`, is no descriptor that can
/// be read, and returns the status for that.
fn refuse_descriptor(shell: &Shell, args: &[Bytes], value: &[u8]) -> i32 {
    shell.report(format_args!(
        "{}: {}: invalid file descriptor",
        lossy(&args[0]),
        lossy(value)
    ));
    1
}

/// The options of `read`.
struct ReadOptions {
    raw: bool,
    /// Whether a terminal does not show what is typed.
    silent: bool,
    timeout: Option<Duration>,
    delimiter: u8,
    /// The most characters to read, and whether exactly that many are read whatever the
    /// delimiter.
    limit: Option<(usize, bool)>,
    array: Option<String>,
    fd: Fd,
    prompt: Option<Bytes>,
}

#[expect(
    clippy::too_many_lines,
    reason = "the options, the input loop and the assignment share their state"
)]
pub(super) fn read(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut options = ReadOptions {
        raw: false,
        silent: false,
        timeout: None,
        delimiter: b'\n',
        limit: None,
        array: None,
        fd: ponsh_sys::STDIN,
        prompt: None,
    };
    let mut index = 1;
    while let Some(flags) = args.get(index).and_then(|arg| arg.strip_prefix(b"-")) {
        index += 1;
        if flags == b"-" {
            break;
        }
        for (position, &flag) in flags.iter().enumerate() {
            if matches!(flag, b'r' | b's' | b'e') {
                options.raw |= flag == b'r';
                options.silent |= flag == b's';
                continue;
            }
            // The other options take a value: the rest of this word, or the next word.
            let value = if position + 1 < flags.len() {
                flags[position + 1..].to_vec()
            } else if let Some(value) = args.get(index) {
                index += 1;
                value.clone()
            } else {
                return usage(shell, args, "option requires an argument");
            };
            let number = || parse_int(&value).and_then(|number| usize::try_from(number).ok());
            match flag {
                b'd' => options.delimiter = value.first().copied().unwrap_or(0),
                b'a' => options.array = Some(lossy(&value).into_owned()),
                b'p' => options.prompt = Some(value),
                b'n' | b'N' => match number() {
                    Some(count) => options.limit = Some((count, flag == b'N')),
                    None => return usage(shell, args, "invalid number"),
                },
                b'u' => match number().and_then(|fd| Fd::try_from(fd).ok()) {
                    Some(fd) => options.fd = fd,
                    None => return Ok(refuse_descriptor(shell, args, &value)),
                },
                b't' => {
                    let Some(timeout) = parse_seconds(&value) else {
                        shell.report(format_args!(
                            "read: {}: invalid timeout specification",
                            lossy(&value)
                        ));
                        return Ok(1);
                    };
                    options.timeout = Some(timeout);
                }
                b'i' => {}
                _ => return usage(shell, args, "invalid option"),
            }
            break;
        }
    }
    let names: Vec<String> = args[index..]
        .iter()
        .map(|name| lossy(name).into_owned())
        .collect();
    // Without any time to wait, the question is only whether there is something to read.
    if options.timeout.is_some_and(|timeout| timeout.is_zero()) {
        let ready = ponsh_sys::is_open(options.fd)
            && has_input(options.fd, Duration::ZERO).unwrap_or(false);
        return Ok(i32::from(!ready));
    }
    let mut typing = Typing::begin(&options);
    if let Some(prompt) = &options.prompt
        && ponsh_sys::is_terminal(options.fd)
    {
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, prompt);
    }

    // A time too far away to be counted is none.
    let deadline = options
        .timeout
        .and_then(|timeout| Instant::now().checked_add(timeout));
    let mut input = Input::of(options.fd, deadline);
    let mut line = Line::default();
    let mut status = 1;
    let exact = options.limit.is_some_and(|(_, exact)| exact);
    let mut backslash = false;
    loop {
        if options.limit.is_some_and(|(limit, _)| line.is_full(limit)) {
            status = 0;
            break;
        }
        if typing.as_ref().is_some_and(Typing::is_over) {
            break;
        }
        let byte = match input.next() {
            Ok(Some(byte)) => byte,
            // A signal may end the wait for input: it ends the shell, its trap runs, or the
            // interrupt key of an interactive shell abandons the command.
            Err(error) if error.kind() == ErrorKind::Interrupted => {
                // A trap is not to notice that signals are held off: it may arrange
                // something else for them, or be ended by one.
                if let Some(typing) = &mut typing {
                    typing.release();
                }
                if shell.is_told_to_end() {
                    // Nothing comes after this that would put the terminal back.
                    typing = None;
                }
                shell.run_pending_traps()?;
                if let Some(typing) = &mut typing {
                    typing.hold();
                }
                continue;
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => {
                status = 128 + ponsh_sys::SIGALRM;
                break;
            }
            Ok(None) => break,
            // Without any input the variables keep their values.
            Err(error) => {
                drop(typing);
                shell.report(format_args!("read: {}: {}", options.fd, describe(&error)));
                return Ok(1);
            }
        };
        if backslash {
            backslash = false;
            if byte == b'\n' {
                continue;
            }
            line.push(byte, true);
        } else if byte == b'\\' && !options.raw {
            backslash = true;
            continue;
        } else if byte == options.delimiter && !exact {
            status = 0;
            break;
        } else if byte == 0 {
            continue;
        } else {
            line.push(byte, false);
        }
        if options.limit.is_some() {
            line.count(byte);
        }
    }

    input.give_back();
    drop(typing);
    let Line {
        bytes: line,
        escaped,
        ..
    } = line;

    let ifs = shell.ifs();
    let split = |line: Bytes, count: usize| {
        // What is read by an exact count is not split.
        if exact {
            vec![line]
        } else {
            split_line(&line, &escaped, &ifs, count)
        }
    };
    if let Some(array) = &options.array {
        if !shell.set_array(array, split(line, usize::MAX))? {
            return Ok(1);
        }
    } else if names.is_empty() {
        if !shell.assign_or_report("REPLY", None, line)? {
            return Ok(2);
        }
    } else {
        let mut fields = split(line, names.len());
        fields.resize(names.len(), Bytes::new());
        for (at, (name, field)) in names.iter().zip(fields).enumerate() {
            if !shell.assign_or_report(name, None, field)? {
                // Bash tells the last variable from those before it.
                return Ok(if at + 1 == names.len() { 1 } else { 2 });
            }
        }
    }
    Ok(status)
}

/// The next line of the input without its end, for `select`. `None` at the end of the input
/// when nothing was read, and after an error, which is reported. The interrupt key of an
/// interactive shell ends the wait for it.
pub(crate) fn line_of_input(shell: &mut Shell) -> Exec<Option<Bytes>> {
    let mut input = Input::of(ponsh_sys::STDIN, None);
    let line = next_line(shell, &mut input, b'\n')?;
    input.give_back();
    match line {
        Ok(Some(mut line)) => {
            line.pop_if(|last| *last == b'\n');
            Ok(Some(line))
        }
        Ok(None) => Ok(None),
        Err(error) => {
            let fd = ponsh_sys::STDIN;
            shell.report(format_args!("select: {fd}: {}", describe(&error)));
            Ok(None)
        }
    }
}

/// The next line of `input` with the delimiter that ends it, or `None` at the end. The
/// inner error is that of reading.
fn next_line(
    shell: &mut Shell,
    input: &mut Input,
    delimiter: u8,
) -> Exec<io::Result<Option<Bytes>>> {
    let mut line = Bytes::new();
    loop {
        match input.next() {
            Ok(Some(byte)) => {
                line.push(byte);
                if byte == delimiter {
                    break;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => shell.run_pending_traps()?,
            Ok(None) => break,
            Err(error) => return Ok(Err(error)),
        }
    }
    Ok(Ok((!line.is_empty()).then_some(line)))
}

/// Says that `mapfile` could not read `fd` to its end, and returns its status then.
fn unreadable(shell: &mut Shell, fd: Fd, error: &io::Error) -> i32 {
    shell.report(format_args!("mapfile: {fd}: {}", describe(error)));
    1
}

#[expect(
    clippy::too_many_lines,
    reason = "the options and the two ways to take the lines share their state"
)]
pub(super) fn mapfile(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut trim = false;
    let mut delimiter = b'\n';
    let (mut limit, mut origin, mut skip) = (usize::MAX, None, 0_usize);
    let mut callback: Option<Bytes> = None;
    let mut quantum = 5000;
    let mut fd = ponsh_sys::STDIN;
    let mut index = 1;
    while let Some(flags) = args.get(index).and_then(|arg| arg.strip_prefix(b"-")) {
        index += 1;
        if flags == b"-" {
            break;
        }
        for (position, &flag) in flags.iter().enumerate() {
            if flag == b't' {
                trim = true;
                continue;
            }
            let value = if position + 1 < flags.len() {
                flags[position + 1..].to_vec()
            } else if let Some(value) = args.get(index) {
                index += 1;
                value.clone()
            } else {
                return usage(shell, args, "option requires an argument");
            };
            let number = parse_int(&value).and_then(|number| usize::try_from(number).ok());
            match (flag, number) {
                (b'd', _) => delimiter = value.first().copied().unwrap_or(0),
                (b'C', _) => callback = Some(value),
                (b'c', Some(1..)) => quantum = number.unwrap_or(quantum),
                (b'c', _) => {
                    shell.report(format_args!(
                        "{}: {}: invalid callback quantum",
                        lossy(&args[0]),
                        lossy(&value)
                    ));
                    return Ok(1);
                }
                (b'n' | b'O' | b's', None) => return usage(shell, args, "invalid number"),
                (b'n', Some(number)) => limit = if number == 0 { usize::MAX } else { number },
                (b'O', Some(_)) => origin = number,
                (b's', Some(number)) => skip = number,
                (b'u', _) => match number.and_then(|number| Fd::try_from(number).ok()) {
                    Some(number) if ponsh_sys::is_open(number) => fd = number,
                    _ => return Ok(refuse_descriptor(shell, args, &value)),
                },
                _ => return usage(shell, args, "invalid option"),
            }
            break;
        }
    }
    let name = args
        .get(index)
        .map_or_else(|| "MAPFILE".to_owned(), |name| lossy(name).into_owned());
    let name = shell.resolve(&name).into_owned();
    if shell.vars.is_readonly(&name) {
        shell.report(format_args!("{name}: readonly variable"));
        shell.refuse()?;
        return Ok(1);
    }
    let trimmed = |line: &[u8]| match line.strip_suffix(&[delimiter]) {
        Some(stripped) if trim => stripped.to_vec(),
        _ => line.to_vec(),
    };
    if origin.is_none() || shell.vars.get(&name).is_none() {
        shell.set_array(&name, [])?;
    }
    let first = origin.unwrap_or(0);

    if limit == usize::MAX && callback.is_none() {
        let mut input = Bytes::new();
        let status = match read_into(fd, &mut input, ponsh_sys::read_or_give_up) {
            Ok(()) => 0,
            Err(error) => {
                shell.end_if_given_up(&error)?;
                unreadable(shell, fd, &error)
            }
        };
        let lines = input.split_inclusive(|&byte| byte == delimiter).skip(skip);
        if origin.is_none() {
            shell.set_array(&name, lines.map(trimmed))?;
            return Ok(status);
        }
        for (read, line) in lines.enumerate() {
            let subscript = (first + read).to_string();
            shell.assign(&name, Some(subscript.as_bytes()), trimmed(line), false)?;
        }
        return Ok(status);
    }

    // The lines after the last one are for others, and a callback sees each as it comes.
    let mut input = Input::of(fd, None);
    for _ in 0..skip {
        match next_line(shell, &mut input, delimiter)? {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(error) => return Ok(unreadable(shell, fd, &error)),
        }
    }
    for read in 0..limit {
        let line = match next_line(shell, &mut input, delimiter)? {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(error) => return Ok(unreadable(shell, fd, &error)),
        };
        let line = trimmed(&line);
        let subscript = (first + read).to_string();
        // The callback comes before the assignment, so it sees the array without the line.
        if let Some(callback) = &callback
            && (read + 1).is_multiple_of(quantum)
        {
            // It may read from the same input.
            input.give_back();
            let quoted = escape::quote_single(&line);
            let command = [
                callback.as_slice(),
                b" ",
                subscript.as_bytes(),
                b" ",
                &quoted,
            ];
            shell.run_text(&command.concat())?;
        }
        shell.assign(&name, Some(subscript.as_bytes()), line, false)?;
    }
    input.give_back();
    Ok(0)
}
