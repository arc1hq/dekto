//! System notification requests, results, clicks and limits (NTF-1). Pure data: nothing
//! here touches the notification centre, so the engine and dekto-gpui run the same
//! checks.

use std::time::Duration;

use super::{HostApiError, HostApiRateKind, HostApiReplyError};

/// Maximum UTF-8 bytes of a notification's title, which must not be empty.
pub const MAX_NOTIFICATION_TITLE_BYTES: usize = 1024;

/// Maximum UTF-8 bytes of a notification's subtitle.
pub const MAX_NOTIFICATION_SUBTITLE_BYTES: usize = 1024;

/// Maximum UTF-8 bytes of a notification's body.
pub const MAX_NOTIFICATION_BODY_BYTES: usize = 4096;

/// Maximum UTF-8 bytes of a notification's id, which must not be empty.
pub const MAX_NOTIFICATION_ID_BYTES: usize = 256;

/// Maximum UTF-8 bytes of the data string a notification carries back on a click.
pub const MAX_NOTIFICATION_DATA_BYTES: usize = 4096;

/// Maximum notification calls in flight per session; one more is refused `busy`.
pub const MAX_PENDING_NOTIFICATION_REQUESTS: usize = 8;

/// Posts the process-wide post bucket holds when full.
pub const NOTIFICATION_POST_BURST: u32 = 10;

/// Time that refills one post token.
pub const NOTIFICATION_POST_INTERVAL: Duration = Duration::from_secs(3);

/// Permission reads and requests admitted per second, process-wide; `listen` takes none.
pub const NOTIFICATION_QUERY_RATE: u32 = 10;

/// Permission reads and requests the process-wide query bucket holds when full.
pub const NOTIFICATION_QUERY_BURST: u32 = 2;

/// Clicks a session's JS has not taken yet; a later one is dropped.
pub const MAX_QUEUED_NOTIFICATION_RESPONSES: usize = 16;

wire_enum! {
    /// What a notification call asks for.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NotificationOp {
        /// Install the notification centre so clicks reach this process; resolves
        /// nothing.
        Listen = "listen",
        /// Read the current permission without prompting.
        GetPermission = "get_permission",
        /// Show the system prompt while undetermined, then read the permission.
        RequestPermission = "request_permission",
        /// Post one notification; never prompts.
        Post = "post",
    }
}

wire_enum! {
    /// What the system lets this app do with notifications.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NotificationPermission {
        /// The person allowed notifications (provisional and ephemeral count).
        Granted = "granted",
        /// The person refused, or turned notifications off in System Settings.
        Denied = "denied",
        /// Nobody has asked yet; a permission request shows the system prompt.
        Undetermined = "undetermined",
        /// Notifications cannot work here: not inside a `.app`, not macOS, or the
        /// native policy is off.
        Unavailable = "unavailable",
    }
}

impl NotificationPermission {
    /// Maps the raw `UNAuthorizationStatus`: 0 is undetermined, 1 denied, and 2
    /// (authorized), 3 (provisional) and 4 (ephemeral) granted. Any other value, which a
    /// later macOS could add, is denied: an unknown state never lets a post through.
    #[must_use]
    pub const fn from_authorization_status(status: isize) -> Self {
        match status {
            0 => Self::Undetermined,
            2..=4 => Self::Granted,
            _ => Self::Denied,
        }
    }
}

/// One text field of a notification, with its byte cap and character rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationField {
    /// Non-empty; no C0 control.
    Title,
    /// No C0 control.
    Subtitle,
    /// No C0 control except line feed and tab.
    Body,
    /// Non-empty; no C0 control.
    Id,
    /// Any text without NUL.
    Data,
}

