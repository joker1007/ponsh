//! The builtins that read input: `read` and `mapfile`.

use ponsh_expand::split::Ifs;
use ponsh_pattern::Charset;
use ponsh_sys::{Disposition, Fd, InputKind};

use std::io::{self, ErrorKind};
use std::time::{Duration, Instant};

use super::usage;
use crate::escape;
use crate::exec::read_into;
use crate::redirect::OwnFds;
use crate::shell::{Exec, Shell};
use crate::targets::{Assigned, Target, invalid_name};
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

/// How many bytes of a pipe are read one at a time before the shell looks into it. That is not
/// only to save the calls that make a pipe to look through, which a few short lines are not
/// worth. Shells that were started apart may share a pipe without knowing, and one that gets
/// more than its line and ends there takes the rest with it. Most that read just a few lines,
/// as workers that take a job each do, are done before this.
const SINGLY: usize = 512;

/// Of how many pipes that are read by turns it is known how much was read of them.
const COUNTED_PIPES: usize = 4;

/// Where the descriptors of that pipe start. A script sees the numbers from 10 on that
/// `exec {name}>file` gets, and they are not to depend on what was read.
const PEEK_FDS_FROM: Fd = 50;

/// How many calls it takes to look into a pipe and read what was seen. A line of no more bytes
/// than that is read as fast one at a time.
const LOOK_CALLS: usize = 4;

/// Up to where descriptors are looked at for pipes that another copy of the shell gets. Those of
/// coprocesses come next, which copies do not get.
const SHARED_FDS_TO: u8 = 60;

/// Up to where they are looked at if the script has given no descriptor a higher number.
const FEW_FDS_TO: Fd = 10;

/// How many pipes are remembered as shared, but for those that something is left of. Those that
/// were not used for longest are most likely closed by now.
const SHARED_PIPES: usize = 32;

/// What the shell knows of the pipes that it reads, and the pipe of its own through which it
/// looks into them. That one is kept from one `read` to the next while a loop runs, and is
/// empty in between.
#[derive(Debug, Default)]
pub(crate) struct Peeking {
    /// The ends to read from and to write to, as [`OwnFds`] knows them.
    ends: Option<(Fd, Fd)>,
    /// How many bytes were read one at a time of the pipes that were read last, by their device
    /// and inode, the latest at the end. It counts from zero when the outermost loop ends, and
    /// for every `read` outside of loops.
    singly: Vec<((u64, u64), usize)>,
    /// How many bytes the last line took. The next one is likely to be about as long.
    last: usize,
    /// Whether the system does not let the shell look into pipes.
    refused: bool,
    /// The device that pipes without a name are on, once the shell has made one.
    nameless: Option<u64>,
    /// Up to where there may be descriptors that a script uses. Not known before it matters: the
    /// shell may have been started with some.
    fds_to: Option<Fd>,
    /// The pipes that others may read from at the same time, the latest at the end.
    shared: Vec<SharedPipe>,
    script: ScriptAhead,
}

/// What was read ahead of a script that is a file at the standard input. Most commands do not
/// read from there, so the position of the file is put right only for what may see it: see
/// [`Peeking::settle_script`].
#[derive(Debug, Default)]
struct ScriptAhead {
    bytes: Bytes,
    /// How many of them were taken.
    taken: usize,
}

impl ScriptAhead {
    fn rest(&self) -> &[u8] {
        &self.bytes[self.taken..]
    }

    /// Moves what is there of the next line to `line`. Returns whether that is all of it.
    fn take_line(&mut self, line: &mut Bytes) -> bool {
        let rest = self.rest();
        let end = memchr::memchr(b'\n', rest);
        let length = end.map_or(rest.len(), |end| end + 1);
        line.extend_from_slice(&rest[..length]);
        self.taken += length;
        end.is_some()
    }

    /// Reads on in the file that is the standard input. Returns whether there was anything.
    fn fill(&mut self) -> io::Result<bool> {
        self.bytes.resize(AHEAD, 0);
        self.taken = 0;
        let result = ponsh_sys::read_stored(ponsh_sys::STDIN, &mut self.bytes);
        self.bytes.truncate(*result.as_ref().unwrap_or(&0));
        Ok(result? > 0)
    }
}

