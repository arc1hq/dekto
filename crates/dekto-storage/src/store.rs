//! The store directory: one process at a time holds its lock and reads, repairs, appends
//! to and compacts the app's store file; any other opener gets a read-only snapshot.
//!
//! The directory's path is native launch configuration and trusted; what is inside it is
//! not (AGENTS.md invariant 6). Its entries:
//!
//! - `lock`: the advisory `flock` the locked store holds until it drops;
//! - `data`: the store file, a header and frames ([`encode_frame`]);
//! - `data.tmp`: a rewrite in progress, removed when the store opens;
//! - `data.bad`: the last file a repair set aside, replaced by the next one.
//!
//! Durability: an append is followed by a plain `fsync`, which on macOS hands the bytes to
//! the drive but may leave them in its cache. A rewrite (compaction or repair) writes
//! `data.tmp`, flushes it to storage (`File::sync_all`, which is `F_FULLFSYNC` on macOS),
//! renames it over `data` and flushes the directory to storage, the update store's
//! sequence (`docs/ota.md`, "The store"). A crash leaves the old file or the new one.

// One hook, in `step`: tests make any filesystem change fail, tear a write after some of
// its bytes, or copy the directory just before a change as a crash there would leave it.
#[cfg(test)]
macro_rules! fault {
    ($operation:expr, $phase:ident) => {
        crate::store::crash_tests::reached($operation, crate::store::crash_tests::Phase::$phase)?
    };
}

#[cfg(not(test))]
macro_rules! fault {
    ($($ignored:tt)*) => {};
}

#[cfg(test)]
macro_rules! torn {
    ($operation:expr, $bytes:expr) => {
        crate::store::crash_tests::torn($operation, $bytes)
    };
}

#[cfg(not(test))]
macro_rules! torn {
    ($operation:expr, $bytes:expr) => {
        $bytes
    };
}

mod files;
mod view;

use std::fmt;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

use thiserror::Error;

use crate::codec::{
    Change, Damage, EncodeError, Ending, HEADER, Map, Replay, Replayed, encode_frame, replay,
};
use crate::error::StorageError;
use crate::limits::COMPACT_SLACK_BYTES;
use files::{BAD_FILE, DATA_FILE, Found, Lock, TEMP_FILE};
use view::View;

/// What [`Store::open`] found in a store directory.
#[derive(Debug)]
pub enum Opened {
    /// This process now holds the directory's lock, until `store` drops.
    Locked {
        /// The open store.
        store: Store,
        /// What the store holds: the whole file, or after a repair its readable prefix.
        map: Map,
        /// The repair the open made, if any, for the `[storage]` line.
        repair: Option<Repair>,
    },
    /// Another open store, in this process or another, holds the lock. Nothing was
    /// written or removed.
    Busy {
        /// A read-only snapshot: the file's frames up to the first that is not whole and
        /// valid, which another writer's append in progress can leave at the end.
        map: Map,
    },
    /// The file names a format above [`FORMAT`](crate::FORMAT): a newer Dekto wrote it.
    /// Nothing in the directory was written or removed (the lock file is created if it
    /// was missing), and no lock is held. The same holds when another instance holds the
    /// lock.
    Newer {
        /// The format the file's header names.
        format: u32,
    },
    /// The directory does not exist: nothing was ever stored. Nothing was created.
    Absent,
}

/// A repair [`Store::open`] made: it set the file it found aside as `data.bad` and wrote
/// what it could read of it as a fresh `data`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repair {
    /// What was wrong with the file.
    pub cause: RepairCause,
    /// How many keys the readable prefix, and so the store, holds.
    pub keys: usize,
}

/// What was wrong with a file [`Store::open`] repaired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairCause {
    /// It ended in a write a crash or power loss interrupted ([`Ending::Unfinished`]).
    Unfinished,
    /// It held bytes this crate would not have written ([`Ending::Damaged`]).
    Damaged(Damage),
    /// `data` was a symlink, a directory or another entry that is not a regular file. It
    /// was neither followed nor read; the store starts empty.
    NotAFile,
}

