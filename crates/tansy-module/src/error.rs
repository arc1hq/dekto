//! The error a module returns from a call.

use std::borrow::Cow;

use thiserror::Error;

use crate::limits::{MAX_ERROR_CODE_BYTES, MAX_ERROR_MESSAGE_BYTES};

/// The code [`ModuleError::new`] uses in place of one that breaks the code rule.
pub const INVALID_ERROR_CODE: &str = "invalid_error_code";

/// A call's failure as the module reports it: a machine-readable code and a message for
/// people.
///
/// The code is always 1 to [`MAX_ERROR_CODE_BYTES`] bytes of lowercase ASCII letters and
/// underscores, and the message at most [`MAX_ERROR_MESSAGE_BYTES`] bytes. Constructing one
/// never panics, whatever the module passes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{code}: {message}")]
pub struct ModuleError {
    code: Cow<'static, str>,
    message: String,
}

impl ModuleError {
    /// An error with `code` and `message`.
    ///
    /// A code that breaks the code rule (empty, over [`MAX_ERROR_CODE_BYTES`] bytes, or with
    /// a character other than `a`–`z` and `_`) is replaced by [`INVALID_ERROR_CODE`], and the
    /// message is kept. This returns an error rather than a `Result` so it fits in
    /// `map_err`, and a module author's typo shows up as that code instead of a panic in
    /// the runner. A message over [`MAX_ERROR_MESSAGE_BYTES`] is cut at the last character
    /// boundary at or below it.
    #[must_use]
    pub fn new(code: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        let code = code.into();
        let code = if is_valid_code(&code) {
            code
        } else {
            Cow::Borrowed(INVALID_ERROR_CODE)
        };
        Self {
            code,
            message: cut(message.into()),
        }
    }

    /// An `invalid_argument` error: the arguments do not fit what the function takes.
    #[must_use]
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new("invalid_argument", message)
    }

    /// An `unknown_function` error, for a function name the module does not handle.
    #[must_use]
    pub fn unknown_function() -> Self {
        Self::new(
            "unknown_function",
            "the module has no function by this name",
        )
    }

    /// The code: 1 to [`MAX_ERROR_CODE_BYTES`] bytes of `a`–`z` and `_`.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The message, at most [`MAX_ERROR_MESSAGE_BYTES`] bytes.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

fn is_valid_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= MAX_ERROR_CODE_BYTES
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

fn cut(mut message: String) -> String {
    if message.len() > MAX_ERROR_MESSAGE_BYTES {
        let end = message.floor_char_boundary(MAX_ERROR_MESSAGE_BYTES);
        message.truncate(end);
        message.shrink_to_fit();
    }
    message
}
