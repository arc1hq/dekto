//! Owned host service requests, policy and pure bounded validation.

mod notification;
mod rate_limit;
mod url_policy;

pub use notification::*;
pub use rate_limit::*;
pub use url_policy::*;

use crate::NodeId;

#[cfg(feature = "serde")]
mod wire;

/// Maximum explicit clipboard text bytes (UTF-8).
pub const MAX_CLIPBOARD_BYTES: usize = 1_048_576;

/// Maximum URL bytes (UTF-8).
pub const MAX_URL_BYTES: usize = 8192;

/// Native-generated session identity, distinct from every other request family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardRequestId(u64);

impl ClipboardRequestId {
    /// First identity in a fresh session.
    pub const FIRST: Self = Self(1);

    /// Advances without wrapping; exhaustion refuses further admission.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Native-generated session identity, distinct from every other request family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRequestId(u64);

impl LinkRequestId {
    /// First identity in a fresh session.
    pub const FIRST: Self = Self(1);

    /// Advances without wrapping; exhaustion refuses further admission.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Native-generated identity of one quit question, whether the app or Dekto's own alert
/// asks it (QUIT-2). Unlike the other families it belongs to the process, not to a
/// session, so a replaced session's answer never names a later question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitRequestId(u64);

impl QuitRequestId {
    /// First identity in the process.
    pub const FIRST: Self = Self(1);

    /// Advances without wrapping; none once every identity is used.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Exact clipboard operation; get cannot carry text. `Debug` shows the text's byte
/// length only, never its contents.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum ClipboardOperation {
    /// Read plain text; remains unavailable pending a bounded backend.
    GetString,
    /// Submit a bounded explicit plain-text write.
    SetString {
        /// Exact text, including embedded NUL and line separators.
        text: String,
    },
}

impl std::fmt::Debug for ClipboardOperation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GetString => formatter.write_str("GetString"),
            Self::SetString { text } => formatter
                .debug_struct("SetString")
                .field("text_bytes", &text.len())
                .finish(),
        }
    }
}

/// Exact JS clipboard request, without a native routing identity.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::wire::MapOnly<wire::ClipboardWire>",
        into = "wire::ClipboardWire"
    )
)]
pub struct ClipboardRequest {
    /// Explicit sole-window owner.
    pub root: NodeId,
    /// Plain-text operation.
    pub operation: ClipboardOperation,
}

wire_enum! {
    /// Exact URL operation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum LinkOperation {
        /// Submit to an OS handler.
        OpenUrl = "open_url",
        /// Query policy and installed handler without opening.
        CanOpenUrl = "can_open_url",
    }
}

/// Owned URL request; validation precedes OS submission. Decodes from an object only.
/// `Debug` shows the URL's byte length only, never its contents.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::wire::MapOnly<wire::LinkWire>")
)]
pub struct LinkRequest {
    /// Explicit sole-window owner.
    pub root: NodeId,
    /// Query or open.
    pub op: LinkOperation,
    /// Original bounded URL, never included in diagnostics.
    pub url: String,
}

impl std::fmt::Debug for LinkRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LinkRequest")
            .field("root", &self.root)
            .field("op", &self.op)
            .field("url_bytes", &self.url.len())
            .finish()
    }
}

/// Successful clipboard completion; shape must match the admitted operation. `Debug`
/// shows the text's byte length only, never its contents.
#[derive(Clone, PartialEq, Eq)]
pub enum ClipboardResult {
    /// Exact bounded text, including empty text.
    String(String),
    /// Write submitted, without guaranteeing pasteboard persistence.
    Written,
}

impl std::fmt::Debug for ClipboardResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::String(text) => formatter
                .debug_struct("String")
                .field("text_bytes", &text.len())
                .finish(),
            Self::Written => formatter.write_str("Written"),
        }
    }
}

/// Successful linking completion; shape must match the admitted operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkResult {
    /// OS accepted submission; no page-load guarantee.
    Opened,
    /// Policy permits the URL and an OS handler is discoverable.
    CanOpen(bool),
}

