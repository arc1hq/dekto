//! An update source served over HTTPS: the same static layout `dekto publish` writes to a
//! directory (`latest.json`, `<path>/manifest.json`, `manifest.sig`, the listed files),
//! fetched with one GET per file.
//!
//! Everything the server sends is untrusted. A response is used only when its status is
//! 200, it has no `Content-Encoding` other than `identity`, and its `Content-Length`, when
//! present, agrees with what the reader already knows (the cap of a capped file, the signed
//! size of a listed file); callers still bound every body they read. Redirects, proxies,
//! cookies and authentication are never used, and every request carries only a generic
//! `User-Agent`. Each request has connect and read timeouts, and the whole check one
//! deadline, so a stalled server ends in [`FetchError::Timeout`], never a hang.
//!
//! [`HttpsSource::new`] only parses the URL: no TLS state exists until a check runs.

use std::fmt;
use std::io::Read;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::files::{Bound, FileError, Files};
use crate::path::PackagePath;

mod agent;

pub(crate) use agent::Agent;

/// Longest wait for a name lookup and, separately, for a connection with its TLS handshake.
/// TCP retries an unanswered SYN after 1, 2, 4 and 8 seconds, so 15 s allows the fourth
/// retry before an unreachable or silent host is given up on.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Longest silence between two reads or writes of one connection (the handshake is also
/// under [`CONNECT_TIMEOUT`]). A static file server sends its first byte in well under a
/// second; 30 s covers a slow, overloaded server, and a server that stops partway through a
/// body fails after it.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The whole check's one deadline, from the first request to the last byte of the last file.
/// A package of [`MAX_TOTAL_BYTES`](crate::MAX_TOTAL_BYTES) (256 MiB) arrives within it at
/// 150 kB/s (1.2 Mbit/s, slower than a basic mobile link), and a bundle of
/// [`MAX_BUNDLE_BYTES`](crate::MAX_BUNDLE_BYTES) in under 4 minutes at that rate. The check
/// runs on its own thread that nothing joins, so the deadline bounds how long it holds the
/// store, not how long anything waits.
pub const CHECK_DEADLINE: Duration = Duration::from_mins(30);

/// The `User-Agent` of every request: the crate and its version, nothing about the app,
/// the user or the machine.
pub const USER_AGENT: &str = concat!("dekto-updates/", env!("CARGO_PKG_VERSION"));

/// Timeouts for an HTTPS source; [`HttpsConfig::default`] is [`CONNECT_TIMEOUT`],
/// [`READ_TIMEOUT`] and [`CHECK_DEADLINE`], with Mozilla's root certificates as the only
/// trust anchors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsConfig {
    connect_timeout: Duration,
    read_timeout: Duration,
    deadline: Duration,
    #[cfg(any(test, feature = "test-support"))]
    test_root: Option<Vec<u8>>,
}

impl Default for HttpsConfig {
    fn default() -> Self {
        Self {
            connect_timeout: CONNECT_TIMEOUT,
            read_timeout: READ_TIMEOUT,
            deadline: CHECK_DEADLINE,
            #[cfg(any(test, feature = "test-support"))]
            test_root: None,
        }
    }
}

impl HttpsConfig {
    /// This configuration with another limit for a name lookup and a connection.
    #[must_use]
    pub fn with_connect_timeout(self, connect_timeout: Duration) -> Self {
        Self {
            connect_timeout,
            ..self
        }
    }

    /// This configuration with another limit for silence between reads or writes.
    #[must_use]
    pub fn with_read_timeout(self, read_timeout: Duration) -> Self {
        Self {
            read_timeout,
            ..self
        }
    }

    /// This configuration with another deadline for the whole check.
    #[must_use]
    pub fn with_deadline(self, deadline: Duration) -> Self {
        Self { deadline, ..self }
    }

