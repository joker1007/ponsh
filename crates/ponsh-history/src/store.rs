//! The history file on disk.
//!
//! Shells append to the file, each record with one write. Now and then a shell writes the
//! file anew, to drop what nobody wants any more: it does so into another file that then
//! takes the name. Locks keep the two apart: whoever appends holds a shared lock, and
//! whoever writes the file anew holds an exclusive one from before it reads the old file
//! until the new one has the name. An appender that got its lock only after that finds that
//! its file no longer has the name, and opens the one that does.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::record::{Entry, decode};

/// How often a lock that another shell holds is asked for again.
const LOCK_TRIES: u32 = 50;

/// How long to wait before asking again. The other shell holds its lock for as long as it
/// takes to write the file, which is a few milliseconds.
const LOCK_PAUSE: Duration = Duration::from_millis(10);

/// How often the file is opened again because another one took its name meanwhile.
const OPEN_TRIES: u32 = 4;

/// A history file, and how far into it this shell has read.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    offset: u64,
    /// Which file was read from: its device and its number there.
    identity: Option<(u64, u64)>,
    /// How many records of a newer version were passed over in what was read of the file.
    foreign: usize,
}

/// What a read of the file found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Found {
    /// The entries that were added to the file since the last read.
    Added(Vec<Entry>),
    /// All the entries of a file that took the place of the one that was read before.
    Whole(Vec<Entry>),
}

impl Found {
    /// The entries that were read.
    #[must_use]
    pub fn into_entries(self) -> Vec<Entry> {
        match self {
            Found::Added(entries) | Found::Whole(entries) => entries,
        }
    }
}

#[derive(Clone, Copy)]
enum Lock {
    Shared,
    Exclusive,
}

