//! The one locale of the C library that the shell uses, for functions that take the
//! characters of a text from the locale.

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::sync::OnceLock;

/// The names to try. The first is part of current C libraries. The empty one stands for what
/// the environment names, and the last is there for old systems.
const NAMES: [&CStr; 3] = [c"C.UTF-8", c"", c"en_US.UTF-8"];

/// A locale whose characters are those of UTF-8. All else in it, such as the order of
/// letters, is as in the locale `C`.
#[derive(Debug)]
pub(crate) struct Locale(libc::locale_t);

// SAFETY: the C library does not change a locale once it is made, and this one is never
// freed, so any thread may use it at any time.
unsafe impl Send for Locale {}
// SAFETY: as above.
unsafe impl Sync for Locale {}

/// The locale for UTF-8, or `None` if there is none to be had.
///
/// It is looked for when first asked for, as that reads files, and what was found is
/// remembered, also that the system has none. A failure that may pass, such as for want of a
/// descriptor, is not: the next call tries again.
pub(crate) fn utf8() -> Option<&'static Locale> {
    static UTF8: OnceLock<Option<Locale>> = OnceLock::new();
    if let Some(known) = UTF8.get() {
        return known.as_ref();
    }
    let found = find_utf8().ok()?;
    UTF8.get_or_init(|| found).as_ref()
}

/// The first of [`NAMES`] that the system has; `Ok(None)` if it has none of them.
///
/// # Errors
///
/// If none was found and any of them could not be looked for.
fn find_utf8() -> io::Result<Option<Locale>> {
    can_open_files()?;
    let mut failure = None;
    for name in NAMES {
        match Locale::new(name) {
            Ok(None) => {}
            Ok(found) => return Ok(found),
            Err(error) => failure = Some(error),
        }
    }
    failure.map_or(Ok(None), Err)
}

/// Whether a file can be opened now, as far as descriptors and memory go.
///
/// This must be known before the C library looks for a locale: glibc calls a locale whose
/// files it could not open missing (`ENOENT`), whatever the reason was, and never tries
/// those files again.
fn can_open_files() -> io::Result<()> {
    match File::open("/") {
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(libc::EMFILE | libc::ENFILE | libc::ENOMEM)
            ) =>
        {
            Err(error)
        }
        _ => Ok(()),
    }
}

impl Locale {
    /// The locale `name`, or `None` if the system does not have it or its characters are not
    /// those of UTF-8.
    ///
    /// # Errors
    ///
    /// If it could not be made for another reason.
    fn new(name: &CStr) -> io::Result<Option<Self>> {
        // SAFETY: `name` is NUL-terminated, and a null base stands for the locale `C`.
        let locale =
            unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
        if locale.is_null() {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::NotFound => Ok(None),
                _ => Err(error),
            };
        }
        // SAFETY: `locale` is a valid locale, and the answer is a NUL-terminated string, which
        // is not kept.
        let encoding = unsafe { CStr::from_ptr(libc::nl_langinfo_l(libc::CODESET, locale)) };
        if encoding.to_bytes() == b"UTF-8" {
            return Ok(Some(Locale(locale)));
        }
        // SAFETY: `locale` came from newlocale, and nothing uses it.
        unsafe { libc::freelocale(locale) };
        Ok(None)
    }

    /// Makes this the locale of the calling thread until the result is dropped. The other
    /// threads keep theirs.
    pub(crate) fn enter(&'static self) -> Entered {
        // SAFETY: the locale is valid, and stays so, as it is never freed.
        let before = unsafe { libc::uselocale(self.0) };
        Entered {
            before,
            _of_this_thread: PhantomData,
        }
    }
}

/// Puts the locale of the thread back that was there before.
#[derive(Debug)]
#[must_use = "the locale is left when this is dropped"]
pub(crate) struct Entered {
    before: libc::locale_t,
    /// It must be dropped in the thread that it is of, so it is not `Send`.
    _of_this_thread: PhantomData<*const ()>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        // SAFETY: `before` is what uselocale gave for this thread: a valid locale or the
        // constant for that of the process. Null, after a failure, changes nothing.
        unsafe { libc::uselocale(self.before) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The locale of this thread.
    fn current() -> libc::locale_t {
        // SAFETY: a null locale only asks which one there is.
        unsafe { libc::uselocale(std::ptr::null_mut()) }
    }

    #[test]
    fn the_locale_is_left_again_in_the_order_it_was_entered() {
        let Some(utf8) = utf8() else {
            return;
        };
        let before = current();
        let outer = utf8.enter();
        assert_eq!(current(), utf8.0);
        drop(utf8.enter());
        assert_eq!(current(), utf8.0);
        drop(outer);
        assert_eq!(current(), before);
    }

    #[test]
    fn a_locale_that_is_missing_or_not_of_utf8_is_none() {
        // The last is skipped as missing or for its encoding, whether the system has it or not.
        for name in [c"no-such-locale", c"C", c"POSIX", c"en_US.ISO-8859-1"] {
            let found = Locale::new(name).expect("nothing stops the search");
            assert!(found.is_none(), "{name:?}");
        }
    }
}
