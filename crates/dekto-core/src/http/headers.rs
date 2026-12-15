use super::{HttpError, MAX_REQUEST_HEADER_BYTES, MAX_REQUEST_HEADERS, is_token};

/// Request headers the client owns. An app's value for one is dropped: framing
/// (`content-length`, `transfer-encoding`, `host`), connection management (`connection`,
/// `keep-alive`, `proxy-connection`, `upgrade`, `te`, `trailer`, `expect`) and
/// compression (`accept-encoding`) must match what the client actually does.
const NATIVE_OWNED: [&str; 11] = [
    "accept-encoding",
    "connection",
    "content-length",
    "expect",
    "host",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// A header name: a non-empty RFC 9110 token of at most [`MAX_REQUEST_HEADER_BYTES`]
/// bytes, lower-cased, so it is always ASCII.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HeaderName(Box<str>);

impl HeaderName {
    /// Lower-cases a header name after checking it.
    ///
    /// # Errors
    /// `TooLarge` over [`MAX_REQUEST_HEADER_BYTES`], checked before anything else;
    /// `InvalidArgument` when empty or when any byte is not a token character (space,
    /// colon, controls, NUL, CR, LF and non-ASCII included).
    pub fn new(name: &str) -> Result<Self, HttpError> {
        if name.len() > MAX_REQUEST_HEADER_BYTES {
            return Err(HttpError::TooLarge);
        }
        if !is_token(name.as_bytes()) {
            return Err(HttpError::InvalidArgument);
        }
        Ok(Self(name.to_ascii_lowercase().into_boxed_str()))
    }

    /// The lower-cased name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the client owns this header, so an app's request value is dropped.
    #[must_use]
    pub fn is_native_owned(&self) -> bool {
        NATIVE_OWNED.contains(&self.as_str())
    }
}

/// A header value: at most [`MAX_REQUEST_HEADER_BYTES`] bytes, with no leading or
/// trailing space or tab, each byte a tab, a space, visible ASCII or a byte 0x80–0xFF
/// (RFC 9110 `field-value`). It may be empty. `Debug` shows its length only.
#[derive(Clone, PartialEq, Eq)]
pub struct HeaderValue(Box<[u8]>);

impl HeaderValue {
    /// Trims leading and trailing tabs, spaces, CRs and LFs, as the Fetch standard
    /// normalizes a value, and checks what is left.
    ///
    /// The grammar is RFC 9110's and stricter than Fetch's, which refuses only NUL, CR
    /// and LF: the `http` crate under the client refuses every other control byte and
    /// DEL too, so refusing them here gives a definite error at admission.
    ///
    /// # Errors
    /// `TooLarge` when `value`, untrimmed, is over [`MAX_REQUEST_HEADER_BYTES`];
    /// `InvalidArgument` when the trimmed value holds NUL, CR, LF, another control byte
    /// or DEL.
    pub fn new(value: &[u8]) -> Result<Self, HttpError> {
        if value.len() > MAX_REQUEST_HEADER_BYTES {
            return Err(HttpError::TooLarge);
        }
        let trimmed = trim_http_whitespace(value);
        if !trimmed.iter().all(|&byte| is_field_byte(byte)) {
            return Err(HttpError::InvalidArgument);
        }
        Ok(Self(trimmed.into()))
    }

    /// The trimmed value's bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for HeaderValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HeaderValue")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// One header line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Lower-cased name.
    pub name: HeaderName,
    /// Trimmed value.
    pub value: HeaderValue,
}

/// Headers in order, repeated names kept separate (`set-cookie` needs that). It holds at
/// most [`MAX_REQUEST_HEADERS`] entries and [`MAX_REQUEST_HEADER_BYTES`] of names plus
/// values. The same bounds hold a response's headers: a head within
/// [`super::MAX_RESPONSE_HEAD_BYTES`], parsed by ureq-proto, always fits. `Debug` shows
/// the count and byte total only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HeaderList {
    entries: Vec<Header>,
    /// Names plus values over `entries`.
    bytes: usize,
}

impl HeaderList {
    /// An empty list.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            bytes: 0,
        }
    }

    /// Appends one header.
    ///
    /// # Errors
    /// `TooLarge` when the list already holds [`MAX_REQUEST_HEADERS`] entries or the
    /// header would take names plus values over [`MAX_REQUEST_HEADER_BYTES`]. The list
    /// is unchanged then.
    pub fn push(&mut self, header: Header) -> Result<(), HttpError> {
        let bytes = self
            .bytes
            .saturating_add(header.name.as_str().len())
            .saturating_add(header.value.as_bytes().len());
        if self.entries.len() >= MAX_REQUEST_HEADERS || bytes > MAX_REQUEST_HEADER_BYTES {
            return Err(HttpError::TooLarge);
        }
        self.entries.push(header);
        self.bytes = bytes;
        Ok(())
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the list has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Header> {
        self.entries.iter()
    }

    /// Drops every native-owned entry, keeping the others in order.
    pub(super) fn remove_native_owned(&mut self) {
        self.remove_where(HeaderName::is_native_owned);
    }

    /// Drops every entry whose name `owned` holds for, keeping the others in order.
    pub(crate) fn remove_where(&mut self, owned: impl Fn(&HeaderName) -> bool) {
        self.entries.retain(|header| !owned(&header.name));
        self.bytes = self
            .entries
            .iter()
            .map(|header| header.name.as_str().len() + header.value.as_bytes().len())
            .sum();
    }
}

impl<'list> IntoIterator for &'list HeaderList {
    type Item = &'list Header;
    type IntoIter = std::slice::Iter<'list, Header>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl std::fmt::Debug for HeaderList {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HeaderList")
            .field("len", &self.entries.len())
            .field("bytes", &self.bytes)
            .finish()
    }
}

/// Fetch's HTTP whitespace: tab, LF, CR and space.
const fn is_http_whitespace(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r' | b' ')
}

/// `value` without leading and trailing HTTP whitespace.
fn trim_http_whitespace(mut value: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = value
        && is_http_whitespace(*first)
    {
        value = rest;
    }
    while let [rest @ .., last] = value
        && is_http_whitespace(*last)
    {
        value = rest;
    }
    value
}

/// RFC 9110 `field-value` bytes: tab, space, visible ASCII and obs-text (0x80–0xFF).
const fn is_field_byte(byte: u8) -> bool {
    byte == b'\t' || (byte >= 0x20 && byte != 0x7F)
}
