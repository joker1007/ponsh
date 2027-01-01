//! The one locale of the C library that the shell uses, for functions that take the
//! characters of a text from the locale.

use std::ffi::CStr;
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

/// The locale for UTF-8, or `None` if the system has none. It is looked for once, when first
/// asked for, as that reads files.
pub(crate) fn utf8() -> Option<&'static Locale> {
    static UTF8: OnceLock<Option<Locale>> = OnceLock::new();
    UTF8.get_or_init(|| NAMES.into_iter().find_map(Locale::new))
        .as_ref()
}

impl Locale {
    /// The locale `name`, if the system has it and its characters are those of UTF-8.
    fn new(name: &CStr) -> Option<Self> {
        // SAFETY: `name` is NUL-terminated, and a null base stands for the locale `C`.
        let locale =
            unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
        if locale.is_null() {
            return None;
        }
        // SAFETY: `locale` is a valid locale, and the answer is a NUL-terminated string, which
        // is not kept.
        let encoding = unsafe { CStr::from_ptr(libc::nl_langinfo_l(libc::CODESET, locale)) };
        if encoding.to_bytes() == b"UTF-8" {
            return Some(Locale(locale));
        }
        // SAFETY: `locale` came from newlocale, and nothing uses it.
        unsafe { libc::freelocale(locale) };
        None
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
        assert!(Locale::new(c"no-such-locale").is_none());
        assert!(Locale::new(c"C").is_none());
    }
}
