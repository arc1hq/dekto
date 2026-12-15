//! The load or refresh that waits for its file to be read.
use super::{message::Message, output::Lines};
use crate::{Load, LoadError, RefreshEnd, RefreshRefusal, refresh::Asked};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// At most one job: the newest load, or without one the newest refresh. Reading its file can
/// take long, or for ever if it names a pipe, and must not keep a quit behind it from being
/// read.
#[derive(Default)]
pub(crate) struct Loads {
    slot: Mutex<Slot>,
    changed: Condvar,
}

#[derive(Default)]
struct Slot {
    newest: Option<Job>,
    closed: bool,
}

enum Job {
    Load(Load),
    Refresh(Asked),
}

impl Loads {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `load` the one to serve next, in place of a load or a refresh that is not being
    /// served yet.
    pub(crate) fn put(&self, load: Load) {
        let replaced = self.slot().newest.replace(Job::Load(load));
        self.changed.notify_all();
        if let Some(Job::Refresh(asked)) = replaced {
            asked.end(RefreshEnd::Superseded);
        }
    }

    /// Makes `asked` the refresh to serve next, in place of one that is not being served yet.
    /// A load that waits will replace the session the refresh is for, so it keeps its place
    /// and the refresh is refused.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the line that asks for a refresh comes with the line protocol's stage"
        )
    )]
    pub(crate) fn refresh(&self, asked: Asked) {
        let (ended, end) = {
            let mut slot = self.slot();
            match slot.newest.take() {
                _ if slot.closed => (asked, RefreshEnd::Stopped),
                Some(load @ Job::Load(_)) => {
                    slot.newest = Some(load);
                    (asked, RefreshEnd::Refused(RefreshRefusal::LoadWaiting))
                }
                // Nobody needs waking: the job it replaces was not taken yet.
                Some(Job::Refresh(older)) => {
                    slot.newest = Some(Job::Refresh(asked));
                    (older, RefreshEnd::Superseded)
                }
                None => {
                    slot.newest = Some(Job::Refresh(asked));
                    self.changed.notify_all();
                    return;
                }
            }
        };
        ended.end(end);
    }

    /// Serves no later load or refresh. A refresh that waits ends as stopped.
    pub(crate) fn close(&self) {
        let mut slot = self.slot();
        slot.closed = true;
        let waiting = slot.newest.take();
        drop(slot);
        self.changed.notify_all();
        if let Some(Job::Refresh(asked)) = waiting {
            asked.end(RefreshEnd::Stopped);
        }
    }

    /// Serves loads through `load`, reporting what it cannot read, and refreshes through
    /// `refresh`, until [`Loads::close`] or until the window takes no more loads, while the
    /// CLI reads the lines they cause. Closed once it returns, so a later refresh still
    /// ends. Call it on a thread of its own.
    pub(crate) fn serve(
        &self,
        lines: &Lines,
        load: impl Fn(Load) -> Result<(), LoadError>,
        refresh: impl Fn(Asked),
    ) {
        while self.wait() && lines.wait_for_room() {
            // A statement of its own: the slot must not stay locked while the job is served.
            let job = self.slot().newest.take();
            let newest = match job {
                Some(Job::Load(newest)) => newest,
                Some(Job::Refresh(asked)) => {
                    refresh(asked);
                    continue;
                }
                // Closed while waiting for room.
                None => break,
            };
            let session = newest.session.get();
            match load(newest) {
                Ok(()) => {}
                // The process is ending, which the CLI is told.
                Err(LoadError::Closed) => break,
                Err(error @ LoadError::Bundle(_)) => {
                    lines.keep(Message::load_failed(session, error.to_string()));
                }
            }
        }
        self.close();
    }

    /// Waits for a job, which stays in the slot; false once closed.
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
