//! Redirections.

use ponsh_syntax::ast::{Redirect, RedirectFd, RedirectOp, RedirectTarget};
use ponsh_sys::{Fd, OpenMode, Sharing};

use crate::shell::{Chunk, Exec, Shell};
use crate::util::{c_string, describe, int_bytes, lossy, parse_int};

/// The lowest descriptor the shell uses for itself. Scripts use the ones below.
pub(crate) const FIRST_PRIVATE_FD: Fd = 10;

/// What a descriptor referred to before a redirection changed it.
#[derive(Debug)]
pub(crate) struct Saved {
    fd: Fd,
    /// A copy of what the descriptor referred to, and whether programs got it, or `None` if
    /// it was closed.
    backup: Option<(Fd, Sharing)>,
}

/// What to do when there is no descriptor left to keep a copy in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backup {
    /// The redirection fails: it could not be undone.
    Required,
    /// The redirection is made for good: it is most likely there to stay.
    IfPossible,
}

/// The descriptors the shell keeps for itself where a script cannot see them, such as the
/// copies it restores redirections from.
///
/// A script may still name the number of one, as in `exec 10>file`: the number is the
/// script's then, and what the shell kept there moves to another. Who keeps such a
/// descriptor therefore knows it by the number it first had, and asks where it is now.
#[derive(Debug, Default)]
pub(crate) struct OwnFds {
    /// The number each was first given, and the one it has now.
    kept: Vec<(Fd, Fd)>,
}

impl OwnFds {
    /// Copies `fd` to a descriptor of the shell's own that is at least `min`, and returns
    /// the number to know it by.
    pub(crate) fn copy(&mut self, fd: Fd, min: Fd) -> std::io::Result<Fd> {
        let copy = self.free_copy(fd, min)?;
        self.kept.push((copy, copy));
        Ok(copy)
    }

    /// Where the descriptor that was first given the number `name` is now.
    pub(crate) fn now(&self, name: Fd) -> Fd {
        let entry = self.kept.iter().find(|&&(known, _)| known == name);
        entry.map_or(name, |&(_, now)| now)
    }

    /// Closes the descriptor known as `name`.
    pub(crate) fn close(&mut self, name: Fd) {
        ponsh_sys::close(self.now(name));
        self.kept.retain(|&(known, _)| known != name);
    }

    /// Whether `fd` is one of these descriptors.
    pub(crate) fn has(&self, fd: Fd) -> bool {
        self.kept.iter().any(|&(_, now)| now == fd)
    }

    /// Frees the number `fd` for a script, if the shell keeps a descriptor there, by
    /// moving that one. Returns the number it moved to.
    pub(crate) fn give_way(&mut self, fd: Fd) -> std::io::Result<Option<Fd>> {
        let Some(at) = self.kept.iter().position(|&(_, now)| now == fd) else {
            return Ok(None);
        };
        let moved = self.free_copy(fd, FIRST_PRIVATE_FD)?;
        ponsh_sys::close(fd);
        self.kept[at].1 = moved;
        Ok(Some(moved))
    }

    /// A copy of `fd` at a number that is at least `min` and that none of these
    /// descriptors is known by: one that moved away has left the number it is known by
    /// free.
    fn free_copy(&self, fd: Fd, min: Fd) -> std::io::Result<Fd> {
        let mut min = min;
        loop {
            let copy = ponsh_sys::dup_above(fd, min)?;
            if !self.kept.iter().any(|&(known, _)| known == copy) {
                return Ok(copy);
            }
            ponsh_sys::close(copy);
            min = copy + 1;
        }
    }
}

/// Where a redirection takes its descriptor from.
enum Source {
    /// A descriptor opened for this redirection, which moves to the target.
    Opened(Fd),
    /// A descriptor that stays open and is copied to the target.
    Copy(Fd),
    /// Like `Copy`, but the original is closed afterwards.
    Move(Fd),
    /// The target is closed.
    Close,
}

impl Source {
    /// Closes what was opened for a redirection that is not made after all.
    fn abandon(&self) {
        if let Source::Opened(fd) = *self {
            ponsh_sys::close(fd);
        }
    }
}

impl Shell {
    /// Performs `redirects` in order. With `saved`, records there how to undo them.
    ///
    /// Returns `Ok(false)` after reporting an error, with the status set to 1; the
    /// redirections done before the error stay in effect until they are undone.
    pub(crate) fn redirect(
        &mut self,
        chunk: &Chunk,
        redirects: &[Redirect],
        saved: Option<&mut Vec<Saved>>,
    ) -> Exec<bool> {
        self.redirect_all(chunk, redirects, saved, Backup::Required)
    }

