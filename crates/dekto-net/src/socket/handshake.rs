//! The opening handshake (RFC 6455 §4): [`request_head`] is what the client sends, and
//! [`Answer`] reads the server's head and admits nothing but a valid 101.
//!
//! An answer with any other status fails, a redirect included, so a server cannot steer a
//! socket at another address. So does an interim response before the 101, which nothing
//! here asks for.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dekto_core::http::{HttpError, MAX_REQUEST_HEADERS, MAX_RESPONSE_HEAD_BYTES};
use dekto_core::socket::{SocketRequest, Subprotocols};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use url::Url;

use crate::USER_AGENT;

#[cfg(test)]
mod tests;

/// What §1.3 appends to the key before hashing it.
const ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The `Sec-WebSocket-Key` of one handshake, as it is sent: a nonce in base64.
pub(crate) struct HandshakeKey(String);

impl HandshakeKey {
    /// The key of a nonce nobody can predict, a new one for each connection (§4.1 point 7).
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 draws the nonce"))]
    pub(crate) fn new(nonce: [u8; 16]) -> Self {
        Self(STANDARD.encode(nonce))
    }

    /// The `Sec-WebSocket-Accept` that proves the server read this key as a WebSocket
    /// handshake (§4.2.2 point 5.4). SHA-1 is what the RFC names; nothing secret rests on it.
    fn accept(&self) -> String {
        let hashed = [self.0.as_str(), ACCEPT_GUID].concat();
        STANDARD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, hashed.as_bytes()))
    }
}

/// The head that asks for the upgrade (§4.1), for the caller to send as it is.
///
/// `url` is the request's URL as the policy admitted it, under either scheme name. Its
/// fragment, user and password are not sent. The app's headers follow the handshake's own,
/// and `User-Agent` is Dekto's unless the app set one. There is no `Origin` unless the app
/// sets one, and no extension is offered.
///
/// # Errors
/// `InvalidArgument` for a URL without a host.
#[cfg_attr(not(test), expect(dead_code, reason = "ws-2 sends it"))]
pub(crate) fn request_head(
    url: &Url,
    request: &SocketRequest,
    key: &HandshakeKey,
) -> Result<Vec<u8>, HttpError> {
    // The URL parser percent-encodes controls, spaces and everything outside ASCII, so
    // neither the target nor the host can end its line.
    let host = url.host_str().ok_or(HttpError::InvalidArgument)?;
    let mut head = Vec::new();
    let mut write = |parts: &[&str]| {
        for part in parts {
            head.extend_from_slice(part.as_bytes());
        }
    };
    write(&["GET ", url.path()]);
    if let Some(query) = url.query() {
        write(&["?", query]);
    }
    write(&[" HTTP/1.1\r\nHost: ", host]);
    if let Some(port) = url.port() {
        write(&[":", &port.to_string()]);
    }
    write(&["\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"]);
    write(&["Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ", &key.0]);
    let offered = request.protocols().iter().collect::<Vec<_>>().join(", ");
    if !offered.is_empty() {
        write(&["\r\nSec-WebSocket-Protocol: ", &offered]);
    }
    write(&["\r\n"]);
    let headers = request.headers();
    if !headers
        .iter()
        .any(|header| header.name.as_str() == "user-agent")
    {
        write(&["User-Agent: ", USER_AGENT, "\r\n"]);
    }
    for header in headers {
        head.extend_from_slice(header.name.as_str().as_bytes());
        head.extend_from_slice(b": ");
        head.extend_from_slice(header.value.as_bytes());
        head.extend_from_slice(b"\r\n");
    }
    head.extend_from_slice(b"\r\n");
    Ok(head)
}

/// The server's answer to one [`request_head`] as its bytes arrive.
pub(crate) struct Answer {
    accept: String,
    offered: Subprotocols,
    head: Vec<u8>,
}

/// What an [`Answer`] is after some more bytes.
#[cfg_attr(not(test), expect(dead_code, reason = "ws-2 acts on it"))]
pub(crate) enum Reading {
    /// Its head is not complete.
    More(Answer),
    /// The server agreed, and this is the subprotocol it chose, spelled as it was offered;
    /// `None` when none was. The connection's next byte is the first frame's.
    Accepted(Option<String>),
}

impl Answer {
    /// The answer to a request with `key` that offered `offered`.
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 reads the answer"))]
    pub(crate) fn new(key: &HandshakeKey, offered: Subprotocols) -> Self {
        Self {
            accept: key.accept(),
            offered,
            head: Vec::new(),
        }
    }

