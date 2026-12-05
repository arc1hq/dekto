//! Temporary directories and tree copies for tests, here and in the crates that turn on
//! the `test-support` feature. Nothing here panics, so it is held to the production lint
//! rules; failures are returned for the test to unwrap.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp dir, removed with everything in it on drop.
#[derive(Debug)]
pub struct TempDirectory {
    path: PathBuf,
    removed: bool,
}

impl TempDirectory {
    /// Creates `<temp dir>/<prefix>-<process id>-<n>`, where `n` counts up within the
    /// process, so no two directories made at once share a path.
    ///
    /// # Errors
    /// Returns the error creating the directory, `AlreadyExists` included.
    pub fn new(prefix: &str) -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path)?;
        Ok(Self {
            path,
            removed: false,
        })
    }

    /// The directory's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the directory and everything in it now, reporting a failure the drop could
    /// only ignore. Once it succeeds the drop removes nothing.
    ///
    /// # Errors
    /// Returns the error removing the tree.
    pub fn remove_now(&mut self) -> io::Result<()> {
        if !self.removed {
            std::fs::remove_dir_all(&self.path)?;
            self.removed = true;
        }
        Ok(())
    }
}

impl Drop for TempDirectory {
    /// Removes the tree unless [`TempDirectory::remove_now`] already did, ignoring a
    /// failure; a test that must see one calls `remove_now`.
    fn drop(&mut self) {
        if !self.removed {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// Which entries [`copy_tree`] copies besides directories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKinds {
    /// Regular files and directories only; any other entry stops the copy with an
    /// `InvalidData` error.
    FilesAndDirectories,
    /// Everything: a symlink becomes a symlink to the same target (on Unix; elsewhere it is
    /// an `Unsupported` error), and any other entry that is not a directory is copied by
    /// content.
    Any,
}

/// How [`copy_tree`] treats the directories it copies into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `to` must not exist (its parent must); it and every directory below it are created.
    New,
    /// `to`, its missing parents and every directory below it are created if missing and
    /// copied into if present, a file already there being overwritten.
    Merge,
}

/// Copies the tree at `from` to `to`: directories recursively, regular files by content, and
/// other entries as `kinds` says, into directories made as `target` says.
///
/// # Errors
/// Returns the first error creating, reading or copying an entry (`AlreadyExists` for an
/// existing directory under [`Target::New`]), or `InvalidData` for an entry `kinds` refuses.
pub fn copy_tree(from: &Path, to: &Path, kinds: TreeKinds, target: Target) -> io::Result<()> {
    match target {
        Target::New => std::fs::create_dir(to)?,
        Target::Merge => std::fs::create_dir_all(to)?,
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let destination = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination, kinds, target)?;
            continue;
        }
        match kinds {
            TreeKinds::FilesAndDirectories if !kind.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the tree holds an entry that is neither a file nor a directory",
                ));
            }
            TreeKinds::Any if kind.is_symlink() => symlink(&entry.path(), &destination)?,
            TreeKinds::FilesAndDirectories | TreeKinds::Any => {
                std::fs::copy(entry.path(), destination)?;
            }
        }
    }
    Ok(())
}

/// Makes `target` a symlink to where the symlink `source` points.
#[cfg(unix)]
fn symlink(source: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, target)
}

/// Symlinks are recreated on Unix only; elsewhere a tree holding one is not copied.
#[cfg(not(unix))]
fn symlink(_source: &Path, _target: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(test)]
mod tests;
