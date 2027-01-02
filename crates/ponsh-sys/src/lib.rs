//! The system calls ponsh needs, as safe functions.
//!
//! This is the only crate of the shell that contains `unsafe` code. Each function is a thin
//! wrapper: it checks what the call needs to be sound and turns the C error convention into
//! [`io::Result`].
//!
//! File descriptors are plain integers here, not owned handles. A shell moves descriptors
//! between numbers the user chose (`3>&1`, `exec 5<file`), which an owning type cannot express.

#![allow(
    unsafe_code,
    reason = "this crate is where the shell's system calls live"
)]

#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    path = "start_portable.rs"
)]
mod start;

mod locale;

use std::ffi::{CStr, c_int};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering, compiler_fence};
use std::time::Duration;
use std::time::Instant;

/// A file descriptor number.
pub type Fd = c_int;

/// A process ID.
pub type Pid = libc::pid_t;

/// The descriptors every process starts with.
pub const STDIN: Fd = 0;
/// Standard output.
pub const STDOUT: Fd = 1;
/// Standard error.
pub const STDERR: Fd = 2;

/// Which side of a [`fork`] the caller is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fork {
    /// The original process, with the ID of the new one.
    Parent(Pid),
    /// The new process.
    Child,
}

/// How a child process changed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitStatus {
    /// The process exited with this status.
    Exited(i32),
    /// The process was killed by this signal.
    Signaled(i32),
    /// The process was stopped by this signal.
    Stopped(i32),
    /// The process, which was stopped, goes on. Only [`wait_change`] reports this.
    Continued,
}

impl WaitStatus {
    /// The exit status a shell reports for this change: `128 + signal` for a signal.
    #[must_use]
    pub fn code(self) -> i32 {
        match self {
            WaitStatus::Exited(status) => status,
            WaitStatus::Signaled(signal) | WaitStatus::Stopped(signal) => 128 + signal,
            WaitStatus::Continued => 0,
        }
    }
}

/// How to open a file for a redirection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// For reading.
    Read,
    /// For writing, created if missing and emptied if not.
    Truncate,
    /// For writing, created if missing; fails if it exists.
    CreateNew,
    /// For writing at the end, created if missing.
    Append,
    /// For reading and writing, created if missing.
    ReadWrite,
}

fn check(result: c_int) -> io::Result<c_int> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Calls `call` again for as long as a signal interrupts it, unless the signal is one that
/// is to end the process.
fn retry(mut call: impl FnMut() -> io::Result<c_int>) -> io::Result<c_int> {
    loop {
        match call() {
            Err(error) if is_idly_interrupted(&error) => {}
            result => return result,
        }
    }
}

/// Whether `error` only says that a signal came for which nothing has to be given up.
fn is_idly_interrupted(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Interrupted && ending_signal().is_none()
}

/// Creates a copy of the calling process.
///
/// The shell does all its work on one thread, so the child can go on running any code.
/// Other threads must hold no lock that the child could need, but for the allocator's,
/// which the C library sets right in the child.
///
/// # Errors
///
/// Returns the system's error when no process can be created.
pub fn fork() -> io::Result<Fork> {
    // SAFETY: fork has no preconditions. The child of a multi-threaded process may only call
    // async-signal-safe functions. The shell has one thread that does all its work. The main
    // thread waits for it and holds no lock that the child could need. The thread that looks
    // files up for the editor allocates, which the C library makes safe across fork, and
    // uses channels that the child never touches.
    let pid = unsafe { libc::fork() };
    match check(pid)? {
        0 => {
            UNHEEDED.store(false, Ordering::Relaxed);
            Ok(Fork::Child)
        }
        pid => Ok(Fork::Parent(pid)),
    }
}

/// The strings a program is started with: its arguments, or its environment.
///
/// They lie end to end in one allocation, each with the NUL that ends it, so that building
/// the environment of a program costs two allocations and not one for each variable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strings {
    bytes: Vec<u8>,
    /// Where each string starts in `bytes`.
    starts: Vec<usize>,
}

impl Strings {
    /// No strings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the string that `parts` make when joined. It is cut at its first NUL, which a C
    /// string cannot hold.
    pub fn push(&mut self, parts: &[&[u8]]) {
        self.starts.push(self.bytes.len());
        for part in parts {
            // The search for a single byte is the fast one; hardly any string has a NUL.
            if part.contains(&0) {
                let end = part.iter().position(|&byte| byte == 0);
                self.bytes
                    .extend_from_slice(&part[..end.unwrap_or(part.len())]);
                break;
            }
            self.bytes.extend_from_slice(part);
        }
        self.bytes.push(0);
    }

    /// How many strings there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// Whether there is no string.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The strings in order, without the NUL that ends each. One that was cut at a NUL
    /// when it was added comes back as it was cut.
    pub fn slices(&self) -> impl Iterator<Item = &[u8]> {
        let ends = self.starts.iter().skip(1).copied();
        let ends = ends.chain([self.bytes.len()]);
        let ranges = self.starts.iter().zip(ends);
        ranges.map(|(&start, end)| &self.bytes[start..end - 1])
    }

    /// A pointer to each string and a null pointer after the last, as `execve` takes them.
    /// The pointers are good for as long as `self` is neither changed nor dropped.
    fn pointers(&self) -> Vec<*const libc::c_char> {
        let pointers = self.starts.iter().map(|&start| {
            // SAFETY: `start` is an offset into `bytes`, where `push` put a string.
            unsafe { self.bytes.as_ptr().add(start) }.cast::<libc::c_char>()
        });
        pointers.chain([std::ptr::null()]).collect()
    }
}

/// Replaces the process with the program at `path`. Returns only on failure.
///
/// `args` and `env` are the argument and environment strings.
#[must_use]
pub fn exec(path: &CStr, args: &Strings, env: &Strings) -> io::Error {
    let (arguments, environment) = (args.pointers(), env.pointers());
    // SAFETY: `path` and every element of both arrays are NUL-terminated strings that
    // outlive the call, and both arrays end in a null pointer.
    unsafe { libc::execve(path.as_ptr(), arguments.as_ptr(), environment.as_ptr()) };
    io::Error::last_os_error()
}

/// What a program started with [`spawn`] gets that its caller does not have.
#[derive(Debug, Clone, Copy, Default)]
pub struct Setup<'a> {
    /// The signals that get their usual meaning, where the caller ignores them.
    pub defaults: &'a [i32],
    /// The signals that are ignored, where the caller does not ignore them.
    pub ignored: &'a [i32],
    /// The process group to put the program in: zero for a new one of its own.
    pub group: Option<Pid>,
    /// The terminal that the group of the program becomes the foreground group of, and when.
    pub terminal: Option<(Fd, Handover)>,
}

/// When a program that is started gets the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handover {
    /// Whoever has it.
    Always,
    /// If the group of the caller has it, or one that is gone.
    FromCaller,
}

/// Why [`spawn`] could not start a program.
#[derive(Debug)]
pub struct NotStarted {
    /// The system's error.
    pub error: io::Error,
    /// The signal that stopped the new process before it failed, if one did. It was meant for
    /// whatever takes the place of the program.
    pub stopped: Option<i32>,
}

impl From<io::Error> for NotStarted {
    fn from(error: io::Error) -> Self {
        NotStarted {
            error,
            stopped: None,
        }
    }
}

/// Starts the program at `path` as a child process, without first copying this one.
///
/// The child gets the descriptors, the signal mask, the ignored signals, the working
/// directory and the process group of the caller, as after [`fork`] and [`exec`], but for
/// what `setup` changes: the group and the terminal are set before the program starts, so
/// that it never runs without them. The caller waits until the program has started, which
/// takes far less than copying the process does.
///
/// # Errors
///
/// Fails when no process can be created or the program cannot be started, such as one that is
/// not there. The error says why, but is not to be relied on: a call that the caller makes at
/// the same moment can put its own in the place of it.
pub fn spawn(path: &CStr, args: &Strings, env: &Strings, setup: &Setup) -> Result<Pid, NotStarted> {
    start::spawn(path, args, env, setup)
}

/// Ends the process at once, without running destructors or flushing Rust's buffers.
///
/// A forked child must leave this way, so that it does not flush what the parent buffered.
pub fn exit(status: i32) -> ! {
    // SAFETY: _exit has no preconditions.
    unsafe { libc::_exit(status) }
}

/// Waits for the child `pid` to exit or be killed.
///
/// # Errors
///
/// Returns the system's error, such as `ECHILD` when `pid` is not a child of this process.
pub fn wait(pid: Pid) -> io::Result<WaitStatus> {
    wait_with(pid, 0).map(|change| change.map_or(WaitStatus::Exited(0), |(_, status)| status))
}

/// Waits for any child to exit or be killed, and returns its ID and status.
///
/// # Errors
///
/// Returns the system's error, such as `ECHILD` when there is no child.
pub fn wait_any() -> io::Result<(Pid, WaitStatus)> {
    match wait_with(-1, 0)? {
        Some(change) => Ok(change),
        None => Err(io::Error::from_raw_os_error(libc::ECHILD)),
    }
}

/// Collects a child that has already exited or been killed, without waiting for one.
///
/// # Errors
///
/// Returns the system's error, such as `ECHILD` when there is no child.
pub fn poll_any() -> io::Result<Option<(Pid, WaitStatus)>> {
    wait_with(-1, libc::WNOHANG)
}

/// Collects the child `pid` if it has already exited or been killed, without waiting for it.
///
/// # Errors
///
/// Returns the system's error, such as `ECHILD` when `pid` is not a child of this process.
pub fn poll(pid: Pid) -> io::Result<Option<WaitStatus>> {
    wait_with(pid, libc::WNOHANG).map(|change| change.map(|(_, status)| status))
}

fn wait_with(pid: Pid, options: c_int) -> io::Result<Option<(Pid, WaitStatus)>> {
    let mut status: c_int = 0;
    // SAFETY: `status` is a valid place for waitpid to write to.
    let found = retry(|| check(unsafe { libc::waitpid(pid, &raw mut status, options) }))?;
    if found == 0 {
        return Ok(None);
    }
    Ok(Some((found, wait_status(status))))
}

fn wait_status(status: c_int) -> WaitStatus {
    if libc::WIFCONTINUED(status) {
        WaitStatus::Continued
    } else if libc::WIFEXITED(status) {
        WaitStatus::Exited(libc::WEXITSTATUS(status))
    } else if libc::WIFSIGNALED(status) {
        WaitStatus::Signaled(libc::WTERMSIG(status))
    } else {
        WaitStatus::Stopped(libc::WSTOPSIG(status))
    }
}

/// Creates a pipe and returns its read end and its write end.
///
/// Both ends are closed when the process executes another program; [`dup2`] onto the
/// descriptor a child should inherit clears that. Neither end gets the number of a standard
/// stream, also when one of those is closed: whoever puts an end in the place of a stream
/// can close the end itself afterwards.
///
/// # Errors
///
/// Returns the system's error when no descriptors are left.
pub fn pipe() -> io::Result<(Fd, Fd)> {
    let mut ends: [c_int; 2] = [0; 2];
    // SAFETY: `ends` is a valid array of two integers for pipe2 to fill.
    check(unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) })?;
    for at in 0..ends.len() {
        if ends[at] <= STDERR {
            match dup_above(ends[at], STDERR + 1) {
                Ok(moved) => close(std::mem::replace(&mut ends[at], moved)),
                Err(error) => {
                    ends.into_iter().for_each(close);
                    return Err(error);
                }
            }
        }
    }
    Ok((ends[0], ends[1]))
}

/// Makes `to` refer to what `from` refers to, closing what `to` referred to before.
///
/// The new descriptor stays open across the execution of another program.
///
/// # Errors
///
/// Returns the system's error, such as `EBADF` when `from` is not open.
pub fn dup2(from: Fd, to: Fd) -> io::Result<()> {
    if from == to {
        // dup2 leaves the close-on-exec flag alone in this case; clear it by hand.
        // SAFETY: fcntl with F_SETFD takes an integer argument and no pointers.
        check(unsafe { libc::fcntl(from, libc::F_SETFD, 0) })?;
        return Ok(());
    }
    // SAFETY: dup2 takes two integers and no pointers.
    retry(|| check(unsafe { libc::dup2(from, to) })).map(drop)
}