/// Native authority; never supplied or mutated by an OTA bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent native authority grants have no shared state machine"
)]
pub struct HostApiPolicy {
    /// Permit native file drops; OTA bundles cannot change this grant.
    pub file_drops: bool,
    /// Reveal absolute dropped paths only under an explicit native grant.
    pub reveal_dropped_paths: bool,
    /// Permit open and save dialogs; false refuses them `permission_denied` before any
    /// panel shows.
    pub file_dialogs: bool,
    /// Reveal absolute paths of picks, save targets and listing entries only under an
    /// explicit native grant; drops keep their own grant.
    pub reveal_picked_paths: bool,
    /// Explicit read grant; does not lift the bounded-backend release gate.
    pub read_clipboard: bool,
    /// Permit bounded explicit writes.
    pub write_clipboard: bool,
    /// Permit HTTPS dispatch and handler queries.
    pub allow_https: bool,
    /// Optional native HTTP grant.
    pub allow_http: bool,
    /// Optional native mailto grant (address only).
    pub allow_mailto: bool,
    /// Permit system notifications (NTF-1); false answers every notification call
    /// `unavailable` before the notification centre is touched. The person's own consent
    /// prompt still gates every post.
    pub notifications: bool,
}

impl Default for HostApiPolicy {
    fn default() -> Self {
        Self {
            file_drops: true,
            reveal_dropped_paths: false,
            file_dialogs: true,
            reveal_picked_paths: false,
            read_clipboard: false,
            write_clipboard: true,
            allow_https: true,
            allow_http: false,
            allow_mailto: false,
            notifications: true,
        }
    }
}

/// Pure validation and service failures, with stable JS codes and generic messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HostApiError {
    /// Stable `invalid_argument` failure.
    #[error("host API: invalid_argument")]
    InvalidArgument,
    /// Stable `too_large` failure.
    #[error("host API: too_large")]
    TooLarge,
    /// Stable `invalid_utf8` failure.
    #[error("host API: invalid_utf8")]
    InvalidUtf8,
    /// Stable `busy` failure.
    #[error("host API: busy")]
    Busy,
    /// Stable `rate_limited` failure.
    #[error("host API: rate_limited")]
    RateLimited,
    /// Stable `not_ready` failure.
    #[error("host API: not_ready")]
    NotReady,
    /// Stable `invalid_root` failure.
    #[error("host API: invalid_root")]
    InvalidRoot,
    /// Stable `reentrant` failure.
    #[error("host API: reentrant")]
    Reentrant,
    /// Stable `stopped` failure.
    #[error("host API: stopped")]
    Stopped,
    /// Stable `window_closed` failure.
    #[error("host API: window_closed")]
    WindowClosed,
    /// Stable `unavailable` failure.
    #[error("host API: unavailable")]
    Unavailable,
    /// Stable `permission_denied` failure.
    #[error("host API: permission_denied")]
    PermissionDenied,
    /// Stable `submission` failure.
    #[error("host API: submission")]
    Submission,
    /// Stable `open_failed` failure.
    #[error("host API: open_failed")]
    OpenFailed,
    /// Stable `token_exhausted` failure.
    #[error("host API: token_exhausted")]
    TokenExhausted,
    /// Stable `denied` failure.
    #[error("host API: denied")]
    Denied,
    /// Stable `not_found` failure: the file handle is unknown or evicted, or its file is
    /// gone.
    #[error("host API: not_found")]
    NotFound,
    /// Stable `not_a_file` failure: a read or write found a folder, symlink or special
    /// file, or a list found a file.
    #[error("host API: not_a_file")]
    NotAFile,
    /// Stable `io_failed` failure: any other OS error; never names the path.
    #[error("host API: io_failed")]
    IoFailed,
    /// Stable `not_allowed` failure: a notification post while the person has not
    /// granted permission, or the system's own refusal of this app.
    #[error("host API: not_allowed")]
    NotAllowed,
    /// Stable `notification_failed` failure: the system refused an allowed notification
    /// call for another reason.
    #[error("host API: notification_failed")]
    NotificationFailed,
}