impl fmt::Display for Repair {
    /// The text after `[storage] ` on the line the runner prints for the repair.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys = self.keys;
        match self.cause {
            RepairCause::Unfinished => write!(
                formatter,
                "an unfinished write was dropped ({keys} keys kept); the file as found is data.bad"
            ),
            RepairCause::Damaged(damage) => write!(
                formatter,
                "the file was damaged ({damage}); kept what was readable ({keys} keys); the file as found is data.bad"
            ),
            RepairCause::NotAFile => formatter.write_str(
                "data was not a regular file; started empty; what was found is data.bad",
            ),
        }
    }
}

/// What [`Store::append`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// Nothing: the batch was empty.
    Nothing,
    /// One frame at the end of the file.
    Appended,
    /// A fresh file holding the whole store, instead of a frame.
    Compacted,
}

/// A filesystem operation the store performs, named in its errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOperation {
    /// Creating the store directory and its missing parents.
    CreateDirectory,
    /// Opening the store directory.
    OpenDirectory,
    /// Opening, creating or taking the lock file's lock.
    Lock,
    /// Opening or reading `data`.
    ReadData,
    /// Checking whether `data` exists.
    CheckData,
    /// Removing a leftover `data.tmp`.
    RemoveTemp,
    /// Creating `data.tmp`.
    CreateTemp,
    /// Writing `data.tmp`.
    WriteTemp,
    /// Flushing `data.tmp` to storage.
    SyncTemp,
    /// Removing the previous `data.bad`.
    RemoveBad,
    /// Setting the file being repaired aside as `data.bad`.
    SetAside,
    /// Renaming `data.tmp` over `data`.
    RenameTemp,
    /// Flushing the store directory to storage after the rename.
    SyncDirectory,
    /// Appending a frame to `data`.
    WriteFrame,
    /// Flushing an appended frame (plain `fsync`).
    SyncFrame,
    /// Cutting `data` back to its length before a failed append.
    Truncate,
    /// Flushing `data` to storage.
    SyncData,
}

impl fmt::Display for FileOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CreateDirectory => "creating the storage directory",
            Self::OpenDirectory => "opening the storage directory",
            Self::Lock => "locking the storage",
            Self::ReadData => "reading data",
            Self::CheckData => "checking for data",
            Self::RemoveTemp => "removing data.tmp",
            Self::CreateTemp => "creating data.tmp",
            Self::WriteTemp => "writing data.tmp",
            Self::SyncTemp => "flushing data.tmp",
            Self::RemoveBad => "removing the previous data.bad",
            Self::SetAside => "setting data aside as data.bad",
            Self::RenameTemp => "replacing data",
            Self::SyncDirectory => "flushing the storage directory",
            Self::WriteFrame => "appending to data",
            Self::SyncFrame => "flushing an append to data",
            Self::Truncate => "cutting a failed append from data",
            Self::SyncData => "flushing data",
        })
    }
}

