//! The client side of WebSocket (RFC 6455; WEB-SOCKET). [`codec`] turns bytes into messages
//! and messages into frames, and [`handshake`] writes the request head and judges the answer.
//! Both are pure functions of bytes: what has to be random, the handshake's nonce and one
//! masking key per frame, is passed in.
//!
//! Around them, each socket has one thread ([`thread`]), which waits for its connection and
//! for the app in one `poll`. The app's side and the thread share a [`Link`]: what the app
//! sends or asks for goes in without waiting and wakes the thread. The name lookup and the
//! TCP connect, which no `poll` covers, run on a helper thread ([`dial`]) that posts what it
//! comes to on the link too. So a socket's own thread is never anywhere an ending cannot
//! reach, except while macOS verifies a certificate.
//!
//! Everything a server sends is untrusted: no byte sequence panics, and nothing is allocated
//! because a length was announced. One thing is not bounded yet: how much waits in memory on
//! either side of the app. Messages are handed over as fast as they arrive, and any number can
//! be queued to send; the limits `dekto_core::socket` has for both come with ws-2b, as do the
//! pings that find a server gone silent.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dekto_core::http::HttpError;
use dekto_core::socket::{CLOSE_WAIT, SocketClose, SocketEnd, SocketMessage};
use ring::rand::{SecureRandom, SystemRandom};

mod codec;
mod connection;
mod dial;
mod handshake;
mod link;
mod talk;
mod target;
mod thread;
mod tls;

#[cfg(test)]
mod tests;

pub(crate) use link::Link;
pub(crate) use thread::{Task, run};

/// Receives what happens to one socket, in order: [`open`](Self::open) at most once, then its
/// messages, then [`closed`](Self::closed) once, which can also come first.
///
/// Once the socket's owner is closed or the client stopped, the receiver is dropped without
/// another call; a call already under way can still end after that. Every call comes from the
/// socket's own thread, outside every lock of the client, and holds that socket up until it
/// returns. A panic in one is caught and changes nothing for the client.
pub trait SocketReceive: Send + 'static {
    /// The server agreed to the connection, with the subprotocol it chose, spelled as it was
    /// offered; `None` when none was.
    fn open(&mut self, protocol: Option<String>);

    /// Takes a message. None comes after [`Socket::close`].
    fn message(&mut self, message: SocketMessage);

    /// The socket is over.
    fn closed(self: Box<Self>, end: SocketEnd);
}

/// The app's side of one socket, usable from any thread. Nothing here waits, and dropping it
/// changes nothing: the socket goes on until it is closed, by either end or by its owner.
pub struct Socket {
    link: Arc<Link>,
}

impl std::fmt::Debug for Socket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Socket")
            .field("buffered", &self.buffered())
            .finish_non_exhaustive()
    }
}

impl Socket {
    pub(crate) fn new(link: Arc<Link>) -> Self {
        Self { link }
    }

    /// Queues `message` behind those before it; one sent while the socket connects waits for
    /// it to open.
    ///
    /// After [`Socket::close`], or once the socket is over, the message is dropped and only
    /// counted in [`Socket::buffered`], as the WebSocket standard has it.
    pub fn send(&self, message: SocketMessage) {
        self.link.send(message);
    }

    /// Starts the closing handshake, with what the close frame is to say, after the messages
    /// queued so far. No further message is received. A socket that is still connecting fails
    /// `stopped` instead. Only the first call counts.
    pub fn close(&self, close: Option<SocketClose>) {
        self.link.close(close);
    }

    /// The bytes of messages passed to [`Socket::send`] that the connection has not taken:
    /// `bufferedAmount`. It counts a frame's bytes until all of the frame is out, and it never
    /// goes back to 0 for a message that will not be sent.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.link.buffered()
    }
}

/// Finds a name's addresses, waiting for as long as it takes.
type Lookup = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

/// Fills a buffer with bytes nobody can predict.
type Random = dyn Fn(&mut [u8]) -> Result<(), HttpError> + Send + Sync;

/// Reads the time every limit but the TCP connect's is counted on.
type Now = dyn Fn() -> Instant + Send + Sync;

/// What every socket of a client runs with; [`Setup::default`] outside tests.
pub(crate) struct Setup {
    /// How long the server has for its half of the closing handshake.
    pub(crate) close_wait: Duration,
    pub(crate) lookup: Box<Lookup>,
    pub(crate) random: Box<Random>,
    pub(crate) now: Box<Now>,
    /// Told each time a socket's thread is about to wait.
    #[cfg(test)]
    pub(crate) parks: Option<std::sync::mpsc::Sender<thread::Parked>>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            close_wait: CLOSE_WAIT,
            lookup: Box::new(dial::look_up),
            random: Box::new(system_random),
            now: Box::new(Instant::now),
            #[cfg(test)]
            parks: None,
        }
    }
}

/// The operating system's randomness, through ring.
fn system_random(bytes: &mut [u8]) -> Result<(), HttpError> {
    SystemRandom::new()
        .fill(bytes)
        .map_err(|_| HttpError::Crashed)
}
