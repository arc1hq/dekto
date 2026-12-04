//! An app's persistent key-value store, with no UI, JavaScript engine or network
//! dependency.
//!
//! Keys and values are strings. The store lives in one file of checksummed frames
//! ([`encode_frame`]) that [`replay`] reads back strictly: the file is untrusted input
//! (AGENTS.md invariant 6), so any bytes give a reported [`Ending`], never a panic, and a
//! frame applies whole or not at all. Every store is held to the `MAX_*` limits, and a call
//! that would break one is refused with a [`StorageError`] whose code JavaScript sees.
//!
//! On unix, a [`Store`] owns one app's store directory under an exclusive lock: it opens
//! and repairs the file, appends each batch of changes and compacts the file when it grows
//! past twice the store.

mod codec;
mod error;
mod limits;
mod mirror;
mod storage;
#[cfg(unix)]
mod store;

pub use codec::{
    Change, Damage, EncodeError, Ending, FrameError, HEADER, HEADER_BYTES, MAX_PAYLOAD_BYTES, Map,
    Replay, Replayed, encode_frame, replay,
};
pub use error::StorageError;
pub use limits::{
    COMPACT_SLACK_BYTES, ENTRY_OVERHEAD_BYTES, FORMAT, MAX_CALL_BYTES, MAX_ENTRIES, MAX_FILE_BYTES,
    MAX_KEY_BYTES, MAX_PENDING_BYTES, MAX_STORE_BYTES, Usage,
};
pub use mirror::{Batch, Changes, Entry, MemoryReason};
pub use storage::{CallError, Storage, Turn};
#[cfg(unix)]
pub use store::{FileOperation, Opened, Repair, RepairCause, Store, StoreError, Written};

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests;
