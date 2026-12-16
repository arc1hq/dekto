//! Owned values of app `WebSocket`s, their limits and pure bounded validators.
//!
//! dekto-js decodes JS into these types and dekto-net puts them on the wire and takes them
//! off it (WEB-SOCKET). A URL is an [`HttpUrl`] and a failure an [`HttpError`], as for
//! `fetch`. Every constructor checks its input's length against a limit below before it
//! copies anything.

use std::time::Duration;

use crate::http::{HeaderList, HttpError, HttpUrl, is_token};

mod close;

pub use close::*;

#[cfg(test)]
mod tests;

/// Maximum sockets one session has, from `new WebSocket` until the connection is gone, so
/// connecting and closing ones count; one more fails `busy`.
pub const MAX_SOCKETS: usize = 16;

/// Maximum bytes of one message each way (16 MiB), after a received one's fragments are
/// joined. A [`SocketMessage`] never holds more.
pub const MAX_MESSAGE_BYTES: usize = 16_777_216;

/// Received messages of one socket JS has not taken yet at which its connection is read no
/// further.
pub const MAX_UNTAKEN_MESSAGES: usize = 256;

/// Bytes of one socket's received messages JS has not taken yet at or above which its
/// connection is read no further (1 MiB).
pub const MAX_UNTAKEN_MESSAGE_BYTES: usize = 1_048_576;

/// Maximum bytes of messages one socket has queued to send and its connection has not taken
/// (16 MiB), which is what `bufferedAmount` counts; a message that does not fit fails the
/// socket `too_large`, as the standard asks for a full buffer.
pub const MAX_SEND_QUEUE_BYTES: usize = 16_777_216;

/// Maximum subprotocols one socket offers.
pub const MAX_PROTOCOLS: usize = 16;

/// Maximum bytes of one socket's subprotocol names together.
pub const MAX_PROTOCOL_BYTES: usize = 1024;

/// Maximum bytes (UTF-8) of a close reason: what a control frame's 125 bytes leave after
/// the code (RFC 6455 §5.5).
pub const MAX_CLOSE_REASON_BYTES: usize = 123;

/// How long the server may be silent before it is sent a ping.
pub const PING_AFTER: Duration = Duration::from_secs(30);

/// How much longer the server may stay silent after that ping before the socket fails.
pub const PONG_WAIT: Duration = Duration::from_secs(30);

/// Bound on the wait for the server's half of the closing handshake, after which the
/// socket fails.
pub const CLOSE_WAIT: Duration = Duration::from_secs(5);

/// Header names of the handshake itself (RFC 6455 §11.3), registered or yet to be.
const HANDSHAKE_PREFIX: &str = "sec-websocket-";

/// What an app reads about a failure of a socket: [`HttpError`]'s own text speaks of requests
/// and responses. It names no URL, header or message.
#[must_use]
pub const fn failure_text(error: HttpError) -> &'static str {
    match error {
        HttpError::Timeout => "the server did not answer in time",
        // The same code for both, and a socket can fail with it at any time.
        HttpError::Connect | HttpError::Broken => {
            "could not connect to the server, or the connection broke"
        }
        HttpError::Tls => "the TLS handshake failed",
        HttpError::Certificate => "the server's certificate did not verify",
        // No redirect is followed, so one is an answer like any other that does not agree.
        HttpError::Protocol | HttpError::Redirect => {
            "the server did not agree to the WebSocket, or broke its protocol"
        }
        HttpError::TooLarge => {
            "a message, what waits to be sent, the URL or the headers are too large"
        }
        HttpError::Denied => "the URL is not allowed",
        HttpError::Busy => "too many WebSockets are open",
        HttpError::Stopped => "it was closed before it was open",
        HttpError::Reentrant => "a WebSocket cannot be opened during a native decode",
        HttpError::TokenExhausted => "WebSocket identities are exhausted",
        HttpError::Unavailable => "networking is unavailable",
        HttpError::InvalidArgument => "an argument is invalid",
        HttpError::Crashed => "the WebSocket client failed",
    }
}

/// The subprotocols a socket offers, in the app's order of preference: at most
/// [`MAX_PROTOCOLS`] names of [`MAX_PROTOCOL_BYTES`] together, each an RFC 9110 token and
/// none twice, whatever its letter case. It may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subprotocols(Box<[Box<str>]>);