/// A pipe that is read a byte at a time as others may read from it: another copy of the shell
/// that runs at the same time has it too, or another process took bytes that the shell had seen
/// and was about to read, so that it got more than its line.
#[derive(Debug)]
struct SharedPipe {
    /// Its device and inode.
    identity: (u64, u64),
    /// What the shell got after its line, which goes to whatever it reads from there next.
    /// Mostly nothing.
    rest: Bytes,
}

impl Peeking {
    /// What is known of the pipe `identity`, if it is shared.
    fn shared(&mut self, identity: (u64, u64)) -> Option<&mut SharedPipe> {
        let mut known = self.shared.iter_mut();
        known.find(|pipe| pipe.identity == identity)
    }

    /// Like [`Peeking::shared`], for the pipe that is open at `fd`.
    fn shared_at(&mut self, fd: Fd) -> Option<&mut SharedPipe> {
        if self.shared.is_empty() {
            return None;
        }
        self.shared(ponsh_sys::identity(fd).ok()?)
    }

    /// Remembers that the pipe `identity` is shared, and returns it.
    fn share(&mut self, identity: (u64, u64)) -> &mut SharedPipe {
        let known = self
            .shared
            .iter()
            .position(|pipe| pipe.identity == identity);
        let pipe = match known {
            Some(at) => self.shared.remove(at),
            None => SharedPipe {
                identity,
                rest: Bytes::new(),
            },
        };
        if self.shared.len() >= SHARED_PIPES
            && let Some(unused) = self.shared.iter().position(|pipe| pipe.rest.is_empty())
        {
            self.shared.remove(unused);
        }
        self.shared.push_mut(pipe)
    }

    /// Remembers the pipes that are open for reading at `first` and above as shared: another copy
    /// of the shell that runs at the same time has them too, or is about to get them.
    pub(crate) fn share_open(&mut self, first: Fd) {
        let fds = first..self.fds_to.unwrap_or(SHARED_FDS_TO.into());
        let mut used_to = FEW_FDS_TO;
        for fd in ponsh_sys::open_among::<{ SHARED_FDS_TO as usize }>(fds) {
            if self.ends.is_some_and(|(from, to)| fd == from || fd == to) {
                continue;
            }
            used_to = used_to.max(fd + 1);
            if let InputKind::Pipe(identity) = ponsh_sys::input_kind(fd)
                && !ponsh_sys::is_writable(fd)
            {
                self.share(identity);
            }
        }
        self.fds_to.get_or_insert(used_to);
    }

    /// Takes note that a script may use the descriptor `fd` from now on.
    pub(crate) fn note_use(&mut self, fd: Fd) {
        if let Some(fds_to) = &mut self.fds_to {
            // The number may be the highest there is.
            *fds_to = (*fds_to).max(fd.min(Fd::from(SHARED_FDS_TO) - 1) + 1);
        }
    }

    /// Moves the position of the standard input to where the script goes on, if more of it was
    /// read. This comes before everything that may read from there, or make it something else: a
    /// copy of the shell, a program, a builtin that reads, a redirection, and the end.
    #[inline]
    pub(crate) fn settle_script(&mut self) {
        let left = self.script.rest().len();
        if left > 0 {
            let _ = ponsh_sys::unread(ponsh_sys::STDIN, left);
            self.script.taken = self.script.bytes.len();
        }
    }

    /// Takes what is left of the pipe `fd` from when more than a line was read.
    fn take_rest(&mut self, fd: Fd) -> Bytes {
        let pipe = self.shared_at(fd);
        pipe.map_or_else(Bytes::new, |pipe| std::mem::take(&mut pipe.rest))
    }

    /// Whether there is something that [`Peeking::take_rest`] would take.
    fn has_rest(&mut self, fd: Fd) -> bool {
        self.shared_at(fd).is_some_and(|pipe| !pipe.rest.is_empty())
    }

