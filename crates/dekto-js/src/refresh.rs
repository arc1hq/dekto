//! Refresh scripts: code a development command evaluates in a runtime that already runs,
//! so an edit reaches the app without losing its state.
//!
//! A runtime takes them only when [`Options::refresh`](crate::Options::refresh) is on.
//! Nothing in the engine can turn it on later and no `__dekto` member reaches it, so a
//! bundle cannot ask for a refresh. Any thread posts a script through [`Refreshes`] without
//! waiting for JS; JS evaluates it in a later native turn and answers with
//! [`Output::Refreshed`](crate::Output::Refreshed).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::SyncSender};

use super::{Ctx, Exception, Message, Value};

/// UTF-8 bytes of a script's result that reach [`Output::Refreshed`](crate::Output::Refreshed);
/// a longer one is cut on a character boundary. It is what one text in a line of `dekto dev`'s
/// protocol holds, so a whole result crosses that too.
pub const MAX_REFRESH_RESULT_BYTES: usize = 65_536;

/// One script to evaluate in the live context of a running session.
///
/// `Debug` shows the source's byte length only, never its contents.
#[derive(Clone, PartialEq, Eq)]
pub struct Refresh {
    /// The caller's number for it, which [`Output::Refreshed`](crate::Output::Refreshed)
    /// echoes. The engine reads no order from it.
    pub number: u64,
    /// Source filename included in stack traces, its own rather than the bundle's.
    pub name: String,
    /// Classic-script source, evaluated at most once as global code. The caller bounds its
    /// size; the engine heap bounds what it allocates.
    pub source: String,
}

impl fmt::Debug for Refresh {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Refresh")
            .field("number", &self.number)
            .field("name", &self.name)
            .field("source_bytes", &self.source.len())
            .finish()
    }
}

/// Why [`Refreshes::post`] dropped a script. It was not evaluated and gets no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RefreshError {
    /// The runtime was started without [`Options::refresh`](crate::Options::refresh).
    #[error("this runtime takes no refresh scripts")]
    Disabled,
    /// The runtime has stopped: a fatal, heap exhaustion, a shutdown or the end of its run.
    #[error("runtime is stopped")]
    Stopped,
}

/// The one refresh script that waits for a session's JS.
#[derive(Default)]
pub(crate) struct RefreshSlot(Mutex<State>);

#[derive(Default)]
enum State {
    /// [`Options::refresh`](crate::Options::refresh) is off: every script is refused.
    #[default]
    Disabled,
    Open {
        waiting: Option<Refresh>,
        wake: SyncSender<Message>,
    },
    /// The session ended. It cannot open again.
    Closed,
}

impl RefreshSlot {
    /// Lets the slot take scripts and wake the runtime behind `wake` for each. Does nothing
    /// once the slot is open or closed.
    pub(crate) fn open(&self, wake: &SyncSender<Message>) {
        let mut state = self.lock();
        if matches!(*state, State::Disabled) {
            *state = State::Open {
                waiting: None,
                wake: wake.clone(),
            };
        }
    }

    fn post(&self, refresh: Refresh) -> Result<(), RefreshError> {
        let (replaced, wake) = match &mut *self.lock() {
            State::Disabled => return Err(RefreshError::Disabled),
            State::Closed => return Err(RefreshError::Stopped),
            State::Open { waiting, wake } => (waiting.replace(refresh), wake.clone()),
        };
        // A whole script may be megabytes; free it after the lock is released.
        drop(replaced);
        // Full means a wake is already pending, and JS looks at the slot again.
        let _ = wake.try_send(Message::Wake);
        Ok(())
    }

    /// The waiting script, which then waits no more.
    pub(crate) fn take(&self) -> Option<Refresh> {
        match &mut *self.lock() {
            State::Open { waiting, .. } => waiting.take(),
            State::Disabled | State::Closed => None,
        }
    }

    /// Whether a script waits.
    pub(crate) fn ready(&self) -> bool {
        matches!(
            *self.lock(),
            State::Open {
                waiting: Some(_),
                ..
            }
        )
    }

    /// Drops the waiting script and refuses every later one as [`RefreshError::Stopped`].
    /// A slot that never took any keeps saying [`RefreshError::Disabled`].
    pub(crate) fn close(&self) {
        let mut state = self.lock();
        if matches!(*state, State::Open { .. }) {
            let closed = std::mem::replace(&mut *state, State::Closed);
            drop(state);
            drop(closed);
        }
    }

    /// Every change of the state is one whole write, so a panic elsewhere while the lock
    /// was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where refresh scripts for one runtime go. Clones share its one place.
#[derive(Clone)]
pub struct Refreshes(pub(crate) Arc<RefreshSlot>);

impl Refreshes {
    /// Leaves `refresh` for the session's JS and returns without waiting for it. At most
    /// one script waits: a newer one replaces one JS has not taken, which is then never
    /// evaluated and gets no answer.
    ///
    /// A script JS has taken is answered with one
    /// [`Output::Refreshed`](crate::Output::Refreshed), unless the runtime stops before its
    /// turn and microtasks have ended. A script that never ends is never answered; only
    /// [`Handle::shutdown`](crate::Handle::shutdown) interrupts it.
    ///
    /// # Errors
    ///
    /// [`RefreshError::Disabled`] when the runtime's
    /// [`Options::refresh`](crate::Options::refresh) is off, and [`RefreshError::Stopped`]
    /// once the runtime has stopped.
    pub fn post(&self, refresh: Refresh) -> Result<(), RefreshError> {
        self.0.post(refresh)
    }
}

impl fmt::Debug for Refreshes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Refreshes").finish_non_exhaustive()
    }
}

/// Evaluates `refresh` as the bundle was: a sloppy classic script in the global scope, under
/// its own file name. Returns its value as [`Output::Refreshed`](crate::Output::Refreshed)
/// carries it.
pub(crate) fn evaluate(ctx: &Ctx<'_>, refresh: Refresh) -> rquickjs::Result<Option<String>> {
    let mut eval = rquickjs::context::EvalOptions::default();
    eval.filename = Some(refresh.name);
    eval.strict = false;
    let value = match ctx.eval_with_options::<Value, _>(refresh.source, eval) {
        // A NUL in the name or the source, which the binding refuses before the engine runs:
        // thrown here, so that it is reported with a message like any other failure.
        Err(error @ rquickjs::Error::InvalidString(_)) => {
            return Err(Exception::throw_message(ctx, &error.to_string()));
        }
        result => result?,
    };
    let Some(text) = value.as_string() else {
        return Ok(None);
    };
    match text.to_string() {
        Ok(mut text) => {
            text.truncate(text.floor_char_boundary(MAX_REFRESH_RESULT_BYTES));
            text.shrink_to_fit();
            Ok(Some(text))
        }
        // A lone surrogate has no UTF-8 form, and no exception is pending for it.
        Err(rquickjs::Error::Utf8(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
