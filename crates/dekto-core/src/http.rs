//! Owned HTTP request and response values for app `fetch`, their limits, the stable error
//! codes JS sees and pure bounded validators.
//!
//! dekto-js decodes JS into these types, dekto-net executes them and dekto-runner joins
//! the two without converting bodies. Nothing here parses a URL: the URL policy needs a
//! parser and lives in dekto-net, next to the only code that connects. Every constructor
//! checks its input's length against a limit below before it copies anything, and no
//! check is more than linear in its input.

mod headers;
mod method;

pub use headers::*;
pub use method::*;

use std::time::Duration;

#[cfg(test)]
mod tests;

/// Maximum bytes (UTF-8) of a request URL and of every redirect target. Long GraphQL GET
/// URLs fit, and it stays under the 65,534 bytes the `http` crate's URI type accepts.
/// This is not Linking's [`crate::MAX_URL_BYTES`] (8192), which bounds URLs handed to the
/// OS.
pub const MAX_URL_BYTES: usize = 32_768;

/// Maximum bytes of a request method. No real method comes near it.
pub const MAX_METHOD_BYTES: usize = 64;

/// Maximum header entries in one [`HeaderList`], counted as the app sent them, before
/// native-owned headers are dropped. ureq-proto parses at most as many response headers.
pub const MAX_REQUEST_HEADERS: usize = 128;

/// Maximum bytes of names plus values in one [`HeaderList`], and so of any one name or
/// value. It matches ureq's default response head limit.
pub const MAX_REQUEST_HEADER_BYTES: usize = 65_536;

/// Maximum bytes of a response's status line and headers. dekto-net sets it on its agent
/// explicitly rather than relying on ureq's default; a longer head fails `protocol`.
pub const MAX_RESPONSE_HEAD_BYTES: usize = 65_536;

/// Maximum bytes of one request body (16 MiB), the same as a native module result. A
/// [`RequestBody`] never holds more.
pub const MAX_REQUEST_BODY_BYTES: usize = 16_777_216;

/// Maximum bytes of one response body after gzip inflation (16 MiB); a longer body, or a
/// `Content-Length` announcing one, fails `too_large`. The text and objects it becomes
/// must fit the engine's 128 MiB heap. A [`ResponseBody`] never holds more.
pub const MAX_RESPONSE_BYTES: usize = 16_777_216;

/// Maximum request body bytes one session holds across its admitted requests (32 MiB).
/// A body that does not fit is refused `busy` at admission, without waiting.
pub const MAX_REQUEST_BYTES_IN_FLIGHT: usize = 33_554_432;

/// Completed response bytes JS has not taken yet at or above which no worker starts that
/// session's next request (32 MiB). Running reads are never paused.
pub const MAX_UNTAKEN_BYTES: usize = 33_554_432;

/// Maximum requests one session has in flight, from admission until JS takes the reply or
/// aborts; one more is refused `busy`. The same as a native module's pending calls.
pub const MAX_IN_FLIGHT: usize = 256;

/// Maximum redirects one request follows, the Fetch standard's limit; one more fails
/// `redirect`.
pub const MAX_REDIRECTS: usize = 20;

/// Bound on each name lookup and on each TCP connect with its TLS handshake; passing it
/// fails `timeout`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Bound on the wait between two reads or two writes on a connection; passing it fails
/// `timeout`.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Bound from submission to the response body's last byte; passing it fails `timeout`.
/// A [`MAX_RESPONSE_BYTES`] body arrives within it at about 56 kB/s.
pub const REQUEST_DEADLINE: Duration = Duration::from_secs(300);

/// Bound on a streamed response body's silence, in place of [`REQUEST_DEADLINE`] and
/// [`IDLE_TIMEOUT`], which a stream does not have; passing it fails `timeout`. It is
/// noticed when the connection has also been quiet for [`IDLE_TIMEOUT`], so a stream may
/// end up to that much later.
pub const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

/// Bytes of a streamed response body read ahead of JS (256 KiB), and the most in one
/// [`BodyPart`] of it. A body announced over [`MAX_RESPONSE_BYTES`] is read ahead no further
/// either before JS has asked for it.
pub const STREAM_WINDOW_BYTES: usize = 262_144;

