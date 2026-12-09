//! The file I/O behind a call, over dekto-fs's hardened primitives, and how each failure
//! reaches JS: `not_found`, `not_a_file`, `too_large`, or `io_failed` naming the OS error's
//! kind, never a path.
//!
//! A handle names what the person chose (DLG-1). A read or a listing resolves its path with
//! `canonicalize` first, so a symlink the person picked or dropped is followed to its
//! target once, and the canonical path is opened without following a symlink or blocking on
//! a FIFO. A write resolves only the folder: the name itself is never followed, so a
//! symlink there is refused `not_a_file` instead of being replaced. A listing leaves
//! symlinks and special files out, so every entry it gives is a regular file or a folder.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use dekto_core::HostApiError;
use dekto_core::files::{EntryKind, PickedEntry};
use dekto_fs::{Access, ConfinedError, OpenRegularError, ReadWithinError, Regular, ReplaceError};
use dekto_js::FileError;

/// The whole regular file at `path`, followed to its target, at most `limit` bytes.
///
/// # Errors
/// `not_found` when it is gone, `not_a_file` for a folder or a special file, `too_large`
/// past `limit`, and `io_failed` for any other OS error.
pub(super) fn read(path: &Path, limit: usize) -> Result<Vec<u8>, FileError> {
    let canonical = std::fs::canonicalize(path).map_err(|error| os(&error))?;
    let regular = dekto_fs::open_regular(&canonical, Access::Read)
        .map_err(|error| opened(&canonical, error))?;
    read_regular(regular, limit)
}

/// Reads an open regular file: refused by the size its metadata gave before anything is
/// read, and bounded while it is read, so a file growing meanwhile is refused too.
///
/// # Errors
/// `too_large` past `limit`, and `io_failed` for a read error.
pub(super) fn read_regular(regular: Regular, limit: usize) -> Result<Vec<u8>, FileError> {
    let limit = u64::try_from(limit).unwrap_or(u64::MAX);
    if regular.len > limit {
        return Err(HostApiError::TooLarge.into());
    }
    dekto_fs::read_within(regular.file, limit).map_err(|error| match error {
        ReadWithinError::TooLarge => HostApiError::TooLarge.into(),
        ReadWithinError::Io(error) => FileError::Io(error.kind()),
    })
}

/// What a listing found, before its entries are admitted.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Listed {
    /// The regular files and folders whose names come first in byte order, in that order,
    /// each at its path in the canonical folder.
    pub(super) entries: Vec<PickedEntry>,
    /// Every regular file and folder in the folder, listed or not; it saturates at
    /// `u32::MAX`.
    pub(super) total: u32,
}

/// One level of the folder at `path`, followed to its target: at most `limit` entries, and
/// how many there were. Only `limit` entries are held at any time, however large the
/// folder; the whole folder is still read to count it.
///
/// # Errors
/// `not_found` when it is gone, `not_a_file` for a file or a special file, and
/// `io_failed` for any other OS error, an unreadable folder included.
pub(super) fn list(path: &Path, limit: usize) -> Result<Listed, FileError> {
    let canonical = std::fs::canonicalize(path).map_err(|error| os(&error))?;
    let folder = dekto_fs::open_directory(&canonical).map_err(directory)?;
    let listing = dekto_fs::list_first(&folder, limit, |entry| {
        entry.is_regular_file() || entry.is_directory()
    })
    .map_err(|error| FileError::Io(error.kind()))?;
    let entries = listing
        .entries
        .into_iter()
        .map(|entry| PickedEntry {
            // From the name's own bytes, so a name that is not UTF-8 still opens.
            path: canonical.join(OsStr::from_bytes(entry.name.as_bytes())),
            kind: if entry.is_directory() {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
        })
        .collect();
    Ok(Listed {
        entries,
        total: u32::try_from(listing.total).unwrap_or(u32::MAX),
    })
}

/// A failed open of the canonical folder: a missing entry is `not_found`, a file, special
/// file or symlink (one swapped in after `canonicalize`) `not_a_file`, anything else
/// `io_failed`.
fn directory(error: ConfinedError) -> FileError {
    match error {
        ConfinedError::Missing(_) => HostApiError::NotFound.into(),
        ConfinedError::NotDirectory(_) | ConfinedError::Symlink(_) => HostApiError::NotAFile.into(),
        ConfinedError::Duplicate(error) | ConfinedError::Other(error) => {
            FileError::Io(error.kind())
        }
        ConfinedError::NotAName => unreachable!("open_directory walks no segment"),
    }
}

/// What a write did: whether the new content took the name, and what JS is told.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Written {
    /// The bytes are at the name, even if the call failed after (the folder's flush).
    pub(super) replaced: bool,
    pub(super) result: Result<(), FileError>,
}

