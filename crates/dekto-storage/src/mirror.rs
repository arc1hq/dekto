//! The process-wide copy of an app's store that every call reads and changes, and the
//! changes waiting for the disk.
//!
//! [`Mirror`] is single-threaded and knows no lock: [`Storage`](crate::Storage) holds it
//! under one mutex and calls one method per call. Each method checks the whole call first
//! and then applies all of it or none, so the map always holds the state after some call,
//! never after half of one.
//!
//! The pending changes keep one invariant: applying them to what the writer last took
//! gives the map. That is why a change that leaves the map as it was records nothing.

use std::collections::BTreeMap;
use std::mem;

use crate::codec::{Change, Map};
use crate::error::StorageError;
use crate::limits::{MAX_CALL_BYTES, MAX_KEY_BYTES, MAX_PENDING_BYTES, Usage};

/// The newest change of each key since the writer last took the pending batch: a value
/// for a set, `None` for a removal. Its order is the keys' code point order.
pub type Changes = BTreeMap<Box<str>, Option<Box<str>>>;

/// One key and the value a call sets it to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    /// The key, at most [`MAX_KEY_BYTES`] bytes.
    pub key: &'a str,
    /// The value it is set to.
    pub value: &'a str,
}

/// Why a store keeps its changes in memory only. The runner prints why; this crate only
/// records it, so the reason can be read back after the fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryReason {
    /// The run names no storage directory: it has no app id, or `HOME` names no usable
    /// place.
    NoLocation,
    /// Another instance of the app holds the store's lock.
    Busy,
    /// The store file names a format above [`FORMAT`](crate::FORMAT): a newer Dekto wrote
    /// it, so it is left as it is.
    Newer {
        /// The format the file names.
        format: u32,
    },
    /// A store file appeared after this process found none at launch: another instance
    /// created it, so writing would append to or compact away data this process never
    /// read.
    Appeared,
}

/// What the writer takes from the mirror in one turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Batch {
    /// The changes since the last take, coalesced: after `clear` (every key removed first,
    /// when set), each key's newest value or removal. Applying them, in order, to the state
    /// the previous batch left gives the map as it was at this take. A turn holds whole
    /// calls, never part of one.
    Changes {
        /// Whether every key is removed before `changes` apply.
        clear: bool,
        /// Each changed key's newest value, or `None` for a removal.
        changes: Changes,
    },
    /// The pending changes passed [`MAX_PENDING_BYTES`] and were dropped: here is the whole
    /// map as it was at this take, for the writer to compact. It replaces every earlier
    /// state.
    Rewrite(Map),
}

impl Batch {
    /// A batch that changes nothing.
    #[must_use]
    pub const fn empty() -> Self {
        Self::Changes {
            clear: false,
            changes: Changes::new(),
        }
    }

    /// Whether the batch changes nothing, so the writer has nothing to write. A
    /// [`Batch::Rewrite`] is never empty, even of an empty map.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Changes { clear, changes } => !clear && changes.is_empty(),
            Self::Rewrite(_) => false,
        }
    }

    /// Whether replaying the batch removes every key first: true for a clear and for a
    /// [`Batch::Rewrite`].
    #[must_use]
    pub const fn clears(&self) -> bool {
        match self {
            Self::Changes { clear, .. } => *clear,
            Self::Rewrite(_) => true,
        }
    }

    /// The batch's changes in key order, as [`encode_frame`](crate::encode_frame) takes
    /// them: a frame of [`Batch::clears`] and these changes, replayed onto the state the
    /// previous batch left, gives the map as it was at this take.
    pub fn changes(&self) -> impl Iterator<Item = Change<'_>> {
        let (changes, rewrite) = match self {
            Self::Changes { changes, .. } => (Some(changes), None),
            Self::Rewrite(map) => (None, Some(map)),
        };
        let changes = changes
            .into_iter()
            .flatten()
            .map(|(key, value)| match value {
                Some(value) => Change::Set { key, value },
                None => Change::Remove { key },
            });
        let rewrite = rewrite
            .into_iter()
            .flatten()
            .map(|(key, value)| Change::Set { key, value });
        changes.chain(rewrite)
    }
}