/// Makes `to` a copy of `from` that is closed when the process executes another program.
///
/// # Errors
///
/// Returns the system's error, such as `EBADF` when `from` is not open, and `EINVAL` when
/// both are the same.
pub fn dup2_private(from: Fd, to: Fd) -> io::Result<()> {
    // SAFETY: dup3 takes three integers and no pointers.
    retry(|| check(unsafe { libc::dup3(from, to, libc::O_CLOEXEC) })).map(drop)
}

/// Copies `fd` to the lowest free descriptor that is at least `min`.
///
/// The copy is closed when the process executes another program. The shell keeps the
/// descriptors it saves around a redirection this way, out of the range scripts use.
///
/// # Errors
///
/// Returns the system's error, such as `EBADF` when `fd` is not open.
pub fn dup_above(fd: Fd, min: Fd) -> io::Result<Fd> {
    // SAFETY: fcntl with F_DUPFD_CLOEXEC takes an integer argument and no pointers.
    check(unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, min) })
}

/// A file that is kept in memory and has no name, open for reading and writing. It is
/// closed when the process executes another program.
///
/// # Errors
///
/// Returns the system's error, such as `EMFILE`.
pub fn memory_file() -> io::Result<Fd> {
    // SAFETY: the name is a NUL-terminated string that outlives the call.
    check(unsafe { libc::memfd_create(c"ponsh".as_ptr(), libc::MFD_CLOEXEC) })
}

/// The device and the number that tell the file of `fd` from every other file.
///
/// # Errors
///
/// Returns the system's error, such as `EBADF`.
pub fn identity(fd: Fd) -> io::Result<(u64, u64)> {
    let mut status = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fstat writes a stat to the pointer, which is to room for one.
    check(unsafe { libc::fstat(fd, status.as_mut_ptr()) })?;
    // SAFETY: fstat succeeded, so it has filled the stat in.
    let status = unsafe { status.assume_init() };
    Ok((status.st_dev, status.st_ino))
}

/// Sets the position that `fd` is read from and written at back to the start of its file.
///
/// # Errors
///
/// Returns the system's error, such as `ESPIPE` for a pipe.
pub fn rewind(fd: Fd) -> io::Result<()> {
    // SAFETY: lseek takes integers and no pointers.
    if unsafe { libc::lseek(fd, 0, libc::SEEK_SET) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Closes `fd`. An error is ignored: the descriptor is gone either way.
pub fn close(fd: Fd) {
    // SAFETY: close takes an integer. Closing a descriptor that is not open is an error the
    // call reports, not undefined behavior.
    unsafe { libc::close(fd) };
}

/// Returns whether `fd` is open.
#[must_use]
pub fn is_open(fd: Fd) -> bool {
    // SAFETY: fcntl with F_GETFD takes no further argument.
    unsafe { libc::fcntl(fd, libc::F_GETFD) != -1 }
}

/// Whether a program that the process executes gets a descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    /// It stays open.
    Inherited,
    /// It is closed.
    Private,
}

/// Whether a program gets `fd`, or `None` if it is not open.
#[must_use]
pub fn sharing(fd: Fd) -> Option<Sharing> {
    // SAFETY: fcntl with F_GETFD takes no further argument.
    match unsafe { libc::fcntl(fd, libc::F_GETFD) } {
        -1 => None,
        flags if flags & libc::FD_CLOEXEC == 0 => Some(Sharing::Inherited),
        _ => Some(Sharing::Private),
    }
}

/// Opens the file at `path`.
///
/// # Errors
///
/// Returns the system's error, such as `ENOENT`, or one of the kind
/// [`io::ErrorKind::Interrupted`] for a signal that waits are given up for. A pipe with a name
/// is waited for until somebody opens its other end.
pub fn open(path: &CStr, mode: OpenMode) -> io::Result<Fd> {
    let flags = match mode {
        OpenMode::Read => libc::O_RDONLY,
        OpenMode::Truncate => libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
        OpenMode::CreateNew => libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        OpenMode::Append => libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
        OpenMode::ReadWrite => libc::O_RDWR | libc::O_CREAT,
    };
    let permissions: libc::c_uint = 0o666;
    // SAFETY: `path` is a NUL-terminated string that outlives the call, and the mode is
    // passed as the unsigned int the variadic call expects.
    let open = || check(unsafe { libc::open(path.as_ptr(), flags, permissions) });
    // The system has no way to look for signals and wait in one step here, as ppoll has.
    let _repeating = SignalRepeat::start();
    loop {
        // One that came before has to be seen as well, as nothing interrupts the wait then.
        if gives_up() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        #[cfg(test)]
        tests::between_look_and_wait();
        match open() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

/// Reads from `fd` into `buffer` and returns how many bytes arrived; zero at the end.
///
/// # Errors
///
/// Returns the system's error, of the kind [`io::ErrorKind::Interrupted`] only for a signal
/// that is caught by [`catch_ending`].
pub fn read(fd: Fd, buffer: &mut [u8]) -> io::Result<usize> {
    read_until(fd, buffer, || ending_signal().is_some(), catches_ending())
}

/// Reads like [`read`], but gives up for the interrupt key as well while
/// [`Interrupts::EndWaits`] holds: for what no program writes that the key reaches too.
///
/// # Errors
///
/// Returns the system's error, of the kind [`io::ErrorKind::Interrupted`] only for a signal
/// that waits are given up for.
pub fn read_or_give_up(fd: Fd, buffer: &mut [u8]) -> io::Result<usize> {
    read_until(fd, buffer, gives_up, may_give_up())
}

/// Reads until something comes or `stops` holds, which it may only do if `watched` is set.
fn read_until(fd: Fd, buffer: &mut [u8], stops: fn() -> bool, watched: bool) -> io::Result<usize> {
    loop {
        let result = if watched {
            read_unless(fd, buffer, stops)
        } else {
            read_now(fd, buffer)
        };
        match result {
            Err(error) if error.kind() == io::ErrorKind::Interrupted && !stops() => {}
            result => return result,
        }
    }
}

/// Writes all of `bytes` to `fd`.
///
/// # Errors
///
/// Returns the system's error, such as `EPIPE`; one of the kind
/// [`io::ErrorKind::Interrupted`] only for a signal that is caught by [`catch_ending`].
pub fn write_all(fd: Fd, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        // SAFETY: `bytes` is valid for reads of its whole length.
        let count = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if let Ok(count) = usize::try_from(count) {
            bytes = &bytes[count..];
            continue;
        }
        let error = io::Error::last_os_error();
        if !is_idly_interrupted(&error) {
            return Err(error);
        }
    }
    Ok(())
}

/// The local time `seconds` after the epoch, written the way `format` says in the
/// notation of `strftime`; `None` if the system cannot tell the time or the result is
/// longer than a few thousand bytes.
#[must_use]
pub fn format_time(format: &CStr, seconds: i64) -> Option<Vec<u8>> {
    /// More than any sensible format makes.
    const LONGEST: usize = 4096;
    let seconds: libc::time_t = seconds;
    // SAFETY: an all-zero tm is a valid place for localtime_r to write to, and both
    // pointers are valid for the call.
    let time = unsafe {
        let mut time: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw const seconds, &raw mut time).is_null() {
            return None;
        }
        time
    };
    if format.is_empty() {
        return Some(Vec::new());
    }
    let mut text = vec![0_u8; LONGEST];
    // SAFETY: the buffer is as long as said, the format is NUL-terminated, and `time` was
    // filled in by localtime_r.
    let written = unsafe {
        libc::strftime(
            text.as_mut_ptr().cast(),
            text.len(),
            format.as_ptr(),
            &raw const time,
        )
    };
    // Nothing written means that it did not fit, as the format is not empty.
    (written > 0).then(|| {
        text.truncate(written);
        text
    })
}

/// The ID of this process.
#[must_use]
pub fn pid() -> Pid {
    // SAFETY: getpid has no preconditions and cannot fail.
    unsafe { libc::getpid() }
}

/// The ID of the process that started this one.
#[must_use]
pub fn parent_pid() -> Pid {
    // SAFETY: getppid has no preconditions and cannot fail.
    unsafe { libc::getppid() }
}

/// What can be done with input that is read, besides reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// A file with contents on a disk: its read position can be moved back to return what was
    /// read. A device may accept that and not do it, and a file that the kernel makes up when
    /// it is read (in `/proc`, where the size is zero) is made again from its start.
    Stored,
    /// A pipe, with a name or without, which can be looked into with [`peek`]. Its device and
    /// its inode are what [`identity`] returns.
    Pipe((u64, u64)),
    /// Anything else, or nothing that is open: what is read is gone.
    Other,
}

/// What kind of input `fd` is.
#[must_use]
pub fn input_kind(fd: Fd) -> InputKind {
    // SAFETY: `stat` is integers, for which all zeros is a value, and fstat is given a
    // pointer to a whole one.
    let status = unsafe {
        let mut status: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &raw mut status) != 0 {
            return InputKind::Other;
        }
        status
    };
    match status.st_mode & libc::S_IFMT {
        libc::S_IFREG if status.st_size > 0 => InputKind::Stored,
        libc::S_IFIFO => InputKind::Pipe((status.st_dev, status.st_ino)),
        _ => InputKind::Other,
    }
}

/// Those of `fds`, of which there are at most `N`, that are open. It takes one call to find out.
///
/// # Panics
///
/// Panics if `N` is more than the system can count.
pub fn open_among<const N: usize>(fds: std::ops::Range<Fd>) -> impl Iterator<Item = Fd> {
    let mut polled = [libc::pollfd {
        fd: -1,
        events: 0,
        revents: 0,
    }; N];
    let mut asked = 0;
    for (entry, fd) in polled.iter_mut().zip(fds) {
        entry.fd = fd;
        asked += 1;
    }
    let count = libc::nfds_t::try_from(asked).expect("a handful of descriptors");
    // SAFETY: `polled` has at least `count` entries, which poll fills in place. It does not
    // wait.
    let known = unsafe { libc::poll(polled.as_mut_ptr(), count, 0) } != -1;
    // If the system does not say, any of them may be open.
    let open = move |entry: &libc::pollfd| {
        entry.fd >= 0 && !(known && entry.revents & libc::POLLNVAL != 0)
    };
    polled.into_iter().filter(open).map(|entry| entry.fd)
}

/// Whether `fd` is open for writing, whatever else it is open for.
#[must_use]
pub fn is_writable(fd: Fd) -> bool {
    // SAFETY: this command of fcntl takes no argument and no pointer.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    flags != -1 && flags & libc::O_ACCMODE != libc::O_RDONLY
}

/// Makes reads from `fd` wait for something to come if they do not. This is so then for everybody
/// who has the same open file.
///
/// # Errors
///
/// Returns the system's error.
pub fn make_waiting(fd: Fd) -> io::Result<()> {
    // SAFETY: this command of fcntl takes no argument and no pointer.
    let flags = check(unsafe { libc::fcntl(fd, libc::F_GETFL) })?;
    if flags & libc::O_NONBLOCK != 0 {
        // SAFETY: this command of fcntl takes an int and no pointer.
        check(unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) })?;
    }
    Ok(())
}

/// Copies the first bytes that the pipe `fd` has into `buffer` without taking them from it,
/// and returns how many: zero if there are none and nobody can write any. This never waits.
///
/// The bytes go by way of `through`, the read end and the write end of another pipe, which has
/// to be empty and that nobody else uses. It is empty again afterwards, but for an error of
/// another kind than [`io::ErrorKind::WouldBlock`].
///
/// Whoever else reads from the pipe may take the bytes before the caller does.
///
/// # Errors
///
/// Returns the system's error; its kind is [`io::ErrorKind::WouldBlock`] when there is nothing
/// in the pipe now.
#[cfg(target_os = "linux")]
pub fn peek(fd: Fd, through: (Fd, Fd), buffer: &mut [u8]) -> io::Result<usize> {
    let (from, to) = through;
    // SAFETY: tee takes integers and no pointers.
    let count = unsafe { libc::tee(fd, to, buffer.len(), libc::SPLICE_F_NONBLOCK) };
    let count = usize::try_from(count).map_err(|_| io::Error::last_os_error())?;
    let mut rest = &mut buffer[..count];
    while !rest.is_empty() {
        match read_now(from, rest) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => rest = &mut rest[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // It must not look like a pipe that has nothing: the copy is still in `through`.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Err(error) => return Err(error),
        }
    }
    Ok(count)
}