/// Why the store could not be opened, created or written.
#[derive(Debug, Error)]
pub enum StoreError {
    /// [`Store::create`]: another open store holds the lock.
    #[error("another instance holds the storage lock")]
    Busy,
    /// [`Store::create`]: `data` exists, so another instance created the store after this
    /// process found none. It was left as it is.
    #[error("the storage directory already holds data")]
    Exists,
    /// The lock file is a symlink, a directory or another entry that is not a regular file.
    #[error("the storage {name} is not a regular file")]
    NotAFile {
        /// The entry's name.
        name: &'static str,
    },
    /// A batch or map would break a store limit; nothing was written.
    #[error("{0}")]
    Limit(#[from] StorageError),
    /// A batch does not encode; nothing was written.
    #[error("{0}")]
    Encode(#[from] EncodeError),
    /// A filesystem operation failed.
    #[error("{operation} failed: {error}")]
    Io {
        /// What the store was doing.
        operation: FileOperation,
        /// The error.
        error: io::Error,
    },
}

/// An open, locked store directory. At most one exists per directory at a time across
/// processes: the exclusive advisory lock on `lock` is taken when it opens and released
/// when it drops.
///
/// It keeps its own copy of what its file holds, the writer's view, and writes changes
/// against it. A file it writes always replays [`Ending::Clean`] to that view, and is
/// never longer than the header, twice [`MAX_STORE_BYTES`](crate::MAX_STORE_BYTES) and
/// [`COMPACT_SLACK_BYTES`], below [`MAX_FILE_BYTES`](crate::MAX_FILE_BYTES).
#[derive(Debug)]
pub struct Store {
    directory: File,
    /// Held, never read: dropping it releases the lock.
    _lock: Lock,
    /// `None` until the store's first write when the directory had no `data`.
    data: Option<Data>,
    view: View,
    /// A failed append could not be cut back, so `data` may hold bytes past `length` and
    /// the next write must rewrite the file instead of appending after them.
    needs_rewrite: bool,
}

/// The open store file and its length, which every byte the store wrote and kept ends
/// within.
#[derive(Debug)]
struct Data {
    file: File,
    length: usize,
}

impl Store {
    /// Opens the store directory at `directory`, a native-configured location.
    ///
    /// Takes the lock without waiting, then reads `data` (at most
    /// [`MAX_FILE_BYTES`](crate::MAX_FILE_BYTES) + 1 bytes, never following a symlink) and
    /// replays it. A newer format is left untouched. Otherwise a leftover `data.tmp` is
    /// removed, and a file that does not replay clean, or a `data` that is not a regular
    /// file, is repaired: a fresh `data` holding the readable prefix is written and flushed
    /// to storage as `data.tmp`, the file found is set aside as `data.bad`, and the fresh
    /// one is renamed over `data`. A crash at any point leaves `data` replaying to the
    /// readable prefix. With the lock held elsewhere, nothing is written.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotAFile`] for an unusable lock file, or the first filesystem failure,
    /// such as a non-empty directory at `data.tmp` or `data.bad`.
    pub fn open(directory: &Path) -> Result<Opened, StoreError> {
        let directory = match files::open_directory(directory) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Opened::Absent),
            Err(error) => return Err(failed(FileOperation::OpenDirectory)(error)),
        };
        let Some(lock) = files::take_lock(&directory)? else {
            return read_only(&directory);
        };
        let found = files::read_data(&directory, true).map_err(failed(FileOperation::ReadData))?;
        let content = match found {
            Found::Missing => Content::Missing,
            Found::NotAFile => Content::NotAFile,
            Found::File { file, bytes } => match replay(&bytes) {
                Replay::Newer { format } => return Ok(Opened::Newer { format }),
                Replay::Read(replayed) => Content::File {
                    data: Data {
                        file,
                        length: bytes.len(),
                    },
                    replayed,
                },
            },
        };
        step(FileOperation::RemoveTemp, || {
            files::remove(&directory, TEMP_FILE)
        })?;
        let mut store = Self {
            directory,
            _lock: lock,
            data: None,
            view: View::default(),
            needs_rewrite: false,
        };
        let repair = match content {
            Content::Missing => None,
            Content::NotAFile => Some((RepairCause::NotAFile, SetAside::Move)),
            Content::File { data, replayed } => {
                let ending = replayed.ending;
                store.view = View::replayed(replayed);
                match ending {
                    Ending::Clean => {
                        store.data = Some(data);
                        None
                    }
                    Ending::Unfinished => Some((RepairCause::Unfinished, SetAside::Link)),
                    Ending::Damaged(damage) => Some((RepairCause::Damaged(damage), SetAside::Link)),
                }
            }
        };
        if let Some((_, aside)) = repair {
            // A failure after the rename is reported too: the repair is then in place, but
            // this run does not count on it surviving a power loss.
            store.rewrite(aside).map_err(|failure| failure.error)?;
        }
        let map = store.view.map().clone();
        let repair = repair.map(|(cause, _)| Repair {
            cause,
            keys: map.len(),
        });
        Ok(Opened::Locked { store, map, repair })
    }

