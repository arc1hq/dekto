//! Replacing one file's whole content atomically: a reader of the name sees the old bytes
//! or the new ones, never a mix, and a failure before the rename leaves the old file as it
//! was.

use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{AtFlags, FileType, Mode, fchmod, renameat, statat, unlinkat};
use rustix::io::Errno;
use thiserror::Error;

use crate::create_new_at;

/// Runs one step of [`replace_with`], an `io::Result`, unless a test armed a failure for
/// it (`tests::Step`), which then fails it unmade.
#[cfg(test)]
macro_rules! step {
    ($step:ident, $change:expr) => {
        match tests::injected(tests::Step::$step) {
            Some(error) => Err(error),
            None => $change,
        }
    };
}

#[cfg(not(test))]
macro_rules! step {
    ($step:ident, $change:expr) => {
        $change
    };
}

/// How many temporary names [`replace_at`] tries before it gives up. Each is random, so a
/// collision means another program made that very name; the bound keeps a hostile one from
/// holding the call in a loop.
const MAX_TEMPORARY_ATTEMPTS: usize = 16;

/// The longest name the filesystems Dekto runs on accept, in bytes (`NAME_MAX` on macOS
/// and Linux).
const MAX_NAME_BYTES: usize = 255;

/// What a temporary name adds to the part of the target's name it keeps:
/// `.` + `.dekto-` + 16 hex digits.
const TEMPORARY_OVERHEAD_BYTES: usize = 1 + ".dekto-".len() + 16;

/// The mode a new file is created with, before the umask: `0o666`, what `File::create`
/// uses.
const NEW_FILE_MODE: Mode = Mode::RUSR
    .union(Mode::WUSR)
    .union(Mode::RGRP)
    .union(Mode::WGRP)
    .union(Mode::ROTH)
    .union(Mode::WOTH);

/// The permission bits copied from a file being replaced, `0o777`. Set-user-ID,
/// set-group-ID and sticky are not: new content does not inherit a privilege the old
/// content had.
const KEPT_MODE_BITS: Mode = Mode::RWXU.union(Mode::RWXG).union(Mode::RWXO);

/// Why [`replace_at`] did not replace the file. Only [`Self::SyncDirectory`] comes after
/// the new content took the name ([`Self::replaced`]); every other variant leaves the
/// entry at the name as it was. No message names the file or its directory.
#[derive(Debug, Error)]
pub enum ReplaceError {
    /// The name is empty, `.` or `..`, or holds `/` or a NUL byte. Nothing was touched.
    #[error("the name is not a plain file name")]
    InvalidName,
    /// An entry exists at the name and is not a regular file: a directory, a symlink (never
    /// followed), a FIFO, a socket or a device. Nothing was written.
    #[error("it is not a regular file")]
    NotRegularFile,
    /// Looking up the entry at the name failed, other than it not existing. Nothing was
    /// written.
    #[error("it could not be looked up: {0}")]
    Inspect(io::Error),
    /// Creating the temporary failed, for example in a read-only directory. Nothing was
    /// written.
    #[error("the temporary file could not be created: {0}")]
    CreateTemporary(io::Error),
    /// Every one of the bounded number of temporary names was taken.
    #[error("every temporary name tried was taken")]
    TemporaryNamesTaken,
    /// Writing the bytes to the temporary failed (a full disk, a quota).
    #[error("the temporary file could not be written: {0}")]
    Write(io::Error),
    /// Giving the temporary the replaced file's permission bits failed.
    #[error("the temporary file's permissions could not be set: {0}")]
    SetMode(io::Error),
    /// Flushing the temporary to storage failed.
    #[error("the temporary file could not be flushed: {0}")]
    Sync(io::Error),
    /// Renaming the temporary over the name failed, for example because a directory took
    /// the name after it was looked up.
    #[error("the file could not be replaced: {0}")]
    Rename(io::Error),
    /// The new content took the name, but flushing the directory failed, so a power loss
    /// may still bring the old file back.
    #[error("the file was replaced but its directory could not be flushed: {0}")]
    SyncDirectory(io::Error),
}

impl ReplaceError {
    /// Whether the new content took the name before the failure: true for
    /// [`Self::SyncDirectory`] only.
    #[must_use]
    pub fn replaced(&self) -> bool {
        matches!(self, Self::SyncDirectory(_))
    }
}

