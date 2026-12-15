//! Owned alert service messages, independent of the retained tree and UI engine.

use crate::NodeId;

/// Maximum UTF-8 title bytes.
pub const MAX_ALERT_TITLE_BYTES: usize = 4096;

/// Maximum UTF-8 detail bytes.
pub const MAX_ALERT_MESSAGE_BYTES: usize = 16384;

/// Maximum UTF-8 bytes per button label.
pub const MAX_ALERT_LABEL_BYTES: usize = 256;

/// Maximum combined title, detail and label bytes, checked before copying.
pub const MAX_ALERT_PAYLOAD_BYTES: usize = 21248;

/// Maximum buttons in one request.
pub const MAX_ALERT_BUTTONS: usize = 3;

/// Session-scoped token; distinct from tree identities and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertRequestId(u64);

impl AlertRequestId {
    /// First token in a fresh runtime.
    pub const FIRST: Self = Self(1);

    /// Returns the next token, or none on exhaustion; never wraps.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

wire_enum! {
    /// Native presentation severity; critical does not imply destructive buttons.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AlertLevel {
        /// Informational sheet.
        Info = "info",
        /// Warning sheet.
        Warning = "warning",
        /// Critical sheet.
        Critical = "critical",
    }
}

/// What a button is for, and so which key answers it (HUE-1). A preferred button is a
/// style of its own here, though the wire gives its index beside the buttons: a cancel or
/// destructive button that is also preferred then cannot be written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertButtonStyle {
    /// Ordinary button. Return answers it when it comes first and none is preferred.
    Default,
    /// Ordinary button that Return answers, wherever it stands.
    Preferred,
    /// Escape action.
    Cancel,
    /// An action that cannot be undone. Return never answers it, and the keyboard focus
    /// starts elsewhere when there is another button.
    Destructive,
}

/// One validated button, in supplied order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertButton {
    /// Nonempty single-line label, at most 256 UTF-8 bytes.
    pub text: String,
    /// Native mapping; at most one cancel and one preferred button per request.
    pub style: AlertButtonStyle,
}

/// Fully owned service request; does not change the tree or its revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRequest {
    /// Native-generated session token.
    pub id: AlertRequestId,
    /// Sole registered native startup root.
    pub root: NodeId,
    /// Title, at most 4096 UTF-8 bytes.
    pub title: String,
    /// Optional detail, at most 16384 UTF-8 bytes; empty is absent.
    pub message: Option<String>,
    /// One to three buttons, in supplied order.
    pub buttons: Vec<AlertButton>,
    /// Native severity.
    pub level: AlertLevel,
}

/// Ordinary non-button completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertDismissReason {
    /// Owner closed before or during presentation.
    WindowClosed,
    /// Native receiver canceled while owner remained live.
    NativeCancelled,
}

/// Owned successful service completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertResult {
    /// Zero-based supplied button index.
    Button {
        /// Must be smaller than the request's button count.
        index: usize,
    },
    /// No button selected.
    Dismissed {
        /// Logical dismissal cause.
        reason: AlertDismissReason,
    },
}

/// Synchronous admission failures, before submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AlertAdmissionError {
    /// Runtime must acknowledge and cannot reenter a decoder.
    #[error("alert requires a running session and cannot re-enter decode")]
    NotRunning,
    /// Slot includes completed but not yet consumed requests.
    #[error("alert is Busy until JS consumes its completion")]
    Busy,
    /// V1 never guesses a window.
    #[error("alert requires exactly one native startup root")]
    RootCount,
    /// Explicit owner must be that native root.
    #[error("alert root must be the sole native startup root")]
    Root,
    /// Session identities cannot wrap.
    #[error("alert request identity space exhausted")]
    Exhausted,
}

/// Asynchronous presentation/submission failures with stable JS codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AlertServiceError {
    /// Native returned an invalid button index.
    #[error("native alert returned an out-of-range button index")]
    InvalidButton,
    /// Command submission failed.
    #[error("alert command submission failed")]
    Submission,
}

impl AlertServiceError {
    /// Stable code installed on the rejected JS Error.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidButton => "invalid_button",
            Self::Submission => "submission",
        }
    }
}

/// Rejected duplicate or stale native completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("alert completion token is stale or already completed")]
pub struct AlertReplyError;

/// Invalid alert data, rejected synchronously before submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AlertValidationError {
    /// Native display strings cannot embed NUL.
    #[error("embedded NUL is not supported")]
    Nul,
    /// Buttons need visible single-line labels.
    #[error("button label must be nonempty without CR/LF")]
    Label,
    /// Blank sheets provide no useful content.
    #[error("title or message must be nonempty")]
    EmptyContent,
    /// V1 supports exactly one to three explicit buttons.
    #[error("expected one to three buttons")]
    ButtonCount,
    /// Escape has a single native target.
    #[error("at most one cancel button")]
    CancelCount,
    /// The preferred index is past the last button.
    #[error("the preferred button does not exist")]
    PreferredIndex,
    /// A button has one key, so a cancel button would lose Escape, and macOS takes Return
    /// from a destructive one.
    #[error("a cancel or destructive button cannot be the preferred one")]
    PreferredStyle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_advance_without_wrapping() {
        assert_ne!(AlertRequestId::FIRST.next(), Some(AlertRequestId::FIRST));
        assert_eq!(AlertRequestId(u64::MAX).next(), None);
    }
}
