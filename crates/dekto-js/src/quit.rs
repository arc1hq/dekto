//! The one quit question that waits for a session's JS (QUIT-2): native asks whether the app
//! may quit, and takes the question back when JS does not get to it in time.
//!
//! Asking, taking back and JS taking the question share one short lock, so a question is
//! either delivered to JS or taken back, never both. Neither of native's calls waits for JS,
//! and no queue of other work holds them up.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::SyncSender};

use dekto_core::QuitRequestId;

use super::Message;

/// The question JS has not taken yet, with room for one.
#[derive(Default)]
pub(crate) struct QuitSlot(Mutex<State>);

#[derive(Default)]
struct State {
    waiting: Option<QuitRequestId>,
    /// The session ended: nothing waits, and nothing will.
    closed: bool,
    /// Wakes the runtime the slot belongs to, once it is spawned.
    wake: Option<SyncSender<Message>>,
}

impl QuitSlot {
    /// Lets later questions wake the runtime behind `wake`. Does nothing once the slot is
    /// closed.
    pub(crate) fn connect(&self, wake: &SyncSender<Message>) {
        let mut state = self.lock();
        if !state.closed {
            state.wake = Some(wake.clone());
        }
    }

    fn ask(&self, request: QuitRequestId) {
        let wake = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            state.waiting = Some(request);
            state.wake.clone()
        };
        if let Some(wake) = wake {
            // Full means a wake is already pending, and JS looks at the slot again.
            let _ = wake.try_send(Message::Wake);
        }
    }

    fn take_back(&self, request: QuitRequestId) -> bool {
        let mut state = self.lock();
        state.closed
            || state
                .waiting
                .take_if(|waiting| *waiting == request)
                .is_some()
    }

    /// The question that waits, which goes on waiting.
    pub(crate) fn waiting(&self) -> Option<QuitRequestId> {
        self.lock().waiting
    }

    /// Takes `request` for JS. False when it no longer waits: native took it back since
    /// [`QuitSlot::waiting`] named it, or the session ended.
    pub(crate) fn take(&self, request: QuitRequestId) -> bool {
        let mut state = self.lock();
        state
            .waiting
            .take_if(|waiting| *waiting == request)
            .is_some()
    }

    /// Drops the question that waits and every later one.
    pub(crate) fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.waiting = None;
        state.wake = None;
    }

    /// Every change of the state is whole before anything can panic, so a lock poisoned
    /// elsewhere still guards a whole state.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where native asks one runtime's app whether it may quit. Clones share its one question.
///
/// Native asks only while the app has a listener, which
/// [`Output::QuitRequests`](crate::Output::QuitRequests) says, and the app's decision comes
/// back as [`Output::QuitAnswer`](crate::Output::QuitAnswer).
#[derive(Clone)]
pub struct QuitRequests(pub(crate) Arc<QuitSlot>);

impl QuitRequests {
    /// Leaves `request` for the session's JS, in place of one JS has not taken, and wakes it.
    /// Never waits for JS.
    ///
    /// JS takes the question only once no alert or open or save panel result waits for it, so
    /// a result completed before this call is settled first and the listener can show an alert
    /// of its own. Does nothing once the runtime has stopped (a fatal, heap exhaustion, a
    /// shutdown or the end of its run): [`QuitRequests::withdraw`] then says so.
    pub fn ask(&self, request: dekto_core::QuitRequestId) {
        self.0.ask(request);
    }

    /// Takes `request` back, and returns whether the app will not answer it. Never waits for
    /// JS.
    ///
    /// True when JS had not taken it, which it now never will, and once the runtime has
    /// stopped. False when JS took it first: its listener has run or will, and may answer.
    #[must_use]
    pub fn withdraw(&self, request: dekto_core::QuitRequestId) -> bool {
        self.0.take_back(request)
    }
}

impl fmt::Debug for QuitRequests {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QuitRequests")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
