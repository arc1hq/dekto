//! The completion lane: how results that native threads produce reach one session's JS
//! thread. Native module calls ([`crate::module::Lane`]) and app `fetch`
//! ([`crate::http::HttpLane`]) each give a session one lane, and differ only in their
//! [`Ledger`] and in the item an [`Armed`] reply queues when it is lost.
//!
//! A lane is engine-neutral owned data that any thread may post to. Posting never waits
//! for JS: the item waits in the lane until JS takes it in a later native turn, and a
//! wake tells an idle JS thread to look.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::SyncSender};

use super::Message;

/// The per-item rules a [`Lane`] applies: what may join its queue, and what leaving the
/// queue releases. The ledger lives inside the lane's lock, so a check and the push it
/// allows, or a take and the release it records, form one critical section that no other
/// thread can split.
///
/// Both methods run with the lane locked. They must be short, call into no other
/// subsystem and drop nothing that runs foreign code. [`admit`](Self::admit) checks
/// everything before it records anything, so a panic inside it leaves the ledger as it
/// was (see [`Lane`] on poisoning).
pub(crate) trait Ledger<T>: Default {
    /// Why an item was refused.
    type Refusal;

    /// Records `item` as queued, or refuses it without changing the ledger.
    fn admit(&mut self, item: &T) -> Result<(), Self::Refusal>;

    /// Records that `item`, which [`admit`](Self::admit) accepted, left the queue.
    fn taken(&mut self, item: &T);
}

/// Why [`Lane::offer`] did not queue an item. The item comes back so that the caller drops
/// it after the lane's lock is released: it may hold a large value, or a lease whose drop
/// runs client code.
#[derive(Debug)]
pub(crate) enum Unqueued<T, R> {
    /// The lane is closed: its session has ended.
    Closed(T),
    /// The lane's [`Ledger`] refused the item.
    Refused(T, R),
}

/// One session's queue of items posted from any thread, in the order they were posted,
/// until JS takes them.
///
/// Guarantees:
///
/// - **Order.** Items leave in the order [`offer`](Self::offer) queued them: one lock
///   orders every post against every other and against [`take`](Self::take).
/// - **Wakes.** Each queued item sends one wake to the runtime the lane is
///   [connected](Self::connect) to, after the lock is released. A full wake channel
///   refuses the wake and the offer still succeeds: every wake means "look again", so a
///   full channel already holds one JS has yet to act on. A disconnected channel (the
///   runtime has gone) is ignored the same way. Before `connect`, items queue without a
///   wake; the runtime looks at every lane when it starts.
/// - **Close.** [`close`](Self::close) drops what waits, resets the ledger, and turns
///   every later offer into [`Unqueued::Closed`] and every later `connect` into a no-op.
///   It cannot be undone.
/// - **Drops outside the lock.** Nothing the lane holds or refuses is dropped while it is
///   locked: a refused or closed-out item goes back to the caller, and what `close`
///   drains is dropped after the lock is released.
/// - **Bounds.** The lane bounds nothing itself; its [`Ledger`] does. Each ledger states
///   its own bound, and an item it accepts is the only way the queue grows.
///
/// # Poison
///
/// A poisoned lock means a thread panicked while holding it, which no input can cause:
/// only the lane's own operations, its ledger's two methods and a
/// [`with_open`](Self::with_open) update run under the lock. The
/// lane recovers the state and goes on. Its posting side has nowhere to report a failure
/// (an [`Armed`] reply posts from `Drop`, and the public `complete` methods and
/// `EventSink::post` have no error for it), and losing a completion would leave a JS
/// promise pending forever, which invariant 6 forbids as a hang. The state stays well
/// formed through such a panic because every critical section is one queue operation and
/// its ledger record, checked before it is written, or a flag write; a `with_open`
/// update is held to the same rule.
///
/// `transport::ReplySlot` reports a poisoned lock as `Error::Thread` instead, because
/// every caller it has can return that error; its comment says why that suits it.
pub(crate) struct Lane<T, X> {
    state: Mutex<State<T, X>>,
}

struct State<T, X> {
    ready: VecDeque<T>,
    ledger: X,
    /// The session ended: nothing more is queued.
    closed: bool,
    /// Wakes the runtime the lane belongs to, once it is spawned.
    wake: Option<SyncSender<Message>>,
}

impl<T, X: Default> Default for Lane<T, X> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                ready: VecDeque::new(),
                ledger: X::default(),
                closed: false,
                wake: None,
            }),
        }
    }
}

impl<T, X: Ledger<T>> Lane<T, X> {
    /// Lets later queued items wake the runtime behind `wake`. Does nothing once the lane
    /// is closed.
    pub(crate) fn connect(&self, wake: &SyncSender<Message>) {
        let mut state = self.lock();
        if !state.closed {
            state.wake = Some(wake.clone());
        }
    }

