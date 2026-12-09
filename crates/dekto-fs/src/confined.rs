//! Opening an entry below a directory handle one path segment at a time. Each segment
//! resolves from the handle of the one before, never from an absolute path, so no symlink
//! anywhere on the path (one swapped in after a containment check included) redirects the
//! open.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::path::{Component, Path};

use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, openat, statat};
use rustix::io::Errno;
use thiserror::Error;

/// One step of a path [`open_confined`] walks.
pub trait Segment {
    /// The name to open in the directory reached so far, or `None` when this step is not a
    /// plain name, which [`open_confined`] refuses as [`ConfinedError::NotAName`] when it
    /// reaches it.
    fn name(&self) -> Option<&OsStr>;
}

/// A `&str` is always a name, passed to the OS unchanged: `""`, `"."` and `".."` get
/// whatever `openat` does with them, so a caller that takes untrusted text validates it
/// first.
impl Segment for &str {
    fn name(&self) -> Option<&OsStr> {
        Some(OsStr::new(self))
    }
}

/// An `&OsStr` is always a name, passed to the OS unchanged, as for `&str`.
impl Segment for &OsStr {
    fn name(&self) -> Option<&OsStr> {
        Some(self)
    }
}

/// Only [`Component::Normal`] is a name; `.`, `..`, a root and a prefix are not.
impl Segment for Component<'_> {
    fn name(&self) -> Option<&OsStr> {
        match self {
            Component::Normal(name) => Some(name),
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => None,
        }
    }
}

/// Why [`open_confined`] or [`open_directory_at`] did not open an entry. Every variant the
/// OS caused keeps the OS's error unchanged, so a caller that reports plain I/O loses
/// nothing by matching on the kind.
#[derive(Debug, Error)]
pub enum ConfinedError {
    /// Duplicating the starting directory's handle failed.
    #[error("the starting directory could not be duplicated: {0}")]
    Duplicate(io::Error),
    /// A segment was not a plain name ([`Segment::name`] gave `None`). Segments before it
    /// were opened; nothing at or after it was.
    #[error("a path segment is not a plain name")]
    NotAName,
    /// The entry or a directory on its path does not exist (`ENOENT`).
    #[error("it does not exist: {0}")]
    Missing(io::Error),
    /// The entry or a directory on its path is a symlink, which is never followed: `ELOOP`,
    /// or `ENOTDIR` where a lookup that does not follow finds a symlink (macOS reports a
    /// symlink opened as a directory that way).
    #[error("it or a directory on its path is a symlink: {0}")]
    Symlink(io::Error),
    /// A directory on its path is not a directory (any other `ENOTDIR`).
    #[error("a directory on its path is not a directory: {0}")]
    NotDirectory(io::Error),
    /// Any other failure to open a segment.
    #[error("{0}")]
    Other(io::Error),
}

/// The flags of every segment's open. NONBLOCK keeps a FIFO from blocking it; the caller
/// then refuses the FIFO as not a regular file.
const SEGMENT_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

/// Opens the entry at `segments` below `start`, one segment at a time, never following a
/// symlink and never blocking on a FIFO. Every segment but the last must be a directory;
/// the last may be an entry of any kind, so a caller that wants a regular file checks its
/// metadata. No segments gives a new handle to `start` itself.
///
/// # Errors
/// Returns [`ConfinedError::Duplicate`] when `start` cannot be duplicated, then, at the
/// first segment that fails, [`ConfinedError::NotAName`] or the kind of the OS's refusal.
pub fn open_confined<S: Segment>(
    start: &File,
    segments: impl IntoIterator<Item = S>,
) -> Result<File, ConfinedError> {
    let mut current = start.try_clone().map_err(ConfinedError::Duplicate)?;
    let mut segments = segments.into_iter().peekable();
    while let Some(segment) = segments.next() {
        let name = segment.name().ok_or(ConfinedError::NotAName)?;
        let mut flags = SEGMENT_FLAGS;
        if segments.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        current = open_segment(&current, name, flags)?;
    }
    Ok(current)
}

/// Opens the directory `name` directly inside `directory`, never following a symlink and
/// never blocking on a FIFO: the flags [`open_confined`] gives a segment that is not the
/// last.
///
/// # Errors
/// Returns the kind of the OS's refusal, as [`open_confined`] names it.
pub fn open_directory_at(directory: &File, name: impl AsRef<OsStr>) -> Result<File, ConfinedError> {
    open_segment(directory, name.as_ref(), SEGMENT_FLAGS | OFlags::DIRECTORY)
}

/// Opens the directory at `path`, never following a symlink at its last component and
/// never blocking on a FIFO. Directories on the way are resolved by path, symlinks
/// included, so `path` must be absolute and come from a trusted place, as for
/// [`open_regular`](crate::open_regular).
///
/// # Errors
/// Returns the kind of the OS's refusal, as [`open_directory_at`] names it:
/// [`ConfinedError::NotDirectory`] for a file, FIFO or other entry that is no directory.
pub fn open_directory(path: &Path) -> Result<File, ConfinedError> {
    open_segment(CWD, path.as_os_str(), SEGMENT_FLAGS | OFlags::DIRECTORY)
}

/// Opens one segment relative to `directory` with `flags` (which hold `NOFOLLOW`), naming
/// a symlink as such on every platform.
fn open_segment(
    directory: impl AsFd + Copy,
    name: &OsStr,
    flags: OFlags,
) -> Result<File, ConfinedError> {
    match openat(directory, name, flags, Mode::empty()) {
        Ok(opened) => Ok(File::from(opened)),
        Err(Errno::NOENT) => Err(ConfinedError::Missing(Errno::NOENT.into())),
        Err(Errno::LOOP) => Err(ConfinedError::Symlink(Errno::LOOP.into())),
        Err(Errno::NOTDIR) => match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode).is_symlink() => {
                Err(ConfinedError::Symlink(Errno::NOTDIR.into()))
            }
            _ => Err(ConfinedError::NotDirectory(Errno::NOTDIR.into())),
        },
        Err(other) => Err(ConfinedError::Other(other.into())),
    }
}

#[cfg(test)]
mod tests;