/// Copies the first bytes that a pipe has without taking them from it, where the system can.
///
/// # Errors
///
/// Always fails here.
#[cfg(not(target_os = "linux"))]
pub fn peek(_fd: Fd, _through: (Fd, Fd), _buffer: &mut [u8]) -> io::Result<usize> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Returns whether `fd` is a terminal.
#[must_use]
pub fn is_terminal(fd: Fd) -> bool {
    // SAFETY: isatty takes an integer and reports a bad descriptor as "not a terminal".
    unsafe { libc::isatty(fd) == 1 }
}

/// Sets the file mode creation mask and returns the previous one.
#[expect(
    clippy::must_use_candidate,
    reason = "the call is made for its effect; the previous mask is often not needed"
)]
pub fn set_umask(mask: u32) -> u32 {
    // SAFETY: umask has no preconditions and cannot fail.
    unsafe { libc::umask(mask) }
}

/// Sends `signal` to the process `pid`.
///
/// # Errors
///
/// Returns the system's error, such as `ESRCH` when there is no such process.
pub fn kill(pid: Pid, signal: i32) -> io::Result<()> {
    // SAFETY: kill takes two integers and no pointers.
    check(unsafe { libc::kill(pid, signal) }).map(drop)
}

/// What a process does when a signal arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// What the system does by default.
    Default,
    /// Nothing.
    Ignore,
    /// It ends the process as by default, but one that comes during [`hold_interrupt`] is only
    /// noted. For `SIGINT` alone.
    Held,
    /// Nothing, but it ends a child, and a program that the process starts or becomes. Calls that
    /// it interrupts go on where the system can do that. For `SIGQUIT` alone.
    Unheeded,
}

impl Disposition {
    fn handler(self) -> libc::sighandler_t {
        let handler: extern "C" fn(c_int) = match self {
            Disposition::Default => return libc::SIG_DFL,
            Disposition::Ignore => return libc::SIG_IGN,
            Disposition::Held => end_unless_held,
            Disposition::Unheeded => end_unless_unheeded,
        };
        handler as libc::sighandler_t
    }
}

/// Sets what happens when `signal` arrives.
///
/// # Errors
///
/// Returns the system's error, such as `EINVAL` for a signal that cannot be changed.
pub fn set_disposition(signal: i32, disposition: Disposition) -> io::Result<()> {
    replace_disposition(signal, disposition).map(drop)
}

/// Does what [`set_disposition`] does, unless `signal` is ignored: then whoever started the
/// process wants that. Signals have to be blocked, as by [`block_signals`], so that none comes
/// before this is known.
///
/// # Errors
///
/// Returns the system's error, such as `EINVAL` for a signal that cannot be changed.
pub fn set_unless_ignored(signal: i32, disposition: Disposition) -> io::Result<()> {
    if replace_disposition(signal, disposition)? == libc::SIG_IGN {
        set_disposition(signal, Disposition::Ignore)?;
    }
    Ok(())
}

/// Sets what happens when `signal` arrives, and returns the handler from before.
fn replace_disposition(signal: i32, disposition: Disposition) -> io::Result<libc::sighandler_t> {
    if disposition == Disposition::Unheeded {
        UNHEEDED.store(true, Ordering::Relaxed);
    }
    // SAFETY: all-zero values are valid for sigaction to read or to overwrite, and the pointers
    // are valid for the call. SIG_DFL and SIG_IGN are handlers for any signal; the others only use
    // atomics and make system calls, which is async-signal-safe. With SA_RESTART a call that such
    // a signal interrupts goes on.
    unsafe {
        let mut before: libc::sigaction = std::mem::zeroed();
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = disposition.handler();
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&raw mut action.sa_mask);
        check(libc::sigaction(signal, &raw const action, &raw mut before))?;
        Ok(before.sa_sigaction)
    }
}

/// What happens when `signal` arrives; `None` if it is caught by [`catch_signal`].
#[must_use]
pub fn disposition(signal: i32) -> Option<Disposition> {
    // SAFETY: an all-zero sigaction is a valid value for the call to overwrite, and without
    // a new action the call changes nothing.
    let (asked, action) = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        let asked = libc::sigaction(signal, std::ptr::null(), &raw mut action);
        (asked, action)
    };
    let all = [
        Disposition::Default,
        Disposition::Ignore,
        Disposition::Held,
        Disposition::Unheeded,
    ];
    all.into_iter()
        .find(|disposition| asked == 0 && disposition.handler() == action.sa_sigaction)
}

/// Whether [`hold_interrupt`] runs.
static HOLDS_INTERRUPT: AtomicBool = AtomicBool::new(false);

/// Whether an interrupt came while it did.
static INTERRUPT_HELD: AtomicBool = AtomicBool::new(false);

/// The child whose output [`read_from_child`] reads, or 0, and where it reads that.
static READ_CHILD: AtomicI32 = AtomicI32::new(0);
static READ_FROM: AtomicI32 = AtomicI32::new(-1);

extern "C" fn end_unless_held(signal: c_int) {
    if HOLDS_INTERRUPT.load(Ordering::Relaxed) {
        INTERRUPT_HELD.store(true, Ordering::Relaxed);
        return;
    }
    let child = READ_CHILD.load(Ordering::Relaxed);
    if child != 0 {
        discard_until_end(READ_FROM.load(Ordering::Relaxed), child);
    }
    end_in_handler(signal);
}

/// Whether this process has itself asked for [`Disposition::Unheeded`], and is not a child that
/// has the handler from who did.
static UNHEEDED: AtomicBool = AtomicBool::new(false);

extern "C" fn end_unless_unheeded(signal: c_int) {
    if !UNHEEDED.load(Ordering::Relaxed) {
        end_in_handler(signal);
    }
}

/// Has `signal` end the process as soon as the handler for it, which calls this, returns.
fn end_in_handler(signal: c_int) {
    // SAFETY: the functions take integers, SIG_DFL is a handler for any signal, and a handler may
    // call them all.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::kill(libc::getpid(), signal);
    }
}

/// Runs `read`, which reads what the child `pid` writes to the pipe `fd`. A `SIGINT` that is
/// [`Disposition::Held`] and comes meanwhile ends the process as [`discard_until_end`] returns.
pub fn read_from_child<T>(fd: Fd, pid: Pid, read: impl FnOnce() -> T) -> T {
    READ_FROM.store(fd, Ordering::Relaxed);
    // The handler runs on this thread: only the compiler could change the order.
    compiler_fence(Ordering::SeqCst);
    READ_CHILD.store(pid, Ordering::Relaxed);
    compiler_fence(Ordering::SeqCst);
    let result = read();
    compiler_fence(Ordering::SeqCst);
    READ_CHILD.store(0, Ordering::Relaxed);
    result
}

/// Waits for the child `pid` to end, and meanwhile throws away what comes from `fd`, so that the
/// child can write. Others may keep the pipe open for longer, which does not matter here. Returns
/// early for a signal other than `SIGINT` that is caught by [`catch_ending`].
///
/// A signal handler may call this.
pub fn discard_until_end(fd: Fd, pid: Pid) {
    /// How many milliseconds may pass before it is seen that the child has ended.
    const PATIENCE: c_int = 20;
    let mut buffer = [0_u8; 4096];
    let mut polled = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    while ending_signal_except(Some(libc::SIGINT)).is_none() {
        // SAFETY: a null pointer for the status is allowed.
        if unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) } != 0 {
            return;
        }
        // SAFETY: the pointers describe `polled`, which is one entry, and `buffer`.
        unsafe {
            if libc::poll(&raw mut polled, 1, PATIENCE) > 0
                && libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) <= 0
            {
                // Nobody writes any more. A negative number is not looked at.
                polled.fd = -1;
            }
        }
    }
}

/// Whether a `SIGINT` has come since [`hold_interrupt`] began, which still runs.
#[must_use]
pub fn is_interrupt_held() -> bool {
    INTERRUPT_HELD.load(Ordering::Relaxed)
}

/// Runs `wait`, during which a `SIGINT` that is [`Disposition::Held`] does not end the process.
/// Returns whether one came. This is not for a `wait` that does so again.
pub fn hold_interrupt<T>(wait: impl FnOnce() -> T) -> (T, bool) {
    HOLDS_INTERRUPT.store(true, Ordering::Relaxed);
    // The handler runs on this thread: only the compiler could change the order.
    compiler_fence(Ordering::SeqCst);
    let result = wait();
    compiler_fence(Ordering::SeqCst);
    HOLDS_INTERRUPT.store(false, Ordering::Relaxed);
    compiler_fence(Ordering::SeqCst);
    (result, INTERRUPT_HELD.swap(false, Ordering::Relaxed))
}

/// Returns whether the C library's `fnmatch` matches `text` against `pattern`, with the
/// extended pattern groups of ksh and bash when `extended`.
///
/// The shell has its own matcher; this one is the reference its tests compare against.
#[must_use]
pub fn fnmatch(pattern: &CStr, text: &CStr, extended: bool) -> bool {
    /// `FNM_EXTMATCH`, a GNU extension the `libc` crate does not name.
    const EXTENDED: c_int = 1 << 5;
    let flags = if extended { EXTENDED } else { 0 };
    // SAFETY: both arguments are NUL-terminated strings that outlive the call.
    unsafe { libc::fnmatch(pattern.as_ptr(), text.as_ptr(), flags) == 0 }
}

/// The real and effective user IDs of this process.
#[must_use]
pub fn user_ids() -> (u32, u32) {
    // SAFETY: getuid and geteuid have no preconditions and cannot fail.
    unsafe { (libc::getuid(), libc::geteuid()) }
}

/// The real and effective group IDs of this process.
#[must_use]
pub fn group_ids() -> (u32, u32) {
    // SAFETY: getgid and getegid have no preconditions and cannot fail.
    unsafe { (libc::getgid(), libc::getegid()) }
}

/// The groups this process is in, with its real group first.
#[must_use]
pub fn groups() -> Vec<u32> {
    let mut groups: Vec<libc::gid_t> = Vec::new();
    loop {
        // SAFETY: with a size of zero, getgroups writes nothing and returns how many there are.
        let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
        groups.resize(usize::try_from(count).unwrap_or(0), 0);
        let Ok(size) = c_int::try_from(groups.len()) else {
            break;
        };
        // SAFETY: `groups` has room for `size` groups, and getgroups writes no more than that.
        let count = unsafe { libc::getgroups(size, groups.as_mut_ptr()) };
        if let Ok(count) = usize::try_from(count) {
            groups.truncate(count);
            break;
        }
        // It fails when there are more than a moment ago.
        if io::Error::last_os_error().raw_os_error() != Some(libc::EINVAL) {
            groups.clear();
            break;
        }
    }
    let (own, _) = group_ids();
    match groups.iter().position(|&group| group == own) {
        Some(place) => groups.swap(0, place),
        None => groups.insert(0, own),
    }
    groups
}

/// Returns whether this process may access `path` in the given way.
#[must_use]
pub fn can_access(path: &CStr, access: Access) -> bool {
    let mode = match access {
        Access::Read => libc::R_OK,
        Access::Write => libc::W_OK,
        Access::Execute => libc::X_OK,
    };
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::faccessat(libc::AT_FDCWD, path.as_ptr(), mode, libc::AT_EACCESS) == 0 }
}

/// A way of accessing a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Reading it.
    Read,
    /// Writing to it.
    Write,
    /// Executing it, or searching it if it is a directory.
    Execute,
}

/// Whom to look up in the user database.
#[derive(Clone, Copy)]
enum User<'a> {
    Named(&'a CStr),
    Numbered(libc::uid_t),
}

/// The home directory of the user named `user`, from the user database.
#[must_use]
pub fn home_dir(user: &CStr) -> Option<Vec<u8>> {
    home_in_database(User::Named(user))
}

/// The home directory of the user who runs this process, from the user database.
#[must_use]
pub fn own_home_dir() -> Option<Vec<u8>> {
    let (user, _) = user_ids();
    home_in_database(User::Numbered(user))
}

