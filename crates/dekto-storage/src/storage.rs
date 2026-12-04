//! The process-wide handle to an app's store: what the JS thread calls and the writer
//! takes from.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use thiserror::Error;

use crate::codec::Map;
use crate::error::StorageError;
use crate::mirror::{Batch, Entry, MemoryReason, Mirror};

/// Why a [`Storage`] call changed and returned nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CallError {
    /// The call breaks a limit.
    #[error(transparent)]
    Refused(#[from] StorageError),
    /// The calling session was stopped or interrupted before the call took effect. Code
    /// `stopped`.
    #[error("the calling session has stopped")]
    Stopped,
}

impl CallError {
    /// The stable code JavaScript sees: [`StorageError::code`] for a refused call, and
    /// `stopped` for [`CallError::Stopped`].
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Refused(error) => error.code(),
            Self::Stopped => "stopped",
        }
    }
}

/// What [`Storage::wait`] gives the writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The changes since the previous take; may be empty on the last turn.
    pub batch: Batch,
    /// No turn follows: a stop was requested, or the store is memory-only. The batch
    /// holds every change recorded before the stop request.
    pub last: bool,
}

/// An app's key-value store for this whole process, shared by every session.
///
/// Cloning gives another handle to the same store. Each call takes one lock once, checks
/// the whole call, then applies all of it or none of it, so every call sees the effect of
/// every call that returned before it, in any session, and the store is always the state
/// after some call. No call does file I/O or waits for a thread that does: a writer takes
/// the changes ([`Storage::take`], [`Storage::wait`]) and writes them outside the lock.
#[derive(Clone)]
pub struct Storage {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when the writer has something to do: changes, a stop request, or the
    /// flip to memory-only.
    turn: Condvar,
}

struct State {
    mirror: Mirror,
    stop_requested: bool,
}

impl State {
    fn writer_has_turn(&self) -> bool {
        self.stop_requested || self.mirror.memory_reason().is_some() || self.mirror.has_pending()
    }
}

impl std::fmt::Debug for Storage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The keys and values are the app's data; say only how the store keeps them.
        formatter
            .debug_struct("Storage")
            .field("memory_reason", &self.memory_reason())
            .finish_non_exhaustive()
    }
}

impl Storage {
    /// A store whose changes a writer takes and writes to disk, starting from `map` (what
    /// the store file held). A map that breaks a store limit is kept as it is; sets are
    /// then refused until removals bring it back within the limits. A map replayed from a
    /// file never does.
    #[must_use]
    pub fn persistent(map: Map) -> Self {
        Self::new(Mirror::persistent(map))
    }

    /// A store whose changes last only as long as the process, starting from `map` (empty,
    /// or the snapshot a busy store gave). [`Storage::is_persistent`] is `false` and
    /// [`Storage::memory_reason`] is `reason`; every call works as on a persistent store.
    #[must_use]
    pub fn memory(reason: MemoryReason, map: Map) -> Self {
        Self::new(Mirror::memory(reason, map))
    }