    /// Like [`Shell::redirect`], for `exec`: one that cannot be recorded, as no descriptor is
    /// left, is made all the same.
    pub(crate) fn redirect_for_exec(
        &mut self,
        chunk: &Chunk,
        redirects: &[Redirect],
        saved: &mut Vec<Saved>,
    ) -> Exec<bool> {
        self.redirect_all(chunk, redirects, Some(saved), Backup::IfPossible)
    }

    fn redirect_all(
        &mut self,
        chunk: &Chunk,
        redirects: &[Redirect],
        mut saved: Option<&mut Vec<Saved>>,
        backup: Backup,
    ) -> Exec<bool> {
        for redirect in redirects {
            if !self.redirect_one(chunk, redirect, saved.as_deref_mut(), backup)? {
                self.status = 1;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Undoes the redirections recorded in `saved`.
    pub(crate) fn restore(&mut self, saved: Vec<Saved>) {
        for entry in saved.into_iter().rev() {
            match entry.backup {
                Some((backup, sharing)) => {
                    let from = self.own_fds.now(backup);
                    let _ = match sharing {
                        Sharing::Inherited => ponsh_sys::dup2(from, entry.fd),
                        Sharing::Private => ponsh_sys::dup2_private(from, entry.fd),
                    };
                    self.own_fds.close(backup);
                }
                None => ponsh_sys::close(entry.fd),
            }
        }
    }

    /// Leaves the redirections recorded in `saved` in effect for good.
    pub(crate) fn make_permanent(&mut self, saved: Vec<Saved>) {
        for entry in saved {
            // The descriptor is the script's own from here on.
            self.release_coprocess_fd(entry.fd);
            if let Some((backup, _)) = entry.backup {
                self.own_fds.close(backup);
            }
        }
    }

    /// Makes `to` refer to what `from` refers to until `saved` is restored. Returns `false`
    /// after reporting an error.
    pub(crate) fn divert(&mut self, saved: &mut Vec<Saved>, from: Fd, to: Fd) -> bool {
        if !self.save(Some(saved), to, Backup::Required) {
            return false;
        }
        match ponsh_sys::dup2(from, to) {
            Ok(()) => true,
            Err(error) => {
                self.report(format_args!("{to}: {}", describe(&error)));
                false
            }
        }
    }

    /// Whether `fd` is a descriptor the shell keeps for itself.
    pub(crate) fn is_own_fd(&self, fd: Fd) -> bool {
        self.own_fds.has(fd) || self.terminal == Some(fd)
    }

    /// Frees the number `fd` for the script: what the shell keeps there moves away.
    fn give_way(&mut self, fd: Fd) -> std::io::Result<()> {
        if self.terminal == Some(fd) {
            let moved = ponsh_sys::dup_above(fd, FIRST_PRIVATE_FD)?;
            ponsh_sys::close(fd);
            self.terminal = Some(moved);
        }
        self.own_fds.give_way(fd).map(drop)
    }

    fn open_file(&mut self, path: &[u8], op: RedirectOp) -> Exec<Option<Fd>> {
        let mode = match op {
            RedirectOp::Input => OpenMode::Read,
            RedirectOp::Append | RedirectOp::AppendBoth => OpenMode::Append,
            RedirectOp::ReadWrite => OpenMode::ReadWrite,
            _ => OpenMode::Truncate,
        };
        // What is opened for reading is another matter: it cannot be written to.
        if op != RedirectOp::Input
            && let Some(fd) = self.open_captured(path)
        {
            return Ok(Some(fd));
        }
        let protects = self.options.noclobber && op == RedirectOp::Output;
        if protects && std::fs::metadata(crate::util::os_str(path)).is_ok_and(|file| file.is_file())
        {
            self.report(format_args!(
                "{}: cannot overwrite existing file",
                lossy(path)
            ));
            return Ok(None);
        }
        match ponsh_sys::open(&c_string(path), mode) {
            Ok(fd) => Ok(Some(fd)),
            Err(error) => {
                // A pipe with a name is waited for until somebody opens its other end.
                self.end_if_given_up(&error)?;
                self.report(format_args!("{}: {}", lossy(path), describe(&error)));
                Ok(None)
            }
        }
    }

    /// Keeps a copy of `fd` so that [`Self::restore`] can put it back. Returns `false`, after
    /// a message, if the copy cannot be made: redirecting anyway would lose `fd` for good.
    fn save(&mut self, saved: Option<&mut Vec<Saved>>, fd: Fd, wanted: Backup) -> bool {
        let Some(saved) = saved else {
            return true;
        };
        let backup = if let Some(sharing) = ponsh_sys::sharing(fd) {
            match self.own_fds.copy(fd, FIRST_PRIVATE_FD) {
                Ok(copy) => Some((copy, sharing)),
                Err(_) if wanted == Backup::IfPossible => {
                    self.release_coprocess_fd(fd);
                    return true;
                }
                Err(error) => {
                    self.report(format_args!("{fd}: {}", describe(&error)));
                    return false;
                }
            }
        } else {
            None
        };
        saved.push(Saved { fd, backup });
        true
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each kind of redirection"
    )]
    fn redirect_one(
        &mut self,
        chunk: &Chunk,
        redirect: &Redirect,
        mut saved: Option<&mut Vec<Saved>>,
        backup: Backup,
    ) -> Exec<bool> {
        let mut op = redirect.op;
        let text = match &redirect.target {
            RedirectTarget::HereDoc(index) => {
                let Some(document) = chunk.heredocs.get(*index) else {
                    return Ok(false);
                };
                self.expand_heredoc(chunk, document, op == RedirectOp::HereDocStripTabs)?
            }
            RedirectTarget::Word(word) if op == RedirectOp::HereString => {
                // For bash it is like the value of an assignment.
                self.expand_assignment(chunk, word)?
            }
            RedirectTarget::Word(word) => {
                // A file name is expanded like an argument and must come out as one word.
                let mut names = Vec::with_capacity(1);
                self.expand_word_into(chunk, word, &mut names)?;
                if let Ok([name]) = <[_; 1]>::try_from(names) {
                    name
                } else {
                    let written = lossy(word.span.bytes(&chunk.source));
                    self.report(format_args!("{written}: ambiguous redirect"));
                    return Ok(false);
                }
            }
        };
        let source = match op {
            RedirectOp::HereDoc | RedirectOp::HereDocStripTabs => {
                Source::Opened(self.text_fd(&text)?)
            }
            RedirectOp::HereString => {
                let mut text = text;
                text.push(b'\n');
                Source::Opened(self.text_fd(&text)?)
            }
            RedirectOp::DupInput | RedirectOp::DupOutput => {
                let (number, moved) = match text.strip_suffix(b"-") {
                    Some(number) if !number.is_empty() => (number, true),
                    _ => (text.as_slice(), false),
                };
                let fd = parse_int(number).and_then(|fd| Fd::try_from(fd).ok());
                match fd {
                    _ if text == b"-" => Source::Close,
                    Some(fd) if number.iter().all(u8::is_ascii_digit) => {
                        // What the shell keeps for itself is not open, as a script sees it.
                        if !ponsh_sys::is_open(fd) || self.is_own_fd(fd) {
                            self.report(format_args!("{fd}: Bad file descriptor"));
                            return Ok(false);
                        }
                        if moved {
                            Source::Move(fd)
                        } else {
                            Source::Copy(fd)
                        }
                    }
                    _ if op == RedirectOp::DupOutput && redirect.fd.is_none() => {
                        // `>&file` sends both standard output and standard error to the file.
                        op = RedirectOp::OutputBoth;
                        match self.open_file(&text, op)? {
                            Some(fd) => Source::Opened(fd),
                            None => return Ok(false),
                        }
                    }
                    _ => {
                        self.report(format_args!("{}: ambiguous redirect", lossy(&text)));
                        return Ok(false);
                    }
                }
            }
            _ => match self.open_file(&text, op)? {
                Some(fd) => Source::Opened(fd),
                None => return Ok(false),
            },
        };
        let default_target = match op {
            RedirectOp::Input
            | RedirectOp::ReadWrite
            | RedirectOp::DupInput
            | RedirectOp::HereString
            | RedirectOp::HereDoc
            | RedirectOp::HereDocStripTabs => ponsh_sys::STDIN,
            _ => ponsh_sys::STDOUT,
        };
        let target = match redirect.fd {
            None => default_target,
            Some(RedirectFd::Number(number)) => {
                if let Ok(fd) = Fd::try_from(number) {
                    fd
                } else {
                    self.report(format_args!("{number}: bad file descriptor"));
                    source.abandon();
                    return Ok(false);
                }
            }
            Some(RedirectFd::Variable(name)) => {
                let name = chunk.word(name);
                return self.redirect_variable(name, &source, saved, backup);
            }
        };
        self.peeking.note_use(target);
        if target == ponsh_sys::STDIN || matches!(source, Source::Move(ponsh_sys::STDIN)) {
            self.peeking.settle_script();
        }
        if let Err(error) = self.give_way(target) {
            self.report(format_args!("{target}: {}", describe(&error)));
            source.abandon();
            return Ok(false);
        }
        // A descriptor that was opened for this and got the number of the target tells that
        // the target was closed, which is what undoing the redirection goes back to.
        let was_closed = matches!(source, Source::Opened(fd) if fd == target);
        if was_closed {
            if let Some(saved) = saved.as_deref_mut() {
                saved.push(Saved {
                    fd: target,
                    backup: None,
                });
            }
        } else if !self.save(saved.as_deref_mut(), target, backup) {
            source.abandon();
            return Ok(false);
        }
        let done = match source {
            Source::Copy(fd) => ponsh_sys::dup2(fd, target),
            Source::Opened(fd) | Source::Move(fd) => {
                let done = ponsh_sys::dup2(fd, target);
                if fd != target {
                    ponsh_sys::close(fd);
                }
                done
            }
            Source::Close => {
                ponsh_sys::close(target);
                Ok(())
            }
        };
        if let Err(error) = done {
            self.report(format_args!("{target}: {}", describe(&error)));
            return Ok(false);
        }
        if matches!(op, RedirectOp::OutputBoth | RedirectOp::AppendBoth) {
            if !self.save(saved, ponsh_sys::STDERR, backup) {
                return Ok(false);
            }
            let _ = ponsh_sys::dup2(target, ponsh_sys::STDERR);
        }
        Ok(true)
    }

    /// Performs a redirection of the form `{name}>file`: the shell picks the descriptor and
    /// stores its number in the variable. It stays open after the command. `{name}>&-` closes
    /// the descriptor, and that is undone like any other.
    fn redirect_variable(
        &mut self,
        name: &str,
        source: &Source,
        saved: Option<&mut Vec<Saved>>,
        backup: Backup,
    ) -> Exec<bool> {
        // It may be the standard input that is closed.
        self.peeking.settle_script();
        let (name, subscript) = match name.split_once('[') {
            Some((name, subscript)) => (name, Some(subscript.trim_end_matches(']'))),
            None => (name, None),
        };
        if let Source::Close = source {
            let value = match self.scalar_value(name, subscript.map(str::as_bytes)) {
                Err(error) if error.is_stopped() => return self.fail_for(&error),
                value => value.ok().flatten(),
            };
            let Some(number) = value
                .and_then(|value| parse_int(&value))
                .filter(|number| *number >= 0)
            else {
                self.report(format_args!("{name}: ambiguous redirect"));
                return Ok(false);
            };
            // No descriptor has a number that is too large for one.
            if let Ok(fd) = Fd::try_from(number) {
                if !self.save(saved, fd, backup) {
                    return Ok(false);
                }
                ponsh_sys::close(fd);
            }
            return Ok(true);
        }
        let (Source::Opened(fd) | Source::Copy(fd) | Source::Move(fd)) = *source else {
            return Ok(true);
        };
        let copy = ponsh_sys::dup_above(fd, FIRST_PRIVATE_FD);
        if !matches!(source, Source::Copy(_)) {
            ponsh_sys::close(fd);
        }
        match copy {
            Ok(copy) => {
                // Unlike the shell's own descriptors, this one is passed on to commands.
                let _ = ponsh_sys::dup2(copy, copy);
                self.peeking.note_use(copy);
                let subscript = subscript.map(str::as_bytes);
                let done = self
                    .assign_or_report(name, subscript, int_bytes(i64::from(copy)))
                    // Without its number nobody could close it.
                    .inspect_err(|_| ponsh_sys::close(copy))?
                    .is_done();
                if !done {
                    self.report(format_args!("{name}: cannot assign fd to variable"));
                    ponsh_sys::close(copy);
                }
                Ok(done)
            }
            Err(error) => {
                self.report(format_args!("{name}: {}", describe(&error)));
                Ok(false)
            }
        }
    }
}