/// The home directory of `user`, from the user database.
fn home_in_database(user: User) -> Option<Vec<u8>> {
    let mut buffer = vec![0 as libc::c_char; 4096];
    loop {
        // SAFETY: an all-zero passwd is a valid value: its fields are integers and pointers.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let (room, length) = (buffer.as_mut_ptr(), buffer.len());
        let result = match user {
            // SAFETY: `name` is NUL-terminated, `entry` and `found` are valid places to
            // write to, and `room` is valid for writes of `length` characters.
            User::Named(name) => unsafe {
                libc::getpwnam_r(name.as_ptr(), &raw mut entry, room, length, &raw mut found)
            },
            // SAFETY: as above, and there is no name.
            User::Numbered(id) => unsafe {
                libc::getpwuid_r(id, &raw mut entry, room, length, &raw mut found)
            },
        };
        if result == libc::ERANGE && buffer.len() < (1 << 20) {
            buffer.resize(buffer.len() * 4, 0);
            continue;
        }
        if result != 0 || found.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        // SAFETY: one of the two calls above succeeded and found an entry, and they promise
        // that pw_dir then points to a NUL-terminated string inside `buffer`, which is alive
        // and unchanged until the end of this block.
        let home = unsafe { CStr::from_ptr(entry.pw_dir) };
        return Some(home.to_bytes().to_vec());
    }
}

/// The signals a shell knows by name, without the `SIG` prefix.
const SIGNALS: &[(&str, c_int)] = &[
    ("HUP", libc::SIGHUP),
    ("INT", libc::SIGINT),
    ("QUIT", libc::SIGQUIT),
    ("ILL", libc::SIGILL),
    ("TRAP", libc::SIGTRAP),
    ("ABRT", libc::SIGABRT),
    ("BUS", libc::SIGBUS),
    ("FPE", libc::SIGFPE),
    ("KILL", libc::SIGKILL),
    ("USR1", libc::SIGUSR1),
    ("SEGV", libc::SIGSEGV),
    ("USR2", libc::SIGUSR2),
    ("PIPE", libc::SIGPIPE),
    ("ALRM", libc::SIGALRM),
    ("TERM", libc::SIGTERM),
    #[cfg(target_os = "linux")]
    ("STKFLT", libc::SIGSTKFLT),
    ("CHLD", libc::SIGCHLD),
    ("CONT", libc::SIGCONT),
    ("STOP", libc::SIGSTOP),
    ("TSTP", libc::SIGTSTP),
    ("TTIN", libc::SIGTTIN),
    ("TTOU", libc::SIGTTOU),
    ("URG", libc::SIGURG),
    ("XCPU", libc::SIGXCPU),
    ("XFSZ", libc::SIGXFSZ),
    ("VTALRM", libc::SIGVTALRM),
    ("PROF", libc::SIGPROF),
    ("WINCH", libc::SIGWINCH),
    ("IO", libc::SIGIO),
    ("PWR", libc::SIGPWR),
    ("SYS", libc::SIGSYS),
];

/// The realtime signals, named the way bash names them, from the first one a program may
/// use on.
const REALTIME: [&str; 31] = [
    "RTMIN", "RTMIN+1", "RTMIN+2", "RTMIN+3", "RTMIN+4", "RTMIN+5", "RTMIN+6", "RTMIN+7",
    "RTMIN+8", "RTMIN+9", "RTMIN+10", "RTMIN+11", "RTMIN+12", "RTMIN+13", "RTMIN+14", "RTMIN+15",
    "RTMAX-14", "RTMAX-13", "RTMAX-12", "RTMAX-11", "RTMAX-10", "RTMAX-9", "RTMAX-8", "RTMAX-7",
    "RTMAX-6", "RTMAX-5", "RTMAX-4", "RTMAX-3", "RTMAX-2", "RTMAX-1", "RTMAX",
];

/// The number of the signal named `name`, with or without the `SIG` prefix, in any case.
#[must_use]
pub fn signal_number(name: &str) -> Option<i32> {
    let name = name.to_ascii_uppercase();
    let name = name.strip_prefix("SIG").unwrap_or(&name);
    signals()
        .find(|(known, _)| *known == name)
        .map(|(_, number)| number)
}

/// The name of the signal `number`, without the `SIG` prefix.
#[must_use]
pub fn signal_name(number: i32) -> Option<&'static str> {
    signals()
        .find(|&(_, known)| known == number)
        .map(|(name, _)| name)
}

/// The names and numbers of the signals a shell knows, in numeric order.
pub fn signals() -> impl Iterator<Item = (&'static str, i32)> {
    // The C library keeps the first realtime signals of the kernel for itself.
    let realtime = REALTIME.iter().copied().zip(libc::SIGRTMIN()..);
    SIGNALS.iter().copied().chain(realtime)
}

/// Processor time used, in user mode and in the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CpuTime {
    /// Time spent running the program's own code.
    pub user: Duration,
    /// Time the kernel spent working for the program.
    pub system: Duration,
}

/// Whose processor time to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// This process.
    Own,
    /// The children of this process that have been waited for.
    Children,
}

/// The processor time used so far.
#[must_use]
pub fn cpu_time(who: Who) -> CpuTime {
    let who = match who {
        Who::Own => libc::RUSAGE_SELF,
        Who::Children => libc::RUSAGE_CHILDREN,
    };
    // SAFETY: an all-zero rusage is a valid value: every field is an integer.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid place for getrusage to write to.
    if unsafe { libc::getrusage(who, &raw mut usage) } != 0 {
        return CpuTime::default();
    }
    let duration = |time: libc::timeval| {
        let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
        let micros = u64::try_from(time.tv_usec).unwrap_or(0);
        Duration::from_secs(seconds) + Duration::from_micros(micros)
    };
    CpuTime {
        user: duration(usage.ru_utime),
        system: duration(usage.ru_stime),
    }
}

/// A compiled POSIX extended regular expression, as `[[ text =~ regex ]]` uses.
pub struct Regex {
    compiled: libc::regex_t,
    /// The locale to match in, which is the one the expression was compiled in; `None` for
    /// that of the process, where every byte is a character.
    locale: Option<&'static locale::Locale>,
    /// How many parenthesized groups the expression has.
    groups: usize,
}

/// Counts the parenthesized groups of an extended regular expression: the parentheses that
/// are not escaped and not inside a bracket expression.
fn count_groups(pattern: &[u8]) -> usize {
    let mut groups = 0;
    let mut index = 0;
    while index < pattern.len() {
        match pattern[index] {
            b'\\' => index += 1,
            b'(' => groups += 1,
            b'[' => {
                // A closing bracket right after the opening one, or after a caret, is literal.
                index += 1;
                if pattern.get(index) == Some(&b'^') {
                    index += 1;
                }
                if pattern.get(index) == Some(&b']') {
                    index += 1;
                }
                while index < pattern.len() && pattern[index] != b']' {
                    let class = pattern[index] == b'['
                        && matches!(pattern.get(index + 1), Some(b':' | b'.' | b'='));
                    if class {
                        let kind = pattern[index + 1];
                        index += 2;
                        while index < pattern.len()
                            && !(pattern[index] == kind && pattern.get(index + 1) == Some(&b']'))
                        {
                            index += 1;
                        }
                        index += 1;
                    }
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    groups
}

impl std::fmt::Debug for Regex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Regex").finish_non_exhaustive()
    }
}

/// How letters compare in a [`Regex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// Upper and lower case differ.
    Sensitive,
    /// Upper and lower case are the same.
    Insensitive,
}

/// What a character is to a [`Regex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Every byte is one.
    Bytes,
    /// The characters of UTF-8. On a system without any locale for it, it is as `Bytes`.
    Utf8,
}

impl Regex {
    /// Compiles `pattern`, or returns `None` if it is not a valid expression.
    #[must_use]
    pub fn new(pattern: &CStr, case: Case, encoding: Encoding) -> Option<Self> {
        let locale = match encoding {
            Encoding::Bytes => None,
            Encoding::Utf8 => locale::utf8(),
        };
        let mut flags = libc::REG_EXTENDED;
        if case == Case::Insensitive {
            flags |= libc::REG_ICASE;
        }
        // SAFETY: an all-zero regex_t is a valid value for regcomp to overwrite.
        let mut compiled: libc::regex_t = unsafe { std::mem::zeroed() };
        let result = {
            let _in_locale = locale.map(locale::Locale::enter);
            // SAFETY: `compiled` is a valid place to write to and `pattern` is NUL-terminated.
            unsafe { libc::regcomp(&raw mut compiled, pattern.as_ptr(), flags) }
        };
        (result == 0).then(|| Regex {
            compiled,
            locale,
            groups: count_groups(pattern.to_bytes()),
        })
    }

    /// Matches `text` and returns the byte range of the whole match followed by those of
    /// the parenthesized groups; `None` for a group that took no part, or when nothing
    /// matches.
    #[must_use]
    pub fn captures(&self, text: &CStr) -> Option<Vec<Option<(usize, usize)>>> {
        let unset = libc::regmatch_t {
            rm_so: -1,
            rm_eo: -1,
        };
        let mut groups = vec![unset; self.groups + 1];
        let _in_locale = self.locale.map(locale::Locale::enter);
        // SAFETY: `compiled` came from a successful regcomp, `text` is NUL-terminated and
        // `groups` is valid for writes of the count given.
        let result = unsafe {
            libc::regexec(
                &raw const self.compiled,
                text.as_ptr(),
                groups.len(),
                groups.as_mut_ptr(),
                0,
            )
        };
        if result != 0 {
            return None;
        }
        let range = |group: &libc::regmatch_t| {
            let start = usize::try_from(group.rm_so).ok()?;
            let end = usize::try_from(group.rm_eo).ok()?;
            Some((start, end))
        };
        Some(groups.iter().map(range).collect())
    }
}

impl Drop for Regex {
    fn drop(&mut self) {
        let _in_locale = self.locale.map(locale::Locale::enter);
        // SAFETY: `compiled` came from a successful regcomp and is freed exactly once.
        unsafe { libc::regfree(&raw mut self.compiled) };
    }
}

/// Catches `signal` by recording that it arrived; [`take_pending_signals`] reports it.
///
/// # Errors
///
/// Returns the system's error, such as `EINVAL` for a signal that cannot be caught.
pub fn catch_signal(signal: i32) -> io::Result<()> {
    extern "C" fn record(signal: c_int) {
        if let Some(flag) = usize::try_from(signal)
            .ok()
            .and_then(|index| PENDING.get(index))
        {
            flag.store(true, Ordering::Relaxed);
            ARRIVED.store(true, Ordering::Relaxed);
        }
        if REPEATS_SIGNALS.load(Ordering::Relaxed) && gives_up() {
            repeat_signal(signal);
        }
    }
    let handler: extern "C" fn(c_int) = record;
    // SAFETY: an all-zero sigaction is a valid value to fill in; the handler only stores to
    // atomics and makes system calls, which is async-signal-safe, and keeps errno; the pointers
    // are valid for the call. Without SA_RESTART a blocking call that the signal interrupts
    // fails with EINTR, which is how the shell gets to run a trap while it waits. The handler
    // is not interrupted by itself for another signal, as it may be making a timer.
    let installed = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as libc::sighandler_t;
        libc::sigfillset(&raw mut action.sa_mask);
        libc::sigaction(signal, &raw const action, std::ptr::null_mut())
    };
    check(installed)?;
    CAUGHT.fetch_or(1 << (signal - 1), Ordering::Relaxed);
    Ok(())
}

/// The signals that [`catch_signal`] has given a handler at some time, a bit for each of
/// the 64.
static CAUGHT: AtomicU64 = AtomicU64::new(0);

/// The signals that may have a handler of the shell.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn caught_signals() -> impl Iterator<Item = i32> {
    let caught = CAUGHT.load(Ordering::Relaxed);
    (1..=64).filter(move |signal| caught & (1 << (signal - 1)) != 0)
}

/// The signals that end a process and that [`catch_ending`] is for. Those that a fault of
/// the process itself raises are not among them: the fault would come again and again.
pub const ENDING_SIGNALS: [i32; 10] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGUSR1,
    libc::SIGUSR2,
    libc::SIGPIPE,
    libc::SIGALRM,
    libc::SIGTERM,
    libc::SIGXCPU,
    libc::SIGXFSZ,
    libc::SIGVTALRM,
];

/// Whether each signal is caught by [`catch_ending`].
static ENDING: [AtomicBool; 65] = [const { AtomicBool::new(false) }; 65];

