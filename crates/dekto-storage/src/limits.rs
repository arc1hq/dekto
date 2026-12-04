//! The limits an app's key-value store is held to, and how a map is charged against them.
//!
//! Each value is a literal expression with no reference to another constant, so a
//! TypeScript mirror could be pinned to it (docs/decisions/LIMIT-PINS.md). The relations
//! between them are pinned by this crate's tests instead.

use crate::error::StorageError;

/// Longest key in UTF-8 bytes. A call with a longer key is refused with
/// [`StorageError::KeyTooLarge`], and [`replay`](crate::replay) stops at a frame that holds
/// one.
pub const MAX_KEY_BYTES: usize = 1024;

/// Most bytes the live entries of one store are charged together, each entry costing
/// [`Usage::charge`] (its key and value bytes plus [`ENTRY_OVERHEAD_BYTES`]). A change that
/// would take the store past it is refused with [`StorageError::StoreFull`], and
/// [`replay`](crate::replay) stops at a frame that would.
pub const MAX_STORE_BYTES: usize = 8 * 1024 * 1024;

/// Bytes every live entry is charged on top of its key and value, so a store cannot hold an
/// unbounded number of empty values within [`MAX_STORE_BYTES`].
pub const ENTRY_OVERHEAD_BYTES: usize = 64;

/// Most live keys in one store. A change that would take the store past it is refused with
/// [`StorageError::TooManyKeys`], and [`replay`](crate::replay) stops at a frame that would.
pub const MAX_ENTRIES: usize = 65_536;

/// Most key and value bytes one call carries, counting what it reads as well as what it
/// writes. A larger call is refused with [`StorageError::CallTooLarge`]. A read of every
/// key and value of a full store fits.
pub const MAX_CALL_BYTES: usize = 8 * 1024 * 1024;

/// Most bytes of changes waiting for the disk before they are dropped and the next write
/// rewrites the whole store instead, so a stalled disk cannot grow the pending changes
/// without bound. No call sees it.
pub const MAX_PENDING_BYTES: usize = 16 * 1024 * 1024;

/// Bytes a store file may grow past twice its live bytes before the writer compacts it
/// instead of appending. With [`MAX_STORE_BYTES`] it bounds every file this crate writes
/// below [`MAX_FILE_BYTES`].
pub const COMPACT_SLACK_BYTES: usize = 1024 * 1024;

/// Longest store file [`replay`](crate::replay) reads. A file this crate writes stays
/// below it, so only a damaged or foreign file reaches it, and replay reports the excess
/// as damage.
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

/// The store file format this crate writes and reads. [`replay`](crate::replay) reports a
/// file with a larger format as [`Replay::Newer`](crate::Replay::Newer) and reads nothing
/// from it.
pub const FORMAT: u32 = 1;

/// What the live entries of a map are charged against [`MAX_STORE_BYTES`] and
/// [`MAX_ENTRIES`].
///
/// It tracks a map only as long as every entry added is later removed with the same key
/// and value; [`replay`](crate::replay) keeps it that way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    bytes: usize,
    entries: usize,
}

impl Usage {
    /// What one entry is charged: its key and value bytes plus [`ENTRY_OVERHEAD_BYTES`].
    #[must_use]
    pub const fn charge(key: &str, value: &str) -> usize {
        key.len() + value.len() + ENTRY_OVERHEAD_BYTES
    }

    /// Sum of [`Usage::charge`] over the live entries.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.bytes
    }

    /// Number of live entries.
    #[must_use]
    pub const fn entries(self) -> usize {
        self.entries
    }

    /// Counts an entry that was not live before.
    pub(crate) const fn add(&mut self, key: &str, value: &str) {
        self.bytes += Self::charge(key, value);
        self.entries += 1;
    }

    /// Uncounts a live entry, given the key and value it was added with.
    pub(crate) fn remove(&mut self, key: &str, value: &str) {
        let charge = Self::charge(key, value);
        debug_assert!(
            self.entries > 0 && self.bytes >= charge,
            "only an added entry is removed"
        );
        self.bytes -= charge;
        self.entries -= 1;
    }

    /// Whether a store with this usage is within the limits.
    ///
    /// # Errors
    ///
    /// [`StorageError::TooManyKeys`] past [`MAX_ENTRIES`], otherwise
    /// [`StorageError::StoreFull`] past [`MAX_STORE_BYTES`].
    pub const fn check(self) -> Result<(), StorageError> {
        if self.entries > MAX_ENTRIES {
            Err(StorageError::TooManyKeys {
                entries: self.entries,
            })
        } else if self.bytes > MAX_STORE_BYTES {
            Err(StorageError::StoreFull { bytes: self.bytes })
        } else {
            Ok(())
        }
    }
}