impl HostApiError {
    /// Stable own enumerable code on the rejected JS Error.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidArgument => "invalid_argument",
            Self::TooLarge => "too_large",
            Self::InvalidUtf8 => "invalid_utf8",
            Self::Busy => "busy",
            Self::RateLimited => "rate_limited",
            Self::NotReady => "not_ready",
            Self::InvalidRoot => "invalid_root",
            Self::Reentrant => "reentrant",
            Self::Stopped => "stopped",
            Self::WindowClosed => "window_closed",
            Self::Unavailable => "unavailable",
            Self::PermissionDenied => "permission_denied",
            Self::Submission => "submission",
            Self::OpenFailed => "open_failed",
            Self::TokenExhausted => "token_exhausted",
            Self::Denied => "denied",
            Self::NotFound => "not_found",
            Self::NotAFile => "not_a_file",
            Self::IoFailed => "io_failed",
            Self::NotAllowed => "not_allowed",
            Self::NotificationFailed => "notification_failed",
        }
    }
}

/// Native completion rejected without touching another request's resolver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HostApiReplyError {
    /// Wrong, stale or already completed routing identity.
    #[error("stale host API completion")]
    Token,
    /// Completion variant differs from the admitted operation.
    #[error("host API completion kind mismatch")]
    Kind,
    /// Backend text exceeds the admitted bound.
    #[error("host API completion exceeds text bound")]
    TooLarge,
}

/// Checks explicit root ownership before service submission.
///
/// # Errors
/// Returns `InvalidRoot` unless the sole registered native root matches.
pub fn validate_host_root(root: NodeId, roots: &[NodeId]) -> Result<(), HostApiError> {
    if roots != [root] || root.get() >= crate::FIRST_NODE_ID {
        return Err(HostApiError::InvalidRoot);
    }
    Ok(())
}

/// Checks UTF-8 clipboard bytes; Rust strings cannot contain lone surrogates.
///
/// # Errors
/// Returns `TooLarge` above one MiB; no truncation or normalization occurs.
pub fn validate_clipboard_text(text: &str) -> Result<(), HostApiError> {
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(HostApiError::TooLarge);
    }
    Ok(())
}

/// Checks URL wire grammar; native parsing must validate the exact URL before opening.
///
/// # Errors
/// Returns `TooLarge` or `InvalidArgument`; never includes URL contents.
pub fn validate_url(url: &str) -> Result<(), HostApiError> {
    if url.len() > MAX_URL_BYTES {
        return Err(HostApiError::TooLarge);
    }
    if url.is_empty()
        || url.chars().any(|character| {
            character.is_whitespace()
                || character.is_control()
                || character == '\\'
                || character == '\u{feff}'
        })
    {
        return Err(HostApiError::InvalidArgument);
    }
    let mut bytes = url.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .and_then(|value| char::from(value).to_digit(16));
            let low = bytes
                .next()
                .and_then(|value| char::from(value).to_digit(16));
            let (Some(high), Some(low)) = (high, low) else {
                return Err(HostApiError::InvalidArgument);
            };
            let decoded = high * 16 + low;
            if decoded < 32 || decoded == 127 {
                return Err(HostApiError::InvalidArgument);
            }
        }
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(HostApiError::InvalidArgument);
    };
    if !scheme.starts_with(|character: char| character.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+-.".contains(character))
    {
        return Err(HostApiError::InvalidArgument);
    }
    if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") {
        let authority = rest
            .strip_prefix("//")
            .and_then(|rest| rest.split(['/', '?', '#']).next());
        if authority.is_none_or(|authority| {
            authority.is_empty() || authority.contains('@') || authority.starts_with(':')
        }) {
            return Err(HostApiError::InvalidArgument);
        }
    }
    if scheme.eq_ignore_ascii_case("mailto") && (rest.is_empty() || rest.contains(['?', '#'])) {
        return Err(HostApiError::InvalidArgument);
    }
    Ok(())
}

impl ClipboardResult {
    /// Checks completion kind and size before reliable reply storage.
    ///
    /// # Errors
    /// Returns a kind mismatch or oversize reply diagnostic.
    pub fn validate(&self, operation: &ClipboardOperation) -> Result<(), HostApiReplyError> {
        match (self, operation) {
            (Self::String(text), ClipboardOperation::GetString) => {
                validate_clipboard_text(text).map_err(|_| HostApiReplyError::TooLarge)
            }
            (Self::Written, ClipboardOperation::SetString { .. }) => Ok(()),
            _ => Err(HostApiReplyError::Kind),
        }
    }
}

