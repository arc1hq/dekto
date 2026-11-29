//! Listing and removing store entries relative to directory handles, never following a
//! symlink, so removal cannot leave the store whatever another process put inside it.

use std::ffi::CString;
use std::fs::File;
use std::io;

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat, unlinkat};
use rustix::io::Errno;

/// One directory entry: its name and its type (a symlink is a symlink, never its target).
pub(super) struct Listed {
    pub(super) name: CString,
    kind: FileType,
}

impl Listed {
    /// Whether the entry is a directory (a symlink to one is not).
    pub(super) fn is_directory(&self) -> bool {
        self.kind == FileType::Directory
    }
}

/// Every entry of `directory` except `.` and `..`, read before anything is removed.
pub(super) fn list(directory: &File) -> io::Result<Vec<Listed>> {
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
        entries.push(Listed {
            name: name.to_owned(),
            kind,
        });
    }
    Ok(entries)
}

/// Removes `name` from `directory` (a whole tree for a directory) if it exists.
pub(super) fn remove_if_present(directory: &File, name: &str) -> io::Result<()> {
    let kind = match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => FileType::from_raw_mode(stat.st_mode),
        Err(Errno::NOENT) => return Ok(()),
        Err(errno) => return Err(errno.into()),
    };
    let name = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    remove_entry(directory, &Listed { name, kind })
}

/// Removes `entry` from `parent`. A directory is emptied depth-first with an explicit stack
/// (a deep tree costs open descriptors, never the call stack); a symlink is unlinked, not
/// followed.
pub(super) fn remove_entry(parent: &File, entry: &Listed) -> io::Result<()> {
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