    /// Reads from the front of `input` up to the end of the head and leaves the rest, which
    /// can already be frames. It holds at most [`MAX_RESPONSE_HEAD_BYTES`], and the work is
    /// linear in the head however it was split on the way.
    ///
    /// # Errors
    /// `Protocol` for a head over that limit or over [`MAX_REQUEST_HEADERS`] headers, one
    /// that is not HTTP/1.1, and any answer but a 101 that §4.1 and the WebSocket standard
    /// accept: see [`Answer::judge`].
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 reads the answer"))]
    pub(crate) fn read(mut self, input: &mut &[u8]) -> Result<Reading, HttpError> {
        while !input.is_empty() {
            let line_end = input.iter().position(|&byte| byte == b'\n');
            let (line, rest) = input.split_at(line_end.map_or(input.len(), |end| end + 1));
            if self.head.len() + line.len() > MAX_RESPONSE_HEAD_BYTES {
                return Err(HttpError::Protocol);
            }
            *input = rest;
            self.head.extend_from_slice(line);
            // An empty line ends a head, so it is parsed once and not once per read. One
            // before the status line ends it too: the parser then finds no status.
            if line_end.is_some() && ends_with_empty_line(&self.head) {
                return self.judge().map(Reading::Accepted);
            }
        }
        Ok(Reading::More(self))
    }

    /// The subprotocol agreed on, if the complete head is a 101 that accepts this request.
    ///
    /// # Errors
    /// `Protocol` unless all of these hold:
    /// - the head parses, as HTTP/1.1 with status 101;
    /// - `Upgrade` is `websocket` and nothing else, in any letter case;
    /// - `Connection` lists `upgrade`, in any letter case;
    /// - `Sec-WebSocket-Accept` is there once, with exactly this key's value;
    /// - there is no `Sec-WebSocket-Extensions`, since none was offered;
    /// - `Sec-WebSocket-Protocol` is there once and spelled exactly as one offered, or is
    ///   missing when none was. The RFC lets a server leave out its choice; the WebSocket
    ///   standard does not, and browsers refuse such an answer.
    fn judge(self) -> Result<Option<String>, HttpError> {
        let mut headers = [httparse::EMPTY_HEADER; MAX_REQUEST_HEADERS];
        let mut response = httparse::Response::new(&mut headers);
        match response.parse(&self.head) {
            Ok(httparse::Status::Complete(length)) if length == self.head.len() => {}
            Ok(_) | Err(_) => return Err(HttpError::Protocol),
        }
        if response.version != Some(1) || response.code != Some(101) {
            return Err(HttpError::Protocol);
        }
        let headers: &[httparse::Header<'_>] = response.headers;
        let upgrade = single(headers, "upgrade")?.ok_or(HttpError::Protocol)?;
        let accept = single(headers, "sec-websocket-accept")?.ok_or(HttpError::Protocol)?;
        let upgrades = values(headers, "connection").any(|value| {
            value
                .split(|&byte| byte == b',')
                .any(|option| option.trim_ascii().eq_ignore_ascii_case(b"upgrade"))
        });
        if !upgrade.eq_ignore_ascii_case(b"websocket")
            || !upgrades
            || accept != self.accept.as_bytes()
            || values(headers, "sec-websocket-extensions").next().is_some()
        {
            return Err(HttpError::Protocol);
        }
        match single(headers, "sec-websocket-protocol")? {
            None if self.offered.is_empty() => Ok(None),
            None => Err(HttpError::Protocol),
            Some(chosen) => self
                .offered
                .iter()
                .find(|name| name.as_bytes() == chosen)
                .map(|name| Some(name.to_owned()))
                .ok_or(HttpError::Protocol),
        }
    }
}

/// Whether the last line of `head`, which ends with a line feed, is empty.
fn ends_with_empty_line(head: &[u8]) -> bool {
    matches!(
        head,
        b"\n" | b"\r\n" | [.., b'\n', b'\n'] | [.., b'\n', b'\r', b'\n']
    )
}

/// The values of every header called `name`, in order.
fn values<'head>(
    headers: &[httparse::Header<'head>],
    name: &str,
) -> impl Iterator<Item = &'head [u8]> {
    headers
        .iter()
        .filter(move |header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value)
}

/// The value of the header called `name`, which may not be repeated.
///
/// # Errors
/// `Protocol` when it is there more than once.
fn single<'head>(
    headers: &[httparse::Header<'head>],
    name: &str,
) -> Result<Option<&'head [u8]>, HttpError> {
    let mut values = values(headers, name);
    let first = values.next();
    if values.next().is_some() {
        return Err(HttpError::Protocol);
    }
    Ok(first)
}