impl LinkResult {
    /// Checks completion kind against its admitted operation.
    ///
    /// # Errors
    /// Returns `Kind` when query and submission results differ.
    pub fn validate(self, operation: LinkOperation) -> Result<(), HostApiReplyError> {
        match (self, operation) {
            (Self::Opened, LinkOperation::OpenUrl)
            | (Self::CanOpen(_), LinkOperation::CanOpenUrl) => Ok(()),
            _ => Err(HostApiReplyError::Kind),
        }
    }
}

impl ClipboardRequest {
    /// Validates owner and byte bounds before native dispatch.
    ///
    /// # Errors
    /// Returns `InvalidRoot` or `TooLarge` without changing service state.
    pub fn validate(&self, roots: &[NodeId]) -> Result<(), HostApiError> {
        validate_host_root(self.root, roots)?;
        match &self.operation {
            ClipboardOperation::GetString => Ok(()),
            ClipboardOperation::SetString { text } => validate_clipboard_text(text),
        }
    }
}

impl LinkRequest {
    /// Validates owner and URL wire grammar before policy or OS work.
    ///
    /// # Errors
    /// Returns a generic root, argument or size error.
    pub fn validate(&self, roots: &[NodeId]) -> Result<(), HostApiError> {
        validate_host_root(self.root, roots)?;
        validate_url(&self.url)
    }
}

/// Clipboard and can-open admission rate per second, independently bucketed.
pub const HOST_API_QUERY_RATE: u32 = 10;

/// Maximum burst for each clipboard/query bucket.
pub const HOST_API_QUERY_BURST: u32 = 2;

/// URL-open admissions per second.
pub const HOST_API_OPEN_RATE: u32 = 1;

/// Maximum initial URL-open burst.
pub const HOST_API_OPEN_BURST: u32 = 1;

/// Accepted opens in a session; checked again before OS submission.
pub const MAX_SESSION_URL_OPENS: u32 = 60;

/// Owned native clipboard command; its identity never enters the JS payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardCommand {
    /// Native session routing identity.
    pub id: ClipboardRequestId,
    /// Validated exact request.
    pub request: ClipboardRequest,
}

