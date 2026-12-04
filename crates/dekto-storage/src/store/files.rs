//! The store directory's entries, opened and changed relative to the directory's handle
//! without following a symlink, so whatever another program leaves inside the directory
//! can neither redirect a read or write nor block one.

use std::fs::{DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use rustix::fs::{
    AtFlags, FileType, FlockOperation, Mode, OFlags, flock, linkat, openat, renameat, statat,
    unlinkat,
};
use rustix::io::Errno;

use super::StoreError;
use crate::limits::MAX_FILE_BYTES;

/// The file whose advisory lock the locked store holds.
pub(super) const LOCK_FILE: &str = "lock";

/// The store file: the header, then frames.
pub(super) const DATA_FILE: &str = "data";

/// Where a rewrite is written before it is renamed over [`DATA_FILE`].
pub(super) const TEMP_FILE: &str = "data.tmp";

/// The last store file a repair set aside.
pub(super) const BAD_FILE: &str = "data.bad";

/// Permission bits for the directories the store creates: the data is the app's alone.
const DIRECTORY_MODE: u32 = 0o700;

/// Permission bits for the files the store creates.
const FILE_MODE: Mode = Mode::from_raw_mode(0o600);

/// Creates `path` and every missing parent with [`DIRECTORY_MODE`].
pub(super) fn create_directories(path: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(DIRECTORY_MODE)
        .create(path)
}

/// Opens the store directory at `path`, a native-configured location (a symlink to it is
/// followed; nothing inside it is), without blocking on a FIFO there.
pub(super) fn open_directory(path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NONBLOCK;
    Ok(File::from(rustix::fs::open(path, flags, Mode::empty())?))
}

/// An exclusive `flock` on the open lock file, released when this drops.
#[derive(Debug)]
pub(super) struct Lock(File);

impl Drop for Lock {
    /// Unlocks before the file closes. A close alone releases a `flock` only once every
    /// descriptor of the open file has closed, and a child process spawned on another
    /// thread holds a copy until its exec closes it. An explicit unlock releases it through
    /// any copy.
    fn drop(&mut self) {
        // Were the unlock to fail, the close that follows still releases the lock once the
        // last copy closes.
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

/// Opens or creates the lock file and locks it without waiting: `None` when another open
/// file holds the lock, in this process or another.
///
/// `flock`, not `fcntl`: its lock belongs to the open file, so a second store in the same
/// process conflicts too, and the drop releases it through any copy of the descriptor.
pub(super) fn take_lock(directory: &File) -> Result<Option<Lock>, StoreError> {
    let not_a_file = || StoreError::NotAFile { name: LOCK_FILE };
    let failed = |error| StoreError::Io {
        operation: super::FileOperation::Lock,
        error,
    };
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let lock = match openat(directory, LOCK_FILE, flags, FILE_MODE) {
        Ok(lock) => File::from(lock),
        Err(Errno::LOOP | Errno::ISDIR) => return Err(not_a_file()),
        Err(errno) => return Err(failed(errno.into())),
    };
    if !lock.metadata().map_err(failed)?.is_file() {
        return Err(not_a_file());
    }
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(Lock(lock))),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(errno) => Err(failed(errno.into())),
    }
}

/// What [`read_data`] found at [`DATA_FILE`].
pub(super) enum Found {
    /// No entry.
    Missing,
    /// A symlink, a directory or another entry that is not a regular file; it was neither
    /// followed nor read.
    NotAFile,
    /// A regular file, open for reading (and writing, when asked), and at most
    /// [`MAX_FILE_BYTES`] + 1 of its bytes.
    File {
        /// The open file.
        file: File,
        /// Its first bytes.
        bytes: Vec<u8>,
    },
}

/// Opens [`DATA_FILE`] without following a symlink or blocking on a FIFO, and reads at
/// most [`MAX_FILE_BYTES`] + 1 bytes of it, so replay can tell a file over the limit.
pub(super) fn read_data(directory: &File, writable: bool) -> io::Result<Found> {
    let access = if writable {
        OFlags::RDWR
    } else {
        OFlags::RDONLY
    };
    let flags = access | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match openat(directory, DATA_FILE, flags, Mode::empty()) {
        Ok(file) => File::from(file),
        Err(Errno::NOENT) => return Ok(Found::Missing),
        Err(Errno::LOOP | Errno::ISDIR) => return Ok(Found::NotAFile),
        Err(errno) => return Err(errno.into()),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(Found::NotAFile);
    }
    let cap = MAX_FILE_BYTES as u64 + 1;
    // The capacity comes from the file's own size, held to the cap, so a length nobody
    // checked never sizes an allocation.
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len().min(cap)).unwrap_or(0));
    (&file).take(cap).read_to_end(&mut bytes)?;
    Ok(Found::File { file, bytes })
}

/// Whether `directory` has an entry `name` of any kind, a dangling symlink included.
pub(super) fn exists(directory: &File, name: &str) -> io::Result<bool> {
    match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(Errno::NOENT) => Ok(false),
        Err(errno) => Err(errno.into()),
    }
}

/// Removes the entry `name` if there is one: a file or symlink (never its target), or an
/// empty directory. A directory with entries is an error and stays as it is.
pub(super) fn remove(directory: &File, name: &str) -> io::Result<()> {
    let kind = match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => FileType::from_raw_mode(stat.st_mode),
        Err(Errno::NOENT) => return Ok(()),
        Err(errno) => return Err(errno.into()),
    };
    let flags = if kind == FileType::Directory {
        AtFlags::REMOVEDIR
    } else {
        AtFlags::empty()
    };
    Ok(unlinkat(directory, name, flags)?)
}

/// Creates `name` for writing; refuses any existing entry, a symlink included.
pub(super) fn create_new(directory: &File, name: &str) -> io::Result<File> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(File::from(openat(directory, name, flags, FILE_MODE)?))
}

/// Gives the file at `from` the second name `to`, which must not exist.
pub(super) fn link(directory: &File, from: &str, to: &str) -> io::Result<()> {
    Ok(linkat(directory, from, directory, to, AtFlags::empty())?)
}

/// Renames `from` to `to`, replacing a file at `to` (a symlink is moved, never followed).
pub(super) fn rename(directory: &File, from: &str, to: &str) -> io::Result<()> {
    Ok(renameat(directory, from, directory, to)?)
}