/// Why a request failed, with the stable code JS reads from the rejected `TypeError`'s
/// own `code` property. The message never contains a URL, a header or a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// `timeout`: the connect, idle or deadline limit passed.
    #[error("the request timed out")]
    Timeout,
    /// `connect`: the name lookup or the TCP connect failed, or the server closed the
    /// connection without answering.
    #[error("could not connect to the server")]
    Connect,
    /// `connect` too, with its own message: the connection ended before the whole body had
    /// arrived.
    #[error("the connection broke before the whole response had arrived")]
    Broken,
    /// `tls`: the TLS handshake failed for a reason other than the certificate.
    #[error("the TLS handshake failed")]
    Tls,
    /// `certificate`: the server's certificate did not verify.
    #[error("the server's certificate did not verify")]
    Certificate,
    /// `protocol`: a malformed response, an unsupported upgrade or a head over its limit.
    #[error("the server sent a malformed or unsupported response")]
    Protocol,
    /// `redirect`: a redirect under redirect mode `error`, or more than
    /// [`MAX_REDIRECTS`].
    #[error("the redirect was refused")]
    Redirect,
    /// `too_large`: a URL, the headers or a body is over its limit.
    #[error("the request or response is too large")]
    TooLarge,
    /// `denied`: the URL policy refuses the URL or a redirect target.
    #[error("the URL is not allowed")]
    Denied,
    /// `busy`: the session's request count or held body bytes are at their limit.
    #[error("too many requests are in flight")]
    Busy,
    /// `stopped`: the session has stopped.
    #[error("the session has stopped")]
    Stopped,
    /// `reentrant`: called while native code was decoding a value.
    #[error("fetch cannot run during a native decode")]
    Reentrant,
    /// `token_exhausted`: the session's request identities ran out; they never wrap.
    #[error("request identities are exhausted")]
    TokenExhausted,
    /// `unavailable`: the embedder gave the engine no HTTP client.
    #[error("networking is unavailable")]
    Unavailable,
    /// `invalid_argument`: a request value native refuses.
    #[error("the request is invalid")]
    InvalidArgument,
    /// `crashed`: the client dropped the request without completing it.
    #[error("the network client failed")]
    Crashed,
}

impl HttpError {
    /// Stable code on the rejected JS error; JS code matches on these strings.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Connect | Self::Broken => "connect",
            Self::Tls => "tls",
            Self::Certificate => "certificate",
            Self::Protocol => "protocol",
            Self::Redirect => "redirect",
            Self::TooLarge => "too_large",
            Self::Denied => "denied",
            Self::Busy => "busy",
            Self::Stopped => "stopped",
            Self::Reentrant => "reentrant",
            Self::TokenExhausted => "token_exhausted",
            Self::Unavailable => "unavailable",
            Self::InvalidArgument => "invalid_argument",
            Self::Crashed => "crashed",
        }
    }
}

/// A request or response URL as text: non-empty and at most [`MAX_URL_BYTES`] bytes.
/// Nothing else is checked here; dekto-net parses it and applies the URL policy. `Debug`
/// shows its length only.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpUrl(String);

impl HttpUrl {
    /// Checks a URL's byte length before the caller copies it.
    ///
    /// # Errors
    /// `InvalidArgument` for zero bytes, `TooLarge` over [`MAX_URL_BYTES`].
    pub const fn check_len(bytes: usize) -> Result<(), HttpError> {
        if bytes == 0 {
            return Err(HttpError::InvalidArgument);
        }
        if bytes > MAX_URL_BYTES {
            return Err(HttpError::TooLarge);
        }
        Ok(())
    }

    /// Takes an owned URL without copying it.
    ///
    /// # Errors
    /// As [`HttpUrl::check_len`].
    pub fn new(url: String) -> Result<Self, HttpError> {
        Self::check_len(url.len())?;
        Ok(Self(url))
    }

