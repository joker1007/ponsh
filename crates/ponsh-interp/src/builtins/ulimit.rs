//! The `ulimit` builtin: the limits the system sets on what the shell and its commands use.

use std::fmt::Write as _;

use ponsh_sys::Resource;

use super::{print, usage};
use crate::shell::{Exec, Shell};
use crate::util::{Bytes, describe, lossy};

/// A limit that `ulimit` knows.
struct Limit {
    option: char,
    /// `None` for the size of a pipe, which is fixed.
    resource: Option<Resource>,
    description: &'static str,
    /// What the values are counted in, for the listing.
    unit: &'static str,
    /// How many of what the system counts make one of the unit.
    scale: u64,
}

const fn limit(
    option: char,
    resource: Resource,
    description: &'static str,
    unit: &'static str,
    scale: u64,
) -> Limit {
    Limit {
        option,
        resource: Some(resource),
        description,
        unit,
        scale,
    }
}

/// The limits in the order bash lists them.
const LIMITS: &[Limit] = &[
    limit(
        'R',
        Resource::RealtimeTime,
        "real-time non-blocking time",
        "microseconds",
        1,
    ),
    limit('c', Resource::Core, "core file size", "blocks", 1024),
    limit('d', Resource::Data, "data seg size", "kbytes", 1024),
    limit('e', Resource::Nice, "scheduling priority", "", 1),
    limit('f', Resource::FileSize, "file size", "blocks", 1024),
    limit('i', Resource::PendingSignals, "pending signals", "", 1),
    limit(
        'l',
        Resource::LockedMemory,
        "max locked memory",
        "kbytes",
        1024,
    ),
    limit(
        'm',
        Resource::ResidentSet,
        "max memory size",
        "kbytes",
        1024,
    ),
    limit('n', Resource::OpenFiles, "open files", "", 1),
    Limit {
        option: 'p',
        resource: None,
        description: "pipe size",
        unit: "512 bytes",
        scale: 1,
    },
    limit(
        'q',
        Resource::MessageQueue,
        "POSIX message queues",
        "bytes",
        1,
    ),
    limit('r', Resource::RealtimePriority, "real-time priority", "", 1),
    limit('s', Resource::Stack, "stack size", "kbytes", 1024),
    limit('t', Resource::CpuTime, "cpu time", "seconds", 1),
    limit('u', Resource::Processes, "max user processes", "", 1),
    limit(
        'v',
        Resource::AddressSpace,
        "virtual memory",
        "kbytes",
        1024,
    ),
    limit('x', Resource::Locks, "file locks", "", 1),
];

/// Where the size of files is in [`LIMITS`]: the limit that is meant when none is named.
const FILE_SIZE: usize = 4;

/// The size of a pipe that can be written in one piece, in blocks of 512 bytes.
const PIPE_BLOCKS: u64 = 8;

/// Which of the two limits of a resource are meant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    /// Neither was asked for: the soft one is shown and both are set.
    Unsaid,
    Soft,
    Hard,
    Both,
}

impl Limit {
    /// The soft and the hard limit, in the unit of the listing.
    fn values(&self) -> std::io::Result<(Option<u64>, Option<u64>)> {
        let Some(resource) = self.resource else {
            return Ok((Some(PIPE_BLOCKS), Some(PIPE_BLOCKS)));
        };
        let (soft, hard) = ponsh_sys::resource_limit(resource)?;
        let scaled = |value: Option<u64>| value.map(|value| value / self.scale);
        Ok((scaled(soft), scaled(hard)))
    }

    /// The limit as `ulimit` prints it.
    fn shown(&self, which: Which) -> std::io::Result<String> {
        let (soft, hard) = self.values()?;
        let value = if which == Which::Hard { hard } else { soft };
        Ok(value.map_or_else(|| "unlimited".to_owned(), |value| value.to_string()))
    }

    /// The start of the line for the limit in a listing.
    fn label(&self) -> String {
        let unit = if self.unit.is_empty() {
            format!("(-{}) ", self.option)
        } else {
            format!("({}, -{}) ", self.unit, self.option)
        };
        format!("{:<20} {unit:>20}", self.description)
    }
}