    /// Leaves everything to the shell that this one is a copy of: both would read what the
    /// other sees in the pipe, and what was read already would be handled twice.
    pub(crate) fn leave_to_parent(&mut self, own_fds: &mut OwnFds) {
        self.end(own_fds);
        for pipe in &mut self.shared {
            pipe.rest.clear();
        }
    }

    /// How many bytes of the pipe `identity` were read one at a time.
    fn singly(&self, identity: (u64, u64)) -> usize {
        let mut counted = self.singly.iter().rev();
        let known = counted.find(|(pipe, _)| *pipe == identity);
        known.map_or(0, |&(_, count)| count)
    }

    /// Takes note of what [`Peeking::singly`] is to return.
    fn count_singly(&mut self, identity: (u64, u64), count: usize) {
        if let Some(latest) = self.singly.last_mut()
            && latest.0 == identity
        {
            latest.1 = count;
            return;
        }
        self.singly.retain(|(pipe, _)| *pipe != identity);
        if self.singly.len() >= COUNTED_PIPES {
            self.singly.remove(0);
        }
        self.singly.push((identity, count));
    }

    /// The ends of the pipe to look through, which is made if there is none. `None` if there
    /// are no descriptors for it.
    fn ends(&mut self, own_fds: &mut OwnFds) -> Option<(Fd, Fd)> {
        if self.ends.is_none() {
            let (from, to) = ponsh_sys::pipe().ok()?;
            self.nameless = ponsh_sys::identity(from).ok().map(|(device, _)| device);
            let kept_from = own_fds.copy(from, PEEK_FDS_FROM);
            let kept_to = own_fds.copy(to, PEEK_FDS_FROM);
            ponsh_sys::close(from);
            ponsh_sys::close(to);
            match (kept_from, kept_to) {
                (Ok(from), Ok(to)) => self.ends = Some((from, to)),
                (kept_from, kept_to) => {
                    let kept = [kept_from, kept_to].into_iter().flatten();
                    kept.for_each(|end| own_fds.close(end));
                }
            }
        }
        let (from, to) = self.ends?;
        Some((own_fds.now(from), own_fds.now(to)))
    }

    /// Closes the pipe, if there is one, and starts to count anew.
    pub(crate) fn end(&mut self, own_fds: &mut OwnFds) {
        self.singly.clear();
        if let Some((from, to)) = self.ends.take() {
            own_fds.close(from);
            own_fds.close(to);
        }
    }
}

/// The input of `read`, which takes no more of it than its line: what follows belongs to
/// the next reader, which may be another program.
///
/// A file is read ahead, and its position moved back to where the line ended. The shell looks
/// into a pipe to see how long the line is, and then takes just that. If another process was
/// faster it gets something else, maybe more than a line, and keeps what is too much for the
/// next that it reads there. From a terminal or a device it reads a byte at a time, and also
/// from a pipe that has a name, which is there for processes to share, or that it can write to
/// as well: such a pipe hands tokens around, and one that the shell keeps would be missed.
struct Input {
    fd: Fd,
    kind: InputKind,
    chunk: [u8; AHEAD],
    /// The bytes of the chunk that were read and not taken.
    ahead: std::ops::Range<usize>,
    /// The byte that ends a line: none after it is taken from a pipe.
    delimiter: u8,
    /// The most bytes that may be taken of anything but a file.
    wanted: usize,
    /// Whether that many are taken whatever they are.
    exact: bool,
    /// Whether a pipe is not to be looked into.
    blind: bool,
    /// Whether it is known if the pipe is shared, and nothing of it is left with the shell.
    settled: bool,
    /// How many bytes the line took from a pipe so far.
    taken: usize,
    /// How many bytes of the pipe were read one at a time.
    singly: usize,
    /// When to stop waiting for more.
    deadline: Option<Instant>,
}

impl Input {
    fn of(fd: Fd, delimiter: u8, deadline: Option<Instant>) -> Self {
        Input {
            fd,
            kind: ponsh_sys::input_kind(fd),
            chunk: [0; AHEAD],
            ahead: 0..0,
            delimiter,
            wanted: AHEAD,
            exact: false,
            blind: false,
            settled: false,
            taken: 0,
            singly: 0,
            deadline,
        }
    }

