//! The lines the runner writes to the CLI, as data.
use crate::modules::ModuleVersions;
use serde::Serialize;

/// Bytes a text may have; a longer one is cut.
pub(crate) const MAX_TEXT_BYTES: usize = 65_536;

/// What `hello` says as `refresh`: the runner takes `refresh` lines.
pub(crate) const REFRESH_LINES: u32 = 1;

/// What `hello` says as `notice`: the runner takes `notice` lines.
pub(crate) const NOTICE_LINES: u32 = 1;

// `refreshed` has no `truncated`, so its result must not need a cut here.
const _: () = assert!(dekto_js::MAX_REFRESH_RESULT_BYTES <= MAX_TEXT_BYTES);

/// Charged to a message for everything but its texts.
const OVERHEAD_BYTES: usize = 128;

/// One line. A message with `truncated` had a text cut.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Message {
    Hello {
        line_protocol: u32,
        #[serde(flatten)]
        versions: Versions,
        refresh: u32,
        notice: u32,
    },
    Window,
    Started {
        session: u64,
    },
    Loaded {
        session: u64,
    },
    Applied {
        session: u64,
    },
    LoadFailed {
        session: u64,
        message: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    Console {
        session: u64,
        level: &'static str,
        text: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    Exception {
        session: u64,
        message: String,
        stack: String,
        rejection: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    Stopped {
        session: u64,
        reason: Reason,
        detail: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    /// A refresh script ran to its end.
    Refreshed {
        session: u64,
        refresh: u64,
        /// Its value if that is a text, as the engine gives it: at most
        /// [`dekto_js::MAX_REFRESH_RESULT_BYTES`].
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<String>,
    },
    /// A refresh ended in any other way.
    RefreshFailed {
        session: u64,
        refresh: u64,
        reason: RefreshFailure,
        message: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    /// The person chose `Reload` in the `Develop` menu.
    Reload,
    Diagnostic {
        text: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    Bye {
        code: i32,
    },
}

/// What a runner is, as `hello` and `--version --json` say it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Versions {
    runner: &'static str,
    protocol: u32,
    host_interface: u32,
    /// The native modules it registers, an empty object for the stock runner.
    modules: ModuleVersions,
}

impl Versions {
    /// This runner's versions, with the native modules it registers.
    pub(crate) fn of(modules: ModuleVersions) -> Self {
        Self {
            runner: env!("CARGO_PKG_VERSION"),
            protocol: dekto_core::PROTOCOL_VERSION,
            host_interface: dekto_js::HOST_INTERFACE_VERSION,
            modules,
        }
    }
}

impl std::fmt::Display for Versions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            runner,
            protocol,
            host_interface,
            ..
        } = self;
        write!(
            formatter,
            "dekto-runner {runner} (protocol {protocol}, host interface {host_interface})"
        )
    }
}

/// Why JS stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    Decode,
    Version,
    Apply,
    Engine,
    OutOfMemory,
}

/// Why a refresh script did not run to its end, as far as the CLI's next step depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RefreshFailure {
    /// The session has failed.
    Failed,
    /// A newer refresh or a load goes instead of it.
    Superseded,
    /// A load took the window from its session while it was unanswered.
    Replaced,
    /// The session's JS has stopped, or the app ends.
    Stopped,
    /// Its session does not have the window.
    NotRunning,
    /// Its script could not be read; the session goes on as it was.
    Unreadable,
}

impl Message {
    pub(crate) fn load_failed(session: u64, message: String) -> Self {
        let mut truncated = false;
        Self::LoadFailed {
            session,
            message: cut(message, &mut truncated),
            truncated,
        }
    }

    pub(crate) fn console(session: u64, level: &'static str, text: String) -> Self {
        let mut truncated = false;
        Self::Console {
            session,
            level,
            text: cut(text, &mut truncated),
            truncated,
        }
    }

    /// An exception whose message starts with the error's name, as `String(error)` does.
    pub(crate) fn exception(
        session: u64,
        name: Option<String>,
        message: String,
        stack: String,
        rejection: bool,
    ) -> Self {
        let mut truncated = false;
        let message = cut(message, &mut truncated);
        let name = cut(name.unwrap_or_default(), &mut truncated);
        let message = match (name.is_empty(), message.is_empty()) {
            (true, _) => message,
            (false, true) => name,
            (false, false) => cut(format!("{name}: {message}"), &mut truncated),
        };
        Self::Exception {
            session,
            message,
            stack: cut(stack, &mut truncated),
            rejection,
            truncated,
        }
    }

    pub(crate) fn stopped(session: u64, reason: Reason, detail: String) -> Self {
        let mut truncated = false;
        Self::Stopped {
            session,
            reason,
            detail: cut(detail, &mut truncated),
            truncated,
        }
    }

    pub(crate) fn refresh_failed(
        session: u64,
        refresh: u64,
        reason: RefreshFailure,
        message: String,
    ) -> Self {
        let mut truncated = false;
        Self::RefreshFailed {
            session,
            refresh,
            reason,
            message: cut(message, &mut truncated),
            truncated,
        }
    }

    pub(crate) fn diagnostic(text: String) -> Self {
        let mut truncated = false;
        Self::Diagnostic {
            text: cut(text, &mut truncated),
            truncated,
        }
    }

    /// The bytes this message is charged while it waits to be written.
    pub(crate) fn weight(&self) -> usize {
        let texts = match self {
            Self::Hello { .. }
            | Self::Window
            | Self::Started { .. }
            | Self::Loaded { .. }
            | Self::Applied { .. }
            | Self::Reload
            | Self::Bye { .. } => 0,
            Self::Refreshed { result, .. } => result.as_ref().map_or(0, String::len),
            Self::LoadFailed { message: text, .. }
            | Self::RefreshFailed { message: text, .. }
            | Self::Console { text, .. }
            | Self::Stopped { detail: text, .. }
            | Self::Diagnostic { text, .. } => text.len(),
            Self::Exception { message, stack, .. } => message.len() + stack.len(),
        };
        OVERHEAD_BYTES + texts
    }
}

/// `text`, at most [`MAX_TEXT_BYTES`] of it up to a code point's boundary, with the rest
/// of its memory given back. Sets `truncated` if it was longer.
fn cut(mut text: String, truncated: &mut bool) -> String {
    if text.len() > MAX_TEXT_BYTES {
        *truncated = true;
        text.truncate(text.floor_char_boundary(MAX_TEXT_BYTES));
        text.shrink_to_fit();
    }
    text
}

#[cfg(test)]
mod tests;
