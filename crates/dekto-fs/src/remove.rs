//! Listing and removing entries relative to directory handles, never following a symlink,
//! so removal cannot leave a directory whatever another process put inside it, and a
//! listing of a directory of any size holds a bounded number of entries.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ffi::CString;
use std::fs::File;
use std::io;

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat, unlinkat};
use rustix::io::Errno;

/// One directory entry: its name and its type (a symlink is a symlink, never its target).
#[derive(Debug)]
pub struct Entry {
    /// The entry's name in its directory.
    pub name: CString,
    kind: FileType,
}

impl Entry {
    /// Whether the entry is a directory (a symlink to one is not).
    #[must_use]
    pub fn is_directory(&self) -> bool {
        self.kind == FileType::Directory
    }

    /// Whether the entry is a regular file (a symlink to one is not).
    #[must_use]
    pub fn is_regular_file(&self) -> bool {
        self.kind == FileType::RegularFile
    }
}

/// What [`remove_if_present`] does with a directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directories {
    /// Removes an empty directory only; one with entries is an error and stays as it is.
    EmptyOnly,
    /// Removes the directory and everything below it, as [`remove_entry`] does.
    WholeTree,
}

/// Every entry of `directory` except `.` and `..`, all read before the caller removes any.
///
/// # Errors
/// Returns the first error reading the directory or, where the listing leaves an entry's
/// type out, looking it up without following it.
pub fn list(directory: &File) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    each_entry(directory, |entry| entries.push(entry))?;
    Ok(entries)
}

/// What [`list_first`] found.
#[derive(Debug)]
pub struct Listing {
    /// At most the call's limit of entries, ordered by their names' bytes.
    pub entries: Vec<Entry>,
    /// Every entry the call's filter kept, in `entries` or not; it saturates at
    /// `usize::MAX`.
    pub total: usize,
}

/// The entries of `directory` that `keep` accepts, `.` and `..` left out: the `limit` of
/// them whose names are first in byte order, in that order, and how many it accepted.
///
/// Guarantees: at most `limit + 1` entries are held at any time, however many the
/// directory has, so memory is bounded by `limit`; which entries are returned does not
/// depend on the order the OS lists them in. The whole directory is still read, so the
/// time taken grows with its size.
///
/// # Errors
/// As [`list`].
pub fn list_first(
    directory: &File,
    limit: usize,
    mut keep: impl FnMut(&Entry) -> bool,
) -> io::Result<Listing> {
    // A max-heap by name: past `limit`, the entry whose name sorts last leaves.
    let mut first = BinaryHeap::new();
    let mut total = 0_usize;
    each_entry(directory, |entry| {
        if !keep(&entry) {
            return;
        }
        total = total.saturating_add(1);
        first.push(ByName(entry));
        if first.len() > limit {
            first.pop();
        }
    })?;
    let entries = first
        .into_sorted_vec()
        .into_iter()
        .map(|ByName(entry)| entry)
        .collect();
    Ok(Listing { entries, total })
}

/// An entry ordered by its name's bytes. Names in one directory are unique, so equal
/// names are the same entry.
struct ByName(Entry);

impl PartialEq for ByName {
    fn eq(&self, other: &Self) -> bool {
        self.0.name == other.0.name
    }
}

impl Eq for ByName {}

impl PartialOrd for ByName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ByName {
    /// `CString` compares its bytes with the closing NUL, which sorts before every other
    /// byte, so this is the names' byte order.
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.name.cmp(&other.0.name)
    }
}

/// Gives `visit` every entry of `directory` except `.` and `..`, in the order the OS
/// lists them, each with its own type (a symlink is a symlink).
fn each_entry(directory: &File, mut visit: impl FnMut(Entry)) -> io::Result<()> {
    for entry in Dir::read_from(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == c"." || name == c".." {
            continue;
        }
        let kind = match entry.file_type() {
            // Some filesystems leave the type out of the listing.
            FileType::Unknown => {
                FileType::from_raw_mode(statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
            }
            kind => kind,
        };
        visit(Entry {
            name: name.to_owned(),
            kind,
        });
    }
    Ok(())
}

/// Removes the entry `name` of `directory` if there is one: a file or symlink (never its
/// target) is unlinked, and a directory is removed as `directories` says. No entry is
/// success.
///
/// # Errors
/// Returns the OS's error looking the entry up or removing it, `InvalidInput` for a name
/// holding a NUL byte under [`Directories::WholeTree`], and, under
/// [`Directories::EmptyOnly`], the OS's error for a directory that is not empty.
pub fn remove_if_present(directory: &File, name: &str, directories: Directories) -> io::Result<()> {
    let kind = match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => FileType::from_raw_mode(stat.st_mode),
        Err(Errno::NOENT) => return Ok(()),
        Err(errno) => return Err(errno.into()),
    };
    match directories {
        Directories::EmptyOnly => {
            let flags = if kind == FileType::Directory {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            };
            Ok(unlinkat(directory, name, flags)?)
        }
        Directories::WholeTree => {
            let name =
                CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            remove_entry(directory, &Entry { name, kind })
        }
    }
}

/// Removes `entry` from `parent`. A directory is emptied depth-first with an explicit stack
/// (a deep tree costs open descriptors, never the call stack); a symlink is unlinked, not
/// followed. A directory swapped for a symlink after it was listed is refused, not followed.
///
/// # Errors
/// Returns the first error opening, listing or unlinking; what was removed before it stays
/// removed.
pub fn remove_entry(parent: &File, entry: &Entry) -> io::Result<()> {
    if entry.kind != FileType::Directory {
        return Ok(unlinkat(parent, entry.name.as_c_str(), AtFlags::empty())?);
    }
    let mut stack = vec![Level::open(parent, entry.name.clone())?];
    while let Some(mut level) = stack.pop() {
        if let Some(child) = level.subdirectories.pop() {
            let opened = Level::open(&level.directory, child)?;
            stack.push(level);
            stack.push(opened);
        } else {
            let holder = stack.last().map_or(parent, |above| &above.directory);
            unlinkat(holder, level.name.as_c_str(), AtFlags::REMOVEDIR)?;
        }
    }
    Ok(())
}

/// A directory being emptied: its handle, its name in its parent and the subdirectories
/// still to empty. Its other entries are already unlinked.
struct Level {
    directory: File,
    name: CString,
    subdirectories: Vec<CString>,
}

impl Level {
    fn open(parent: &File, name: CString) -> io::Result<Self> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let directory = File::from(openat(parent, name.as_c_str(), flags, Mode::empty())?);
        let mut subdirectories = Vec::new();
        for entry in list(&directory)? {
            if entry.kind == FileType::Directory {
                subdirectories.push(entry.name);
            } else {
                unlinkat(&directory, entry.name.as_c_str(), AtFlags::empty())?;
            }
        }
        Ok(Self {
            directory,
            name,
            subdirectories,
        })
    }
}

#[cfg(test)]
mod tests;