/// The changes since the writer's last take, held to [`MAX_PENDING_BYTES`].
#[derive(Debug, Default)]
struct Pending {
    clear: bool,
    changes: Changes,
    /// Sum of [`Usage::charge`] over `changes`, a removal charged as an empty value.
    bytes: usize,
    /// The changes passed [`MAX_PENDING_BYTES`] and were dropped; the next take copies the
    /// whole map instead, and nothing is recorded until then.
    rewrite: bool,
}

impl Pending {
    fn is_empty(&self) -> bool {
        !self.rewrite && !self.clear && self.changes.is_empty()
    }

    fn record(&mut self, key: &str, value: Option<&str>) {
        if self.rewrite {
            return;
        }
        self.bytes += Usage::charge(key, value.unwrap_or_default());
        if let Some(earlier) = self.changes.insert(key.into(), value.map(Into::into)) {
            let charge = Usage::charge(key, earlier.as_deref().unwrap_or_default());
            debug_assert!(self.bytes >= charge, "the earlier change was counted");
            self.bytes -= charge;
        }
        if self.bytes > MAX_PENDING_BYTES {
            // A writer that stalls while JS keeps removing distinct keys would otherwise
            // grow the removals without bound; one copy of the map is bounded by the store.
            self.changes = Changes::new();
            self.clear = false;
            self.bytes = 0;
            self.rewrite = true;
        }
    }

    fn record_clear(&mut self) {
        if self.rewrite {
            return;
        }
        self.changes = Changes::new();
        self.bytes = 0;
        self.clear = true;
    }
}

/// Whether the mirror's changes are on their way to the disk.
#[derive(Debug)]
enum Mode {
    /// A writer takes the pending changes.
    Persistent(Pending),
    /// Nothing is recorded; the changes last as long as the process.
    Memory(MemoryReason),
}

/// The map every call reads and changes, what it is charged, and the changes waiting for
/// the writer.
#[derive(Debug)]
pub(crate) struct Mirror {
    map: Map,
    usage: Usage,
    mode: Mode,
}

impl Mirror {
    /// A mirror whose changes the writer takes, starting from `map`.
    pub(crate) fn persistent(map: Map) -> Self {
        Self::new(map, Mode::Persistent(Pending::default()))
    }

    /// A mirror whose changes stay in memory, starting from `map`.
    pub(crate) fn memory(reason: MemoryReason, map: Map) -> Self {
        Self::new(map, Mode::Memory(reason))
    }

    fn new(map: Map, mode: Mode) -> Self {
        let mut usage = Usage::default();
        for (key, value) in &map {
            usage.add(key, value);
        }
        Self { map, usage, mode }
    }

    /// Why the changes stay in memory, or `None` while a writer takes them.
    pub(crate) const fn memory_reason(&self) -> Option<MemoryReason> {
        match self.mode {
            Mode::Persistent(_) => None,
            Mode::Memory(reason) => Some(reason),
        }
    }

    /// Whether [`Mirror::take`] would return a batch that is not empty.
    pub(crate) fn has_pending(&self) -> bool {
        match &self.mode {
            Mode::Persistent(pending) => !pending.is_empty(),
            Mode::Memory(_) => false,
        }
    }

    /// Each key's value, in the order asked, copied out.
    pub(crate) fn get(
        &self,
        keys: &[impl AsRef<str>],
    ) -> Result<Vec<Option<Box<str>>>, StorageError> {
        let mut bytes = check_keys(keys)?;
        // What a call reads counts against its limit too, so a request that names one
        // large value many times cannot copy without bound.
        for key in keys {
            if let Some(value) = self.map.get(key.as_ref()) {
                bytes = add_call_bytes(bytes, value.len())?;
            }
        }
        Ok(keys
            .iter()
            .map(|key| self.map.get(key.as_ref()).cloned())
            .collect())
    }

    /// Every key, in code point order, copied out.
    pub(crate) fn keys(&self) -> Vec<Box<str>> {
        self.map.keys().cloned().collect()
    }