    /// Queues `item` behind everything already queued, if the lane is open and its ledger
    /// admits it, then wakes the connected runtime.
    ///
    /// # Errors
    ///
    /// [`Unqueued::Closed`] once the lane is closed, and [`Unqueued::Refused`] with the
    /// ledger's refusal; either hands `item` back and wakes nothing.
    pub(crate) fn offer(&self, item: T) -> Result<(), Unqueued<T, X::Refusal>> {
        let wake = {
            let mut state = self.lock();
            if state.closed {
                return Err(Unqueued::Closed(item));
            }
            if let Err(refusal) = state.ledger.admit(&item) {
                return Err(Unqueued::Refused(item, refusal));
            }
            state.ready.push_back(item);
            state.wake.clone()
        };
        if let Some(wake) = wake {
            // Full means a wake is already pending, and JS looks at the lane again;
            // disconnected means no runtime is left to look.
            let _ = wake.try_send(Message::Wake);
        }
        Ok(())
    }

    /// The oldest item JS has not taken, recorded as taken in the ledger.
    pub(crate) fn take(&self) -> Option<T> {
        let mut state = self.lock();
        let item = state.ready.pop_front()?;
        state.ledger.taken(&item);
        Some(item)
    }

    /// Whether an item waits.
    pub(crate) fn ready(&self) -> bool {
        !self.lock().ready.is_empty()
    }

    /// Runs `update` on the ledger and the queue under the lock, or returns `None`
    /// without running it once the lane is closed. `update` must leave the ledger in step
    /// with the queue, and hand back anything it removes rather than drop it, so that it
    /// is dropped after the lock is released. Like a [`Ledger`] method it must be short,
    /// call into no other subsystem, and leave the state well formed if it panics: one
    /// change, made after its checks.
    pub(crate) fn with_open<R>(
        &self,
        update: impl FnOnce(&mut X, &mut VecDeque<T>) -> R,
    ) -> Option<R> {
        let mut state = self.lock();
        if state.closed {
            return None;
        }
        let State { ready, ledger, .. } = &mut *state;
        Some(update(ledger, ready))
    }

    /// Ends the lane: what waits is dropped, the ledger is reset, and every later item is
    /// handed back as [`Unqueued::Closed`].
    pub(crate) fn close(&self) {
        let drained = {
            let mut state = self.lock();
            state.closed = true;
            state.wake = None;
            (
                std::mem::take(&mut state.ready),
                std::mem::take(&mut state.ledger),
            )
        };
        drop(drained);
    }

    /// Recovers a poisoned lock; see [`Lane`] on why that is sound and why the lane does
    /// not report it.
    fn lock(&self) -> MutexGuard<'_, State<T, X>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What an [`Armed`] reply queues when it is dropped without being completed.
pub(crate) trait Crash {
    /// The token that names one request within its session.
    type Token: Copy;

    /// The item that completes the request `token` as crashed.
    fn crashed(token: Self::Token) -> Self;
}

/// The completion endpoint of one request, on its session's lane. Any thread may complete
/// it, and completing never waits for JS.
///
/// Every item it queues carries its token. [`complete`](Self::complete) queues the last one
/// and takes it by value; an endpoint with more than one to queue [offers](Self::offer) the
/// others before. Dropping it uncompleted queues [`Crash::crashed`], so no request stays
/// pending in JS because its endpoint was lost; [`disarm`](Self::disarm) drops it queuing
/// nothing, for a request JS no longer waits for. An item the lane does not queue
/// (it is closed, or its ledger refuses) is dropped after the lane's lock is released.
pub(crate) struct Armed<T: Crash, X: Ledger<T>> {
    lane: Arc<Lane<T, X>>,
    token: T::Token,
    /// False once completed or disarmed, so `Drop` queues nothing.
    live: bool,
}

impl<T: Crash, X: Ledger<T>> Armed<T, X> {
    /// An endpoint for the request `token` whose completion goes to `lane`.
    pub(crate) fn new(lane: Arc<Lane<T, X>>, token: T::Token) -> Self {
        Self {
            lane,
            token,
            live: true,
        }
    }

    /// The token of the request this endpoint completes.
    pub(crate) fn token(&self) -> T::Token {
        self.token
    }

    /// Queues the item `completion` builds from this endpoint's token.
    pub(crate) fn complete(mut self, completion: impl FnOnce(T::Token) -> T) {
        self.live = false;
        self.post(completion(self.token));
    }

    /// Queues the item `build` makes from this endpoint's token, with more to come.
    ///
    /// # Errors
    ///
    /// As [`Lane::offer`], with the item handed back.
    pub(crate) fn offer(
        &self,
        build: impl FnOnce(T::Token) -> T,
    ) -> Result<(), Unqueued<T, X::Refusal>> {
        self.lane.offer(build(self.token))
    }

    /// Drops the endpoint, queuing nothing.
    pub(crate) fn disarm(mut self) {
        self.live = false;
    }

    fn post(&self, item: T) {
        // An unqueued item is dropped here, after `offer` has released the lock.
        let _ = self.lane.offer(item);
    }
}

impl<T: Crash, X: Ledger<T>> Drop for Armed<T, X> {
    fn drop(&mut self) {
        if self.live {
            self.live = false;
            self.post(T::crashed(self.token));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
