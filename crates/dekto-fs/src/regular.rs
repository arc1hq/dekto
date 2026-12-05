//! Opening one regular file without following a symlink or blocking on a FIFO, and
//! creating one that did not exist.

use std::fs::File;
use std::io;
use std::path::Path;

use rustix::fd::OwnedFd;
use rustix::fs::{Mode, OFlags, open, openat};
use rustix::io::Errno;
use thiserror::Error;

/// How [`open_regular_at`] and [`open_regular`] open a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Reading only.
    Read,
    /// Reading and writing.
    ReadWrite,
}

/// A regular file, open, and the size its metadata gave when it was opened.
#[derive(Debug)]
pub struct Regular {
    /// The open file.
    pub file: File,
    /// Its size in bytes at open time, which may change after; a reader still bounds
    /// what it reads ([`read_capped`](crate::read_capped)).
    pub len: u64,
}

/// Why [`open_regular_at`] or [`open_regular`] opened no regular file. Every variant the
/// OS caused keeps the OS's error unchanged.
#[derive(Debug, Error)]
pub enum OpenRegularError {
    /// No entry (`ENOENT`).
    #[error("it does not exist: {0}")]
    Missing(io::Error),
    /// The entry is a symlink, which is not followed (`ELOOP`).
    #[error("it is a symlink: {0}")]
    Symlink(io::Error),
    /// The entry is a directory the access refused (`EISDIR`, which writing gets). Reading
    /// opens a directory instead, which is then [`Self::NotRegularFile`].
    #[error("it is a directory: {0}")]
    Directory(io::Error),
    /// Opening failed otherwise.
    #[error("{0}")]
    Other(io::Error),
    /// The open file's metadata could not be read.
    #[error("its metadata could not be read: {0}")]
    Metadata(io::Error),
    /// The entry opened but is not a regular file: a directory, FIFO, socket or device.
    #[error("it is not a regular file")]
    NotRegularFile,
}

/// The flags for `access`, never following a symlink or blocking on a FIFO.
fn flags(access: Access) -> OFlags {
    let access = match access {
        Access::Read => OFlags::RDONLY,
        Access::ReadWrite => OFlags::RDWR,
    };
    access | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

/// Opens the regular file `name` directly inside `directory` with `access`, never
/// following a symlink and never blocking on a FIFO.
///
/// # Errors
/// Returns the [`OpenRegularError`] for why no regular file was opened.
pub fn open_regular_at(
    directory: &File,
    name: &str,
    access: Access,
) -> Result<Regular, OpenRegularError> {
    regular(openat(directory, name, flags(access), Mode::empty()))
}

/// Opens the regular file at `path` with `access`, never following a symlink at its last
/// component and never blocking on a FIFO. Directories on the way are resolved by path,
/// symlinks included, so `path` must come from a trusted place.
///
/// # Errors
/// Returns the [`OpenRegularError`] for why no regular file was opened.
pub fn open_regular(path: &Path, access: Access) -> Result<Regular, OpenRegularError> {
    regular(open(path, flags(access), Mode::empty()))
}

fn regular(opened: Result<OwnedFd, Errno>) -> Result<Regular, OpenRegularError> {
    let file = match opened {
        Ok(file) => File::from(file),
        Err(Errno::NOENT) => return Err(OpenRegularError::Missing(Errno::NOENT.into())),
        Err(Errno::LOOP) => return Err(OpenRegularError::Symlink(Errno::LOOP.into())),
        Err(Errno::ISDIR) => return Err(OpenRegularError::Directory(Errno::ISDIR.into())),
        Err(errno) => return Err(OpenRegularError::Other(errno.into())),
    };
    let metadata = file.metadata().map_err(OpenRegularError::Metadata)?;
    if !metadata.is_file() {
        return Err(OpenRegularError::NotRegularFile);
    }
    Ok(Regular {
        file,
        len: metadata.len(),
    })
}

/// Creates the file `name` in `directory` for writing, with `mode` before the umask.
/// Refuses any existing entry, a symlink included (`O_EXCL` with `O_NOFOLLOW`), so a write
/// through the result reaches only the new file.
///
/// # Errors
/// Returns the OS's error, `AlreadyExists` for an existing entry.
pub fn create_new_at(directory: &File, name: &str, mode: Mode) -> io::Result<File> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(File::from(openat(directory, name, flags, mode)?))
}

#[cfg(test)]
mod tests;
