//! The store directory at launch, and the writer thread that owns it afterwards.
//!
//! The writer waits for changes, takes them as one batch and writes them, outside the
//! store's lock, so no JS call waits for the disk. A batch that could not be written is
//! kept and written with the next one: when the next change wakes the writer, or at quit.
//! It never retries by itself, so a failing disk costs nothing while JS changes nothing.
use super::{AppStorage, MEMORY_ONLY, Say, memory_line, writing};
use dekto_storage::{
    Batch, MAX_PENDING_BYTES, Map, MemoryReason, Opened, Storage, Store, StoreError, Turn, Usage,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Opens the store directory at `path` for the process: its data and a writer when this
/// process holds its lock or it does not exist yet, otherwise memory-only storage with one
/// line saying why.
pub(super) fn open(path: &Path, say: Say, wait: Duration) -> std::io::Result<AppStorage> {
    let (storage, store) = match Store::open(path) {
        Ok(Opened::Locked { store, map, repair }) => {
            if let Some(repair) = repair {
                say(&repair.to_string());
            }
            (Storage::persistent(map), Some(store))
        }
        Ok(Opened::Absent) => (Storage::persistent(Map::new()), None),
        Ok(Opened::Busy { map }) => {
            return Ok(memory(MemoryReason::Busy, map, say));
        }
        Ok(Opened::Newer { format }) => {
            return Ok(memory(MemoryReason::Newer { format }, Map::new(), say));
        }
        Err(error) => {
            say(&format!(
                "{MEMORY_ONLY}its storage could not be opened: {error}"
            ));
            // No reason names an unusable directory; the line gives the detail.
            return Ok(AppStorage::in_memory(
                MemoryReason::NoLocation,
                Map::new(),
                say,
            ));
        }
    };
    let directory = Directory {
        path: path.to_owned(),
        store,
    };
    writing(storage, directory, say, wait)
}

fn memory(reason: MemoryReason, map: Map, say: Say) -> AppStorage {
    say(&memory_line(reason));
    AppStorage::in_memory(reason, map, say)
}

/// Where the writer puts batches: the store directory, or a test's stand-in.
pub(crate) trait Disk {
    /// Writes `batch` onto what the earlier writes left, whole or not at all.
    ///
    /// # Errors
    /// [`WriteError::Failed`] when nothing was written, or [`WriteError::Taken`] when the
    /// store belongs to another instance.
    fn write(&mut self, batch: &Batch) -> Result<(), WriteError>;

    /// Flushes what was written to storage, for a clean quit.
    ///
    /// # Errors
    /// The flush's failure.
    fn sync(&mut self) -> Result<(), StoreError>;
}

/// Why [`Disk::write`] wrote nothing.
#[derive(Debug)]
pub(crate) enum WriteError {
    /// The write failed; the same changes may be written later.
    Failed(StoreError),
    /// Another instance of the app owns the store, so nothing may ever be written to it.
    Taken(MemoryReason),
}

/// The store directory. `store` is `None` until the first batch when the directory did
/// not exist at launch: an app that never writes creates nothing.
struct Directory {
    path: PathBuf,
    store: Option<Store>,
}

impl Disk for Directory {
    fn write(&mut self, batch: &Batch) -> Result<(), WriteError> {
        let store = match &mut self.store {
            Some(store) => store,
            None => self
                .store
                .insert(Store::create(&self.path).map_err(|error| {
                    match error {
                        StoreError::Busy => WriteError::Taken(MemoryReason::Busy),
                        // Writing would append to, or compact away, data this process never
                        // read.
                        StoreError::Exists => WriteError::Taken(MemoryReason::Appeared),
                        error => WriteError::Failed(error),
                    }
                })?),
        };
        let written = match batch {
            Batch::Changes { .. } => store
                .append(batch.clears(), &batch.changes().collect::<Vec<_>>())
                .map(drop),
            // A copy: a failed compaction leaves the batch to be tried again.
            Batch::Rewrite(map) => store.compact(map.clone()),
        };
        written.map_err(WriteError::Failed)
    }

    fn sync(&mut self) -> Result<(), StoreError> {
        self.store.as_ref().map_or(Ok(()), Store::sync)
    }
}

/// Writes `storage`'s changes to `disk` until a turn is the last: a stop was requested,
/// or the store became memory-only. Prints one line when writing starts to fail, one when
/// it works again, and one when the last changes could not be written or flushed at quit.
pub(crate) fn write(storage: &Storage, disk: &mut impl Disk, say: &Say) {
    let mut unwritten: Option<Unwritten> = None;
    loop {
        let Turn { batch, last } = storage.wait();
        let attempt = match unwritten.take() {
            None => Unwritten::fresh(batch),
            Some(held) => held.then(batch, storage),
        };
        if !attempt.batch.is_empty() {
            match disk.write(&attempt.batch) {
                Ok(()) => {
                    if attempt.retried {
                        say("the changes a failed write kept are written now");
                    }
                }
                Err(WriteError::Failed(error)) => {
                    if last {
                        say(&format!(
                            "could not write the last changes before quitting: {error}"
                        ));
                    } else if !attempt.retried {
                        say(&format!(
                            "could not write: {error}; the changes are kept and written \
                             with the next ones"
                        ));
                    }
                    unwritten = Some(attempt.kept());
                }
                Err(WriteError::Taken(reason)) => {
                    storage.stop_persisting(reason);
                    say(&memory_line(reason));
                    return;
                }
            }
        }
        if last {
            if let Err(error) = disk.sync() {
                say(&format!(
                    "could not flush the store before quitting: {error}"
                ));
            }
            return;
        }
    }
}

/// A batch to write, and what the writer knows of it.
struct Unwritten {
    batch: Batch,
    /// [`charge`] of `batch` when known: for a batch kept after a failed write.
    bytes: Option<usize>,
    /// Whether an earlier write of some of these changes failed.
    retried: bool,
}

impl Unwritten {
    /// A batch just taken.
    const fn fresh(batch: Batch) -> Self {
        Self {
            batch,
            bytes: None,
            retried: false,
        }
    }

    /// This batch, whose write failed, kept for the next try.
    fn kept(self) -> Self {
        let bytes = self.bytes.unwrap_or_else(|| charge(&self.batch));
        Self {
            batch: self.batch,
            bytes: Some(bytes),
            retried: true,
        }
    }

    /// The kept changes followed by `later`'s, as one batch. Kept changes larger than
    /// [`MAX_PENDING_BYTES`] become a copy of the whole store instead, so a disk that keeps
    /// failing while JS changes ever new keys cannot grow them without bound.
    fn then(self, later: Batch, storage: &Storage) -> Self {
        let bytes = self.bytes.unwrap_or_else(|| charge(&self.batch));
        let (batch, bytes) = merge(self.batch, bytes, later);
        if bytes > MAX_PENDING_BYTES
            && let Some(state) = snapshot(storage)
        {
            return Self {
                batch: state,
                bytes: Some(0),
                retried: true,
            };
        }
        Self {
            batch,
            bytes: Some(bytes),
            retried: true,
        }
    }
}

/// What a batch's changes are charged: each key and value, a removal as an empty value,
/// plus the overhead, as the store charges entries; 0 for a [`Batch::Rewrite`], which
/// holds a store and so is within the store's limits.
fn charge(batch: &Batch) -> usize {
    match batch {
        Batch::Changes { changes, .. } => changes
            .iter()
            .map(|(key, value)| Usage::charge(key, value.as_deref().unwrap_or("")))
            .sum(),
        Batch::Rewrite(_) => 0,
    }
}

/// `earlier`, charged `bytes`, followed by `later`, as one batch, and its charge.
fn merge(earlier: Batch, bytes: usize, later: Batch) -> (Batch, usize) {
    match (earlier, later) {
        (_, later @ (Batch::Rewrite(_) | Batch::Changes { clear: true, .. })) => {
            let bytes = charge(&later);
            (later, bytes)
        }
        (Batch::Rewrite(mut map), Batch::Changes { changes, .. }) => {
            for (key, value) in changes {
                match value {
                    Some(value) => {
                        map.insert(key, value);
                    }
                    None => {
                        map.remove(&key);
                    }
                }
            }
            (Batch::Rewrite(map), 0)
        }
        (
            Batch::Changes {
                clear,
                changes: mut kept,
            },
            Batch::Changes { changes, .. },
        ) => {
            let mut bytes = bytes;
            for (key, value) in changes {
                let added = Usage::charge(&key, value.as_deref().unwrap_or(""));
                if let Some(previous) = kept.get(&key) {
                    bytes = bytes
                        .saturating_sub(Usage::charge(&key, previous.as_deref().unwrap_or("")));
                }
                bytes = bytes.saturating_add(added);
                kept.insert(key, value);
            }
            (
                Batch::Changes {
                    clear,
                    changes: kept,
                },
                bytes,
            )
        }
    }
}

/// The whole store as it is now, as a batch that replaces everything written: every key
/// and its value, then the changes made meanwhile, which the reads did not see together,
/// taken so that the batch is the state after some call. `None` when the reads were
/// refused, as changes between them can make a read of every value pass the call limit;
/// the next turn tries again.
fn snapshot(storage: &Storage) -> Option<Batch> {
    let keys = storage.keys(|| false).ok()?;
    let values = storage.get(&keys, || false).ok()?;
    let map: Map = keys
        .into_iter()
        .zip(values)
        // A key removed between the two reads has no value; the taken changes remove it.
        .filter_map(|(key, value)| Some((key, value?)))
        .collect();
    let (batch, _) = merge(Batch::Rewrite(map), 0, storage.take());
    Some(batch)
}