    /// The limit for a name lookup and, separately, a connection.
    #[must_use]
    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }

    /// The limit for silence between reads or writes of a connection.
    #[must_use]
    pub fn read_timeout(&self) -> Duration {
        self.read_timeout
    }

    /// The deadline for the whole check.
    #[must_use]
    pub fn deadline(&self) -> Duration {
        self.deadline
    }

    /// This configuration trusting only `root`, a DER certificate, instead of Mozilla's
    /// roots: for tests against a loopback server with a test-only certificate. It adds a
    /// trust anchor; nothing turns certificate verification off.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_test_root(self, root: Vec<u8>) -> Self {
        Self {
            test_root: Some(root),
            ..self
        }
    }
}

/// Why a URL is not accepted as an HTTPS update source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UrlError {
    /// Only `https://` is accepted: no `http://`, `file://` or other scheme, and no
    /// plain-http fallback.
    #[error("an update source URL must start with https://")]
    Scheme,
    /// The authority names a user (`https://user@host/`); no credentials are ever sent.
    #[error("an update source URL must not name a user")]
    Userinfo,
    /// The URL has a `?query`; no request carries data beyond the file's path.
    #[error("an update source URL must not have a query")]
    Query,
    /// The URL has a `#fragment`.
    #[error("an update source URL must not have a fragment")]
    Fragment,
    /// The host is empty or not a DNS name, an IPv4 address or a bracketed IPv6 address.
    #[error("an update source URL must name a host")]
    Host,
    /// The port is empty, not decimal, 0 or above 65535.
    #[error("an update source URL's port must be from 1 to 65535")]
    Port,
    /// The path has a character outside RFC 3986's path characters, or a `%` not followed
    /// by two hex digits.
    #[error("an update source URL's path has a character that is not allowed")]
    Path,
}

/// An HTTPS update source: a base URL whose directory holds `latest.json` and the packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsSource {
    base: String,
    config: HttpsConfig,
}

impl HttpsSource {
    /// Parses `url`, a native-configured `https://host[:port][/path]` URL, without any
    /// network or TLS work.
    ///
    /// The URL names the source's directory, so when its path does not end with `/` one is
    /// added: `https://example.com/updates` and `https://example.com/updates/` are the same
    /// source, and `latest.json` is `https://example.com/updates/latest.json`.
    ///
    /// # Errors
    /// Returns the first rule the URL breaks.
    pub fn new(url: &str, config: HttpsConfig) -> Result<Self, UrlError> {
        let rest = url
            .split_once("://")
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("https"))
            .map(|(_, rest)| rest)
            .ok_or(UrlError::Scheme)?;
        if rest.contains('#') {
            return Err(UrlError::Fragment);
        }
        if rest.contains('?') {
            return Err(UrlError::Query);
        }
        let (authority, path) = rest
            .find('/')
            .map_or((rest, ""), |slash| rest.split_at(slash));
        if authority.contains('@') {
            return Err(UrlError::Userinfo);
        }
        validate_authority(authority)?;
        validate_path(path)?;
        let mut base = format!("https://{authority}{path}");
        if !base.ends_with('/') {
            base.push('/');
        }
        Ok(Self { base, config })
    }

    /// The base URL every file's path is appended to; it ends with `/`.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The timeouts and trust anchors this source is fetched with.
    #[must_use]
    pub fn config(&self) -> &HttpsConfig {
        &self.config
    }
}

/// Checks `host[:port]`: a DNS name or IPv4 address of ASCII letters, digits, `.` and `-`,
/// or a bracketed IPv6 address, and an optional decimal port from 1 to 65535.
fn validate_authority(authority: &str) -> Result<(), UrlError> {
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (address, after) = bracketed.split_once(']').ok_or(UrlError::Host)?;
        if address.is_empty()
            || !address
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b':' | b'.'))
        {
            return Err(UrlError::Host);
        }
        match after {
            "" => (address, None),
            _ => (
                address,
                Some(after.strip_prefix(':').ok_or(UrlError::Host)?),
            ),
        }
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        {
            return Err(UrlError::Host);
        }
        (host, port)
    };
    debug_assert!(!host.is_empty(), "an empty host is refused above");
    if let Some(port) = port
        && !(port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|number| number != 0))
    {
        return Err(UrlError::Port);
    }
    Ok(())
}