impl NotificationField {
    /// The field's cap in UTF-8 bytes.
    #[must_use]
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Title => MAX_NOTIFICATION_TITLE_BYTES,
            Self::Subtitle => MAX_NOTIFICATION_SUBTITLE_BYTES,
            Self::Body => MAX_NOTIFICATION_BODY_BYTES,
            Self::Id => MAX_NOTIFICATION_ID_BYTES,
            Self::Data => MAX_NOTIFICATION_DATA_BYTES,
        }
    }

    /// The check a caller holding UTF-16 makes before converting it. Every code unit
    /// becomes at least one UTF-8 byte, so more units than the cap is too large; fewer
    /// proves nothing, and [`Self::validate`] still checks the converted text.
    ///
    /// # Errors
    /// `TooLarge` when `units` is over [`Self::max_bytes`].
    pub const fn check_utf16_units(self, units: usize) -> Result<(), HostApiError> {
        if units > self.max_bytes() {
            return Err(HostApiError::TooLarge);
        }
        Ok(())
    }

    /// Checks converted text against the field's cap and character rule. Lone
    /// surrogates cannot reach a Rust string; the engine refuses them before conversion.
    ///
    /// # Errors
    /// `TooLarge` over [`Self::max_bytes`]; `InvalidArgument` for an empty title or id,
    /// NUL in any field, or another C0 control (U+0001 to U+001F) in a title, subtitle
    /// or id, or in a body other than line feed and tab. DEL and C1 controls pass.
    pub fn validate(self, text: &str) -> Result<(), HostApiError> {
        if text.len() > self.max_bytes() {
            return Err(HostApiError::TooLarge);
        }
        let required = matches!(self, Self::Title | Self::Id);
        let refused = |character: char| match self {
            Self::Title | Self::Subtitle | Self::Id => character < ' ',
            Self::Body => character < ' ' && !matches!(character, '\n' | '\t'),
            Self::Data => character == '\0',
        };
        if (required && text.is_empty()) || text.contains(refused) {
            return Err(HostApiError::InvalidArgument);
        }
        Ok(())
    }
}

/// One notification to post, as the app gave it. `Debug` shows each text's byte length,
/// never its contents.
#[derive(Clone, PartialEq, Eq)]
pub struct NotificationRequest {
    /// The bold first line.
    pub title: String,
    /// The line under the title.
    pub subtitle: Option<String>,
    /// The message text.
    pub body: Option<String>,
    /// The app's id; posting the same id again replaces the earlier notification.
    /// Native makes a unique one when absent.
    pub id: Option<String>,
    /// Text returned with a click on this notification.
    pub data: Option<String>,
    /// Whether the default notification sound plays.
    pub sound: bool,
}

impl NotificationRequest {
    /// Checks every field's cap and character rule before native work.
    ///
    /// # Errors
    /// The first field's error from [`NotificationField::validate`], in the order
    /// title, subtitle, body, id, data.
    pub fn validate(&self) -> Result<(), HostApiError> {
        NotificationField::Title.validate(&self.title)?;
        for (field, text) in [
            (NotificationField::Subtitle, &self.subtitle),
            (NotificationField::Body, &self.body),
            (NotificationField::Id, &self.id),
            (NotificationField::Data, &self.data),
        ] {
            if let Some(text) = text {
                field.validate(text)?;
            }
        }
        Ok(())
    }
}

impl std::fmt::Debug for NotificationRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NotificationRequest")
            .field("title_bytes", &self.title.len())
            .field("subtitle_bytes", &self.subtitle.as_ref().map(String::len))
            .field("body_bytes", &self.body.as_ref().map(String::len))
            .field("id_bytes", &self.id.as_ref().map(String::len))
            .field("data_bytes", &self.data.as_ref().map(String::len))
            .field("sound", &self.sound)
            .finish()
    }
}

/// One notification call from JS. Only a post carries fields, so a field on another op
/// is not representable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationCommand {
    /// See [`NotificationOp::Listen`].
    Listen,
    /// See [`NotificationOp::GetPermission`].
    GetPermission,
    /// See [`NotificationOp::RequestPermission`].
    RequestPermission,
    /// See [`NotificationOp::Post`].
    Post(NotificationRequest),
}

impl NotificationCommand {
    /// The op this command answers.
    #[must_use]
    pub const fn op(&self) -> NotificationOp {
        match self {
            Self::Listen => NotificationOp::Listen,
            Self::GetPermission => NotificationOp::GetPermission,
            Self::RequestPermission => NotificationOp::RequestPermission,
            Self::Post(_) => NotificationOp::Post,
        }
    }