/// Takes a lock on `file`, waiting a little for a shell that holds one against it. Returns
/// whether the lock was taken.
///
/// # Errors
///
/// Returns the system's error, such as the one of a file system that has no locks.
fn lock(file: &File, kind: Lock) -> io::Result<bool> {
    for _ in 0..LOCK_TRIES {
        let tried = match kind {
            Lock::Shared => file.try_lock_shared(),
            Lock::Exclusive => file.try_lock(),
        };
        match tried {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_PAUSE),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Ok(false)
}

/// Makes the names of scratch files differ within a process.
static SCRATCH: AtomicU32 = AtomicU32::new(0);

fn identity(file: &File) -> io::Result<(u64, u64)> {
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

impl Store {
    /// The store in the file at `path`, which need not exist yet.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Store {
            path: path.into(),
            offset: 0,
            identity: None,
            foreign: 0,
        }
    }

    /// How many records there are, in what was read of the file, that a newer version of
    /// this code wrote and this one cannot read. Writing the file anew loses them.
    #[must_use]
    pub fn unreadable(&self) -> usize {
        self.foreign
    }

    /// The file this store reads and writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether `file` is the one that has the name of the history file now.
    fn has_the_name(&self, file: &File) -> bool {
        let named = fs::metadata(&self.path).map(|metadata| (metadata.dev(), metadata.ino()));
        matches!((identity(file), named), (Ok(open), Ok(named)) if open == named)
    }

    /// Reads the entries that were added since the last call, by this shell or any other.
    /// It does not tell whether they are all of another file: [`Store::read`] does.
    ///
    /// # Errors
    ///
    /// Returns the error of opening or reading the file. A file that does not exist has no
    /// entries and is not an error.
    pub fn read_new(&mut self) -> io::Result<Vec<Entry>> {
        self.read().map(Found::into_entries)
    }

    /// Reads what is new in the file: what was added to it since the last call, or all of
    /// it if another file has taken its place.
    ///
    /// # Errors
    ///
    /// Returns the error of opening or reading the file. A file that does not exist has no
    /// entries and is not an error.
    pub fn read(&mut self) -> io::Result<Found> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // Whatever comes to be there next is read from its start.
                self.offset = 0;
                self.identity = None;
                return Ok(Found::Added(Vec::new()));
            }
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        let open = (metadata.dev(), metadata.ino());
        // A file that is shorter than what was read of it was cut or written anew in place.
        let replaced =
            self.identity.is_some_and(|known| known != open) || metadata.len() < self.offset;
        if replaced {
            self.offset = 0;
            self.foreign = 0;
        }
        self.identity = Some(open);
        let mut entries = Vec::new();
        if metadata.len() > self.offset {
            file.seek(SeekFrom::Start(self.offset))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            let decoded = decode(&bytes);
            self.offset += decoded.consumed as u64;
            self.foreign += decoded.foreign;
            entries = decoded.entries;
        }
        Ok(if replaced {
            Found::Whole(entries)
        } else {
            Found::Added(entries)
        })
    }

    /// Appends `entry` to the file, which is created if it does not exist.
    ///
    /// # Errors
    ///
    /// Returns the error of creating the directory or of opening or writing the file.
    pub fn append(&self, entry: &Entry) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            fs::create_dir_all(directory)?;
        }
        let mut record = Vec::new();
        entry.encode(&mut record);
        let open = || {
            OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .open(&self.path)
        };
        for _ in 0..OPEN_TRIES {
            let mut file = open()?;
            // Without a lock the record is written all the same: it is better kept in a
            // file that may lose its name than not at all.
            let locked = lock(&file, Lock::Shared).unwrap_or(false);
            if locked && !self.has_the_name(&file) {
                continue;
            }
            // One write for the whole record, so that the records of several shells stay
            // apart.
            file.write_all(&record)?;
            // What was written without a lock into a file that has lost its name since is
            // written again, into the file that has the name.
            if locked || self.has_the_name(&file) {
                return Ok(());
            }
        }
        open()?.write_all(&record)
    }

    /// Writes the file anew with the entries that `keep` makes of those it has; `keep` is
    /// also told how many of them, from the first, this shell has read before, or `None` if
    /// the file is another one than it read. Returns
    /// what this shell had not read of the old file: the entries that were added to it
    /// since the last read, which `keep` has seen as well, or, if the file was another one
    /// than was read before, all that is written.
    ///
    /// A file that is not there is left so. Records that this code cannot read, such as
    /// those of a newer version, are not carried over. A link to the file stays one.
    ///
    /// # Errors
    ///
    /// Returns the error of locking or reading the old file or of writing the new one, and
    /// [`io::ErrorKind::WouldBlock`] if other shells kept the file to themselves. The old
    /// file is then as it was.
    pub fn replace(
        &mut self,
        keep: impl FnOnce(Vec<Entry>, Option<usize>) -> Vec<Entry>,
    ) -> io::Result<Found> {
        let busy = || io::Error::new(io::ErrorKind::WouldBlock, "other shells hold the file");
        let mut locked = None;
        for _ in 0..OPEN_TRIES {
            let file = match File::open(&self.path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(Found::Added(Vec::new()));
                }
                Err(error) => return Err(error),
            };
            if !lock(&file, Lock::Exclusive)? {
                return Err(busy());
            }
            if self.has_the_name(&file) {
                locked = Some(file);
                break;
            }
        }
        // The lock is held until the file is closed, at the end of this function.
        let mut old = locked.ok_or_else(busy)?;
        let metadata = old.metadata()?;
        let same = self.identity == Some((metadata.dev(), metadata.ino()));
        let mut bytes = Vec::new();
        old.read_to_end(&mut bytes)?;
        // What this shell has not read yet starts where its last read ended.
        let seen = usize::try_from(self.offset).ok();
        let unseen = seen
            .filter(|&seen| same && seen <= bytes.len())
            .map(|seen| decode(&bytes[seen..]).entries);
        let entries = decode(&bytes).entries;
        let read_before = unseen.as_ref().map(|unseen| entries.len() - unseen.len());
        let kept = keep(entries, read_before);
        let mut records = Vec::new();
        for entry in &kept {
            entry.encode(&mut records);
        }
        // The name may be a link: the file it leads to is the one to write anew.
        let path = fs::canonicalize(&self.path)?;
        write_anew(&path, &records, &metadata)?;
        let written = fs::metadata(&path)?;
        self.identity = Some((written.dev(), written.ino()));
        self.offset = records.len() as u64;
        self.foreign = 0;
        Ok(match unseen {
            Some(unseen) => Found::Added(unseen),
            None => Found::Whole(kept),
        })
    }
}

/// Puts a file with `records` in the place of the file at `path`, with the owner and the
/// permissions of `old`, the file that was there.
fn write_anew(path: &Path, records: &[u8], old: &fs::Metadata) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let count = SCRATCH.fetch_add(1, Ordering::Relaxed);
    let scratch = path.with_file_name(format!(".{name}.{}.{count}.new", std::process::id()));
    // What a shell that died left under this name is not in the way.
    let _ = fs::remove_file(&scratch);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&scratch)
        .and_then(|mut file| {
            file.write_all(records)?;
            file.set_permissions(old.permissions())?;
            // Another user's file stays that user's, where this one may say so.
            if std::os::unix::fs::fchown(&file, Some(old.uid()), Some(old.gid())).is_err() {
                // The group alone is not worth failing for.
                if file.metadata()?.uid() != old.uid() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "the file is another user's",
                    ));
                }
            }
            // The old file is gone once the new one has its name: the new one has to be on
            // the disk before that.
            file.sync_all()
        })
        .and_then(|()| fs::rename(&scratch, path));
    if written.is_err() {
        let _ = fs::remove_file(&scratch);
        return written;
    }
    // The name is on the disk when the directory is; without that the old file comes back
    // after a crash, which loses nothing but the tidying.
    if let Some(directory) = path
        .parent()
        .and_then(|directory| File::open(directory).ok())
    {
        let _ = directory.sync_all();
    }
    Ok(())
}
