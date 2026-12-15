//! What the app's side of a socket, its thread and its dial helper share. Every call is one
//! short critical section, and what concerns the thread wakes it, so nobody waits for anybody
//! here: not the app for the thread, and the thread only in its own `poll`.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dekto_core::http::HttpError;
use dekto_core::socket::{
    MAX_SEND_QUEUE_BYTES, MAX_UNTAKEN_MESSAGE_BYTES, MAX_UNTAKEN_MESSAGES, SocketClose,
    SocketMessage,
};

use super::MAX_QUEUED_MESSAGES;
use super::dial::Dial;

#[cfg(test)]
mod tests;

/// One socket as its sides share it.
pub(crate) struct Link {
    state: Mutex<State>,
    /// The other end is in the thread's `poll`.
    waker: UnixStream,
}

#[derive(Default)]
struct State {
    /// Whose word is the last one.
    stage: Stage,
    queued: VecDeque<SocketMessage>,
    /// The bytes given to [`Link::send`] that no flushed frame holds.
    buffered: usize,
    untaken: Untaken,
    dial: Dial,
}

/// The messages handed to the app whose [`SocketLease`] is still held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Untaken {
    messages: usize,
    bytes: usize,
}

impl Untaken {
    fn is_full(self) -> bool {
        self.messages >= MAX_UNTAKEN_MESSAGES || self.bytes >= MAX_UNTAKEN_MESSAGE_BYTES
    }
}

#[derive(Default)]
enum Stage {
    #[default]
    Going,
    /// The app closed the socket; what the close frame says is taken once, for the frame.
    Closing(Option<SocketClose>),
    /// The app sent more than the queue may hold, and the thread has to end the socket.
    Overflowed,
    /// The thread has reported the socket's end, or is about to.
    Over,
    /// The owner is closed or the client stopped, and the app hears nothing more.
    Left,
}

impl State {
    /// [`Link::is_behind`].
    fn is_behind(&self) -> bool {
        matches!(self.stage, Stage::Going) && self.untaken.is_full()
    }

    /// Takes what only a socket that goes on needs, for the caller to drop outside the lock:
    /// the app can hold its [`Socket`](super::Socket) for long after the end.
    fn empty(&mut self) -> (VecDeque<SocketMessage>, Dial) {
        (
            std::mem::take(&mut self.queued),
            std::mem::take(&mut self.dial),
        )
    }
}

/// What a socket's thread is to do, as it finds it on each turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    GoOn,
    /// Send what is queued, then close.
    Close,
    /// Fail the socket: the queue overflowed and is gone.
    Overflow,
    /// End without another word to the app.
    Leave,
}

impl Link {
    /// A link, and the end that becomes readable whenever the thread has to look at it.
    ///
    /// # Errors
    /// The system's error when the process can open no more files.
    pub(crate) fn new() -> io::Result<(Arc<Self>, UnixStream)> {
        let (waker, thread_end) = UnixStream::pair()?;
        // A wake never waits: when the pair is full the thread has one to read already.
        waker.set_nonblocking(true)?;
        thread_end.set_nonblocking(true)?;
        let link = Self {
            state: Mutex::default(),
            waker,
        };
        Ok((Arc::new(link), thread_end))
    }

    /// [`Socket::send`](super::Socket::send).
    pub(super) fn send(&self, message: SocketMessage) {
        let mut state = self.lock();
        state.buffered = state
            .buffered
            .saturating_add(message.data().as_bytes().len());
        if !matches!(state.stage, Stage::Going) {
            return;
        }
        // While the socket goes on, what is buffered is what waits to be sent.
        if state.buffered > MAX_SEND_QUEUE_BYTES || state.queued.len() >= MAX_QUEUED_MESSAGES {
            state.stage = Stage::Overflowed;
            let dropped = state.empty();
            drop(state);
            drop(dropped);
        } else {
            state.queued.push_back(message);
            drop(state);
        }
        self.wake();
    }

    /// [`Socket::close`](super::Socket::close).
    pub(super) fn close(&self, close: Option<SocketClose>) {
        let mut state = self.lock();
        if matches!(state.stage, Stage::Going) {
            state.stage = Stage::Closing(close);
            drop(state);
            self.wake();
        }
    }

    /// [`Socket::buffered`](super::Socket::buffered).
    pub(super) fn buffered(&self) -> usize {
        self.lock().buffered
    }

    /// Ends the socket for its owner or client: its receiver gets no further call. Idempotent.
    pub(crate) fn leave(&self) {
        let dropped = {
            let mut state = self.lock();
            state.stage = Stage::Left;
            state.empty()
        };
        drop(dropped);
        self.wake();
    }

