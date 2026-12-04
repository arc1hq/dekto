//! The store's own copy of what its file holds, and how a batch is applied to it so that
//! a write that fails can be taken back.

use std::mem;

use crate::codec::{Change, Map, Replayed};
use crate::error::StorageError;
use crate::limits::{MAX_KEY_BYTES, Usage};

/// The entries the store's file holds, and what they are charged. `usage` always tracks
/// `map` exactly, every key is at most [`MAX_KEY_BYTES`] and the store limits hold, so the
/// whole view always encodes as one frame that replays.
#[derive(Debug, Default)]
pub(super) struct View {
    map: Map,
    usage: Usage,
}

/// What [`View::apply`] changed, so [`View::undo`] can put it back.
pub(super) struct Applied<'a> {
    usage: Usage,
    /// The whole map as it was before a batch that cleared it.
    cleared: Option<Map>,
    /// Each key a batch without a clear changed, with the value it had before, in order.
    previous: Vec<(&'a str, Option<Box<str>>)>,
}

impl View {
    /// A view of `map`, or why `map` breaks a store limit.
    pub(super) fn of(map: Map) -> Result<Self, StorageError> {
        let mut usage = Usage::default();
        for (key, value) in &map {
            if key.len() > MAX_KEY_BYTES {
                return Err(StorageError::KeyTooLarge { bytes: key.len() });
            }
            usage.add(key, value);
        }
        usage.check()?;
        Ok(Self { map, usage })
    }

    /// The view of a replayed file, whose usage already tracks its map within the limits.
    pub(super) fn replayed(replayed: Replayed) -> Self {
        Self {
            map: replayed.map,
            usage: replayed.usage,
        }
    }

    pub(super) const fn map(&self) -> &Map {
        &self.map
    }

    pub(super) const fn usage(&self) -> Usage {
        self.usage
    }

    /// Applies a batch in order, or nothing of it when the result would break a store
    /// limit. The caller has already encoded the batch, which refuses a key over
    /// [`MAX_KEY_BYTES`]. Costs `log n` per change; a clear keeps the old map whole until
    /// the batch is kept.
    pub(super) fn apply<'a>(
        &mut self,
        clear: bool,
        changes: &[Change<'a>],
    ) -> Result<Applied<'a>, StorageError> {
        let mut applied = Applied {
            usage: self.usage,
            cleared: None,
            previous: Vec::new(),
        };
        debug_assert!(
            changes
                .iter()
                .all(|change| key_bytes(change) <= MAX_KEY_BYTES),
            "a batch is encoded, which refuses a long key, before it is applied"
        );
        if clear {
            applied.cleared = Some(mem::take(&mut self.map));
            self.usage = Usage::default();
        }
        for &change in changes {
            let (key, previous) = match change {
                Change::Set { key, value } => {
                    let previous = self.map.insert(key.into(), value.into());
                    if let Some(previous) = &previous {
                        self.usage.remove(key, previous);
                    }
                    self.usage.add(key, value);
                    (key, previous)
                }
                Change::Remove { key } => {
                    let previous = self.map.remove(key);
                    if let Some(previous) = &previous {
                        self.usage.remove(key, previous);
                    }
                    (key, previous)
                }
            };
            if applied.cleared.is_none() {
                applied.previous.push((key, previous));
            }
        }
        if let Err(error) = self.usage.check() {
            self.undo(applied);
            return Err(error);
        }
        Ok(applied)
    }

    /// Takes back the batch [`View::apply`] returned `applied` for, which must be the
    /// last batch applied.
    pub(super) fn undo(&mut self, applied: Applied<'_>) {
        self.usage = applied.usage;
        if let Some(map) = applied.cleared {
            self.map = map;
            return;
        }
        for (key, previous) in applied.previous.into_iter().rev() {
            match previous {
                Some(previous) => self.map.insert(key.into(), previous),
                None => self.map.remove(key),
            };
        }
    }
}

const fn key_bytes(change: &Change<'_>) -> usize {
    match *change {
        Change::Set { key, .. } | Change::Remove { key } => key.len(),
    }
}