    /// The next byte, or `None` at the end of the input. An error of the kind `TimedOut`
    /// means that the deadline came first.
    #[inline]
    fn next(&mut self, shell: &mut Shell) -> io::Result<Option<u8>> {
        if self.ahead.is_empty() {
            self.fill(shell)?;
        }
        Ok(self.ahead.next().map(|index| self.chunk[index]))
    }

    /// Waits for more input and reads it. Kept apart from [`Input::next`], which runs for
    /// every byte and is to stay small.
    #[inline(never)]
    fn fill(&mut self, shell: &mut Shell) -> io::Result<()> {
        if !self.settled {
            shell.peeking.settle_script();
            if self.take_rest(shell) {
                return Ok(());
            }
        }
        let result = self.read_more(shell);
        if let Err(error) = &result
            && error.kind() == ErrorKind::Interrupted
        {
            // A trap that runs now may read from the same pipe, or share it.
            self.settled = false;
        }
        result
    }

    /// Finds out whether the pipe is shared, and whether the shell has something left of it,
    /// which is what comes next then.
    fn take_rest(&mut self, shell: &mut Shell) -> bool {
        self.settled = true;
        let InputKind::Pipe(identity) = self.kind else {
            return false;
        };
        self.singly = self.singly.max(shell.peeking.singly(identity));
        let Some(pipe) = shell.peeking.shared(identity) else {
            return false;
        };
        self.blind = true;
        // It came with one read, and so fits.
        let rest = std::mem::take(&mut pipe.rest);
        self.chunk[..rest.len()].copy_from_slice(&rest);
        self.ahead = 0..rest.len();
        !rest.is_empty()
    }

    /// Reads what comes next, once there is something.
    fn read_more(&mut self, shell: &mut Shell) -> io::Result<()> {
        if let Some(deadline) = self.deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !has_input(self.fd, left)? {
                return Err(ErrorKind::TimedOut.into());
            }
        }
        let count = match self.kind {
            InputKind::Stored => ponsh_sys::read_stored(self.fd, &mut self.chunk)?,
            _ if self.exact => {
                let length = self.wanted.min(AHEAD);
                ponsh_sys::read_once(self.fd, &mut self.chunk[..length])?
            }
            InputKind::Pipe(_) => {
                let length = self.look_ahead(shell);
                // Another process may have taken what was seen there: what counts is what
                // this gets.
                ponsh_sys::read_once(self.fd, &mut self.chunk[..length])?
            }
            InputKind::Other => ponsh_sys::read_once(self.fd, &mut self.chunk[..1])?,
        };
        self.ahead = 0..count;
        self.taken += count;
        Ok(())
    }

    /// How many bytes to read from the pipe: as many as are in it up to the end of the line,
    /// and one if that is not known. Waiting for the first is left to reading it.
    fn look_ahead(&mut self, shell: &mut Shell) -> usize {
        let wanted = self.wanted.min(AHEAD);
        let is_short = shell.peeking.last <= LOOK_CALLS && self.taken < LOOK_CALLS;
        let looks = self.singly >= SINGLY && !self.blind && !shell.peeking.refused;
        if looks && wanted > 1 && !is_short {
            if self.has_name(shell) || ponsh_sys::is_writable(self.fd) {
                self.blind = true;
                return 1;
            }
            let Some(through) = shell.peeking.ends(&mut shell.own_fds) else {
                // It is tried again after as many bytes.
                self.singly = 1;
                return 1;
            };
            // Whether it has a name is only known now, if this is the first.
            if self.has_name(shell) {
                self.blind = true;
                return 1;
            }
            match ponsh_sys::peek(self.fd, through, &mut self.chunk[..wanted]) {
                Ok(0) => {}
                Ok(count) => {
                    let mut seen = self.chunk[..count].iter();
                    let end = seen.position(|&byte| byte == self.delimiter);
                    return end.map_or(count, |end| end + 1);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if is_refusal(&error) => {
                    shell.peeking.end(&mut shell.own_fds);
                    shell.peeking.refused = true;
                }
                // Something may be left in the pipe of the shell's own.
                Err(_) => {
                    shell.peeking.end(&mut shell.own_fds);
                    self.singly = 0;
                }
            }
        }
        self.singly += 1;
        1
    }

    /// Whether the pipe is known to have a name. It takes no call to find out: such a pipe is on
    /// the device of its file, and the others are all on one of their own.
    fn has_name(&self, shell: &Shell) -> bool {
        let InputKind::Pipe((device, _)) = self.kind else {
            return false;
        };
        let nameless = shell.peeking.nameless;
        nameless.is_some_and(|known| known != device)
    }

    /// Takes note that a line has ended.
    fn end_line(&mut self, shell: &mut Shell) {
        if let InputKind::Pipe(identity) = self.kind {
            shell.peeking.count_singly(identity, self.singly);
            shell.peeking.last = std::mem::take(&mut self.taken);
        }
    }

    /// Returns what was read and not taken to the file, or keeps it for the next that reads
    /// from the pipe.
    fn give_back(&mut self, shell: &mut Shell) {
        // What runs before the next line may read there as well.
        self.settled = false;
        let rest = std::mem::take(&mut self.ahead);
        if rest.is_empty() {
            return;
        }
        if let InputKind::Pipe(identity) = self.kind {
            shell.peeking.share(identity).rest = self.chunk[rest].to_vec();
        } else {
            // Of anything else but a file no more is read than is taken, and the position of
            // a file can be moved.
            let _ = ponsh_sys::unread(self.fd, rest.len());
        }
    }
}