    /// Makes the thread look at everything again.
    pub(super) fn wake(&self) {
        // Full, it holds a wake already; broken, the thread has ended.
        let _ = (&self.waker).write_all(&[0]);
    }

    pub(super) fn order(&self) -> Order {
        match self.lock().stage {
            Stage::Going => Order::GoOn,
            Stage::Closing(_) => Order::Close,
            Stage::Overflowed => Order::Overflow,
            Stage::Left => Order::Leave,
            Stage::Over => unreachable!("the thread takes no order after the socket's end"),
        }
    }

    /// Whether the app still waits for the socket to open.
    pub(super) fn is_wanted(&self) -> bool {
        matches!(self.lock().stage, Stage::Going)
    }

    /// Whether the app will hear no more of the socket because its owner or client is gone.
    pub(super) fn has_left(&self) -> bool {
        matches!(self.lock().stage, Stage::Left)
    }

    /// Counts a message of `bytes` as handed to the app, or says with `None` that the app may be
    /// given no more: it closed the socket, or the socket is over.
    ///
    /// This is where a message and [`Link::close`] meet. One that has its lease when the app
    /// closes the socket still goes out, and no other does.
    pub(super) fn lease(self: &Arc<Self>, bytes: usize) -> Option<SocketLease> {
        let mut state = self.lock();
        if !matches!(state.stage, Stage::Going) {
            return None;
        }
        state.untaken.messages += 1;
        state.untaken.bytes += bytes;
        Some(SocketLease {
            link: Arc::clone(self),
            bytes,
        })
    }

    /// Whether the app has so many messages it has not taken that it gets no other for now.
    /// False once it has closed the socket: it gets none at all then, and the server's close
    /// frame has to be found behind them.
    pub(super) fn is_behind(&self) -> bool {
        self.lock().is_behind()
    }

    /// Takes the oldest message queued.
    pub(super) fn next_message(&self) -> Option<SocketMessage> {
        self.lock().queued.pop_front()
    }

    /// Takes what the app's close frame is to say.
    pub(super) fn take_close(&self) -> Option<SocketClose> {
        match &mut self.lock().stage {
            Stage::Closing(close) => close.take(),
            _ => None,
        }
    }

    /// The connection took a frame with `bytes` of a message.
    pub(super) fn sent(&self, bytes: usize) {
        self.lock().buffered -= bytes;
    }

    /// The thread is done with the connection. Whether the receiver may still be told: not if
    /// the owner or client was first.
    pub(super) fn finish(&self) -> bool {
        let mut state = self.lock();
        if matches!(state.stage, Stage::Left) {
            return false;
        }
        state.stage = Stage::Over;
        let dropped = state.empty();
        drop(state);
        drop(dropped);
        true
    }

    /// The helper has the addresses and goes on to connect.
    pub(super) fn looked_up(&self) {
        self.lock().dial = Dial::Connecting;
        self.wake();
    }

    /// The helper is done. A connection nobody waits for any more is closed here.
    pub(super) fn dialled(&self, result: Result<TcpStream, HttpError>) {
        let mut state = self.lock();
        if matches!(state.stage, Stage::Going) {
            state.dial = Dial::Done(result);
            drop(state);
            self.wake();
        }
    }

    /// How far the helper is; its result comes out once.
    pub(super) fn dial(&self) -> Dial {
        let mut state = self.lock();
        match state.dial {
            Dial::LookingUp => Dial::LookingUp,
            Dial::Connecting => Dial::Connecting,
            Dial::Done(_) => std::mem::take(&mut state.dial),
        }
    }

    /// Each critical section leaves the state whole at every step, so a panic elsewhere while
    /// it was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts one received message against what its socket may have handed out: at
/// [`MAX_UNTAKEN_MESSAGES`] or [`MAX_UNTAKEN_MESSAGE_BYTES`] the connection is read no further,
/// which in the end stops the server. Drop it once the message is copied to where it is going.
/// It may be dropped on any thread and outlive the socket.
pub struct SocketLease {
    link: Arc<Link>,
    bytes: usize,
}

impl std::fmt::Debug for SocketLease {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SocketLease")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl Drop for SocketLease {
    fn drop(&mut self) {
        let has_caught_up = {
            let mut state = self.link.lock();
            let was_behind = state.is_behind();
            state.untaken.messages -= 1;
            state.untaken.bytes -= self.bytes;
            was_behind && !state.is_behind()
        };
        // Otherwise the thread is not waiting for this.
        if has_caught_up {
            self.link.wake();
        }
    }
}
