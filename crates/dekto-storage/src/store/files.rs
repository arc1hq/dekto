//! The store directory's entries, opened and changed relative to the directory's handle
//! without following a symlink, so whatever another program leaves inside the directory
//! can neither redirect a read or write nor block one.

use std::fs::{DirBuilder, File};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use dekto_fs::{Access, Directories, LockError, OpenRegularError, Regular};
use rustix::fs::{AtFlags, Mode, OFlags, linkat, renameat, statat};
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

/// The store's lock: [`dekto_fs::StoreLock`], released when it drops.
pub(super) type Lock = dekto_fs::StoreLock;

/// Opens or creates the lock file and locks it without waiting: `None` when another open
/// file holds the lock, in this process or another. A symlink, directory or other entry
/// that is not a regular file is [`StoreError::NotAFile`]; any other failure is an I/O
/// error of [`FileOperation::Lock`](super::FileOperation::Lock).
pub(super) fn take_lock(directory: &File) -> Result<Option<Lock>, StoreError> {
    let failed = |error| StoreError::Io {
        operation: super::FileOperation::Lock,
        error,
    };
    dekto_fs::try_lock(directory, LOCK_FILE, FILE_MODE).map_err(|error| match error {
        LockError::Symlink | LockError::Directory | LockError::NotRegularFile => {
            StoreError::NotAFile { name: LOCK_FILE }
        }
        LockError::Open(error) | LockError::Metadata(error) | LockError::Lock(error) => {
            failed(error)
        }
    })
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
        Access::ReadWrite
    } else {
        Access::Read
    };
    let Regular { file, len } = match dekto_fs::open_regular_at(directory, DATA_FILE, access) {
        Ok(opened) => opened,
        Err(OpenRegularError::Missing(_)) => return Ok(Found::Missing),
        Err(
            OpenRegularError::Symlink(_)
            | OpenRegularError::Directory(_)
            | OpenRegularError::NotRegularFile,
        ) => return Ok(Found::NotAFile),
        Err(OpenRegularError::Other(error) | OpenRegularError::Metadata(error)) => {
            return Err(error);
        }
    };
    let limit = MAX_FILE_BYTES as u64;
    // The capacity comes from the file's own size, held to the cap, so a length nobody
    // checked never sizes an allocation.
    let capacity = usize::try_from(len.min(limit + 1)).unwrap_or(0);
    let bytes = dekto_fs::read_capped(&file, limit, capacity)?;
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
    dekto_fs::remove_if_present(directory, name, Directories::EmptyOnly)
}

/// Creates `name` for writing with [`FILE_MODE`]; refuses any existing entry, a symlink
/// included.
pub(super) fn create_new(directory: &File, name: &str) -> io::Result<File> {
    dekto_fs::create_new_at(directory, name, FILE_MODE)
}

/// Gives the file at `from` the second name `to`, which must not exist.
pub(super) fn link(directory: &File, from: &str, to: &str) -> io::Result<()> {
    Ok(linkat(directory, from, directory, to, AtFlags::empty())?)
}

/// Renames `from` to `to`, replacing a file at `to` (a symlink is moved, never followed).
pub(super) fn rename(directory: &File, from: &str, to: &str) -> io::Result<()> {
    Ok(renameat(directory, from, directory, to)?)
}