    /// The URL exactly as given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for HttpUrl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpUrl")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// A request body of at most [`MAX_REQUEST_BODY_BYTES`] bytes. `Debug` shows its length
/// only.
#[derive(Clone, PartialEq, Eq)]
pub struct RequestBody(Vec<u8>);

impl RequestBody {
    /// Checks a body's byte length before the caller copies it out of JS.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_REQUEST_BODY_BYTES`].
    pub const fn check_len(bytes: usize) -> Result<(), HttpError> {
        if bytes > MAX_REQUEST_BODY_BYTES {
            return Err(HttpError::TooLarge);
        }
        Ok(())
    }

    /// Takes owned bytes without copying them.
    ///
    /// # Errors
    /// As [`RequestBody::check_len`].
    pub fn new(bytes: Vec<u8>) -> Result<Self, HttpError> {
        Self::check_len(bytes.len())?;
        Ok(Self(bytes))
    }

    /// The exact bytes to send.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for RequestBody {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RequestBody")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// A response body, inflated, of at most [`MAX_RESPONSE_BYTES`] bytes. `Debug` shows its
/// length only.
#[derive(Clone, PartialEq, Eq)]
pub struct ResponseBody(Vec<u8>);

impl ResponseBody {
    /// Checks a body's byte length, announced or read so far, before reading more.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_RESPONSE_BYTES`].
    pub const fn check_len(bytes: usize) -> Result<(), HttpError> {
        if bytes > MAX_RESPONSE_BYTES {
            return Err(HttpError::TooLarge);
        }
        Ok(())
    }

    /// Takes owned bytes without copying them.
    ///
    /// # Errors
    /// As [`ResponseBody::check_len`].
    pub fn new(bytes: Vec<u8>) -> Result<Self, HttpError> {
        Self::check_len(bytes.len())?;
        Ok(Self(bytes))
    }

    /// The exact bytes received, after inflation.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for ResponseBody {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ResponseBody")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// A response status code in 100–599. dekto-net refuses a final 101 itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HttpStatus(u16);

impl HttpStatus {
    /// Accepts a status code a server sent.
    ///
    /// # Errors
    /// `Protocol` outside 100–599.
    pub const fn new(code: u16) -> Result<Self, HttpError> {
        if matches!(code, 100..=599) {
            Ok(Self(code))
        } else {
            Err(HttpError::Protocol)
        }
    }

    /// The code, in 100–599.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// What a request does with a redirect response, the Fetch `redirect` option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RedirectMode {
    /// `follow`: follow up to [`MAX_REDIRECTS`] redirects, each checked by the URL policy.
    #[default]
    Follow,
    /// `error`: a redirect response fails the request `redirect`.
    Error,
    /// `manual`: the redirect response itself is the result.
    Manual,
}

impl RedirectMode {
    /// Reads the option's value. Like any Web IDL enum value it matches exactly, so
    /// `"Follow"` is refused.
    ///
    /// # Errors
    /// `InvalidArgument` for anything but `follow`, `error` and `manual`.
    pub fn from_name(name: &str) -> Result<Self, HttpError> {
        match name {
            "follow" => Ok(Self::Follow),
            "error" => Ok(Self::Error),
            "manual" => Ok(Self::Manual),
            _ => Err(HttpError::InvalidArgument),
        }
    }

    /// The option's value, as [`RedirectMode::from_name`] reads it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Follow => "follow",
            Self::Error => "error",
            Self::Manual => "manual",
        }
    }
}

/// A request native admitted: GET and HEAD carry no body, and the headers hold no
/// native-owned header ([`HeaderName::is_native_owned`]). `Debug` shows lengths and
/// counts, never the URL, header values or body.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    method: Method,
    url: HttpUrl,
    headers: HeaderList,
    body: Option<RequestBody>,
    redirect: RedirectMode,
}