    /// Creates the store directory at `directory` (mode 0700, with any missing parents)
    /// and takes its lock, for a process whose [`Store::open`] found it
    /// [`Opened::Absent`]. The store is empty; its first write creates `data`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Busy`] when another instance holds the lock, [`StoreError::Exists`]
    /// when `data` exists (another instance created the store and wrote to it meanwhile;
    /// nothing is changed), [`StoreError::NotAFile`] for an unusable lock file, or the
    /// first filesystem failure.
    pub fn create(directory: &Path) -> Result<Self, StoreError> {
        step(FileOperation::CreateDirectory, || {
            files::create_directories(directory)
        })?;
        let directory =
            files::open_directory(directory).map_err(failed(FileOperation::OpenDirectory))?;
        let lock = files::take_lock(&directory)?.ok_or(StoreError::Busy)?;
        if files::exists(&directory, DATA_FILE).map_err(failed(FileOperation::CheckData))? {
            return Err(StoreError::Exists);
        }
        step(FileOperation::RemoveTemp, || {
            files::remove(&directory, TEMP_FILE)
        })?;
        Ok(Self {
            directory,
            _lock: lock,
            data: None,
            view: View::default(),
            needs_rewrite: false,
        })
    }

    /// Writes one batch: with `clear`, every key is removed first, then `changes` apply in
    /// order. It goes to the end of the file as one frame followed by a plain `fsync`, or,
    /// when [`Store::should_compact`] says the frame would make the file too long (and
    /// before the first write), as a compaction: a fresh file holding the whole store,
    /// written as a repair writes one. An empty batch writes nothing.
    ///
    /// A batch applies whole or not at all. When an append fails, the file is cut back to
    /// its length before it; should that fail too, the next write compacts instead of
    /// appending after the stray bytes.
    ///
    /// # Errors
    ///
    /// [`StoreError::Encode`] for a key over [`MAX_KEY_BYTES`](crate::MAX_KEY_BYTES) or a
    /// frame over [`MAX_PAYLOAD_BYTES`](crate::MAX_PAYLOAD_BYTES), [`StoreError::Limit`]
    /// when the store would pass a limit, or a filesystem failure. After any error but
    /// one, the store and its file are as before the call. The exception is a failure
    /// flushing the directory after a compaction's rename
    /// ([`FileOperation::SyncDirectory`]): the batch is then in the file, though perhaps
    /// not past a power loss. Writing the same changes again is harmless either way.
    pub fn append(&mut self, clear: bool, changes: &[Change<'_>]) -> Result<Written, StoreError> {
        if !clear && changes.is_empty() {
            return Ok(Written::Nothing);
        }
        let mut frame = Vec::new();
        encode_frame(&mut frame, clear, changes.iter().copied())?;
        let applied = self.view.apply(clear, changes)?;
        if self.should_compact(frame.len(), self.view.usage().bytes()) {
            return match self.rewrite(SetAside::None) {
                Ok(()) => Ok(Written::Compacted),
                Err(failure) => {
                    if !failure.renamed {
                        self.view.undo(applied);
                    }
                    Err(failure.error)
                }
            };
        }
        let Some(data) = self.data.as_mut() else {
            unreachable!("should_compact is true while the store has no file");
        };
        match append_frame(data, &frame) {
            Ok(()) => Ok(Written::Appended),
            Err(failure) => {
                self.needs_rewrite |= !failure.cut_back;
                self.view.undo(applied);
                Err(failure.error)
            }
        }
    }

    /// Whether [`Store::append`] compacts instead of appending a frame of `frame_bytes`
    /// that leaves `live_bytes` (as [`Usage::bytes`](crate::Usage::bytes) charges them)
    /// in the store: always before the first write or after an append that could not be
    /// cut back, and otherwise when the file would pass the header, twice `live_bytes`
    /// and [`COMPACT_SLACK_BYTES`]. Each byte written is so rewritten about once, and no
    /// file the store writes passes the bound its own docs state.
    #[must_use]
    pub fn should_compact(&self, frame_bytes: usize, live_bytes: usize) -> bool {
        let Some(data) = &self.data else {
            return true;
        };
        let bound = HEADER
            .len()
            .saturating_add(live_bytes.saturating_mul(2))
            .saturating_add(COMPACT_SLACK_BYTES);
        self.needs_rewrite || data.length.saturating_add(frame_bytes) > bound
    }

    /// Replaces everything the store holds with `map`, as a compaction: the fallback when
    /// the pending changes were dropped and the whole store is written again.
    ///
    /// # Errors
    ///
    /// [`StoreError::Limit`] when `map` breaks a store limit (a key over
    /// [`MAX_KEY_BYTES`](crate::MAX_KEY_BYTES) included), or a filesystem failure. As for
    /// [`Store::append`], only a failure flushing the directory after the rename leaves
    /// `map` in place; after any other the store is as before.
    pub fn compact(&mut self, map: Map) -> Result<(), StoreError> {
        let previous = std::mem::replace(&mut self.view, View::of(map)?);
        self.rewrite(SetAside::None).map_err(|failure| {
            if !failure.renamed {
                self.view = previous;
            }
            failure.error
        })
    }

    /// Flushes the store file to storage (`F_FULLFSYNC` on macOS), for a clean quit.
    ///
    /// # Errors
    ///
    /// The flush's failure.
    pub fn sync(&self) -> Result<(), StoreError> {
        match &self.data {
            Some(data) => step(FileOperation::SyncData, || data.file.sync_all()),
            None => Ok(()),
        }
    }

    /// Writes the view as a fresh `data` through `data.tmp`, setting the file found aside
    /// as `aside` says, and makes the fresh file the store's.
    fn rewrite(&mut self, aside: SetAside) -> Result<(), Rewrite> {
        let mut bytes = HEADER.to_vec();
        let entries = self.view.map().iter();
        if encode_frame(
            &mut bytes,
            true,
            entries.map(|(key, value)| Change::Set { key, value }),
        )
        .is_err()
        {
            unreachable!("a view within the store limits encodes as one frame");
        }
        let before = |error| Rewrite {
            error,
            renamed: false,
        };
        let temp = write_temp(&self.directory, &bytes, aside).map_err(before)?;
        if let Err(error) = step(FileOperation::RenameTemp, || {
            files::rename(&self.directory, TEMP_FILE, DATA_FILE)
        }) {
            // The rename's error is the one to report; a temp file left behind goes at the
            // next open.
            let _ = files::remove(&self.directory, TEMP_FILE);
            return Err(before(error));
        }
        self.data = Some(Data {
            file: temp,
            length: bytes.len(),
        });
        self.needs_rewrite = false;
        step(FileOperation::SyncDirectory, || self.directory.sync_all()).map_err(|error| Rewrite {
            error,
            renamed: true,
        })
    }
}

/// What [`Store::open`] found at `data` while holding the lock.
enum Content {
    Missing,
    NotAFile,
    File { data: Data, replayed: Replayed },
}

/// How a rewrite sets the file it replaces aside as `data.bad`.
#[derive(Clone, Copy)]
enum SetAside {
    /// It does not: a compaction replaces a valid file.
    None,
    /// A second name, so `data` keeps naming the damaged file until the rename replaces
    /// it, and a crash in between leaves it to be repaired again.
    Link,
    /// A rename, for a `data` that is not a regular file: a hard link cannot name a
    /// directory, and with nothing readable in it a crash before the fresh file lands
    /// leaves the same empty store as after.
    Move,
}

/// A failed rewrite, and whether its rename had already replaced `data`.
struct Rewrite {
    error: StoreError,
    renamed: bool,
}

/// Writes `bytes` to a new `data.tmp` and flushes it to storage, then sets `data` aside.
/// On failure the temp file is removed.
fn write_temp(directory: &File, bytes: &[u8], aside: SetAside) -> Result<File, StoreError> {
    step(FileOperation::RemoveTemp, || {
        files::remove(directory, TEMP_FILE)
    })?;
    let temp = step(FileOperation::CreateTemp, || {
        files::create_new(directory, TEMP_FILE)
    })?;
    let written = write_step(FileOperation::WriteTemp, &temp, bytes, 0)
        .and_then(|()| step(FileOperation::SyncTemp, || temp.sync_all()))
        .and_then(|()| set_aside(directory, aside));
    if let Err(error) = written {
        // The write's error is the one to report; a temp file left behind goes at the next
        // open.
        let _ = files::remove(directory, TEMP_FILE);
        return Err(error);
    }
    Ok(temp)
}

fn set_aside(directory: &File, aside: SetAside) -> Result<(), StoreError> {
    let name_aside: fn(&File, &str, &str) -> io::Result<()> = match aside {
        SetAside::None => return Ok(()),
        SetAside::Link => files::link,
        SetAside::Move => files::rename,
    };
    step(FileOperation::RemoveBad, || {
        files::remove(directory, BAD_FILE)
    })?;
    step(FileOperation::SetAside, || {
        name_aside(directory, DATA_FILE, BAD_FILE)
    })
}

/// A failed append, and whether the file was cut back to its length before it.
struct AppendFailure {
    error: StoreError,
    cut_back: bool,
}

/// Appends `frame` at the end of `data` and flushes it; on failure cuts `data` back.
fn append_frame(data: &mut Data, frame: &[u8]) -> Result<(), AppendFailure> {
    let offset = data.length as u64;
    let written = write_step(FileOperation::WriteFrame, &data.file, frame, offset).and_then(|()| {
        step(FileOperation::SyncFrame, || {
            rustix::fs::fsync(&data.file).map_err(io::Error::from)
        })
    });
    match written {
        Ok(()) => {
            data.length += frame.len();
            Ok(())
        }
        Err(error) => {
            let cut_back = step(FileOperation::Truncate, || data.file.set_len(offset)).is_ok();
            Err(AppendFailure { error, cut_back })
        }
    }
}

/// The read-only snapshot for a directory whose lock another store holds.
fn read_only(directory: &File) -> Result<Opened, StoreError> {
    match files::read_data(directory, false).map_err(failed(FileOperation::ReadData))? {
        Found::File { bytes, .. } => Ok(match replay(&bytes) {
            Replay::Newer { format } => Opened::Newer { format },
            Replay::Read(replayed) => Opened::Busy { map: replayed.map },
        }),
        Found::Missing | Found::NotAFile => Ok(Opened::Busy { map: Map::new() }),
    }
}

/// The error mapper for a failed `operation`.
fn failed(operation: FileOperation) -> impl Fn(io::Error) -> StoreError {
    move |error| StoreError::Io { operation, error }
}

/// Runs one filesystem change. Every change the store makes passes through here, which is
/// where tests make it fail or stop just before it as a crash would.
fn step<T>(
    operation: FileOperation,
    change: impl FnOnce() -> io::Result<T>,
) -> Result<T, StoreError> {
    fault!(operation, Before);
    let value = change().map_err(failed(operation))?;
    fault!(operation, After);
    Ok(value)
}

/// Writes `bytes` at `offset` of `file` as one [`step`].
fn write_step(
    operation: FileOperation,
    file: &File,
    bytes: &[u8],
    offset: u64,
) -> Result<(), StoreError> {
    step(operation, || {
        file.write_all_at(torn!(operation, bytes), offset)
    })
}

#[cfg(test)]
mod crash_tests;

#[cfg(test)]
mod tests;