impl Subprotocols {
    /// Checks and copies the names JS gave.
    ///
    /// Two names that differ only in letter case count as a repetition, as the Web Platform
    /// Tests have it; RFC 6455 §4.1 only asks for unique strings.
    ///
    /// # Errors
    /// `InvalidArgument`, for which the constructor throws a `SyntaxError`: more names or
    /// bytes than the limits, a name that is empty or not a token, or a repeated one.
    pub fn new<'name>(names: impl IntoIterator<Item = &'name str>) -> Result<Self, HttpError> {
        let mut accepted: Vec<Box<str>> = Vec::new();
        let mut bytes = 0_usize;
        for name in names {
            bytes = bytes.saturating_add(name.len());
            if accepted.len() >= MAX_PROTOCOLS
                || bytes > MAX_PROTOCOL_BYTES
                || !is_token(name.as_bytes())
                || accepted.iter().any(|seen| seen.eq_ignore_ascii_case(name))
            {
                return Err(HttpError::InvalidArgument);
            }
            accepted.push(name.into());
        }
        Ok(Self(accepted.into_boxed_slice()))
    }

    /// The names in order.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(AsRef::as_ref)
    }

    /// Whether none is offered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What opens a socket. Its headers hold none the client owns: neither `fetch`'s
/// ([`HeaderName::is_native_owned`](crate::http::HeaderName::is_native_owned)) nor the
/// handshake's. `Debug` shows lengths and counts, never the URL or header values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketRequest {
    url: HttpUrl,
    protocols: Subprotocols,
    headers: HeaderList,
}

impl SocketRequest {
    /// Builds a request, dropping every header the client owns, as a `fetch` request does,
    /// and every `Sec-WebSocket-` one.
    #[must_use]
    pub fn new(url: HttpUrl, protocols: Subprotocols, mut headers: HeaderList) -> Self {
        headers.remove_where(|name| {
            name.is_native_owned() || name.as_str().starts_with(HANDSHAKE_PREFIX)
        });
        Self {
            url,
            protocols,
            headers,
        }
    }

    /// The URL as JS gave it, not yet parsed.
    #[must_use]
    pub fn url(&self) -> &HttpUrl {
        &self.url
    }

    /// The subprotocols to offer.
    #[must_use]
    pub fn protocols(&self) -> &Subprotocols {
        &self.protocols
    }

    /// The app's headers in the order given, without those the client owns.
    #[must_use]
    pub fn headers(&self) -> &HeaderList {
        &self.headers
    }
}

/// The content of a [`SocketMessage`].
#[derive(Clone, PartialEq, Eq)]
pub enum MessageData {
    /// A text message.
    Text(String),
    /// A binary message.
    Binary(Vec<u8>),
}

impl MessageData {
    /// The bytes as they are on the wire before masking; a text's are UTF-8.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Binary(bytes) => bytes,
        }
    }
}

impl std::fmt::Debug for MessageData {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self {
            Self::Text(_) => "Text",
            Self::Binary(_) => "Binary",
        };
        formatter
            .debug_struct(kind)
            .field("bytes", &self.as_bytes().len())
            .finish()
    }
}

/// One whole message, sent or received, of at most [`MAX_MESSAGE_BYTES`] bytes. It may be
/// empty. `Debug` shows its kind and length only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketMessage(MessageData);

impl SocketMessage {
    /// Checks a message's byte length before the caller copies it out of JS.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_MESSAGE_BYTES`].
    pub const fn check_len(bytes: usize) -> Result<(), HttpError> {
        if bytes > MAX_MESSAGE_BYTES {
            return Err(HttpError::TooLarge);
        }
        Ok(())
    }

    /// Takes a message's content without copying it.
    ///
    /// # Errors
    /// As [`SocketMessage::check_len`].
    pub fn new(data: MessageData) -> Result<Self, HttpError> {
        Self::check_len(data.as_bytes().len())?;
        Ok(Self(data))
    }

    /// The content.
    #[must_use]
    pub fn data(&self) -> &MessageData {
        &self.0
    }

    /// The content, without copying it.
    #[must_use]
    pub fn into_data(self) -> MessageData {
        self.0
    }
}