/// Owned native linking command; its identity never enters the JS payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCommand {
    /// Native session routing identity.
    pub id: LinkRequestId,
    /// Validated exact request.
    pub request: LinkRequest,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_lengths_and_kinds_never_contents() -> Result<(), crate::ValueError> {
        let root = NodeId::new(0)?;
        let url = "https://private.example/secret-token";
        let text = "secret clipboard text";
        let link = LinkCommand {
            id: LinkRequestId::FIRST,
            request: LinkRequest {
                root,
                op: LinkOperation::OpenUrl,
                url: url.into(),
            },
        };
        let clipboard = ClipboardCommand {
            id: ClipboardRequestId::FIRST,
            request: ClipboardRequest {
                root,
                operation: ClipboardOperation::SetString { text: text.into() },
            },
        };
        let result = ClipboardResult::String(text.into());
        for debug in [
            format!("{link:?}"),
            format!("{link:#?}"),
            format!("{clipboard:?}"),
            format!("{clipboard:#?}"),
            format!("{result:?}"),
        ] {
            assert!(
                !debug.contains("secret") && !debug.contains("private"),
                "{debug}"
            );
        }
        assert!(format!("{link:?}").contains(&format!("url_bytes: {}", url.len())));
        assert!(format!("{clipboard:?}").contains(&format!("text_bytes: {}", text.len())));
        assert!(format!("{result:?}").contains(&format!("text_bytes: {}", text.len())));
        assert_eq!(format!("{:?}", ClipboardOperation::GetString), "GetString");
        assert_eq!(format!("{:?}", ClipboardResult::Written), "Written");
        Ok(())
    }

    #[test]
    fn bounds_tokens_policy_and_reply_kinds() {
        assert_eq!(ClipboardRequestId(u64::MAX).next(), None);
        assert_eq!(LinkRequestId(u64::MAX).next(), None);
        assert_ne!(
            ClipboardRequestId::FIRST.next(),
            Some(ClipboardRequestId::FIRST)
        );
        assert_ne!(LinkRequestId::FIRST.next(), Some(LinkRequestId::FIRST));
        assert_eq!(QuitRequestId(u64::MAX).next(), None);
        assert_ne!(QuitRequestId::FIRST.next(), Some(QuitRequestId::FIRST));
        let policy = HostApiPolicy::default();
        assert!(!policy.read_clipboard && policy.write_clipboard && policy.allow_https);
        assert!(!policy.allow_http && !policy.allow_mailto && policy.notifications);
        let text = "😀".repeat(MAX_CLIPBOARD_BYTES / 4);
        assert_eq!(validate_clipboard_text(&text), Ok(()));
        assert_eq!(
            validate_clipboard_text(&(text + "a")),
            Err(HostApiError::TooLarge)
        );
        assert_eq!(validate_clipboard_text("\0\r\n"), Ok(()));
        let prefix = "https://host/";
        let url = format!("{prefix}{}", "a".repeat(MAX_URL_BYTES - prefix.len()));
        assert_eq!(validate_url(&url), Ok(()));
        assert_eq!(validate_url(&(url + "a")), Err(HostApiError::TooLarge));
        assert_eq!(
            ClipboardResult::Written.validate(&ClipboardOperation::GetString),
            Err(HostApiReplyError::Kind)
        );
        assert_eq!(
            ClipboardResult::String(String::new()).validate(&ClipboardOperation::GetString),
            Ok(())
        );
        assert_eq!(
            ClipboardResult::String("a".repeat(MAX_CLIPBOARD_BYTES + 1))
                .validate(&ClipboardOperation::GetString),
            Err(HostApiReplyError::TooLarge)
        );
        assert_eq!(
            LinkResult::Opened.validate(LinkOperation::CanOpenUrl),
            Err(HostApiReplyError::Kind)
        );
        assert_eq!(
            LinkResult::CanOpen(false).validate(LinkOperation::CanOpenUrl),
            Ok(())
        );
    }

    #[test]
    #[cfg(feature = "serde")]
    fn shared_host_api_fixtures() {
        let fixture =
            crate::fixture::parse(include_str!("../../../fixtures/protocol/host-api.json"))
                .unwrap();
        let roots = [NodeId::new(0).unwrap()];
        for entry in fixture["startup_cases"].as_array().unwrap() {
            assert_eq!(
                serde_json::from_value::<crate::Startup>(entry["value"].clone()).is_ok(),
                entry["valid"].as_bool().unwrap(),
                "{entry}"
            );
        }
        for entry in fixture["environment_cases"].as_array().unwrap() {
            let valid =
                serde_json::from_value::<crate::EnvironmentSnapshot>(entry["value"].clone())
                    .is_ok_and(|value| value.validate(&roots).is_ok());
            assert_eq!(valid, entry["valid"].as_bool().unwrap(), "{entry}");
        }
        for entry in fixture["clipboard_cases"].as_array().unwrap() {
            let valid = serde_json::from_value::<ClipboardRequest>(entry["value"].clone())
                .is_ok_and(|value| value.validate(&roots).is_ok());
            assert_eq!(valid, entry["valid"].as_bool().unwrap(), "{entry}");
        }
        for entry in fixture["linking_cases"].as_array().unwrap() {
            let valid = serde_json::from_value::<LinkRequest>(entry["value"].clone())
                .is_ok_and(|value| value.validate(&roots).is_ok());
            assert_eq!(valid, entry["valid"].as_bool().unwrap(), "{entry}");
        }
        let valid = serde_json::json!({"version":crate::PROTOCOL_VERSION,"roots":[0],"environment": fixture["environment_cases"][0]["value"],"fonts":[]});
        assert!(serde_json::from_value::<crate::Startup>(valid.clone()).is_ok());
        for invalid in [
            serde_json::json!({"version":30,"roots":[0],"environment":valid["environment"],"fonts":[]}),
            serde_json::json!({"version":crate::PROTOCOL_VERSION,"roots":[1],"environment":valid["environment"],"fonts":[]}),
            serde_json::json!({"version":crate::PROTOCOL_VERSION,"roots":[0],"environment":valid["environment"],"fonts":[],"extra":0}),
        ] {
            assert!(serde_json::from_value::<crate::Startup>(invalid).is_err());
        }
    }
}
