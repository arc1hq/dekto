//! App `WebSocket`s as the engine sees them: the [`SocketHost`] that opens one, the
//! [`SocketHandle`] JS sends and closes through, and the [`SocketEvents`] that bring what
//! happens to it back through the session's lane.
//!
//! Everything here is engine-neutral owned data: a socket is opened with a checked
//! [`SocketRequest`], and what it brings is a [`SocketMessage`] or a [`SocketEnd`]. The
//! function each socket's events go to stays on the JS thread, keyed by the socket's token,
//! and never crosses threads.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::Arc;

use dekto_core::http::HttpError;
use dekto_core::socket::{
    MAX_SOCKETS, MAX_UNTAKEN_MESSAGE_BYTES, MAX_UNTAKEN_MESSAGES, SocketClose, SocketEnd,
    SocketMessage, SocketRequest,
};

use crate::lane::{self, Armed, Crash, Ledger, Unqueued};

/// The client one session's sockets are opened by, or none.
///
/// [`NativeSockets::default`] has none: every socket is refused `unavailable` before anything
/// is decoded, so an embedder that gives none is unaffected. Clones share one host.
#[derive(Clone, Default)]
pub struct NativeSockets {
    host: Option<Arc<dyn SocketHost>>,
    /// Test builds only: the session also gives the bundle the socket functions, as
    /// `__dektoSocketTest`.
    #[cfg(test)]
    pub(crate) exposed: bool,
}

impl NativeSockets {
    /// Sockets are opened by `host`.
    #[must_use]
    pub fn new(host: Arc<dyn SocketHost>) -> Self {
        Self {
            host: Some(host),
            #[cfg(test)]
            exposed: false,
        }
    }

    /// Like [`NativeSockets::new`] with `host`, or like [`NativeSockets::default`] for `None`,
    /// and the socket functions reachable from the bundle as `__dektoSocketTest`.
    #[cfg(test)]
    pub(crate) fn exposed(host: Option<Arc<dyn SocketHost>>) -> Self {
        Self {
            host,
            exposed: true,
        }
    }

    /// The host that opens sockets; `None` refuses them all `unavailable`.
    pub(crate) fn host(&self) -> Option<&Arc<dyn SocketHost>> {
        self.host.as_ref()
    }
}

impl fmt::Debug for NativeSockets {
    /// Says whether a host is present; the host is not shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeSockets")
            .field("available", &self.host.is_some())
            .finish_non_exhaustive()
    }
}

/// What opens one session's sockets: native code with a thread for each.
pub trait SocketHost: Send + Sync {
    /// Starts to open a socket for `request`, already admitted and checked, and returns at
    /// once: the JS thread calls it while JS waits, so it must never block on I/O or on
    /// another thread. From any thread, and also from inside this call, the client tells
    /// `events` what happens to the socket, a connection that could not be made included.
    ///
    /// # Errors
    ///
    /// [`SocketBusy`] holding `events`, when the client cannot have another socket now; JS
    /// then refuses the socket `busy`, and nothing `events` was told reaches it.
    fn open(
        &self,
        request: SocketRequest,
        events: SocketEvents,
    ) -> Result<Arc<dyn SocketHandle>, SocketBusy>;
}

/// The events endpoint a [`SocketHost`] hands back with a refusal.
#[derive(Debug)]
pub struct SocketBusy(pub SocketEvents);

/// The app's side of one socket. The JS thread calls it while JS waits, so nothing here may
/// block. Dropping it closes nothing: the engine drops it once JS has heard of the end.
pub trait SocketHandle: Send + Sync {
    /// Queues `message` behind those before it, also while the socket still connects. After
    /// [`close`](Self::close), or once the socket is over, it is dropped and only counted in
    /// [`buffered`](Self::buffered). A client that has too much queued fails the socket.
    fn send(&self, message: SocketMessage);

    /// Starts the closing handshake after the messages queued so far, with what the close
    /// frame says, or ends a socket that still connects. Only the first call counts, and one
    /// after the end does nothing.
    ///
    /// JS closes its sockets with this. The engine does it with code 1001 for every socket of
    /// a session that ends, and for one whose events it lost: nobody else would end those.
    fn close(&self, close: Option<SocketClose>);

    /// The bytes of messages given to [`send`](Self::send) that the connection has not taken:
    /// `bufferedAmount`. It never goes back to 0 for a message that will not be sent.
    fn buffered(&self) -> usize;
}

/// One socket's token, unique within its session and never reused. JS holds it as a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SocketToken(u32);

impl SocketToken {
    pub(crate) const FIRST: Self = Self(1);

    /// The next token, or `None` after the last one, so tokens never wrap.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }

    /// The token JS holds as `number`, when it is one a session could have given out.
    pub(crate) fn from_number(number: f64) -> Option<Self> {
        if number.fract() != 0.0 || !(1.0..=f64::from(u32::MAX)).contains(&number) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an integral number in the u32 range converts exactly"
        )]
        Some(Self(number as u32))
    }

    /// The token as the JS number it is given out as.
    pub(crate) fn number(self) -> f64 {
        f64::from(self.0)
    }
}

