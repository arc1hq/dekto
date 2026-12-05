//! Listing and removing entries relative to directory handles, never following a symlink,
//! so removal cannot leave a directory whatever another process put inside it.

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
        entries.push(Entry {
            name: name.to_owned(),
            kind,
        });
    }
    Ok(entries)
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