fn ending_flag(signal: i32) -> Option<&'static AtomicBool> {
    ENDING.get(usize::try_from(signal).ok()?)
}

/// Catches `signal`, one of [`ENDING_SIGNALS`], for a process that has something to do
/// before it dies of it: [`ending_signal`] tells that it came, and calls that wait give up
/// with an error of the kind [`io::ErrorKind::Interrupted`].
///
/// # Errors
///
/// Returns the system's error, such as `EINVAL` for a signal that cannot be caught.
pub fn catch_ending(signal: i32) -> io::Result<()> {
    if let Some(flag) = ending_flag(signal) {
        flag.store(true, Ordering::Relaxed);
    }
    catch_signal(signal)
}

/// Whether `signal` is caught by [`catch_ending`].
#[must_use]
pub fn is_ending(signal: i32) -> bool {
    ending_flag(signal).is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// Whether any signal is caught by [`catch_ending`].
fn catches_ending() -> bool {
    ENDING_SIGNALS.into_iter().any(is_ending)
}

/// Takes back that `signal` was caught by [`catch_ending`]. What the signal does is left as
/// it is. Returns whether it has come.
#[must_use]
pub fn release_ending(signal: i32) -> bool {
    let caught = ending_flag(signal).is_some_and(|flag| flag.swap(false, Ordering::Relaxed));
    caught && is_pending(signal)
}

/// The signal that is caught by [`catch_ending`] and has come, if there is one.
#[must_use]
pub fn ending_signal() -> Option<i32> {
    ending_signal_except(None)
}

fn ending_signal_except(skipped: Option<i32>) -> Option<i32> {
    if !ARRIVED.load(Ordering::Relaxed) {
        return None;
    }
    ENDING_SIGNALS
        .into_iter()
        .find(|&signal| Some(signal) != skipped && is_ending(signal) && is_pending(signal))
}

/// What becomes of a wait when the interrupt key is hit, and [`catch_signal`] takes note of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupts {
    /// Opening a file, [`read_or_give_up`], [`read_once`] and [`wait_readable`] give up with an
    /// error of the kind [`io::ErrorKind::Interrupted`], also if the key was hit before.
    EndWaits,
    /// The wait goes on where it can.
    AreNoted,
}

static INTERRUPTS_END_WAITS: AtomicBool = AtomicBool::new(false);

/// Sets what becomes of waits from now on. At first interrupts [are noted](Interrupts::AreNoted).
pub fn set_interrupts(interrupts: Interrupts) {
    INTERRUPTS_END_WAITS.store(interrupts == Interrupts::EndWaits, Ordering::Relaxed);
}

/// Whether there is a signal that waits are given up for.
fn may_give_up() -> bool {
    INTERRUPTS_END_WAITS.load(Ordering::Relaxed) || catches_ending()
}

/// Whether a signal has come that waits are given up for.
fn gives_up() -> bool {
    ending_signal().is_some()
        || INTERRUPTS_END_WAITS.load(Ordering::Relaxed) && is_pending(libc::SIGINT)
}

/// Whether a signal that waits are given up for is to come again a moment later: it may have
/// come between the last look for it and the wait, and would interrupt nothing then.
static REPEATS_SIGNALS: AtomicBool = AtomicBool::new(false);

/// The timer that sends the signal again, or [`NO_TIMER`].
static REPEAT_TIMER: AtomicI32 = AtomicI32::new(NO_TIMER);

const NO_TIMER: c_int = -1;

/// How long after a signal it comes again, in nanoseconds. If the wait has not begun by then,
/// it comes once more.
const REPEAT_AFTER: libc::c_long = 2_000_000;

/// While this is there, a signal that waits are given up for comes again and again. Nothing
/// is asked of the system unless there is one.
struct SignalRepeat;

impl SignalRepeat {
    fn start() -> Self {
        REPEATS_SIGNALS.store(true, Ordering::Relaxed);
        // The handler runs on this thread: only the compiler could change the order.
        compiler_fence(Ordering::SeqCst);
        SignalRepeat
    }
}

impl Drop for SignalRepeat {
    fn drop(&mut self) {
        compiler_fence(Ordering::SeqCst);
        REPEATS_SIGNALS.store(false, Ordering::Relaxed);
        compiler_fence(Ordering::SeqCst);
        let timer = REPEAT_TIMER.swap(NO_TIMER, Ordering::Relaxed);
        if timer != NO_TIMER {
            // A signal that it has sent is handled before this returns, and is not left for
            // what runs next.
            // SAFETY: the timer was made by `repeat_signal` and is deleted once.
            unsafe { libc::syscall(libc::SYS_timer_delete, timer) };
        }
    }
}

/// Has `signal` come again in a moment, for this thread. Called by the handler of the signal:
/// the functions of the C library for timers may not be, but the system calls may.
fn repeat_signal(signal: c_int) {
    // SAFETY: errno is a place of this thread. What the handler interrupted may be about to
    // read it, so it is put back.
    let errno = unsafe { *libc::__errno_location() };
    let mut timer = REPEAT_TIMER.load(Ordering::Relaxed);
    if timer == NO_TIMER {
        // SAFETY: an all-zero sigevent is a valid value to fill in, and both pointers are valid
        // for the call. The thread is the one that runs.
        let made = unsafe {
            let mut event: libc::sigevent = std::mem::zeroed();
            event.sigev_notify = libc::SIGEV_THREAD_ID;
            event.sigev_signo = signal;
            event.sigev_notify_thread_id = libc::gettid();
            libc::syscall(
                libc::SYS_timer_create,
                libc::CLOCK_MONOTONIC,
                &raw mut event,
                &raw mut timer,
            )
        };
        if made == 0 {
            REPEAT_TIMER.store(timer, Ordering::Relaxed);
        }
    }
    if timer != NO_TIMER {
        let once = libc::itimerspec {
            it_interval: libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            it_value: libc::timespec {
                tv_sec: 0,
                tv_nsec: REPEAT_AFTER,
            },
        };
        // SAFETY: the timer is there, `once` is valid for the call, and a null pointer asks for
        // no former value.
        unsafe {
            libc::syscall(
                libc::SYS_timer_settime,
                timer,
                0,
                &raw const once,
                std::ptr::null_mut::<libc::itimerspec>(),
            );
        }
    }
    // SAFETY: as above.
    unsafe { *libc::__errno_location() = errno };
}

/// Ends the process by `signal`, as if it had never been caught.
pub fn die_of(signal: i32) -> ! {
    let _ = set_disposition(signal, Disposition::Default);
    let _ = kill(pid(), signal);
    // Only a signal that ends no process gets here.
    exit(128 + signal)
}

/// The signals a thread has blocked.
#[derive(Clone, Copy)]
pub struct SignalMask(libc::sigset_t);

impl std::fmt::Debug for SignalMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SignalMask")
    }
}

/// A resource whose use the system limits for a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    /// The size of a core file.
    Core,
    /// The size of the data segment.
    Data,
    /// How far the scheduling priority can be raised.
    Nice,
    /// The size of a file that is written.
    FileSize,
    /// How many signals can wait.
    PendingSignals,
    /// How much memory can be locked.
    LockedMemory,
    /// How much memory can be resident.
    ResidentSet,
    /// How many files can be open.
    OpenFiles,
    /// How many bytes the message queues can hold.
    MessageQueue,
    /// The highest realtime priority.
    RealtimePriority,
    /// The size of the stack.
    Stack,
    /// The processor time, in seconds.
    CpuTime,
    /// How many processes the user can have.
    Processes,
    /// The size of the address space.
    AddressSpace,
    /// How many file locks can be held.
    Locks,
    /// How long a realtime process may run without blocking, in microseconds.
    RealtimeTime,
}

impl Resource {
    fn number(self) -> libc::__rlimit_resource_t {
        match self {
            Resource::Core => libc::RLIMIT_CORE,
            Resource::Data => libc::RLIMIT_DATA,
            Resource::Nice => libc::RLIMIT_NICE,
            Resource::FileSize => libc::RLIMIT_FSIZE,
            Resource::PendingSignals => libc::RLIMIT_SIGPENDING,
            Resource::LockedMemory => libc::RLIMIT_MEMLOCK,
            Resource::ResidentSet => libc::RLIMIT_RSS,
            Resource::OpenFiles => libc::RLIMIT_NOFILE,
            Resource::MessageQueue => libc::RLIMIT_MSGQUEUE,
            Resource::RealtimePriority => libc::RLIMIT_RTPRIO,
            Resource::Stack => libc::RLIMIT_STACK,
            Resource::CpuTime => libc::RLIMIT_CPU,
            Resource::Processes => libc::RLIMIT_NPROC,
            Resource::AddressSpace => libc::RLIMIT_AS,
            Resource::Locks => libc::RLIMIT_LOCKS,
            Resource::RealtimeTime => libc::RLIMIT_RTTIME,
        }
    }
}

/// The soft and the hard limit of `resource`; `None` stands for no limit.
///
/// # Errors
///
/// Returns the system's error.
pub fn resource_limit(resource: Resource) -> io::Result<(Option<u64>, Option<u64>)> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a valid place for getrlimit to write to.
    if unsafe { libc::getrlimit(resource.number(), &raw mut limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let bounded = |value: libc::rlim_t| (value != libc::RLIM_INFINITY).then_some(value);
    Ok((bounded(limit.rlim_cur), bounded(limit.rlim_max)))
}

/// Sets the soft and the hard limit of `resource`; `None` stands for no limit.
///
/// # Errors
///
/// Returns the system's error, as when a hard limit would be raised.
pub fn set_resource_limit(
    resource: Resource,
    soft: Option<u64>,
    hard: Option<u64>,
) -> io::Result<()> {
    let limit = libc::rlimit {
        rlim_cur: soft.unwrap_or(libc::RLIM_INFINITY),
        rlim_max: hard.unwrap_or(libc::RLIM_INFINITY),
    };
    // SAFETY: `limit` is a valid rlimit for setrlimit to read.
    if unsafe { libc::setrlimit(resource.number(), &raw const limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Makes `command` start its program with no signal blocked and none ignored, whatever
/// the shell itself does with them: a program that is started inherits both otherwise.
pub fn with_default_signals(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::unix::process::CommandExt as _;

    /// The signals a shell ignores or blocks for itself.
    const SHELL_SIGNALS: [c_int; 8] = [
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTERM,
        libc::SIGTSTP,
        libc::SIGTTIN,
        libc::SIGTTOU,
        libc::SIGCHLD,
        libc::SIGPIPE,
    ];
    let reset = || {
        // SAFETY: only functions that may be called between fork and exec are used. An
        // all-zero sigset_t is a valid value for sigemptyset to overwrite.
        unsafe {
            for signal in SHELL_SIGNALS {
                libc::signal(signal, libc::SIG_DFL);
            }
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&raw mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &raw const none, std::ptr::null_mut());
        }
        Ok(())
    };
    // SAFETY: the closure runs in the child between fork and exec, and calls nothing but
    // signal, sigemptyset and sigprocmask, which are safe to call there.
    unsafe { command.pre_exec(reset) }
}

/// Blocks every signal in the calling thread, so that the process's other threads get them,
/// and returns what was blocked before.
#[must_use]
pub fn block_signals() -> SignalMask {
    // SAFETY: an all-zero sigset_t is a valid value for sigfillset and pthread_sigmask to
    // overwrite, and both sets are valid for the calls.
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        let mut old: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&raw mut all);
        libc::pthread_sigmask(libc::SIG_BLOCK, &raw const all, &raw mut old);
        SignalMask(old)
    }
}

/// Makes `mask` the signals that the calling thread has blocked.
pub fn restore_signals(mask: &SignalMask) {
    // SAFETY: the set is valid, and a null pointer for the old mask is allowed.
    unsafe {
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const mask.0, std::ptr::null_mut());
    }
}

/// One flag for each signal number that [`catch_signal`] can record.
static PENDING: [AtomicBool; 65] = [const { AtomicBool::new(false) }; 65];

/// Whether any flag of [`PENDING`] was ever set. Most shells never get a signal, and this
/// spares them looking through all of the flags after every command.
static ARRIVED: AtomicBool = AtomicBool::new(false);

