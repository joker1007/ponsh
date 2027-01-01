//! Starting a program with the `posix_spawn` of the C library, where `start.rs` does not work.
//!
//! The suspend key can stop the new process before it has become the program, and then nothing
//! but the death of that process ends the call.

use std::ffi::{CStr, c_int};
use std::io;

use crate::{NotStarted, Pid, Setup, Strings};

/// Turns what a function of the `posix_spawn` family returns into a result.
fn spawned(error: c_int) -> io::Result<()> {
    match error {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

/// The attributes of a program to start, which are destroyed with this.
struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    /// Those that `setup` asks for, or `None` if it asks for none.
    fn of(setup: &Setup) -> io::Result<Option<Self>> {
        if setup.defaults.is_empty() && setup.group.is_none() {
            return Ok(None);
        }
        let mut flags = 0;
        // SAFETY: the attributes and the set of signals are plain data, for which all zeros
        // is a value, and each is initialized by its function before anything reads it.
        // Every pointer is to a value that lives through the call it is passed to.
        unsafe {
            let mut attributes: libc::posix_spawnattr_t = std::mem::zeroed();
            spawned(libc::posix_spawnattr_init(&raw mut attributes))?;
            let mut attributes = Attributes(attributes);
            if !setup.defaults.is_empty() {
                let mut signals: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&raw mut signals);
                for &signal in setup.defaults {
                    let added = libc::sigaddset(&raw mut signals, signal);
                    debug_assert_eq!(added, 0, "{signal} is no signal");
                }
                spawned(libc::posix_spawnattr_setsigdefault(
                    &raw mut attributes.0,
                    &raw const signals,
                ))?;
                flags |= libc::POSIX_SPAWN_SETSIGDEF;
            }
            if let Some(group) = setup.group {
                spawned(libc::posix_spawnattr_setpgroup(
                    &raw mut attributes.0,
                    group,
                ))?;
                flags |= libc::POSIX_SPAWN_SETPGROUP;
            }
            let flags = libc::c_short::try_from(flags).map_err(|_| io::ErrorKind::InvalidInput)?;
            spawned(libc::posix_spawnattr_setflags(&raw mut attributes.0, flags))?;
            Ok(Some(attributes))
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the attributes were initialized, and are not used again.
        unsafe {
            libc::posix_spawnattr_destroy(&raw mut self.0);
        }
    }
}

/// Starts a program as [`crate::spawn`] does, unless it is to get the terminal or to have a signal
/// ignored, which the C library cannot do: that is an error, after which the caller copies itself.
pub(crate) fn spawn(
    path: &CStr,
    args: &Strings,
    env: &Strings,
    setup: &Setup,
) -> Result<Pid, NotStarted> {
    if setup.terminal.is_some() || !setup.ignored.is_empty() {
        return Err(NotStarted::from(io::Error::from(
            io::ErrorKind::Unsupported,
        )));
    }
    let (arguments, environment) = (args.pointers(), env.pointers());
    let attributes = Attributes::of(setup)?;
    let mut pid: Pid = 0;
    // SAFETY: `pid` is a valid place to write to. `path` and every element of both arrays
    // are NUL-terminated strings that outlive the call, and both arrays end in a null
    // pointer; posix_spawn does not write through them, though its signature says `*mut`.
    // The attributes are initialized and live until after the call; a null pointer for them
    // or for the file actions asks for none.
    let error = unsafe {
        libc::posix_spawn(
            &raw mut pid,
            path.as_ptr(),
            std::ptr::null(),
            attributes
                .as_ref()
                .map_or(std::ptr::null(), |attributes| &raw const attributes.0),
            arguments.as_ptr().cast::<*mut libc::c_char>(),
            environment.as_ptr().cast::<*mut libc::c_char>(),
        )
    };
    spawned(error)?;
    Ok(pid)
}