impl HttpRequest {
    /// Builds a request, dropping every native-owned header: the client owns framing,
    /// connection management and compression, as a browser owns its forbidden headers.
    ///
    /// # Errors
    /// `InvalidArgument` when a GET or HEAD request has a body, an empty one included.
    pub fn new(
        method: Method,
        url: HttpUrl,
        mut headers: HeaderList,
        body: Option<RequestBody>,
        redirect: RedirectMode,
    ) -> Result<Self, HttpError> {
        if body.is_some() && (method == Method::GET || method == Method::HEAD) {
            return Err(HttpError::InvalidArgument);
        }
        headers.remove_native_owned();
        Ok(Self {
            method,
            url,
            headers,
            body,
            redirect,
        })
    }

    /// The normalized method.
    #[must_use]
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The URL as JS gave it, not yet parsed.
    #[must_use]
    pub fn url(&self) -> &HttpUrl {
        &self.url
    }

    /// The app's headers in the order given, without native-owned ones.
    #[must_use]
    pub fn headers(&self) -> &HeaderList {
        &self.headers
    }

    /// The body; `None` for every GET and HEAD.
    #[must_use]
    pub fn body(&self) -> Option<&RequestBody> {
        self.body.as_ref()
    }

    /// What to do with a redirect response.
    #[must_use]
    pub fn redirect(&self) -> RedirectMode {
        self.redirect
    }
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &self.headers)
            .field("body", &self.body)
            .field("redirect", &self.redirect)
            .finish()
    }
}

/// A complete response. Each field's type carries its bound: the head within the header
/// limits and the body within [`MAX_RESPONSE_BYTES`]. `Debug` shows lengths and counts,
/// never the URL, header values or body.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The final response's status; a 3xx only under redirect mode `manual` or for a
    /// 3xx that is not a redirect (300, 304).
    pub status: HttpStatus,
    /// The final response's headers in the order received, `content-encoding` and
    /// `content-length` included even when the body was inflated.
    pub headers: HeaderList,
    /// The final URL after redirects; the request's URL when none was followed.
    pub url: HttpUrl,
    /// Whether at least one redirect was followed.
    pub redirected: bool,
    /// The body, inflated; empty for HEAD and for statuses that carry none.
    pub body: ResponseBody,
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("url", &self.url)
            .field("redirected", &self.redirected)
            .field("body", &self.body)
            .finish()
    }
}

/// A response's head: everything but its body, known before any of the body is read.
/// Each field's type carries its bound. `Debug` shows lengths and counts, never the URL or
/// header values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpHead {
    /// The final response's status, as [`HttpResponse::status`].
    pub status: HttpStatus,
    /// The final response's headers, as [`HttpResponse::headers`].
    pub headers: HeaderList,
    /// The final URL after redirects, as [`HttpResponse::url`].
    pub url: HttpUrl,
    /// Whether at least one redirect was followed.
    pub redirected: bool,
    /// Whether a body follows.
    pub body: HeadBody,
}

/// Whether a response's body follows its head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadBody {
    /// No byte of a body follows: a response to HEAD, a 204 or 304, or one that announces
    /// `Content-Length: 0`.
    None,
    /// A body follows. It may still turn out empty, and a 205 whose server sends a body
    /// against the standard counts too.
    Follows,
}

/// Bytes of a response body, inflated, in the order received. `Debug` shows their count
/// only.
#[derive(Clone, PartialEq, Eq)]
pub struct BodyPart {
    /// The bytes; empty only in a part that ends the body.
    pub bytes: Vec<u8>,
    /// Whether these are the body's last bytes.
    pub end: bool,
}

impl std::fmt::Debug for BodyPart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BodyPart")
            .field("bytes", &self.bytes.len())
            .field("end", &self.end)
            .finish()
    }
}

/// What JS asks of a response body that has not all arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyDemand {
    /// The next bytes, as soon as there are any. The first such demand makes the body a
    /// stream, without a size cap or a deadline.
    Next,
    /// Everything up to the body's end in one part, at most [`MAX_RESPONSE_BYTES`].
    Rest,
}

/// Whether `bytes` is an RFC 9110 token: one or more `tchar`s.
pub(crate) fn is_token(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(|&byte| is_tchar(byte))
}

/// RFC 9110 `tchar`: an ASCII letter or digit, or one of ``!#$%&'*+-.^_`|~``.
const fn is_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}