/// What a client told one socket's events, as JS takes it.
pub(crate) struct SocketArrival {
    pub(crate) token: SocketToken,
    pub(crate) event: SocketEvent,
}

/// One thing that happens to a socket.
pub(crate) enum SocketEvent {
    /// The server agreed to the connection, with the subprotocol it chose.
    Open { protocol: Option<String> },
    Message {
        message: SocketMessage,
        /// The client's hold on the message. Dropped after the message is copied into the
        /// engine heap, or when it is dropped instead.
        lease: Box<dyn Send>,
    },
    /// The socket is over. Nothing follows.
    Closed(SocketEnd),
}

impl Crash for SocketArrival {
    type Token = SocketToken;

    fn crashed(token: SocketToken) -> Self {
        Self {
            token,
            event: SocketEvent::Closed(SocketEnd::Failed(HttpError::Crashed)),
        }
    }
}

/// Where a client tells what happens to one socket, in order: [`open`](Self::open) at most
/// once, then its messages, then [`closed`](Self::closed), which can also come first. Using it
/// never waits for JS: what it is told waits in the session's lane until JS takes it in a later
/// native turn.
///
/// Dropping it before [`closed`](Self::closed) ends the socket `crashed`, behind what still
/// waits for JS, so no socket stays open in JS because its endpoint was lost. So does anything
/// out of turn, because passing over a message would leave a hole nobody sees. Whatever comes
/// for a session that has ended is dropped at once.
pub struct SocketEvents(
    /// `None` once something out of turn has ended the socket.
    Option<Armed<SocketArrival, Connections>>,
);

impl SocketEvents {
    pub(crate) fn new(lane: Arc<SocketLane>, token: SocketToken) -> Self {
        Self(Some(Armed::new(lane, token)))
    }

    /// The server agreed to the connection, with the subprotocol it chose, if any was offered.
    /// Dropped when JS has closed the socket.
    pub fn open(&mut self, protocol: Option<String>) {
        self.tell(SocketEvent::Open { protocol });
    }

    /// Delivers `message`. `lease` is the client's hold on it: it is dropped once JS has its
    /// copy of the message, or as soon as the message is dropped, which it is when JS has
    /// closed the socket or the session has ended. A client that accounts for nothing passes
    /// `Box::new(())`.
    ///
    /// The client has to stop while [`MAX_UNTAKEN_MESSAGES`] leases are out, or leases for
    /// [`MAX_UNTAKEN_MESSAGE_BYTES`]. A message past that is out of turn.
    pub fn message(&mut self, message: SocketMessage, lease: Box<dyn Send>) {
        self.tell(SocketEvent::Message { message, lease });
    }

    /// The socket is over. Unlike everything else this is never refused.
    pub fn closed(self, end: SocketEnd) {
        if let Some(endpoint) = self.0 {
            endpoint.complete(|token| SocketArrival {
                token,
                event: SocketEvent::Closed(end),
            });
        }
    }

    fn tell(&mut self, event: SocketEvent) {
        let Some(endpoint) = self.0.take() else {
            return;
        };
        match endpoint.offer(|token| SocketArrival { token, event }) {
            // Dropped, the endpoint delivers the end.
            Err(Unqueued::Refused(_, refusal)) if refusal.is_out_of_turn() => drop(endpoint),
            Ok(()) | Err(_) => self.0 = Some(endpoint),
        }
    }

    /// Drops the endpoint without another word, for a socket JS never had.
    pub(crate) fn disarm(self) {
        if let Some(endpoint) = self.0 {
            endpoint.disarm();
        }
    }
}

impl fmt::Debug for SocketEvents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SocketEvents")
            .field("token", &self.0.as_ref().map(Armed::token))
            .finish_non_exhaustive()
    }
}

/// What one session's clients told, in the order it came, until JS takes it.
///
/// For each of at most [`MAX_SOCKETS`] sockets it holds an `Open`, a `Closed` and at most
/// [`MAX_UNTAKEN_MESSAGES`] messages, and admits none while those it holds count
/// [`MAX_UNTAKEN_MESSAGE_BYTES`]. All sockets share the one queue, so these bounds are also how
/// long a busy socket can keep another one waiting.
pub(crate) type SocketLane = lane::Lane<SocketArrival, Connections>;

/// Where each socket JS has is. The lane queues something only when it is the socket's turn
/// for it, so JS never takes anything it has no use for.
#[derive(Default)]
pub(crate) struct Connections(HashMap<SocketToken, Connection>);

struct Connection {
    awaits: Awaits,
    /// How many of its messages wait for JS, and their bytes.
    messages: usize,
    bytes: usize,
}

/// What may be queued for a socket next, besides its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaits {
    /// Its opening.
    Open,
    /// Messages.
    Messages,
    /// Only its end: JS has closed it.
    End,
    /// Not even that: its end waits for JS.
    Nothing,
}