/// Checks the path: RFC 3986 path characters (unreserved, sub-delims, `:`, `@`, `/`) and
/// `%` followed by two hex digits.
fn validate_path(path: &str) -> Result<(), UrlError> {
    let bytes = path.as_bytes();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'%' {
            let escape = bytes.get(index + 1..index + 3).ok_or(UrlError::Path)?;
            if !escape.iter().all(u8::is_ascii_hexdigit) {
                return Err(UrlError::Path);
            }
            index += 3;
            continue;
        }
        let allowed = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
                    | b'/'
            );
        if !allowed {
            return Err(UrlError::Path);
        }
        index += 1;
    }
    Ok(())
}

/// Why a request to an HTTPS source failed or its response was refused.
#[derive(Debug, Error)]
pub enum FetchError {
    /// A name lookup or connection, a read or write, or the whole check ran out of time.
    #[error("the update source timed out ({0})")]
    Timeout(Timeout),
    /// The server's certificate did not verify against the trust anchors.
    #[error("the update source's certificate did not verify: {0}")]
    Certificate(TransportError),
    /// The TLS connection failed for another reason.
    #[error("the TLS connection to the update source failed: {0}")]
    Tls(TransportError),
    /// The host was not found, refused the connection, or the connection broke.
    #[error("the update source could not be reached: {0}")]
    Connect(TransportError),
    /// The response is not HTTP/1.1 ureq accepts (malformed or oversized headers).
    #[error("the update source's response is not valid HTTP: {0}")]
    Protocol(TransportError),
    /// The server answered with a redirect, which is never followed.
    #[error("the update source answered {status}, a redirect, which is never followed")]
    Redirect {
        /// The 3xx status.
        status: u16,
    },
    /// The server answered with a status other than 200.
    #[error("the update source answered {status}, not 200")]
    Status {
        /// The status.
        status: u16,
    },
    /// The response has a `Content-Encoding` other than `identity`; nothing is decompressed.
    #[error("the update source's response has a Content-Encoding other than identity")]
    ContentEncoding,
    /// The response has more than one `Content-Length`, or one that is not a decimal number.
    #[error("the update source's response has an invalid Content-Length")]
    ContentLength,
    /// A listed file's `Content-Length` is not its signed size; its body is not read.
    #[error("the update source's Content-Length, {declared}, is not the signed size, {signed}")]
    LengthMismatch {
        /// The response's `Content-Length`.
        declared: u64,
        /// The size the manifest signs.
        signed: u64,
    },
}

/// Which limit a [`FetchError::Timeout`] reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeout {
    /// A name lookup or a connection took longer than the connect timeout.
    Connect,
    /// A read or write of a connection waited longer than the read timeout.
    Read,
    /// The check's deadline passed.
    Deadline,
}

impl fmt::Display for Timeout {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Connect => "connecting",
            Self::Read => "waiting for data",
            Self::Deadline => "the check's deadline passed",
        })
    }
}

/// The HTTP client's own description of a failure, kept opaque so no HTTP or TLS crate's
/// type is part of this crate's interface.
#[derive(Debug)]
pub struct TransportError(Box<dyn std::error::Error + Send + Sync>);

impl fmt::Display for TransportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for TransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.0)
    }
}

/// One GET's response as the rules see it: the status, every value of the two headers the
/// rules read, and the body.
pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) content_length: Vec<Vec<u8>>,
    pub(crate) content_encoding: Vec<Vec<u8>>,
    pub(crate) body: Box<dyn Read>,
}

/// One HTTP exchange, below every rule this module applies: the production [`Agent`] or a
/// test's in-memory server.
pub(crate) trait Transport {
    /// The current time on the clock the check's deadline is measured with.
    fn now(&self) -> Instant;

    /// Sends one GET for `url`, which must complete (body included) within `remaining`.
    fn get(&self, url: &str, remaining: Duration) -> Result<Response, FetchError>;
}

