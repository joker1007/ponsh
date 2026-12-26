//! The history file on disk.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::record::{Entry, decode};

/// A history file, and how far into it this shell has read.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    offset: u64,
}

impl Store {
    /// The store in the file at `path`, which need not exist yet.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Store {
            path: path.into(),
            offset: 0,
        }
    }

    /// The file this store reads and writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the entries that were added since the last call, by this shell or any other.
    ///
    /// # Errors
    ///
    /// Returns the error of opening or reading the file. A file that does not exist has no
    /// entries and is not an error.
    pub fn read_new(&mut self) -> io::Result<Vec<Entry>> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let size = file.metadata()?.len();
        if size < self.offset {
            // The file was replaced by a shorter one: read it afresh.
            self.offset = 0;
        }
        if size == self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let decoded = decode(&bytes);
        self.offset += decoded.consumed as u64;
        Ok(decoded.entries)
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
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)?;
        let mut record = Vec::new();
        entry.encode(&mut record);
        // One write for the whole record, so that the records of several shells stay apart.
        file.write_all(&record)
    }
}
