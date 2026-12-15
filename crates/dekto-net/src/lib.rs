//! The HTTP client behind app `fetch`, and the WebSocket client: the URL policy, redirects
//! followed in Dekto code, gzip inflated under the body cap, and every failure classified
//! into [`dekto_core::http::HttpError`].
//!
//! [`Agent::execute`] runs one [`HttpRequest`] to completion on the calling thread and
//! returns a whole [`HttpResponse`]. Everything a server sends is untrusted: the head is
//! held to [`MAX_RESPONSE_HEAD_BYTES`](dekto_core::http::MAX_RESPONSE_HEAD_BYTES), the
//! body to [`MAX_RESPONSE_BYTES`](dekto_core::http::MAX_RESPONSE_BYTES) on the wire and
//! again after inflation, whatever its `Content-Length` says, and the request to the
//! connect, idle and deadline limits of its [`Config`]. Nothing here panics on input, and
//! no wait is unbounded.
//!
//! [`Agent::open`] stops at the response's head instead and leaves the body to a
//! [`BodyReader`], which yields it as it arrives and can be made a stream, with no size cap
//! and no deadline (NET-STREAM). A server can then hold the reading thread for as long as it
//! keeps sending, so whoever reads must be able to cancel. [`Owner::open`], which app
//! requests go through, reads on the [`Client`]'s threads, where a clock ends a body that is
//! past its limits, whatever its server sends.
//!
//! The policy ([`policy`]) admits `https://` to any host and `http://` only to loopback,
//! and is checked again on every redirect hop, where a target on this machine is admitted
//! only from a URL on this machine. Certificates are verified by the platform (`SecTrust`).
//! No proxy, no cookies, HTTP/1.1 only.
//!
//! [`Owner::connect`] opens a WebSocket (WEB-SOCKET), under the same policy and the same
//! certificate check, on a thread of its own.
//!
//! [`transport`] is the ureq agent builder, error classification and deadline this client
//! shares with dekto-updates' HTTPS source, each crate passing in its own trust policy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dekto_core::http::{
    CONNECT_TIMEOUT, HttpError, HttpRequest, HttpResponse, IDLE_TIMEOUT, REQUEST_DEADLINE,
    STREAM_IDLE_TIMEOUT,
};

mod agent;
mod body;
mod classify;
mod client;
mod exchange;
pub mod policy;
mod socket;
pub mod transport;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
mod tests;

pub use agent::Agent;
pub use body::{BodyReader, StreamSwitch};
pub use client::{
    AskError, Client, Lease, MAX_STREAMS, MAX_WORKERS, Owner, Receive, Refusal, Refused, STOP_WAIT,
    Stopped, Ticket,
};
pub use exchange::OpenResponse;
pub use socket::{Socket, SocketLease, SocketReceive};

/// The `User-Agent` a request carries unless the app sets its own: the crate and its
/// version, nothing about the app, the user or the machine.
pub const USER_AGENT: &str = concat!("dekto/", env!("CARGO_PKG_VERSION"));

/// Timeouts for requests; [`Config::default`] is dekto-core's [`CONNECT_TIMEOUT`],
/// [`IDLE_TIMEOUT`], [`REQUEST_DEADLINE`] and [`STREAM_IDLE_TIMEOUT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    connect_timeout: Duration,
    idle_timeout: Duration,
    deadline: Duration,
    stream_idle_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            connect_timeout: CONNECT_TIMEOUT,
            idle_timeout: IDLE_TIMEOUT,
            deadline: REQUEST_DEADLINE,
            stream_idle_timeout: STREAM_IDLE_TIMEOUT,
        }
    }
}

impl Config {
    /// This configuration with another bound on each name lookup and on each connect with
    /// its TLS handshake.
    #[must_use]
    pub fn with_connect_timeout(self, connect_timeout: Duration) -> Self {
        Self {
            connect_timeout,
            ..self
        }
    }

    /// This configuration with another bound on the wait between two reads or two writes.
    #[must_use]
    pub fn with_idle_timeout(self, idle_timeout: Duration) -> Self {
        Self {
            idle_timeout,
            ..self
        }
    }

    /// This configuration with another bound on one whole request, redirects and the
    /// body's last byte included.
    #[must_use]
    pub fn with_deadline(self, deadline: Duration) -> Self {
        Self { deadline, ..self }
    }

    /// This configuration with another bound on a streamed body's silence, which is noticed
    /// when the idle limit passes too.
    #[must_use]
    pub fn with_stream_idle_timeout(self, stream_idle_timeout: Duration) -> Self {
        Self {
            stream_idle_timeout,
            ..self
        }
    }

    /// The bound on each name lookup and on each connect with its TLS handshake.
    #[must_use]
    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }

    /// The bound on the wait between two reads or two writes of a connection.
    #[must_use]
    pub fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }

    /// The bound on one whole request, counted from the start of [`Agent::execute`] or
    /// [`Agent::open`]; a body made a stream leaves it behind.
    #[must_use]
    pub fn deadline(&self) -> Duration {
        self.deadline
    }

    /// The bound on the wait for a streamed body's next bytes on the wire.
    #[must_use]
    pub fn stream_idle_timeout(&self) -> Duration {
        self.stream_idle_timeout
    }
}

/// A request's cancel flag, set from any thread. [`Agent::execute`] and [`Agent::open`] read
/// it before each hop and a [`BodyReader`] before each read, and once it is set they return
/// [`HttpError::Stopped`] there. It does not interrupt a wait on the network; the caller that owns the agent
/// does that by shutting the agent down, and the error that then surfaces can be any
/// class. So a caller that cancelled discards the result, whatever it is: JS has stopped
/// waiting for it.
#[derive(Debug, Default)]
pub struct Cancel {
    cancelled: AtomicBool,
}

impl Cancel {
    /// A flag that is not set.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
        }
    }

    /// Sets the flag. Idempotent, and never blocks.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Whether the flag is set.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Runs `request` on the calling thread with a fresh [`Agent`] built from `config`, as
/// [`Agent::execute`] does.
///
/// # Errors
/// As [`Agent::execute`].
pub fn execute(
    request: &HttpRequest,
    cancel: &Cancel,
    config: &Config,
) -> Result<HttpResponse, HttpError> {
    Agent::new(config).execute(request, cancel)
}