/// The files below one directory of an HTTPS source (its root, or a package), all fetched
/// before one deadline.
pub(crate) struct HttpsFiles<'check, T> {
    transport: &'check T,
    /// The directory's URL, ending with `/`.
    directory: String,
    deadline: Deadline,
}

/// The check's one deadline: `budget` after `start` on the transport's clock. Kept as a
/// start and a length so no instant is computed that could overflow.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Deadline {
    start: Instant,
    budget: Duration,
}

impl Deadline {
    /// What is left of the budget at `now`, or `None` once it is spent.
    fn remaining(self, now: Instant) -> Option<Duration> {
        self.budget
            .checked_sub(now.saturating_duration_since(self.start))
            .filter(|remaining| !remaining.is_zero())
    }
}

impl<'check, T: Transport> HttpsFiles<'check, T> {
    /// The root of `source`, fetched through `transport`; the check's deadline starts now.
    pub(crate) fn root(transport: &'check T, source: &HttpsSource) -> Self {
        Self {
            transport,
            directory: source.base.clone(),
            deadline: Deadline {
                start: transport.now(),
                budget: source.config.deadline,
            },
        }
    }

    /// The directory at `path` below this one. Nothing is requested until a file is opened.
    pub(crate) fn subdirectory(&self, path: &PackagePath) -> Self {
        let mut directory = self.directory.clone();
        push_path(&mut directory, path.as_str());
        directory.push('/');
        Self {
            transport: self.transport,
            directory,
            deadline: self.deadline,
        }
    }

    /// The URL of the file at `path` below this directory.
    fn url(&self, path: &str) -> String {
        let mut url = self.directory.clone();
        push_path(&mut url, path);
        url
    }
}

/// Appends `path`, which obeys the package path rule, to `url`. Every character the rule
/// allows is an RFC 3986 path character, so only `+` is escaped (`%2B`): some object stores
/// read a bare `+` in a path as a space, and every server decodes `%2B` as `+`.
fn push_path(url: &mut String, path: &str) {
    for character in path.chars() {
        match character {
            '+' => url.push_str("%2B"),
            other => url.push(other),
        }
    }
}

impl<T: Transport> Files for HttpsFiles<'_, T> {
    type Reader = Box<dyn Read>;

    fn open(&self, path: &str, bound: Bound) -> Result<Box<dyn Read>, FileError> {
        let remaining = self
            .deadline
            .remaining(self.transport.now())
            .ok_or(FileError::Fetch(FetchError::Timeout(Timeout::Deadline)))?;
        let response = self
            .transport
            .get(&self.url(path), remaining)
            .map_err(FileError::Fetch)?;
        accept(&response, bound)?;
        Ok(response.body)
    }
}

/// Applies the response rules before any body byte is read: status 200, no encoding but
/// `identity`, and a `Content-Length` (when present) within the cap or equal to the signed
/// size.
fn accept(response: &Response, bound: Bound) -> Result<(), FileError> {
    let refuse = |error| Err(FileError::Fetch(error));
    match response.status {
        200 => {}
        status @ 300..=399 => return refuse(FetchError::Redirect { status }),
        status => return refuse(FetchError::Status { status }),
    }
    if !response
        .content_encoding
        .iter()
        .all(|value| value.trim_ascii().eq_ignore_ascii_case(b"identity"))
    {
        return refuse(FetchError::ContentEncoding);
    }
    let declared = match response.content_length.as_slice() {
        [] => None,
        [value] => Some(decimal(value).ok_or(FileError::Fetch(FetchError::ContentLength))?),
        _ => return refuse(FetchError::ContentLength),
    };
    match (declared, bound) {
        (Some(declared), Bound::AtMost(limit)) if declared > limit => Err(FileError::TooLarge),
        (Some(declared), Bound::Exactly(signed)) if declared != signed => {
            refuse(FetchError::LengthMismatch { declared, signed })
        }
        _ => Ok(()),
    }
}

/// A `Content-Length` value: one or more ASCII digits (surrounding spaces allowed) that fit
/// a `u64`.
fn decimal(value: &[u8]) -> Option<u64> {
    let digits = value.trim_ascii();
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod tls_tests;
