//! The app id an update is bound to: a reverse-DNS name, the rule `dekto build` applies.

use thiserror::Error;

/// Longest app id, in bytes: a DNS name's limit (RFC 1035). Equals `dekto build`'s
/// `MAX_APP_ID_LENGTH` (`packages/dekto-cli/src/app-id.ts`).
pub const MAX_APP_ID_LENGTH: usize = 253;

/// Longest label of an app id, in bytes: a DNS label's limit. Equals the label rule of
/// `packages/dekto-cli/src/app-id.ts`.
pub const MAX_APP_LABEL_LENGTH: usize = 63;

/// Why text is not an app id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AppIdError {
    /// Longer than [`MAX_APP_ID_LENGTH`] bytes.
    #[error("the app id is longer than {MAX_APP_ID_LENGTH} bytes")]
    Length,
    /// Fewer than two `.`-separated labels.
    #[error("the app id needs two or more dot-separated labels, such as com.example.notes")]
    Labels,
    /// A label is empty, longer than [`MAX_APP_LABEL_LENGTH`], or not lowercase ASCII
    /// letters, digits and inner hyphens.
    #[error(
        "each label of the app id is 1 to {MAX_APP_LABEL_LENGTH} lowercase ASCII letters, digits and inner hyphens"
    )]
    Label,
}

/// A reverse-DNS app id such as `com.example.notes`: two or more `.`-separated labels of
/// lowercase ASCII letters, digits and inner hyphens, each at most
/// [`MAX_APP_LABEL_LENGTH`] bytes and [`MAX_APP_ID_LENGTH`] in all. Lowercase keeps one
/// spelling per app, since a manifest's `app` is compared byte for byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppId(String);

impl AppId {
    /// Accepts `text` when it obeys the rule above.
    ///
    /// # Errors
    /// Returns the first rule `text` breaks: its length, its label count, then a label.
    pub fn new(text: &str) -> Result<Self, AppIdError> {
        if text.len() > MAX_APP_ID_LENGTH {
            return Err(AppIdError::Length);
        }
        if text.split('.').count() < 2 {
            return Err(AppIdError::Labels);
        }
        if !text.split('.').all(is_label) {
            return Err(AppIdError::Label);
        }
        Ok(Self(text.to_owned()))
    }

    /// The id's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for AppId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// One DNS label: 1 to 63 of `[a-z0-9-]`, neither first nor last a hyphen.
fn is_label(label: &str) -> bool {
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let bytes = label.as_bytes();
    match (bytes.first(), bytes.last()) {
        (Some(&first), Some(&last)) => {
            bytes.len() <= MAX_APP_LABEL_LENGTH
                && alphanumeric(first)
                && alphanumeric(last)
                && bytes.iter().all(|&byte| alphanumeric(byte) || byte == b'-')
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