/// The lowest caught signal other than `signal` that has arrived and has not been taken
/// yet.
#[must_use]
pub fn pending_signal_except(signal: i32) -> Option<i32> {
    let skipped = usize::try_from(signal).ok();
    let at = PENDING
        .iter()
        .enumerate()
        .position(|(at, flag)| Some(at) != skipped && flag.load(Ordering::Relaxed))?;
    i32::try_from(at).ok()
}

/// The lowest caught signal that has arrived and has not been taken yet.
#[must_use]
pub fn pending_signal() -> Option<i32> {
    let at = PENDING
        .iter()
        .position(|flag| flag.load(Ordering::Relaxed))?;
    i32::try_from(at).ok()
}

/// Whether the caught signal `signal` has arrived and has not been taken yet.
#[must_use]
pub fn is_pending(signal: i32) -> bool {
    usize::try_from(signal)
        .ok()
        .and_then(|index| PENDING.get(index))
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
}

/// Forgets that the caught signal `signal` has arrived.
pub fn forget_pending(signal: i32) {
    let flag = usize::try_from(signal)
        .ok()
        .and_then(|index| PENDING.get(index));
    if let Some(flag) = flag {
        flag.store(false, Ordering::Relaxed);
    }
}

/// The number of the signal of an alarm clock.
pub const SIGALRM: i32 = libc::SIGALRM;
/// The number of the signal a terminal sends for its interrupt key.
pub const SIGINT: i32 = libc::SIGINT;
/// The signal that ends a process, which cannot ignore or catch it.
pub const SIGKILL: i32 = libc::SIGKILL;
/// The number of the signal a terminal sends for its quit key.
pub const SIGQUIT: i32 = libc::SIGQUIT;
/// The number of the signal that tells a process its terminal is gone.
pub const SIGHUP: i32 = libc::SIGHUP;
/// The number of the signal for writing to a pipe nobody reads.
pub const SIGPIPE: i32 = libc::SIGPIPE;
/// The number of the signal that asks a process to end.
pub const SIGTERM: i32 = libc::SIGTERM;
/// The number of the signal that lets a stopped process go on.
pub const SIGCONT: i32 = libc::SIGCONT;
/// The number of the signal that tells a process one of its children changed state.
pub const SIGCHLD: i32 = libc::SIGCHLD;
/// The number of the signal that stops a process whatever it has arranged.
pub const SIGSTOP: i32 = libc::SIGSTOP;
/// The number of the signal a terminal sends for its suspend key.
pub const SIGTSTP: i32 = libc::SIGTSTP;
/// The number of the signal for a background process that reads the terminal.
pub const SIGTTIN: i32 = libc::SIGTTIN;
/// The number of the signal for a background process that writes to the terminal.
pub const SIGTTOU: i32 = libc::SIGTTOU;
/// The number of the signal for a terminal that changed size.
pub const SIGWINCH: i32 = libc::SIGWINCH;

/// What the system calls `signal`, such as "Terminated".
#[must_use]
pub fn signal_description(signal: i32) -> String {
    // SAFETY: strsignal takes any integer. The string it returns stays valid until the next
    // call on this thread, and it is copied before this function returns.
    let text = unsafe {
        let text = libc::strsignal(signal);
        if text.is_null() {
            return format!("Signal {signal}");
        }
        CStr::from_ptr(text)
    };
    text.to_string_lossy().into_owned()
}

/// The caught signals that arrived since the last call, in numeric order, but for those
/// caught by [`catch_ending`].
pub fn take_pending_signals() -> impl Iterator<Item = i32> {
    let flags: &[AtomicBool] = if ARRIVED.load(Ordering::Relaxed) {
        &PENDING
    } else {
        &[]
    };
    let taken = flags.iter().enumerate();
    taken.filter_map(|(signal, flag)| {
        let signal = i32::try_from(signal).ok()?;
        (!is_ending(signal) && flag.swap(false, Ordering::Relaxed)).then_some(signal)
    })
}

/// Moves the read position of `fd` back by `count` bytes, to return input that was read
/// ahead. Fails on a pipe or a terminal.
///
/// # Errors
///
/// Returns the system's error, such as `ESPIPE`.
pub fn unread(fd: Fd, count: usize) -> io::Result<()> {
    let back = libc::off_t::try_from(count).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: lseek takes integers and no pointers.
    if unsafe { libc::lseek(fd, -back, libc::SEEK_CUR) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Puts the process `pid`, or the calling process if it is zero, into the process group
/// `group`, or into a new group of its own if that is zero.
///
/// # Errors
///
/// Returns the system's error, such as `ESRCH` or, for a child that has already executed a
/// program, `EACCES`.
pub fn set_process_group(pid: Pid, group: Pid) -> io::Result<()> {
    // SAFETY: setpgid has no memory-safety preconditions.
    check(unsafe { libc::setpgid(pid, group) }).map(|_| ())
}

/// The process group of the calling process.
#[must_use]
pub fn process_group() -> Pid {
    // SAFETY: getpgrp has no preconditions and cannot fail.
    unsafe { libc::getpgrp() }
}

/// Whether `group` is that of the process that started this one, or that of the leader of the
/// session, which is most often the shell at the terminal.
#[must_use]
pub fn is_group_of_starter(group: Pid) -> bool {
    // SAFETY: these take integers and only fail for a process that is gone.
    let (parent, leader) = unsafe { (libc::getppid(), libc::getsid(0)) };
    // Zero stands for a process that cannot be seen from here, and would be taken for this one.
    [parent, leader]
        .into_iter()
        // SAFETY: as above.
        .any(|pid| pid != 0 && unsafe { libc::getpgid(pid) } == group)
}

/// Notes whether this process is stopped and continued for as long as this is there. What is
/// started meanwhile has the signal to continue blocked.
#[derive(Debug)]
pub struct ContinueWatch {
    before: SignalMask,
}

impl ContinueWatch {
    /// Starts to watch.
    #[must_use]
    pub fn start() -> Self {
        // SAFETY: an all-zero sigset_t is a valid value for the calls to overwrite, and the sets
        // are valid for them. The signal continues a process that blocks it all the same, and
        // stays pending then, whatever is set for it.
        unsafe {
            let mut signal: libc::sigset_t = std::mem::zeroed();
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&raw mut signal);
            libc::sigaddset(&raw mut signal, libc::SIGCONT);
            libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signal, &raw mut before);
            ContinueWatch {
                before: SignalMask(before),
            }
        }
    }

    /// Whether the process was continued since the start.
    #[must_use]
    pub fn was_continued(&self) -> bool {
        // SAFETY: an all-zero sigset_t is a valid value for sigpending to overwrite.
        unsafe {
            let mut pending: libc::sigset_t = std::mem::zeroed();
            libc::sigpending(&raw mut pending) == 0
                && libc::sigismember(&raw const pending, libc::SIGCONT) == 1
        }
    }
}

impl Drop for ContinueWatch {
    fn drop(&mut self) {
        restore_signals(&self.before);
    }
}

/// The process group in the foreground of the terminal `fd`.
///
/// # Errors
///
/// Returns the system's error, such as `ENOTTY`.
pub fn foreground_group(fd: Fd) -> io::Result<Pid> {
    // SAFETY: tcgetpgrp has no memory-safety preconditions.
    check(unsafe { libc::tcgetpgrp(fd) })
}

/// Puts the process group `group` in the foreground of the terminal `fd`.
///
/// A caller in a background group must ignore or block `SIGTTOU`, or it is stopped.
///
/// # Errors
///
/// Returns the system's error, such as `ENOTTY` or `EPERM`.
pub fn set_foreground_group(fd: Fd, group: Pid) -> io::Result<()> {
    // SAFETY: tcsetpgrp has no memory-safety preconditions.
    match check(unsafe { libc::tcsetpgrp(fd, group) }) {
        // A caller in the background that catches `SIGTTOU` is refused at every try, or
        // interrupted, unless the signal is blocked.
        Err(_) => seize_foreground(fd, group),
        Ok(_) => Ok(()),
    }
}

/// Does what [`set_foreground_group`] does for a caller that may be in the background and would
/// be stopped by `SIGTTOU`.
///
/// # Errors
///
/// Returns the system's error, such as `ENOTTY` or `EPERM`.
pub fn seize_foreground(fd: Fd, group: Pid) -> io::Result<()> {
    let mask = block_signals();
    // SAFETY: tcsetpgrp has no memory-safety preconditions.
    let done = check(unsafe { libc::tcsetpgrp(fd, group) }).map(drop);
    restore_signals(&mask);
    done
}

/// Sends `signal` to every process of the group `group`.
///
/// # Errors
///
/// Returns the system's error, such as `ESRCH` when the group has no process.
pub fn kill_group(group: Pid, signal: i32) -> io::Result<()> {
    // SAFETY: killpg has no memory-safety preconditions.
    check(unsafe { libc::killpg(group, signal) }).map(|_| ())
}

/// Whether there is any process in the group `group`.
#[must_use]
pub fn group_exists(group: Pid) -> bool {
    // Signal zero only asks. It is refused if the processes are somebody else's.
    kill_group(group, 0).map_or_else(|error| error.raw_os_error() != Some(libc::ESRCH), |()| true)
}

/// Whether [`wait_change`] waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Waits until a child changes state.
    Block,
    /// Returns at once when no child has changed state.
    Poll,
}

/// Collects one change of state, an exit, a kill, a stop or a continuation, of the child `pid`, or of any
/// child for `None`. Returns `None` when polling finds no change.
///
/// Unlike [`wait`], this reports children that stop and does not go on waiting when a
/// signal handler runs.
///
/// # Errors
///
/// Returns the system's error: `ECHILD` when there is no such child, and an error of the
/// kind [`io::ErrorKind::Interrupted`] when a signal was caught while waiting.
pub fn wait_change(pid: Option<Pid>, wait: Wait) -> io::Result<Option<(Pid, WaitStatus)>> {
    let options = match wait {
        Wait::Block => libc::WUNTRACED | libc::WCONTINUED,
        Wait::Poll => libc::WUNTRACED | libc::WCONTINUED | libc::WNOHANG,
    };
    let mut status: c_int = 0;
    // SAFETY: `status` is a valid place for waitpid to write to.
    let found = check(unsafe { libc::waitpid(pid.unwrap_or(-1), &raw mut status, options) })?;
    if found == 0 {
        return Ok(None);
    }
    Ok(Some((found, wait_status(status))))
}

/// Waits until a child changes state, which is returned as by [`wait_change`], or until a
/// signal that is caught by [`catch_signal`] has arrived, for which `None` is returned.
/// The signal for a child that changed state is not one to return for.
///
/// Unlike a check of [`pending_signal`] that is followed by [`wait_change`], this leaves
/// no moment between the two in which a signal goes unseen until a child changes state:
/// signals are held back while it looks, and let in only while it sleeps.
///
/// # Errors
///
/// Returns the system's error: `ECHILD` when there is no child.
pub fn wait_change_or_signal() -> io::Result<Option<(Pid, WaitStatus)>> {
    sleep_until(|| match wait_change(None, Wait::Poll) {
        // The signal for a child is no reason to stop waiting. Nor is it one when a trap is
        // set for it: the trap runs, the wait goes on.
        Ok(None) => pending_signal_except(libc::SIGCHLD).map(|_| Ok(None)),
        found => Some(found),
    })
}

/// Waits for the child `pid` to exit or be killed, or until a signal has come that is caught
/// by [`catch_ending`] and is not `skipped`. No such signal goes unseen.
///
/// # Errors
///
/// Returns the system's error, and one of the kind [`io::ErrorKind::Interrupted`] for the
/// signal.
pub fn wait_unless_ending(pid: Pid, skipped: Option<i32>) -> io::Result<WaitStatus> {
    sleep_until(|| match wait_with(pid, libc::WNOHANG) {
        Ok(None) => ending_signal_except(skipped).map(|_| Err(io::ErrorKind::Interrupted.into())),
        Ok(Some((_, status))) => Some(Ok(status)),
        Err(error) => Some(Err(error)),
    })
}

/// Waits for a change of state of the child `pid`, as [`wait_change`] reports it, or until a signal
/// has come that is caught by [`catch_ending`] and is not `skipped`. No such signal goes unseen.
///
/// # Errors
///
/// Returns the system's error, and one of the kind [`io::ErrorKind::Interrupted`] for the
/// signal.
pub fn wait_change_unless_ending(
    pid: Pid,
    skipped: Option<i32>,
) -> io::Result<Option<(Pid, WaitStatus)>> {
    sleep_until(|| match wait_change(Some(pid), Wait::Poll) {
        Ok(None) => ending_signal_except(skipped).map(|_| Err(io::ErrorKind::Interrupted.into())),
        found => Some(found),
    })
}