/// Whether `error` says that the system does not let the shell look into any pipe.
fn is_refusal(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::InvalidInput | ErrorKind::Unsupported | ErrorKind::PermissionDenied
    )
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
    /// The signals that are held off meanwhile, and what they did before.
    held: Vec<(i32, Disposition)>,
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
            .filter_map(|signal| {
                let before = ponsh_sys::disposition(signal)?;
                let deadly = matches!(before, Disposition::Default | Disposition::Held);
                // This way they end a wait also if they come just before it. QUIT does not, which
                // is held only in a subshell of a shell with a trap for it.
                (deadly && ponsh_sys::catch_ending(signal).is_ok()).then_some((signal, before))
            })
            .collect();
    }

    /// Lets the signals act again. One that has come meanwhile ends the shell now.
    fn release(&mut self) {
        for (signal, before) in std::mem::take(&mut self.held) {
            let _ = ponsh_sys::set_disposition(signal, before);
            if ponsh_sys::release_ending(signal) {
                let _ = ponsh_sys::set_terminal_modes(self.fd, &self.modes);
                let _ = ponsh_sys::kill(ponsh_sys::pid(), signal);
            }
        }
    }

    /// Whether a signal has come that ends the shell.
    fn is_over(&self) -> bool {
        self.held
            .iter()
            .any(|&(signal, _)| ponsh_sys::is_pending(signal))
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
    charset: Charset,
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
            self.owed = char_width(byte, self.charset) - 1;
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

pub(crate) fn read(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let result = read_line(shell, args);
    shell.end_peeking();
    result
}

#[expect(
    clippy::too_many_lines,
    reason = "the options, the input loop and the assignment share their state"
)]
fn read_line(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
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
    let names = &args[index..];
    // As in bash, only the first name is looked at before anything is read.
    if let Some(name) = names.first().filter(|_| options.array.is_none())
        && Target::parse(name).is_none()
    {
        return Ok(refuse_name(shell, "read", name));
    }
    // What the shell keeps for itself is not open, as a script sees it.
    if shell.is_own_fd(options.fd) {
        if !options.timeout.is_some_and(|timeout| timeout.is_zero()) {
            shell.report(format_args!("read: {}: Bad file descriptor", options.fd));
        }
        return Ok(1);
    }
    // Without any time to wait, the question is only whether there is something to read.
    if options.timeout.is_some_and(|timeout| timeout.is_zero()) {
        let ready = ponsh_sys::is_open(options.fd)
            && (shell.peeking.has_rest(options.fd)
                || has_input(options.fd, Duration::ZERO).unwrap_or(false));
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
    let mut input = Input::of(options.fd, options.delimiter, deadline);
    let mut line = Line {
        charset: shell.vars.charset(),
        ..Line::default()
    };
    let mut status = 1;
    let exact = options.limit.is_some_and(|(_, exact)| exact);
    input.exact = exact;
    let mut backslash = false;
    loop {
        if let Some((limit, _)) = options.limit {
            if line.is_full(limit) {
                status = 0;
                break;
            }
            // A character has at least one byte, so none of these is too much.
            input.wanted = limit.saturating_sub(line.chars).max(1);
        }
        if typing.as_ref().is_some_and(Typing::is_over) {
            break;
        }
        let byte = match input.next(shell) {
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

    input.end_line(shell);
    input.give_back(shell);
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
        let array = match shell.indexed_target(array.as_bytes()) {
            Ok(array) => array,
            Err(error) => {
                shell.report(format_args!("read: {error}"));
                return Ok(1);
            }
        };
        if !shell.fill_array(&array, split(line, usize::MAX))? {
            return Ok(1);
        }
    } else if names.is_empty() {
        if !shell.assign_or_report("REPLY", None, line)?.is_done() {
            return Ok(2);
        }
    } else {
        let mut fields = split(line, names.len());
        fields.resize(names.len(), Bytes::new());
        for (at, (name, field)) in names.iter().zip(fields).enumerate() {
            let Some(target) = Target::parse(name) else {
                return Ok(refuse_name(shell, "read", name));
            };
            match shell.assign_target(target, field)? {
                Assigned::Done => {}
                // Bash tells the last variable from those before it.
                Assigned::Refused if at + 1 < names.len() => return Ok(2),
                Assigned::Refused | Assigned::Nowhere => return Ok(1),
            }
        }
    }
    Ok(status)
}

/// Says that `name`, an argument of `builtin`, names no variable. Returns the status of most
/// builtins then.
pub(super) fn refuse_name(shell: &Shell, builtin: &str, name: &[u8]) -> i32 {
    shell.report(format_args!("{builtin}: {}", invalid_name(name)));
    1
}

/// The next line of a script that comes from the standard input, and nothing at the end of it.
/// What follows is for whoever reads there next. Calls `interrupted` when a signal comes before
/// the line does. The inner error is that of reading.
pub(crate) fn read_script_line(
    shell: &mut Shell,
    interrupted: impl Fn(&mut Shell) -> Exec,
) -> Exec<io::Result<Bytes>> {
    let mut line = Bytes::new();
    while !shell.peeking.script.take_line(&mut line) {
        let mut input = Input::of(ponsh_sys::STDIN, b'\n', None);
        if !matches!(input.kind, InputKind::Stored) {
            let more = next_line_or(shell, &mut input, b'\n', interrupted);
            input.give_back(shell);
            return Ok(more?.map(|more| {
                line.extend(more.unwrap_or_default());
                line
            }));
        }
        match shell.peeking.script.fill() {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) if error.kind() == ErrorKind::Interrupted => interrupted(shell)?,
            Err(error) => return Ok(Err(error)),
        }
    }
    Ok(Ok(line))
}

/// The next line of `input` with the delimiter that ends it, or `None` at the end. The
/// inner error is that of reading.
fn next_line(
    shell: &mut Shell,
    input: &mut Input,
    delimiter: u8,
) -> Exec<io::Result<Option<Bytes>>> {
    next_line_or(shell, input, delimiter, Shell::run_pending_traps)
}

/// Does what [`next_line`] does, and calls `interrupted` when a signal comes.
fn next_line_or(
    shell: &mut Shell,
    input: &mut Input,
    delimiter: u8,
    interrupted: impl Fn(&mut Shell) -> Exec,
) -> Exec<io::Result<Option<Bytes>>> {
    let mut line = Bytes::new();
    loop {
        match input.next(shell) {
            Ok(Some(byte)) => {
                line.push(byte);
                if byte == delimiter {
                    break;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => interrupted(shell)?,
            Ok(None) => break,
            Err(error) => return Ok(Err(error)),
        }
    }
    input.end_line(shell);
    Ok(Ok((!line.is_empty()).then_some(line)))
}

/// Says that `mapfile` could not read `fd` to its end, and returns its status then.
fn unreadable(shell: &mut Shell, fd: Fd, error: &io::Error) -> i32 {
    shell.report(format_args!("mapfile: {fd}: {}", describe(error)));
    1
}

pub(super) fn mapfile(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let result = read_lines(shell, args);
    shell.end_peeking();
    result
}

#[expect(
    clippy::too_many_lines,
    reason = "the options and the two ways to take the lines share their state"
)]
fn read_lines(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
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
                    Some(number) if ponsh_sys::is_open(number) && !shell.is_own_fd(number) => {
                        fd = number;
                    }
                    _ => return Ok(refuse_descriptor(shell, args, &value)),
                },
                _ => return usage(shell, args, "invalid option"),
            }
            break;
        }
    }
    let name = args.get(index).map_or(b"MAPFILE".as_slice(), Vec::as_slice);
    if name.is_empty() {
        return usage(shell, args, "empty array variable name");
    }
    let name = match shell.indexed_target(name) {
        Ok(name) => name,
        Err(error) => {
            shell.report(format_args!("{}: {error}", lossy(&args[0])));
            return Ok(1);
        }
    };
    if shell.vars.is_readonly(&name) {
        shell.report(format_args!("{name}: readonly variable"));
        shell.refuse()?;
        return Ok(1);
    }
    let trimmed = |line: &[u8]| match line.strip_suffix(&[delimiter]) {
        Some(stripped) if trim => stripped.to_vec(),
        _ => line.to_vec(),
    };
    // As in bash, a line ends where it has a NUL, which may be its delimiter.
    let cut = |mut line: Bytes| {
        let end = line.iter().position(|&byte| byte == 0);
        line.truncate(end.unwrap_or(line.len()));
        line
    };
    if origin.is_none() || shell.vars.get(&name).is_none() {
        shell.replace_array(&name, [])?;
    } else {
        // It has a value from now on, also if there is no line to read.
        shell.vars.entry(&name).bare = false;
    }
    let first = origin.unwrap_or(0);

    if limit == usize::MAX && callback.is_none() {
        shell.peeking.settle_script();
        let mut input = shell.peeking.take_rest(fd);
        let status = match read_into(fd, &mut input, ponsh_sys::read_or_give_up) {
            Ok(()) => 0,
            Err(error) => {
                shell.end_if_given_up(&error)?;
                unreadable(shell, fd, &error)
            }
        };
        // Most inputs have no NUL, and then the lines need not be looked through.
        let has_nul = input.contains(&0);
        let trimmed = |line: &[u8]| {
            let line = trimmed(line);
            if has_nul { cut(line) } else { line }
        };
        let lines = input.split_inclusive(|&byte| byte == delimiter).skip(skip);
        if origin.is_none() {
            shell.fill_array(&name, lines.map(trimmed))?;
            return Ok(status);
        }
        for (read, line) in lines.enumerate() {
            let subscript = (first + read).to_string();
            shell.assign(&name, Some(subscript.as_bytes()), trimmed(line), false)?;
        }
        return Ok(status);
    }

    // The lines after the last one are for others, and a callback sees each as it comes.
    let mut input = Input::of(fd, delimiter, None);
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
        let line = cut(trimmed(&line));
        let subscript = (first + read).to_string();
        // The callback comes before the assignment, so it sees the array without the line.
        if let Some(callback) = &callback
            && (read + 1).is_multiple_of(quantum)
        {
            // It may read from the same input.
            input.give_back(shell);
            let quoted = escape::quote_single(&line);
            let command = [
                callback.as_slice(),
                b" ",
                subscript.as_bytes(),
                b" ",
                &quoted,
            ];
            let outer = std::mem::replace(&mut shell.calls_back, true);
            let ran = shell.run_text(&command.concat());
            shell.calls_back = outer;
            ran?;
        }
        if let Err(end) = shell.assign(&name, Some(subscript.as_bytes()), line, false) {
            input.give_back(shell);
            return Err(end);
        }
    }
    input.give_back(shell);
    Ok(0)
}