    /// The process-wide bucket this command takes a token from at execution; `None` for
    /// `listen`, which only installs the centre.
    #[must_use]
    pub const fn rate_kind(&self) -> Option<HostApiRateKind> {
        match self {
            Self::Listen => None,
            Self::GetPermission | Self::RequestPermission => {
                Some(HostApiRateKind::NotificationQuery)
            }
            Self::Post(_) => Some(HostApiRateKind::NotificationPost),
        }
    }

    /// Checks a post's fields; the other ops have none.
    ///
    /// # Errors
    /// As [`NotificationRequest::validate`].
    pub fn validate(&self) -> Result<(), HostApiError> {
        match self {
            Self::Post(request) => request.validate(),
            Self::Listen | Self::GetPermission | Self::RequestPermission => Ok(()),
        }
    }
}

/// A successful notification call's value; its shape must match the call's op. `Debug`
/// shows a posted id's byte length, never the id.
#[derive(Clone, PartialEq, Eq)]
pub enum NotificationResult {
    /// `listen` installed the centre, or found it installed.
    Listening,
    /// `get_permission` or `request_permission` read this permission.
    Permission(NotificationPermission),
    /// The system accepted a post under this id: the app's, or the one native made.
    Posted(String),
}

impl NotificationResult {
    /// Checks the value's kind against the call's op, and a posted id's size, before the
    /// reply is stored.
    ///
    /// # Errors
    /// `Kind` when the value does not answer `op`; `TooLarge` for a posted id over
    /// [`MAX_NOTIFICATION_ID_BYTES`].
    pub fn validate(&self, op: NotificationOp) -> Result<(), HostApiReplyError> {
        match (self, op) {
            (Self::Listening, NotificationOp::Listen)
            | (
                Self::Permission(_),
                NotificationOp::GetPermission | NotificationOp::RequestPermission,
            ) => Ok(()),
            (Self::Posted(id), NotificationOp::Post) => {
                if id.len() > MAX_NOTIFICATION_ID_BYTES {
                    return Err(HostApiReplyError::TooLarge);
                }
                Ok(())
            }
            _ => Err(HostApiReplyError::Kind),
        }
    }
}

impl std::fmt::Debug for NotificationResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Listening => formatter.write_str("Listening"),
            Self::Permission(permission) => formatter
                .debug_tuple("Permission")
                .field(permission)
                .finish(),
            Self::Posted(id) => formatter
                .debug_struct("Posted")
                .field("id_bytes", &id.len())
                .finish(),
        }
    }
}

/// A click on one of this app's notifications, bounded before it reaches JS. Built only
/// by [`Self::from_os`], so its id always passes the id rule and its data the data rule.
/// `Debug` shows byte lengths, never the text.
#[derive(Clone, PartialEq, Eq)]
pub struct NotificationResponse {
    id: String,
    data: Option<String>,
}

impl NotificationResponse {
    /// Bounds a click the system delivered. Only another version of this app could have
    /// posted a notification that fails the rules, so the click is dropped (`None`) when
    /// its id fails the id rule, and its data becomes `None` when it fails the data rule.
    #[must_use]
    pub fn from_os(id: String, data: Option<String>) -> Option<Self> {
        NotificationField::Id.validate(&id).ok()?;
        let data = data.filter(|data| NotificationField::Data.validate(data).is_ok());
        Some(Self { id, data })
    }

    /// The clicked notification's id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The data the notification was posted with, if it had any that passes the rule.
    #[must_use]
    pub fn data(&self) -> Option<&str> {
        self.data.as_deref()
    }

    /// The id and data, moved out for the JS lane.
    #[must_use]
    pub fn into_parts(self) -> (String, Option<String>) {
        (self.id, self.data)
    }
}

impl std::fmt::Debug for NotificationResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NotificationResponse")
            .field("id_bytes", &self.id.len())
            .field("data_bytes", &self.data.as_ref().map(String::len))
            .finish()
    }
}

#[cfg(test)]
mod tests;