/// Sleeps until `look` finds something, which is looked for again whenever a child changes
/// state or a signal comes. None of these goes unseen: signals are held back while it looks,
/// and let in only while the process sleeps.
fn sleep_until<T>(mut look: impl FnMut() -> Option<T>) -> T {
    let children = ChildSignal::hold();
    loop {
        if let Some(found) = look() {
            return found;
        }
        // SAFETY: the set is valid. The signals that were held back since they were
        // blocked arrive now, and end the sleep at once.
        unsafe { libc::sigsuspend(&raw const children.sleeping) };
    }
}

/// Whether the signal for a child came while a [`ChildSignal`] had a handler for it.
static CHILD_CHANGED: AtomicBool = AtomicBool::new(false);

/// While this is there, signals are held back, and a child that changes state ends a sleep
/// that lets in the signals of `sleeping`. All is as before when it is dropped.
struct ChildSignal {
    before: Option<libc::sigaction>,
    mask: SignalMask,
    sleeping: libc::sigset_t,
}

impl ChildSignal {
    fn hold() -> Self {
        extern "C" fn wake(_signal: c_int) {
            CHILD_CHANGED.store(true, Ordering::Relaxed);
        }
        let handler: extern "C" fn(c_int) = wake;
        let mask = block_signals();
        // SAFETY: all-zero values are valid for sigaction to fill in or to read as "no flags
        // and an empty mask"; the handler only stores to an atomic, which is
        // async-signal-safe; the pointers are valid for the calls. A signal for a child that
        // is ignored, as it is unless a trap is set for it, would not end the sleep: it is
        // given a handler for as long as this is there.
        let before = unsafe {
            let mut before: libc::sigaction = std::mem::zeroed();
            libc::sigaction(libc::SIGCHLD, std::ptr::null(), &raw mut before);
            let unhandled =
                before.sa_sigaction == libc::SIG_DFL || before.sa_sigaction == libc::SIG_IGN;
            unhandled.then(|| {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = handler as libc::sighandler_t;
                libc::sigemptyset(&raw mut action.sa_mask);
                libc::sigaction(libc::SIGCHLD, &raw const action, std::ptr::null_mut());
                before
            })
        };
        let mut sleeping = mask.0;
        // SAFETY: the set is valid. Whatever the shell was started with, the sleep ends when
        // a child changes state.
        unsafe { libc::sigdelset(&raw mut sleeping, libc::SIGCHLD) };
        ChildSignal {
            before,
            mask,
            sleeping,
        }
    }
}

impl Drop for ChildSignal {
    fn drop(&mut self) {
        if let Some(before) = &self.before {
            // SAFETY: `before` is what sigaction filled in.
            unsafe { libc::sigaction(libc::SIGCHLD, before, std::ptr::null_mut()) };
        }
        restore_signals(&self.mask);
    }
}

/// Reads from `fd` into `buffer` once and returns how many bytes arrived; zero is the end.
///
/// Unlike [`read`], this does not go on reading when a signal handler runs.
///
/// # Errors
///
/// Returns the system's error; its kind is [`io::ErrorKind::Interrupted`] when a signal was
/// caught before any byte arrived.
pub fn read_once(fd: Fd, buffer: &mut [u8]) -> io::Result<usize> {
    if may_give_up() {
        read_unless(fd, buffer, gives_up)
    } else {
        read_now(fd, buffer)
    }
}

/// Reads from `fd` like [`read_once`], for a file that is stored: reading that never waits, so
/// it is enough to look for a signal caught by [`catch_ending`] first.
///
/// # Errors
///
/// Returns the system's error, or one of the kind [`io::ErrorKind::Interrupted`] for such a
/// signal.
pub fn read_stored(fd: Fd, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        if ending_signal().is_some() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match read_now(fd, buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

fn read_now(fd: Fd, buffer: &mut [u8]) -> io::Result<usize> {
    // SAFETY: the pointer and the length describe `buffer`, which is valid for writes.
    let count = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    usize::try_from(count).map_err(|_| io::Error::last_os_error())
}

/// Reads what `fd` has, or waits until it has something. A signal that makes `stops` hold, which
/// is one that waits are given up for, never goes unseen, also if it comes just before the wait.
fn read_unless(fd: Fd, buffer: &mut [u8], stops: fn() -> bool) -> io::Result<usize> {
    if stops() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let part = libc::iovec {
        iov_base: buffer.as_mut_ptr().cast(),
        iov_len: buffer.len(),
    };
    // Asked for without waiting first: input that is there takes no more than this one call.
    // SAFETY: `part` describes `buffer`, which is valid for writes, and is the only one. The
    // offset -1 stands for the position of the file.
    let count = unsafe { libc::preadv2(fd, &raw const part, 1, -1, libc::RWF_NOWAIT) };
    if let Ok(count) = usize::try_from(count) {
        return Ok(count);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::EBADF) {
        return Err(error);
    }
    // Only reading from a terminal stops a process in the background, waiting does not. The
    // shell whose waits the interrupt key ends has the terminal.
    if !is_terminal(fd) || INTERRUPTS_END_WAITS.load(Ordering::Relaxed) {
        let mut polled = [libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        }];
        poll_unless(&mut polled, None, stops)?;
    }
    // This may wait all the same. A terminal throws away what was typed when the interrupt key
    // is hit, and can say that there is something while it does; or somebody else reads it
    // first. A terminal cannot be read without waiting unless everybody who has it open does.
    let _repeating = SignalRepeat::start();
    if stops() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    #[cfg(test)]
    tests::between_look_and_wait();
    read_now(fd, buffer)
}

/// Waits like poll, but fails with an error of the kind [`io::ErrorKind::Interrupted`] also for
/// a signal that made `stops` hold before the wait: signals are held back while it is looked
/// for, and let in only during the wait.
fn poll_unless(
    polled: &mut [libc::pollfd],
    timeout: Option<std::time::Duration>,
    stops: fn() -> bool,
) -> io::Result<()> {
    let mask = block_signals();
    let result = if stops() {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        poll_with(polled, timeout, &mask.0)
    };
    restore_signals(&mask);
    result
}

/// Waits like poll, with the signals of `mask` blocked meanwhile and no others.
fn poll_with(
    polled: &mut [libc::pollfd],
    timeout: Option<std::time::Duration>,
    mask: &libc::sigset_t,
) -> io::Result<()> {
    let timeout = timeout.map(|timeout| libc::timespec {
        tv_sec: libc::time_t::try_from(timeout.as_secs()).unwrap_or(libc::time_t::MAX),
        tv_nsec: timeout.subsec_nanos().into(),
    });
    let timeout = timeout
        .as_ref()
        .map_or(std::ptr::null(), std::ptr::from_ref);
    let count = libc::nfds_t::try_from(polled.len()).expect("a handful of descriptors");
    // SAFETY: the pointer and the count describe `polled`, which ppoll fills in place; the
    // time is null or valid for the call, and so is the set.
    check(unsafe { libc::ppoll(polled.as_mut_ptr(), count, timeout, mask) }).map(drop)
}

/// How a terminal treats what is typed and what is written.
#[derive(Clone, Copy)]
pub struct TerminalModes(libc::termios);

impl std::fmt::Debug for TerminalModes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TerminalModes")
    }
}

impl TerminalModes {
    /// These modes changed for a line editor: every key arrives at once and unechoed, and
    /// the keys that send signals or stop the output arrive as bytes. Output is still
    /// processed, so a line feed returns the carriage too.
    #[must_use]
    pub fn for_editing(&self) -> Self {
        let mut modes = self.0;
        modes.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        modes.c_iflag &= !(libc::IXON | libc::ICRNL | libc::INLCR | libc::IGNCR | libc::ISTRIP);
        modes.c_cc[libc::VMIN] = 1;
        modes.c_cc[libc::VTIME] = 0;
        TerminalModes(modes)
    }

    /// These modes, but what is typed is not shown.
    #[must_use]
    pub fn without_echo(&self) -> Self {
        let mut modes = self.0;
        modes.c_lflag &= !libc::ECHO;
        TerminalModes(modes)
    }

    /// These modes, but every key arrives at once and not only with the end of its line.
    #[must_use]
    pub fn key_by_key(&self) -> Self {
        let mut modes = self.0;
        modes.c_lflag &= !libc::ICANON;
        modes.c_cc[libc::VMIN] = 1;
        modes.c_cc[libc::VTIME] = 0;
        TerminalModes(modes)
    }

    /// These modes with the keys that send signals sending them again: for code that runs
    /// between two keys of a line editor and that the interrupt key is to stop.
    #[must_use]
    pub fn with_signals(&self) -> Self {
        let mut modes = self.0;
        modes.c_lflag |= libc::ISIG;
        TerminalModes(modes)
    }
}

/// The modes of the terminal `fd`.
///
/// # Errors
///
/// Returns the system's error, such as `ENOTTY`.
pub fn terminal_modes(fd: Fd) -> io::Result<TerminalModes> {
    // SAFETY: an all-zero termios is a valid value for tcgetattr to overwrite.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `modes` is a valid place for tcgetattr to write to.
    check(unsafe { libc::tcgetattr(fd, &raw mut modes) })?;
    Ok(TerminalModes(modes))
}

/// Sets the modes of the terminal `fd`, once the output written so far has been sent.
///
/// # Errors
///
/// Returns the system's error, such as `ENOTTY`.
pub fn set_terminal_modes(fd: Fd, modes: &TerminalModes) -> io::Result<()> {
    // SAFETY: the pointer is to a valid termios.
    retry(|| check(unsafe { libc::tcsetattr(fd, libc::TCSADRAIN, &raw const modes.0) })).map(|_| ())
}

/// The size of the terminal `fd` in columns and rows, if it has one.
#[must_use]
pub fn terminal_size(fd: Fd) -> Option<(u16, u16)> {
    // SAFETY: an all-zero winsize is a valid value for the request to overwrite.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: TIOCGWINSZ writes a winsize through the pointer, which is valid.
    let done = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &raw mut size) };
    (done == 0 && size.ws_col > 0 && size.ws_row > 0).then_some((size.ws_col, size.ws_row))
}

/// Waits until one of `fds` has something to read, or until `timeout` has passed. Returns,
/// for each descriptor, whether it is ready; a descriptor that was closed at its other end
/// counts as ready, since reading it then returns at once.
///
/// # Errors
///
/// Returns the system's error. One of the kind `Interrupted` means a signal arrived first.
///
/// # Panics
///
/// Panics if `fds` has more descriptors than the system can count, which no caller has.
pub fn wait_readable(fds: &[Fd], timeout: Option<std::time::Duration>) -> io::Result<Vec<bool>> {
    let mut polled = readable(fds);
    if may_give_up() {
        poll_unless(&mut polled, timeout, gives_up)?;
        return Ok(polled.iter().map(|entry| entry.revents != 0).collect());
    }
    // Rounded up: a wait that ends before its time is asked for again, in a tight loop.
    let wait = timeout.map_or(-1, |timeout| {
        c_int::try_from(timeout.as_micros().div_ceil(1000)).unwrap_or(c_int::MAX)
    });
    let count = libc::nfds_t::try_from(polled.len()).expect("a handful of descriptors");
    // SAFETY: the pointer and the count describe `polled`, which poll fills in place.
    check(unsafe { libc::poll(polled.as_mut_ptr(), count, wait) })?;
    Ok(polled.iter().map(|entry| entry.revents != 0).collect())
}

