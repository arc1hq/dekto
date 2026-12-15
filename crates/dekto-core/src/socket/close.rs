use super::MAX_CLOSE_REASON_BYTES;
use crate::http::HttpError;

/// The code a `close` event has when the server's close frame held none (RFC 6455 §7.1.5).
/// It is never on the wire.
const NO_STATUS: u16 = 1005;

/// The code a `close` event has when the connection ended without a closing handshake. It is
/// never on the wire.
const ABNORMAL: u16 = 1006;

/// A close code that may be in a close frame: 1000–1003, 1007–1014 or 3000–4999.
///
/// RFC 6455 §7.4.1 defines 1000–1003 and 1007–1011, and IANA registered 1012–1014 later.
/// 1004 is reserved; 1005, 1006 and 1015 only ever describe a connection and are not sent;
/// the others below 3000 have no meaning yet (§7.4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CloseCode(u16);

impl CloseCode {
    /// 1000, the purpose of the connection is fulfilled.
    pub const NORMAL: Self = Self(1000);
    /// 1001, this end is going away: the session that owned the socket has ended.
    pub const GOING_AWAY: Self = Self(1001);
    /// 1002, the other end broke the protocol.
    pub const PROTOCOL_ERROR: Self = Self(1002);
    /// 1007, a message or a reason does not match its type: text that is not UTF-8.
    pub const INVALID_DATA: Self = Self(1007);
    /// 1009, a message is too big to process.
    pub const TOO_BIG: Self = Self(1009);

    /// Accepts a code a server sent.
    ///
    /// # Errors
    /// `Protocol` for a code that may not be in a close frame.
    pub const fn from_server(code: u16) -> Result<Self, HttpError> {
        if matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999) {
            Ok(Self(code))
        } else {
            Err(HttpError::Protocol)
        }
    }

    /// Accepts a code an app passed to `close()`: 1000, or 3000–4999, which are for
    /// libraries and apps. The others speak for the client itself.
    ///
    /// # Errors
    /// `InvalidArgument`, for which `close()` throws an `InvalidAccessError`.
    pub const fn from_app(code: u16) -> Result<Self, HttpError> {
        if matches!(code, 1000 | 3000..=4999) {
            Ok(Self(code))
        } else {
            Err(HttpError::InvalidArgument)
        }
    }

    /// The code's number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// A close reason of at most [`MAX_CLOSE_REASON_BYTES`] bytes of UTF-8; empty when there is
/// none. `Debug` shows its length only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CloseReason(Box<str>);

impl CloseReason {
    /// Copies a reason after checking its length.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_CLOSE_REASON_BYTES`], for which `close()` throws a
    /// `SyntaxError`.
    pub fn new(reason: &str) -> Result<Self, HttpError> {
        if reason.len() > MAX_CLOSE_REASON_BYTES {
            return Err(HttpError::TooLarge);
        }
        Ok(Self(reason.into()))
    }

    /// The reason.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CloseReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CloseReason")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// What a close frame says, when it says anything: a reason never comes without a code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketClose {
    /// Why the sender closes.
    pub code: CloseCode,
    /// The same in words; often empty.
    pub reason: CloseReason,
}

/// How a socket ended, which is all its last events say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEnd {
    /// Both ends sent a close frame: a clean `close` event with what the server's said.
    Closed(Option<SocketClose>),
    /// Anything else: an `error` event with this failure's code, then a `close` event that
    /// is not clean.
    Failed(HttpError),
}

impl SocketEnd {
    /// The `close` event's `code`: the server's, 1005 when its close frame held none, and
    /// 1006 for a failure, whatever this end told the server about it.
    #[must_use]
    pub const fn code(&self) -> u16 {
        match self {
            Self::Closed(Some(close)) => close.code.get(),
            Self::Closed(None) => NO_STATUS,
            Self::Failed(_) => ABNORMAL,
        }
    }

    /// The `close` event's `reason`: the server's, or empty.
    #[must_use]
    pub fn reason(&self) -> &str {
        match self {
            Self::Closed(Some(close)) => close.reason.as_str(),
            Self::Closed(None) | Self::Failed(_) => "",
        }
    }
}