    fn new(mirror: Mirror) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    mirror,
                    stop_requested: false,
                }),
                turn: Condvar::new(),
            }),
        }
    }

    /// Each key's value, in the order asked, `None` for a key with none.
    ///
    /// `interrupted` runs under the store's lock before anything is read, and a `true`
    /// refuses the call; it must not call this store.
    ///
    /// # Errors
    ///
    /// [`CallError::Stopped`] when `interrupted` says so; otherwise
    /// [`StorageError::KeyTooLarge`] for a key over [`MAX_KEY_BYTES`](crate::MAX_KEY_BYTES),
    /// or [`StorageError::CallTooLarge`] when the keys and the values found pass
    /// [`MAX_CALL_BYTES`](crate::MAX_CALL_BYTES).
    pub fn get(
        &self,
        keys: &[impl AsRef<str>],
        interrupted: impl FnOnce() -> bool,
    ) -> Result<Vec<Option<Box<str>>>, CallError> {
        let state = self.admit(interrupted)?;
        Ok(state.mirror.get(keys)?)
    }

    /// Every key, in code point order (the order of their UTF-8 bytes).
    ///
    /// `interrupted` is checked as for [`Storage::get`].
    ///
    /// # Errors
    ///
    /// [`CallError::Stopped`] when `interrupted` says so.
    pub fn keys(&self, interrupted: impl FnOnce() -> bool) -> Result<Vec<Box<str>>, CallError> {
        let state = self.admit(interrupted)?;
        Ok(state.mirror.keys())
    }

    /// Sets each entry's key to its value, in order, so a key named twice keeps its last
    /// value. The store limits are checked on the state after the whole call: either every
    /// entry applies or none does.
    ///
    /// `interrupted` is checked as for [`Storage::get`], before anything changes.
    ///
    /// # Errors
    ///
    /// [`CallError::Stopped`] when `interrupted` says so; otherwise
    /// [`StorageError::KeyTooLarge`], [`StorageError::CallTooLarge`] when the keys and
    /// values pass [`MAX_CALL_BYTES`](crate::MAX_CALL_BYTES), or
    /// [`StorageError::TooManyKeys`] or [`StorageError::StoreFull`] when the result would
    /// break a store limit.
    pub fn set(
        &self,
        entries: &[Entry<'_>],
        interrupted: impl FnOnce() -> bool,
    ) -> Result<(), CallError> {
        let mut state = self.admit(interrupted)?;
        state.mirror.set(entries)?;
        self.changed(state);
        Ok(())
    }

    /// Removes each key that has a value; a key without one is no error.
    ///
    /// `interrupted` is checked as for [`Storage::get`], before anything changes.
    ///
    /// # Errors
    ///
    /// [`CallError::Stopped`] when `interrupted` says so; otherwise
    /// [`StorageError::KeyTooLarge`] or [`StorageError::CallTooLarge`], with nothing
    /// removed.
    pub fn remove(
        &self,
        keys: &[impl AsRef<str>],
        interrupted: impl FnOnce() -> bool,
    ) -> Result<(), CallError> {
        let mut state = self.admit(interrupted)?;
        state.mirror.remove(keys)?;
        self.changed(state);
        Ok(())
    }

    /// Removes every key.
    ///
    /// `interrupted` is checked as for [`Storage::get`], before anything changes.
    ///
    /// # Errors
    ///
    /// [`CallError::Stopped`] when `interrupted` says so.
    pub fn clear(&self, interrupted: impl FnOnce() -> bool) -> Result<(), CallError> {
        let mut state = self.admit(interrupted)?;
        let removed = state.mirror.clear();
        self.changed(state);
        // Freeing every entry costs time in the store's size; do it outside the lock.
        drop(removed);
        Ok(())
    }

    /// Whether changes reach the disk: `false` from launch for a memory-only store, and
    /// from the moment [`Storage::stop_persisting`] runs.
    #[must_use]
    pub fn is_persistent(&self) -> bool {
        self.memory_reason().is_none()
    }

    /// Why changes stay in memory, or `None` while they reach the disk.
    #[must_use]
    pub fn memory_reason(&self) -> Option<MemoryReason> {
        self.lock().mirror.memory_reason()
    }

    /// Takes the changes recorded since the previous take, leaving none, without waiting.
    /// The lock is held for constant time, except after the pending changes passed
    /// [`MAX_PENDING_BYTES`](crate::MAX_PENDING_BYTES), when the batch is a
    /// [`Batch::Rewrite`] copy of the map. A memory-only store gives an empty batch.
    #[must_use]
    pub fn take(&self) -> Batch {
        self.lock().mirror.take()
    }

    /// Blocks the calling thread (the writer's) until there are changes, a stop was
    /// requested or the store became memory-only, then takes the changes as
    /// [`Storage::take`] does. A turn is never lost: a change or stop request made at any
    /// time before this call is seen by it.
    #[must_use]
    pub fn wait(&self) -> Turn {
        let state = self.lock();
        let mut state = self
            .shared
            .turn
            .wait_while(state, |state| !state.writer_has_turn())
            .unwrap_or_else(PoisonError::into_inner);
        let last = state.stop_requested || state.mirror.memory_reason().is_some();
        Turn {
            batch: state.mirror.take(),
            last,
        }
    }

    /// Asks the writer to finish: its current or next [`Storage::wait`] returns with every
    /// change recorded so far and marks the turn the last. Changes after this still apply
    /// to the store and are recorded; only a further [`Storage::take`] or
    /// [`Storage::wait`] takes them, so a writer that ends at the last turn leaves them in
    /// memory.
    pub fn request_stop(&self) {
        self.lock().stop_requested = true;
        self.shared.turn.notify_all();
    }

    /// Makes the store memory-only for the rest of the process: pending changes are
    /// dropped (they stay in the store), later changes record nothing,
    /// [`Storage::is_persistent`] becomes `false` and [`Storage::memory_reason`] gives
    /// `reason`. A store that is already memory-only keeps its first reason.
    pub fn stop_persisting(&self, reason: MemoryReason) {
        self.lock().mirror.stop_persisting(reason);
        self.shared.turn.notify_all();
    }

    /// Takes the lock and refuses the call if its session was interrupted. The check runs
    /// under the lock so that once a replaced session's interrupt is raised, none of its
    /// calls can apply after a call of the session that replaced it.
    fn admit(
        &self,
        interrupted: impl FnOnce() -> bool,
    ) -> Result<MutexGuard<'_, State>, CallError> {
        let state = self.lock();
        if interrupted() {
            return Err(CallError::Stopped);
        }
        Ok(state)
    }

    /// Releases the lock after a change, then wakes the writer if it has work.
    fn changed(&self, state: MutexGuard<'_, State>) {
        let wake = state.mirror.has_pending();
        drop(state);
        if wake {
            self.shared.turn.notify_all();
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Only an `interrupted` hook can panic while the lock is held, and it runs before
        // anything changes, so a poisoned lock still guards a whole state.
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