/// Replaces the whole content of the file `name` in `directory` with `bytes`, or creates
/// it, atomically.
///
/// The bytes go to a new temporary sibling, `.<name>.dekto-<16 hex digits>` (the name part
/// cut on a character boundary so the whole fits 255 bytes), created with `O_EXCL` and
/// `O_NOFOLLOW`: that, not the random suffix, is what keeps the write off any existing
/// entry; the suffix only keeps two writers from colliding, and a taken name is retried a
/// bounded number of times. The temporary is flushed to storage, renamed over `name`, and
/// the directory is flushed. A replaced file's permission bits (`0o777`, not set-ID or
/// sticky) are copied exactly; a new file gets `0o666` less the umask. Its owner, extended
/// attributes and ACLs are not kept, and a hard link to it keeps the old content. The old
/// file's own write permission is not consulted, only the directory's.
///
/// An entry at `name` that is not a regular file is refused before anything is written and
/// is never followed or replaced. On every failure before the rename the temporary is
/// removed (unless removing it fails too) and the entry at `name` is unchanged. A process
/// that dies mid-call can leave the temporary behind.
///
/// # Errors
/// Returns the [`ReplaceError`] for the step that failed.
pub fn replace_at(directory: &File, name: &str, bytes: &[u8]) -> Result<(), ReplaceError> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err(ReplaceError::InvalidName);
    }
    let kept = match statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {
            Some(Mode::from_raw_mode(stat.st_mode).intersection(KEPT_MODE_BITS))
        }
        Ok(_) => return Err(ReplaceError::NotRegularFile),
        Err(Errno::NOENT) => None,
        Err(errno) => return Err(ReplaceError::Inspect(errno.into())),
    };
    replace_with(directory, name, bytes, kept, random_suffix)
}

/// The steps of [`replace_at`] after the entry at `name` was checked: `kept` is the mode
/// of the regular file being replaced, `None` for a new file, and `suffixes` names the
/// temporaries to try.
fn replace_with(
    directory: &File,
    name: &str,
    bytes: &[u8],
    kept: Option<Mode>,
    suffixes: impl FnMut() -> u64,
) -> Result<(), ReplaceError> {
    let mut temporary = Temporary::create(directory, name, kept, suffixes)?;
    step!(Write, temporary.file.write_all(bytes)).map_err(ReplaceError::Write)?;
    if let Some(mode) = kept {
        // Exact bits, whatever the umask took off at creation; before the flush, so one
        // flush makes both the bytes and the mode durable.
        step!(
            SetMode,
            fchmod(&temporary.file, mode).map_err(io::Error::from)
        )
        .map_err(ReplaceError::SetMode)?;
    }
    step!(Sync, temporary.file.sync_all()).map_err(ReplaceError::Sync)?;
    temporary.rename_over(name)?;
    step!(SyncDirectory, directory.sync_all()).map_err(ReplaceError::SyncDirectory)
}

/// A temporary sibling this call created, removed on drop unless it was renamed over the
/// target. Only a name `create_new_at` made is ever held, so the drop never removes an
/// entry another program made.
struct Temporary<'directory> {
    directory: &'directory File,
    name: String,
    file: File,
    renamed: bool,
}

impl<'directory> Temporary<'directory> {
    /// Creates a new temporary for `target` in `directory`, trying a fresh suffix whenever
    /// the name is taken, at most [`MAX_TEMPORARY_ATTEMPTS`] times. `kept` is the mode of
    /// the file being replaced, `None` for a new file.
    fn create(
        directory: &'directory File,
        target: &str,
        kept: Option<Mode>,
        mut suffixes: impl FnMut() -> u64,
    ) -> Result<Self, ReplaceError> {
        // Created with the final bits where they are known, so the temporary is never
        // readable by more than the file it becomes (the umask can only remove bits).
        let mode = kept.unwrap_or(NEW_FILE_MODE);
        for _ in 0..MAX_TEMPORARY_ATTEMPTS {
            let name = temporary_name(target, suffixes());
            match create_new_at(directory, &name, mode) {
                Ok(file) => {
                    return Ok(Self {
                        directory,
                        name,
                        file,
                        renamed: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(ReplaceError::CreateTemporary(error)),
            }
        }
        Err(ReplaceError::TemporaryNamesTaken)
    }

    /// Renames the temporary over `target`; from then on the drop leaves the name alone.
    fn rename_over(&mut self, target: &str) -> Result<(), ReplaceError> {
        step!(
            Rename,
            renameat(self.directory, self.name.as_str(), self.directory, target)
                .map_err(io::Error::from)
        )
        .map_err(ReplaceError::Rename)?;
        self.renamed = true;
        Ok(())
    }
}

impl Drop for Temporary<'_> {
    fn drop(&mut self) {
        if !self.renamed {
            // The step's error is the one reported; a temporary that cannot be removed
            // either stays, as after a crash.
            let _ = unlinkat(self.directory, self.name.as_str(), AtFlags::empty());
        }
    }
}

/// `.<target>.dekto-<suffix in 16 hex digits>`, with `target` cut on a character boundary
/// so the name fits [`MAX_NAME_BYTES`].
fn temporary_name(target: &str, suffix: u64) -> String {
    let end = target.floor_char_boundary(MAX_NAME_BYTES - TEMPORARY_OVERHEAD_BYTES);
    // `floor_char_boundary` returns a character boundary no greater than the length.
    let kept = &target[..end];
    format!(".{kept}.dekto-{suffix:016x}")
}

/// A suffix no other process can predict: std's per-process random hash keys over this
/// process's id and a count that never repeats within it.
fn random_suffix() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    RandomState::new().hash_one((std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

#[cfg(test)]
mod tests;
