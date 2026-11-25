//! The load that waits for its bundle to be read.
use super::{message::Message, output::Lines};
use crate::{Load, LoadError};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// At most one load: the newest. Reading its bundle can take long, or for ever if it
/// names a pipe, and must not keep a quit behind it from being read.
#[derive(Default)]
pub(crate) struct Loads {
    slot: Mutex<Slot>,
    changed: Condvar,
}

#[derive(Default)]
struct Slot {
    newest: Option<Load>,
    closed: bool,
}

impl Loads {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `load` the one to serve next, in place of one that is not being served yet.
    pub(crate) fn put(&self, load: Load) {
        self.slot().newest = Some(load);
        self.changed.notify_all();
    }

    /// Serves no later load.
    pub(crate) fn close(&self) {
        let mut slot = self.slot();
        slot.closed = true;
        slot.newest = None;
        drop(slot);
        self.changed.notify_all();
    }

    /// Serves loads through `load` until [`Loads::close`], reporting what it cannot read,
    /// while the CLI reads the lines that loads cause. Call it on a thread of its own.
    pub(crate) fn serve(&self, lines: &Lines, load: impl Fn(Load) -> Result<(), LoadError>) {
        while self.wait() && lines.wait_for_room() {
            let Some(newest) = self.slot().newest.take() else {
                // Closed while waiting for room.
                return;
            };
            let session = newest.session.get();
            match load(newest) {
                Ok(()) => {}
                // The process is ending, which the CLI is told.
                Err(LoadError::Closed) => return,
                Err(error @ LoadError::Bundle(_)) => {
                    lines.keep(Message::load_failed(session, error.to_string()));
                }
            }
        }
    }

    /// Waits for a load, which stays in the slot; false once closed.
    fn wait(&self) -> bool {
        let slot = self
            .changed
            .wait_while(self.slot(), |slot| slot.newest.is_none() && !slot.closed)
            .unwrap_or_else(PoisonError::into_inner);
        !slot.closed
    }
}

#[cfg(test)]
mod tests;
