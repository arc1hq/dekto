//! A store's exclusive advisory lock on a lock file inside its directory.

use std::fs::File;
use std::io;

use rustix::fs::{FlockOperation, Mode, OFlags, flock, openat};
use rustix::io::Errno;
use thiserror::Error;

/// An exclusive `flock` on an open lock file, released when this drops.
///
/// `flock`, not `fcntl`: its lock belongs to the open file, so a second lock taken in the
/// same process conflicts too, and the drop releases it through any copy of the descriptor.
#[derive(Debug)]
pub struct StoreLock(File);

impl StoreLock {
    /// A second descriptor of the locked open file, as a child process spawned while the
    /// lock is held would have. Dropping the lock still releases it while this lives.
    ///
    /// # Errors
    /// Returns the error duplicating the descriptor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn duplicate_descriptor(&self) -> io::Result<File> {
        self.0.try_clone()
    }
}

impl Drop for StoreLock {
    /// Unlocks before the file closes. A close alone releases a `flock` only once every
    /// descriptor of the open file has closed, and a child process spawned on another
    /// thread holds a copy until its exec closes it, so a lock taken right after this drop
    /// would find it still held. An explicit unlock releases it through any copy.
    fn drop(&mut self) {
        // Were the unlock to fail, the close that follows still releases the lock once the
        // last copy closes, as it would without the unlock.
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

/// Why [`try_lock`] took no lock, by the step that failed.
#[derive(Debug, Error)]
pub enum LockError {
    /// The lock file is a symlink, which is not followed (`ELOOP` on open).
    #[error("the lock file is a symlink")]
    Symlink,
    /// The lock file is a directory (`EISDIR` on open).
    #[error("the lock file is a directory")]
    Directory,
    /// The lock file opened but is not a regular file (a FIFO, socket or device).
    #[error("the lock file is not a regular file")]
    NotRegularFile,
    /// Opening or creating the lock file failed otherwise.
    #[error("opening the lock file failed: {0}")]
    Open(io::Error),
    /// Reading the open lock file's metadata failed.
    #[error("reading the lock file's metadata failed: {0}")]
    Metadata(io::Error),
    /// `flock` failed for a reason other than another holder.
    #[error("taking the lock failed: {0}")]
    Lock(io::Error),
}

/// Opens or creates the lock file `name` in `directory` (with `mode`, before the umask)
/// without following a symlink or blocking on a FIFO, and locks it exclusively without
/// waiting.
///
/// Returns `Ok(None)` when another open file holds the lock, in this process or another.
/// The lock is held until the returned [`StoreLock`] drops.
///
/// # Errors
/// Returns the [`LockError`] for the step that failed.
pub fn try_lock(directory: &File, name: &str, mode: Mode) -> Result<Option<StoreLock>, LockError> {
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let lock = match openat(directory, name, flags, mode) {
        Ok(lock) => File::from(lock),
        Err(Errno::LOOP) => return Err(LockError::Symlink),
        Err(Errno::ISDIR) => return Err(LockError::Directory),
        Err(errno) => return Err(LockError::Open(errno.into())),
    };
    if !lock.metadata().map_err(LockError::Metadata)?.is_file() {
        return Err(LockError::NotRegularFile);
    }
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(StoreLock(lock))),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(errno) => Err(LockError::Lock(errno.into())),
    }
}

#[cfg(test)]
mod tests;