/// Replaces the file named `path` with `bytes` atomically, in its canonical folder,
/// without following the name.
pub(super) fn write(path: &Path, bytes: &[u8]) -> Written {
    let failed = |error: FileError| Written {
        replaced: false,
        result: Err(error),
    };
    // Admission keeps only paths with a file name, so neither is missing; a name that is
    // not UTF-8 cannot be given to `replace_at`.
    let (Some(folder), Some(name)) = (
        path.parent(),
        path.file_name().and_then(|name| name.to_str()),
    ) else {
        return failed(FileError::Io(ErrorKind::InvalidFilename));
    };
    let folder = match std::fs::canonicalize(folder).and_then(File::open) {
        Ok(folder) => folder,
        Err(error) => return failed(os(&error)),
    };
    replaced(dekto_fs::replace_at(&folder, name, bytes))
}

/// How a [`dekto_fs::replace_at`] result reaches JS. A failed flush of the folder after
/// the rename rejects `io_failed`, since the new content may not survive a power loss,
/// but it counts as replaced: the file holds the new bytes.
pub(super) fn replaced(result: Result<(), ReplaceError>) -> Written {
    let replaced = result
        .as_ref()
        .map_or_else(ReplaceError::replaced, |()| true);
    let result = result.map_err(|error| match error {
        ReplaceError::NotRegularFile => HostApiError::NotAFile.into(),
        ReplaceError::InvalidName => FileError::Io(ErrorKind::InvalidFilename),
        ReplaceError::TemporaryNamesTaken => FileError::Io(ErrorKind::AlreadyExists),
        ReplaceError::Inspect(error)
        | ReplaceError::CreateTemporary(error)
        | ReplaceError::Write(error)
        | ReplaceError::SetMode(error)
        | ReplaceError::Sync(error)
        | ReplaceError::Rename(error)
        | ReplaceError::SyncDirectory(error) => FileError::Io(error.kind()),
    });
    Written { replaced, result }
}

/// A failed open of the canonical `path`: a missing entry is `not_found`, a folder,
/// symlink or special file `not_a_file`, anything else `io_failed`.
fn opened(path: &Path, error: OpenRegularError) -> FileError {
    match error {
        OpenRegularError::Missing(_) => HostApiError::NotFound.into(),
        OpenRegularError::Symlink(_)
        | OpenRegularError::Directory(_)
        | OpenRegularError::NotRegularFile => HostApiError::NotAFile.into(),
        // Opening a socket fails with an OS error that names no file kind (`EOPNOTSUPP` on
        // macOS, `ENXIO` on Linux), so the entry's own kind decides. `path` is canonical,
        // so this reads no link.
        OpenRegularError::Other(error) => match std::fs::symlink_metadata(path) {
            Ok(metadata) if !metadata.is_file() => HostApiError::NotAFile.into(),
            _ => FileError::Io(error.kind()),
        },
        OpenRegularError::Metadata(error) => FileError::Io(error.kind()),
    }
}

/// A failed path lookup: a missing entry is `not_found`, anything else `io_failed`.
fn os(error: &io::Error) -> FileError {
    match error.kind() {
        ErrorKind::NotFound => HostApiError::NotFound.into(),
        kind => FileError::Io(kind),
    }
}