/// Why the ledger refused something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// JS does not have the socket: it heard of the end, or never got it.
    Unknown,
    /// JS has closed the socket.
    Closing,
    /// Its end came before.
    AfterClosed,
    /// It was open already.
    SecondOpen,
    /// A message of a socket that is not open yet.
    BeforeOpen,
    /// A message while as many wait as the client may have out.
    Full,
}

impl Refusal {
    /// Whether only a client that breaks the order of [`SocketEvents`] gets it. The others
    /// come when the client and JS act at the same time.
    const fn is_out_of_turn(self) -> bool {
        match self {
            Self::Unknown | Self::Closing | Self::AfterClosed => false,
            Self::SecondOpen | Self::BeforeOpen | Self::Full => true,
        }
    }
}

impl Ledger<SocketArrival> for Connections {
    type Refusal = Refusal;

    fn admit(&mut self, arrival: &SocketArrival) -> Result<(), Refusal> {
        let connection = self.0.get_mut(&arrival.token).ok_or(Refusal::Unknown)?;
        match (&arrival.event, connection.awaits) {
            (_, Awaits::Nothing) => return Err(Refusal::AfterClosed),
            (SocketEvent::Closed(_), _) => connection.awaits = Awaits::Nothing,
            (_, Awaits::End) => return Err(Refusal::Closing),
            (SocketEvent::Open { .. }, Awaits::Open) => connection.awaits = Awaits::Messages,
            (SocketEvent::Open { .. }, Awaits::Messages) => return Err(Refusal::SecondOpen),
            (SocketEvent::Message { .. }, Awaits::Open) => return Err(Refusal::BeforeOpen),
            (SocketEvent::Message { message, .. }, Awaits::Messages) => {
                if connection.messages >= MAX_UNTAKEN_MESSAGES
                    || connection.bytes >= MAX_UNTAKEN_MESSAGE_BYTES
                {
                    return Err(Refusal::Full);
                }
                connection.messages += 1;
                connection.bytes += message.data().as_bytes().len();
            }
        }
        Ok(())
    }

    fn taken(&mut self, arrival: &SocketArrival) {
        match &arrival.event {
            SocketEvent::Open { .. } => {}
            SocketEvent::Message { message, .. } => {
                let Some(connection) = self.0.get_mut(&arrival.token) else {
                    unreachable!("what waits for JS is of a socket JS has")
                };
                connection.messages -= 1;
                connection.bytes -= message.data().as_bytes().len();
            }
            SocketEvent::Closed(_) => {
                self.0.remove(&arrival.token);
            }
        }
    }
}

impl SocketLane {
    /// Expects the events of the socket `token`. False, changing nothing, once the lane is
    /// closed: the session has ended and nothing may be opened.
    pub(crate) fn admit(&self, token: SocketToken) -> bool {
        self.with_open(|connections, _| {
            debug_assert!(
                connections.0.len() < MAX_SOCKETS,
                "JS has at most MAX_SOCKETS sockets"
            );
            let previous = connections.0.insert(
                token,
                Connection {
                    awaits: Awaits::Open,
                    messages: 0,
                    bytes: 0,
                },
            );
            debug_assert!(previous.is_none(), "tokens are never reused");
        })
        .is_some()
    }

    /// JS closes the socket `token`: from here it hears only of its end, whatever its client
    /// is about to say. What waits besides the end is handed back for the caller to drop
    /// outside the lock.
    #[must_use = "drop it outside every borrow: a lease can run client code"]
    pub(crate) fn hush(&self, token: SocketToken) -> VecDeque<SocketArrival> {
        self.with_open(|connections, ready| {
            let Some(connection) = connections.0.get_mut(&token) else {
                return VecDeque::new();
            };
            if connection.awaits != Awaits::Nothing {
                connection.awaits = Awaits::End;
            }
            connection.messages = 0;
            connection.bytes = 0;
            extract(ready, |arrival| {
                arrival.token == token && !matches!(arrival.event, SocketEvent::Closed(_))
            })
        })
        .unwrap_or_default()
    }

    /// Stops expecting anything for `token`, a socket JS never got. What waits for it is
    /// handed back as by [`hush`](Self::hush).
    #[must_use = "drop it outside every borrow: a lease can run client code"]
    pub(crate) fn forget(&self, token: SocketToken) -> VecDeque<SocketArrival> {
        self.with_open(|connections, ready| {
            connections.0.remove(&token);
            extract(ready, |arrival| arrival.token == token)
        })
        .unwrap_or_default()
    }
}

/// Takes what `gone` picks out of the queue and leaves the rest in order, in one pass over it.
fn extract(
    ready: &mut VecDeque<SocketArrival>,
    gone: impl Fn(&SocketArrival) -> bool,
) -> VecDeque<SocketArrival> {
    let (taken, kept) = std::mem::take(ready).into_iter().partition(gone);
    *ready = kept;
    taken
}

#[cfg(test)]
pub(crate) mod tests;
