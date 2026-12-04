//! Why a storage call was refused.

use thiserror::Error;

use crate::limits::{MAX_CALL_BYTES, MAX_ENTRIES, MAX_KEY_BYTES, MAX_STORE_BYTES};

/// A storage call that breaks a limit. A refused call changes nothing.
///
/// Each variant has a stable [`code`](StorageError::code) that JavaScript sees as the
/// thrown error's `code`; the codes never change meaning once shipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StorageError {
    /// A key is longer than [`MAX_KEY_BYTES`]. Code `too_large`.
    #[error("a key of {bytes} bytes is longer than {MAX_KEY_BYTES} bytes")]
    KeyTooLarge {
        /// The key's length in UTF-8 bytes.
        bytes: usize,
    },
    /// One call carries more than [`MAX_CALL_BYTES`] of keys and values. Code `too_large`.
    #[error("a call of {bytes} bytes is larger than {MAX_CALL_BYTES} bytes")]
    CallTooLarge {
        /// The call's key and value bytes, counted up to the first byte past the limit or
        /// in full.
        bytes: usize,
    },
    /// The store would be charged more than [`MAX_STORE_BYTES`]. Code `storage_full`.
    #[error("the store would hold {bytes} bytes, more than {MAX_STORE_BYTES}")]
    StoreFull {
        /// What the store would be charged after the change.
        bytes: usize,
    },
    /// The store would hold more than [`MAX_ENTRIES`] keys. Code `storage_full`.
    #[error("the store would hold {entries} keys, more than {MAX_ENTRIES}")]
    TooManyKeys {
        /// How many keys the store would hold after the change.
        entries: usize,
    },
}

impl StorageError {
    /// The stable code JavaScript sees: `too_large` for a key or call over its limit,
    /// `storage_full` for a store that would pass its limits.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyTooLarge { .. } | Self::CallTooLarge { .. } => "too_large",
            Self::StoreFull { .. } | Self::TooManyKeys { .. } => "storage_full",
        }
    }
}