/// Waits as [`wait_readable`] does, and calls `collect` first and whenever a child changes
/// state meanwhile. It is to collect the children that have ended, and to return whether there
/// are others to wait for; if there are none, this is no different from [`wait_readable`].
///
/// Signals are held back while `collect` runs.
///
/// # Errors
///
/// Returns the system's error. One of the kind `Interrupted` means that a signal arrived
/// first, other than the one for a child.
///
/// # Panics
///
/// Panics if `fds` has more descriptors than the system can count, which no caller has.
pub fn wait_readable_collecting(
    fds: &[Fd],
    timeout: Option<std::time::Duration>,
    collect: &mut dyn FnMut() -> bool,
) -> io::Result<Vec<bool>> {
    // Most of the time there is no child, and nothing more to do for it.
    if !collect() {
        return wait_readable(fds, timeout);
    }
    let end = timeout.map(|timeout| Instant::now() + timeout);
    loop {
        // However many children end, the wait takes no longer for it.
        let left = end.map(|end| end.saturating_duration_since(Instant::now()));
        let children = ChildSignal::hold();
        CHILD_CHANGED.store(false, Ordering::Relaxed);
        if !collect() {
            drop(children);
            return wait_readable(fds, left);
        }
        if gives_up() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut polled = readable(fds);
        match poll_with(&mut polled, left, &children.sleeping) {
            Ok(()) => return Ok(polled.iter().map(|entry| entry.revents != 0).collect()),
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted
                    && CHILD_CHANGED.load(Ordering::Relaxed)
                    && pending_signal().is_none() => {}
            Err(error) => return Err(error),
        }
    }
}

/// What poll is to look for to find out which of `fds` can be read.
fn readable(fds: &[Fd]) -> Vec<libc::pollfd> {
    let entry = |&fd: &Fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    fds.iter().map(entry).collect()
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    std::thread_local! {
        /// What happens when a call has just looked for signals and is about to wait.
        static MEANWHILE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
    }

    /// Called between a look for signals and the wait after it.
    pub(super) fn between_look_and_wait() {
        if let Some(happens) = MEANWHILE.take() {
            happens();
        }
    }

    fn hit_key() {
        // SAFETY: raise has no preconditions. The signal is handled before it returns.
        unsafe { libc::raise(SIGINT) };
    }

    /// Only one test at a time can say what becomes of signals.
    static SIGNALS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_signal_right_before_a_terminal_is_read_ends_that() {
        let _alone = SIGNALS.lock().expect("no test panicked");
        let (mut keyboard, mut terminal) = (-1, -1);
        // SAFETY: the first two pointers are valid places for a descriptor each, and the others
        // may be null.
        check(unsafe {
            libc::openpty(
                &raw mut keyboard,
                &raw mut terminal,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        })
        .expect("a terminal");
        write_all(keyboard, b"typed\n").expect("the terminal takes keys");
        // Not to wait for ever if the signal is lost.
        let (done, ended) = std::sync::mpsc::channel::<()>();
        let helper = std::thread::spawn(move || {
            let limit = std::time::Duration::from_secs(5);
            if ended.recv_timeout(limit).is_err() {
                write_all(keyboard, b"late\n").expect("the terminal takes keys");
            }
        });
        let before = handler_of(SIGINT);
        catch_signal(SIGINT).expect("the signal can be caught");
        set_interrupts(Interrupts::EndWaits);
        // The key throws away what was typed, so there was something to read and is not now.
        MEANWHILE.set(Some(Box::new(move || {
            // SAFETY: tcflush takes integers and no pointers.
            unsafe { libc::tcflush(terminal, libc::TCIFLUSH) };
            hit_key();
        })));
        let mut buffer = [0; 16];
        let read = read_once(terminal, &mut buffer);
        set_interrupts(Interrupts::AreNoted);
        let _ = done.send(());
        helper.join().expect("no panic");
        assert!(MEANWHILE.take().is_none(), "the terminal was not read");
        assert!(is_pending(SIGINT));
        forget_pending(SIGINT);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!is_pending(SIGINT));
        set_handler(SIGINT, &before);
        close(terminal);
        close(keyboard);
        let error = read.expect_err("nothing was left to read");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn descriptors_that_are_not_open_are_left_out() {
        let (from, to) = pipe().expect("a pipe is made");
        let from = dup_above(from, 200).expect("there is room");
        assert!(open_among::<8>(from..from + 1).eq([from]));
        close(from);
        assert_eq!(open_among::<8>(from..from + 1).count(), 0);
        close(to);
    }

    #[test]
    fn a_look_into_a_pipe_takes_nothing_and_leaves_nothing_behind() {
        let _alone = SIGNALS.lock().expect("no test panicked");
        let (from, to) = pipe().expect("a pipe is made");
        let through = pipe().expect("a pipe is made");
        let mut seen = [0; 8];
        let empty = peek(from, through, &mut seen).expect_err("there is nothing");
        assert_eq!(empty.kind(), io::ErrorKind::WouldBlock);
        write_all(to, b"some words").expect("there is room");
        for _ in 0..2 {
            assert_eq!(peek(from, through, &mut seen).expect("a look"), 8);
            assert_eq!(&seen, b"some wor");
        }
        let left = wait_readable(&[through.0], Some(std::time::Duration::ZERO));
        assert_eq!(left.expect("it is open"), [false]);
        close(to);
        let mut all = [0; 16];
        assert_eq!(read(from, &mut all).expect("it is open"), 10);
        assert_eq!(&all[..10], b"some words");
        // The child of another test may have the end to write to for a moment.
        let start = std::time::Instant::now();
        let end = loop {
            match peek(from, through, &mut seen) {
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        && start.elapsed() < std::time::Duration::from_secs(5) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                end => break end,
            }
        };
        assert_eq!(end.expect("a look at the end"), 0);
        [from, through.0, through.1].into_iter().for_each(close);
    }

    #[test]
    fn a_signal_right_before_an_open_waits_ends_that() {
        let _alone = SIGNALS.lock().expect("no test panicked");
        let path = std::env::temp_dir().join(format!("ponsh-sys-pipe-{}", pid()));
        let name = CString::new(path.as_os_str().as_encoded_bytes()).expect("a path has no NUL");
        // SAFETY: `name` is a NUL-terminated string that outlives the call.
        check(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }).expect("a pipe with a name");
        // Not to wait for ever if the signal is lost.
        let (done, ended) = std::sync::mpsc::channel::<()>();
        let helper = std::thread::spawn({
            let name = name.clone();
            move || {
                if ended
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .is_err()
                {
                    open(&name, OpenMode::ReadWrite)
                        .map(close)
                        .expect("the other end");
                }
            }
        });
        let before = handler_of(SIGINT);
        catch_signal(SIGINT).expect("the signal can be caught");
        set_interrupts(Interrupts::EndWaits);
        MEANWHILE.set(Some(Box::new(hit_key)));
        let opened = open(&name, OpenMode::Read);
        set_interrupts(Interrupts::AreNoted);
        let _ = done.send(());
        helper.join().expect("no panic");
        // It is there once, and does not come again.
        assert!(is_pending(SIGINT));
        forget_pending(SIGINT);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!is_pending(SIGINT));
        set_handler(SIGINT, &before);
        std::fs::remove_file(&path).expect("it is there");
        let error = opened.expect_err("nobody opened the other end");
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    fn handler_of(signal: i32) -> libc::sigaction {
        // SAFETY: an all-zero sigaction is a valid value to fill in, and a null pointer
        // changes nothing.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &raw mut action);
            action
        }
    }

    fn set_handler(signal: i32, action: &libc::sigaction) {
        // SAFETY: `action` came from the system.
        unsafe { libc::sigaction(signal, action, std::ptr::null_mut()) };
    }

    #[test]
    fn a_pipe_carries_bytes_from_its_write_end_to_its_read_end() {
        let (reader, writer) = pipe().expect("a pipe");
        write_all(writer, b"hello").expect("writing to the pipe");
        close(writer);
        let mut buffer = [0; 16];
        let count = read(reader, &mut buffer).expect("reading from the pipe");
        assert_eq!(&buffer[..count], b"hello");
        assert_eq!(read(reader, &mut buffer).expect("reading at the end"), 0);
        close(reader);
    }

    #[test]
    fn a_child_reports_its_exit_status() {
        match fork().expect("a child process") {
            Fork::Child => exit(7),
            Fork::Parent(child) => {
                assert_eq!(
                    wait(child).expect("the child's status"),
                    WaitStatus::Exited(7)
                );
            }
        }
    }

    #[test]
    fn strings_are_cut_at_a_nul_and_come_back_in_order() {
        let mut strings = Strings::new();
        assert!(strings.is_empty());
        strings.push(&[b"NAME", b"=", b"value"]);
        strings.push(&[b""]);
        strings.push(&[b"cut\0here", b"gone"]);
        assert_eq!(strings.len(), 3);
        let all: Vec<&[u8]> = strings.slices().collect();
        assert_eq!(all, [b"NAME=value".as_slice(), b"", b"cut"]);
    }

    #[test]
    fn a_spawned_program_gets_its_arguments_and_environment() {
        let script = b"test \"$1 $GREETING\" = 'one hello' && exit 3";
        let mut args = Strings::new();
        for arg in [b"sh".as_slice(), b"-c", script, b"sh", b"one"] {
            args.push(&[arg]);
        }
        let mut env = Strings::new();
        env.push(&[b"GREETING", b"=", b"hello"]);
        let child = spawn(c"/bin/sh", &args, &env, &Setup::default()).expect("a child process");
        assert_eq!(wait(child).expect("its status"), WaitStatus::Exited(3));
    }

    #[test]
    fn spawning_reports_why_a_program_does_not_start() {
        let mut args = Strings::new();
        args.push(&[b"nothing"]);
        let error = spawn(
            c"/nonexistent/program",
            &args,
            &Strings::new(),
            &Setup::default(),
        );
        let error = error.expect_err("no such program");
        assert_eq!(error.error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_regex_reports_its_groups() {
        let regex = Regex::new(
            c"^([a-z]+)-([0-9]+)?[()]$",
            Case::Sensitive,
            Encoding::Bytes,
        )
        .expect("valid");
        let groups = regex.captures(c"abc-(").expect("matches");
        assert_eq!(groups, [Some((0, 5)), Some((0, 3)), None]);
        assert!(regex.captures(c"abc").is_none());
        assert!(Regex::new(c"(", Case::Sensitive, Encoding::Bytes).is_none());
    }

    #[test]
    fn a_regex_takes_the_characters_it_was_compiled_for() {
        let compile = |encoding| Regex::new(c"^(.)", Case::Sensitive, encoding).expect("valid");
        let bytes = compile(Encoding::Bytes);
        let utf8 = compile(Encoding::Utf8);
        let first = |regex: &Regex| regex.captures(c"\u{3042}").expect("matches")[1];
        // A system without a locale for UTF-8 has only bytes.
        let width = if locale::utf8().is_some() { 3 } else { 1 };
        for _ in 0..2 {
            assert_eq!(first(&bytes), Some((0, 1)));
            assert_eq!(first(&utf8), Some((0, width)));
        }
    }

    #[test]
    fn signals_have_names_and_numbers() {
        assert_eq!(signal_number("sigterm"), Some(15));
        assert_eq!(signal_name(2), Some("INT"));
    }

    #[test]
    fn a_saved_descriptor_is_out_of_the_way_and_closes() {
        let (reader, writer) = pipe().expect("a pipe");
        let saved = dup_above(reader, 10).expect("a copy of the read end");
        assert!(saved >= 10, "copy {saved} is in the range scripts use");
        close(saved);
        assert!(!is_open(saved));
        close(reader);
        close(writer);
    }

    #[test]
    fn children_that_change_state_do_not_make_a_wait_longer() {
        let _alone = SIGNALS.lock().expect("no test panicked");
        let (reader, writer) = pipe().expect("a pipe");
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        // SAFETY: pthread_self has no preconditions.
        let waiting = unsafe { libc::pthread_self() };
        let helper = std::thread::spawn({
            let stop = std::sync::Arc::clone(&stop);
            move || {
                for _ in 0..200 {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    // SAFETY: the thread runs until it has joined this one.
                    unsafe { libc::pthread_kill(waiting, libc::SIGCHLD) };
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        });
        let begun = Instant::now();
        let limit = std::time::Duration::from_millis(200);
        let mut looks = 0;
        let ready = wait_readable_collecting(&[reader], Some(limit), &mut || {
            looks += 1;
            true
        });
        let took = begun.elapsed();
        stop.store(true, Ordering::Relaxed);
        helper.join().expect("the helper ends");
        close(reader);
        close(writer);
        assert_eq!(ready.expect("no other signal comes"), [false]);
        assert!(looks > 2, "the signal ended no wait: {looks} looks");
        assert!(took >= limit, "gave up after {took:?}");
        // The signals go on for four seconds.
        assert!(took < limit * 10, "waited for {took:?}");
    }
}