    /// Sets every entry, in order, so a key named twice keeps its last value; or, when the
    /// state after the whole call would break a store limit, sets none.
    pub(crate) fn set(&mut self, entries: &[Entry<'_>]) -> Result<(), StorageError> {
        let mut bytes = 0;
        for entry in entries {
            check_key(entry.key)?;
            bytes = add_call_bytes(bytes, entry.key.len())?;
            bytes = add_call_bytes(bytes, entry.value.len())?;
        }
        let mut last: BTreeMap<&str, &str> = BTreeMap::new();
        for entry in entries {
            last.insert(entry.key, entry.value);
        }
        let mut usage = self.usage;
        for (&key, &value) in &last {
            if let Some(previous) = self.map.get(key) {
                usage.remove(key, previous);
            }
            usage.add(key, value);
        }
        usage.check()?;
        self.usage = usage;
        for (key, value) in last {
            match self.map.get_mut(key) {
                Some(previous) if **previous == *value => continue,
                Some(previous) => *previous = value.into(),
                None => {
                    self.map.insert(key.into(), value.into());
                }
            }
            self.record(key, Some(value));
        }
        Ok(())
    }

    /// Removes every key that has a value.
    pub(crate) fn remove(&mut self, keys: &[impl AsRef<str>]) -> Result<(), StorageError> {
        check_keys(keys)?;
        for key in keys {
            let key = key.as_ref();
            if let Some(previous) = self.map.remove(key) {
                self.usage.remove(key, &previous);
                self.record(key, None);
            }
        }
        Ok(())
    }

    /// Removes every key, returning the old entries so the caller can free them after it
    /// releases the lock.
    pub(crate) fn clear(&mut self) -> Map {
        if self.map.is_empty() {
            return Map::new();
        }
        self.usage = Usage::default();
        if let Mode::Persistent(pending) = &mut self.mode {
            pending.record_clear();
        }
        mem::take(&mut self.map)
    }

    /// Takes the pending changes, leaving none. Constant time, except after the pending
    /// changes overflowed, when it copies the map. A memory-only mirror gives an empty
    /// batch.
    pub(crate) fn take(&mut self) -> Batch {
        let Mode::Persistent(pending) = &mut self.mode else {
            return Batch::empty();
        };
        if mem::take(&mut pending.rewrite) {
            return Batch::Rewrite(self.map.clone());
        }
        pending.bytes = 0;
        Batch::Changes {
            clear: mem::take(&mut pending.clear),
            changes: mem::take(&mut pending.changes),
        }
    }

    /// Stops recording changes for good: the pending ones are dropped, the map keeps
    /// serving, and [`Mirror::memory_reason`] gives `reason`. A mirror that is already
    /// memory-only keeps its first reason.
    pub(crate) fn stop_persisting(&mut self, reason: MemoryReason) {
        if let Mode::Persistent(_) = self.mode {
            self.mode = Mode::Memory(reason);
        }
    }

    fn record(&mut self, key: &str, value: Option<&str>) {
        if let Mode::Persistent(pending) = &mut self.mode {
            pending.record(key, value);
        }
    }
}

fn check_key(key: &str) -> Result<(), StorageError> {
    if key.len() > MAX_KEY_BYTES {
        return Err(StorageError::KeyTooLarge { bytes: key.len() });
    }
    Ok(())
}

/// Checks each key's length and their total against the call limit, returning the total.
fn check_keys(keys: &[impl AsRef<str>]) -> Result<usize, StorageError> {
    let mut bytes = 0;
    for key in keys {
        let key = key.as_ref();
        check_key(key)?;
        bytes = add_call_bytes(bytes, key.len())?;
    }
    Ok(bytes)
}

/// Adds `more` to a call's byte count, refusing a count over [`MAX_CALL_BYTES`].
fn add_call_bytes(bytes: usize, more: usize) -> Result<usize, StorageError> {
    let bytes = bytes.saturating_add(more);
    if bytes > MAX_CALL_BYTES {
        return Err(StorageError::CallTooLarge { bytes });
    }
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests;
