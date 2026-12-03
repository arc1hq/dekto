//! The stop notice of a session that another may replace before anyone sees it.
use dekto_gpui::{Handle, NoticeClosed, NoticeRefused};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A session's stop notice, held from the session's start until whoever may replace the
/// session decides. While it is held, a stop shows no notice: the replacement covers the
/// stopped session's last frame instead. Released, the notice a stop owed is shown, and
/// later stops show theirs as without it.
pub(crate) struct HeldNotice {
    state: Mutex<State>,
}

enum State {
    /// `owed` is the window of the session once it has stopped.
    Held {
        owed: Option<Handle>,
    },
    Released,
}

impl HeldNotice {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::Held { owed: None }),
        })
    }

    /// Keeps the notice that the session of `handle` owes, if the notice is held. Returns
    /// false once it is released: the session then shows its notice itself.
    pub(crate) fn hold(&self, handle: &Handle) -> bool {
        match &mut *self.state() {
            State::Held { owed } => {
                *owed = Some(handle.clone());
                true
            }
            State::Released => false,
        }
    }

    /// Releases the notice on a worker thread, which may wait for queue space behind the
    /// stopped session's last commits: the main thread drains it, and closing the window
    /// wakes the wait.
    ///
    /// # Errors
    /// Returns that the window no longer takes the notice.
    pub(crate) fn release_waiting(&self) -> Result<(), NoticeClosed> {
        self.release().map_or(Ok(()), |owed| owed.show_stopped())
    }

    /// Releases the notice on the main thread, which never waits.
    ///
    /// # Errors
    /// Returns that the window refused the notice: its queue is full of the stopped
    /// session's last commits, or it is closed.
    pub(crate) fn release_now(&self) -> Result<(), NoticeRefused> {
        self.release()
            .map_or(Ok(()), |owed| owed.try_show_stopped())
    }

    /// The window of a stop that is owed its notice. The lock is not held across the
    /// renderer call that shows it.
    fn release(&self) -> Option<Handle> {
        match std::mem::replace(&mut *self.state(), State::Released) {
            State::Held { owed } => owed,
            State::Released => None,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while the state is held, so a poisoned one is still whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
