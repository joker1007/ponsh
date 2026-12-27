//! The builtins that read input: `read` and `mapfile`.

use ponsh_expand::split::Ifs;
use ponsh_sys::Fd;

use super::usage;
use crate::exec::read_to_end;
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, lossy, parse_int};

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
}

impl Input {
    fn of(fd: Fd) -> Self {
        Input {
            fd,
            chunk: [0; AHEAD],
            ahead: 0..0,
            step: if ponsh_sys::is_regular_file(fd) {
                AHEAD
            } else {
                1
            },
        }
    }

    /// The next byte, or `None` at the end of the input.
    fn next(&mut self) -> std::io::Result<Option<u8>> {
        if self.ahead.is_empty() {
            let count = ponsh_sys::read_once(self.fd, &mut self.chunk[..self.step])?;
            self.ahead = 0..count;
        }
        Ok(self.ahead.next().map(|index| self.chunk[index]))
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

/// The options of `read`.
struct ReadOptions {
    raw: bool,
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
                    None => return usage(shell, args, "invalid file descriptor"),
                },
                b't' | b'i' => {}
                _ => return usage(shell, args, "invalid option"),
            }
            break;
        }
    }
    let names: Vec<String> = args[index..]
        .iter()
        .map(|name| lossy(name).into_owned())
        .collect();
    if let Some(prompt) = &options.prompt
        && ponsh_sys::is_terminal(options.fd)
    {
        let _ = ponsh_sys::write_all(ponsh_sys::STDERR, prompt);
    }

    let mut input = Input::of(options.fd);
    let mut line = Bytes::new();
    let mut escaped = Vec::new();
    let mut complete = false;
    let mut backslash = false;
    loop {
        if options.limit.is_some_and(|(limit, _)| line.len() >= limit) {
            complete = true;
            break;
        }
        // A signal may end the wait for input: its trap runs, or the interrupt key of an
        // interactive shell abandons the command.
        let got = loop {
            match input.next() {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                    shell.run_pending_traps()?;
                }
                got => break got,
            }
        };
        let Ok(Some(byte)) = got else {
            break;
        };
        let exact = options.limit.is_some_and(|(_, exact)| exact);
        if backslash {
            backslash = false;
            if byte != b'\n' {
                line.push(byte);
                escaped.push(true);
            }
        } else if byte == b'\\' && !options.raw {
            backslash = true;
        } else if byte == options.delimiter && !exact {
            complete = true;
            break;
        } else if byte != 0 {
            line.push(byte);
            escaped.push(false);
        }
    }

    input.give_back();

    let ifs = shell.ifs();
    if let Some(array) = &options.array {
        shell.set_array(array, split_line(&line, &escaped, &ifs, usize::MAX));
    } else if names.is_empty() {
        shell.set("REPLY", line);
    } else {
        let exact = options.limit.is_some_and(|(_, exact)| exact);
        let mut fields = if exact && names.len() == 1 {
            vec![line]
        } else {
            split_line(&line, &escaped, &ifs, names.len())
        };
        fields.resize(names.len(), Bytes::new());
        for (name, field) in names.iter().zip(fields) {
            shell.assign(name, None, field, false)?;
        }
    }
    Ok(i32::from(!complete))
}

pub(super) fn mapfile(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let mut trim = false;
    let mut delimiter = b'\n';
    let (mut limit, mut origin, mut skip) = (usize::MAX, 0_usize, 0_usize);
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
            let Some(number) = (flag == b'd')
                .then_some(0)
                .or_else(|| parse_int(&value).and_then(|number| usize::try_from(number).ok()))
            else {
                return usage(shell, args, "invalid number");
            };
            match flag {
                b'd' => delimiter = value.first().copied().unwrap_or(0),
                b'n' => limit = if number == 0 { usize::MAX } else { number },
                b'O' => origin = number,
                b's' => skip = number,
                b'u' => fd = Fd::try_from(number).unwrap_or(ponsh_sys::STDIN),
                b'C' | b'c' => {}
                _ => return usage(shell, args, "invalid option"),
            }
            break;
        }
    }
    let name = args
        .get(index)
        .map_or_else(|| "MAPFILE".to_owned(), |name| lossy(name).into_owned());
    let input = read_to_end(fd);
    let lines = input
        .split_inclusive(|&byte| byte == delimiter)
        .skip(skip)
        .take(limit);
    let lines = lines.map(|line| match line.strip_suffix(&[delimiter]) {
        Some(stripped) if trim => stripped.to_vec(),
        _ => line.to_vec(),
    });
    if origin == 0 {
        shell.set_array(&name, lines.collect::<Vec<Bytes>>());
    } else {
        for (offset, line) in lines.enumerate() {
            let subscript = (origin + offset).to_string();
            shell.assign(&name, Some(subscript.as_bytes()), line, false)?;
        }
    }
    Ok(0)
}