/// What the arguments of `ulimit` ask for.
struct Request {
    which: Which,
    /// `-a`: every limit is listed.
    all: bool,
    /// The limits that were named, each with the value to set it to, if one follows.
    named: Vec<(&'static Limit, Option<String>)>,
}

/// Reads the arguments; the error is an option that `ulimit` does not have.
fn request(args: &[Bytes]) -> Result<Request, char> {
    let mut request = Request {
        which: Which::Unsaid,
        all: false,
        named: Vec::new(),
    };
    let mut words = args.iter().map(|arg| lossy(arg).into_owned()).peekable();
    while let Some(word) = words.next() {
        let options = word.strip_prefix('-').filter(|options| !options.is_empty());
        let Some(options) = options else {
            // A value with no option before it is for the size of files.
            request.named.push((&LIMITS[FILE_SIZE], Some(word)));
            continue;
        };
        for option in options.chars() {
            match (option, request.which) {
                ('S', Which::Hard) | ('H', Which::Soft) => request.which = Which::Both,
                ('S', _) => request.which = Which::Soft,
                ('H', _) => request.which = Which::Hard,
                ('a', _) => request.all = true,
                _ => {
                    let limit = LIMITS.iter().find(|limit| limit.option == option);
                    request.named.push((limit.ok_or(option)?, None));
                }
            }
        }
        // A word that is no option is the value for the last limit named before it.
        if let Some(last) = request.named.last_mut()
            && last.1.is_none()
            && words.peek().is_some_and(|next| !next.starts_with('-'))
        {
            last.1 = words.next();
        }
    }
    if request.named.is_empty() {
        request.named.push((&LIMITS[FILE_SIZE], None));
    }
    Ok(request)
}

/// Sets `limit` to `value`: a number in the unit of the listing, `unlimited`, `soft` or
/// `hard`. The error is the message to report.
fn set(limit: &Limit, value: &str, which: Which) -> Result<(), String> {
    let failed = |what: &str, error: &std::io::Error| {
        format!("{}: {what}: {}", limit.description, describe(error))
    };
    let Some(resource) = limit.resource else {
        let fixed = std::io::Error::from(std::io::ErrorKind::InvalidInput);
        return Err(failed("cannot modify limit", &fixed));
    };
    let (soft, hard) =
        ponsh_sys::resource_limit(resource).map_err(|error| failed("cannot get limit", &error))?;
    let wanted = match value {
        "unlimited" => None,
        "soft" => soft,
        "hard" => hard,
        number => {
            let number: u64 = number
                .parse()
                .map_err(|_| format!("{number}: invalid number"))?;
            Some(number.saturating_mul(limit.scale))
        }
    };
    let (soft, hard) = match which {
        Which::Soft => (wanted, hard),
        Which::Hard => (soft, wanted),
        Which::Unsaid | Which::Both => (wanted, wanted),
    };
    ponsh_sys::set_resource_limit(resource, soft, hard)
        .map_err(|error| failed("cannot modify limit", &error))
}

/// `ulimit [-SHa] [-bcdefiklmnpqrstuvxPRT] [limit]`.
pub(super) fn ulimit(shell: &mut Shell, args: &[Bytes]) -> Exec<i32> {
    let request = match request(&args[1..]) {
        Ok(request) => request,
        Err(option) => {
            shell.report(format_args!("ulimit: -{option}: invalid option"));
            // The line is the one bash prints, with the options that only other systems have.
            return usage(
                shell,
                args,
                "usage: ulimit [-SHabcdefiklmnpqrstuvxPRT] [limit]",
            );
        }
    };
    let listed = request.all || request.named.len() > 1;
    let named = if request.all {
        LIMITS.iter().map(|limit| (limit, None)).collect()
    } else {
        request.named
    };
    let mut out = String::new();
    for (limit, value) in named {
        let done = match value {
            Some(value) => set(limit, &value, request.which),
            None => match limit.shown(request.which) {
                Ok(value) => {
                    let label = if listed { limit.label() } else { String::new() };
                    let _ = writeln!(out, "{label}{value}");
                    Ok(())
                }
                Err(error) => Err(format!(
                    "{}: cannot get limit: {}",
                    limit.description,
                    describe(&error)
                )),
            },
        };
        if let Err(message) = done {
            print(shell, out.as_bytes());
            shell.report(format_args!("ulimit: {message}"));
            return Ok(1);
        }
    }
    Ok(print(shell, out.as_bytes()))
}
