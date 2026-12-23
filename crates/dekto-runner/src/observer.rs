//! What a process's app sessions report, and the observer that prints it as text.
use crate::{RefreshEnd, RefreshNumber};
use dekto_core::ApplyError;
use dekto_gpui::RunError;
use dekto_js::{ConsoleLevel, StopReason};
use std::num::NonZeroU64;

/// A session's number, chosen by whoever asked for the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionNumber(NonZeroU64);

impl SessionNumber {
    /// The number of the one session a process that loads nothing else runs.
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    /// A session numbered `number`.
    #[must_use]
    pub const fn new(number: NonZeroU64) -> Self {
        Self(number)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

/// Receives what a process and its app sessions report.
///
/// It is called on the main thread, on JS threads and, for how a refresh ended, on the
/// threads that ask for refreshes and loads. Every call must return promptly and wait for
/// none of them: starting another session waits for a call in progress on the
/// thread of the session it replaces. A session's reports are complete before the
/// [`Report::Started`] of the session that replaces it, except for
/// [`Report::JoinFailed`].
pub trait Observer: Send + Sync {
    /// One report, in the order its thread made it.
    fn observe(&self, observation: Observation);
}

/// One report to an [`Observer`].
#[derive(Debug)]
pub enum Observation {
    /// The window exists and serves loads; no session has started in it.
    Window,
    /// Something one session did.
    Session {
        /// The session.
        session: SessionNumber,
        /// What it did.
        report: Report,
    },
    /// A requested session was not started; the running one goes on untouched.
    Refused {
        /// The session that was requested.
        session: SessionNumber,
        /// Why.
        error: RunError,
    },
    /// How a refresh that was asked for ended: reported once for each, unless the process
    /// exits first. A refresh that was refused or superseded can be reported after another
    /// session has started; the other ends come before that.
    Refresh {
        /// The session the refresh was for.
        session: SessionNumber,
        /// The refresh.
        number: RefreshNumber,
        /// How it ended.
        end: RefreshEnd,
    },
    /// The process's own run failed, or the last session's window ended with an error.
    Failed(RunError),
    /// What launching with update settings did or found; never under `--dev`.
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    Update(crate::Update),
}

/// What one session did.
#[derive(Debug)]
pub enum Report {
    /// The session it replaces has stopped, and its JS thread was started.
    Started,
    /// The script and its microtasks completed.
    Loaded,
    /// Its first batch was applied. Reported once.
    Applied,
    /// A console call.
    Console {
        /// The method.
        level: ConsoleLevel,
        /// The inspected arguments.
        text: String,
    },
    /// An uncaught exception, which fails the session (it keeps its last frame), or an
    /// unhandled rejection, which does not: that session goes on.
    Exception {
        /// The name of a thrown `Error`.
        name: Option<String>,
        /// The exception's message, or the inspected thrown value.
        message: String,
        /// The engine's stack; empty when it has none.
        stack: String,
        /// Whether a rejected promise carried it.
        rejection: bool,
    },
    /// The session stopped: it is failed and keeps its last frame. The first report says
    /// why; after [`Stop::Rejected`] a [`Stop::Ended`] may follow from its JS thread.
    Stopped(Stop),
    /// Something a developer may want to know that did not fail the session.
    Warning(String),
    /// The JS thread was not seen to end. Reported at quit, or after the session was
    /// replaced.
    JoinFailed(JoinError),
}

/// Why a session stopped; its `Display` is the detail to show.
#[derive(Debug, thiserror::Error)]
pub enum Stop {
    /// Its JS thread could not be started.
    #[error(transparent)]
    NotStarted(dekto_js::Error),
    /// The renderer rejected one of its batches.
    #[error(transparent)]
    Rejected(ApplyError),
    /// Its JS thread ended by itself.
    #[error("{}", stop_reason(.reason, *.development))]
    Ended {
        /// The engine's reason; never [`StopReason::Shutdown`].
        reason: StopReason,
        /// Whether the session ran with the development heap.
        development: bool,
    },
}

/// Why a session's JS thread was not seen to end.
#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    /// The thread failed.
    #[error(transparent)]
    Thread(dekto_js::Error),
    /// No helper thread could be started to wait for it; it ends by itself.
    #[error("could not start a thread to wait for JS: {0}")]
    Helper(std::io::Error),
}

pub(crate) fn stop_reason(reason: &StopReason, development: bool) -> &'static str {
    match reason {
        StopReason::Shutdown => "shutdown",
        StopReason::Decode { .. } => "invalid batch",
        StopReason::Version { .. } => "protocol version mismatch",
        StopReason::Apply => "batch rejected",
        StopReason::Engine { .. } => "engine failure",
        StopReason::OutOfMemory { .. } if !development => {
            "JS heap exhausted (out of memory); for development bundles, retry with --development (256 MiB heap)"
        }
        StopReason::OutOfMemory { .. } => "JS heap exhausted (out of memory)",
    }
}

pub(crate) fn console_level(level: ConsoleLevel) -> &'static str {
    match level {
        ConsoleLevel::Log => "log",
        ConsoleLevel::Info => "info",
        ConsoleLevel::Warn => "warn",
        ConsoleLevel::Error => "error",
        ConsoleLevel::Debug => "debug",
    }
}

/// Prints one running session's reports as text for a person, without its number.
pub struct Terminal;

impl Observer for Terminal {
    fn observe(&self, observation: Observation) {
        match Line::of(&observation) {
            Some(Line::Output(text)) => println!("{text}"),
            Some(Line::Error(text)) => eprintln!("{text}"),
            None => {}
        }
    }
}

/// One line of terminal text and the stream it goes to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// Standard output.
    Output(String),
    /// Standard error.
    Error(String),
}

impl Line {
    /// The line for `observation`; `None` for what only a load's requester asks about.
    pub(crate) fn of(observation: &Observation) -> Option<Self> {
        let report = match observation {
            // Only `--dev` takes refreshes, and it reports lines instead.
            Observation::Window | Observation::Refresh { .. } => return None,
            Observation::Session { report, .. } => report,
            Observation::Refused { error, .. } | Observation::Failed(error) => {
                return Some(Self::Error(format!("[fatal] {error}")));
            }
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            Observation::Update(update) => return Some(Self::Error(format!("[update] {update}"))),
        };
        Some(match report {
            Report::Started | Report::Loaded | Report::Applied => return None,
            Report::Console { level, text } => {
                let line = format!("[{}] {text}", console_level(*level));
                match level {
                    ConsoleLevel::Warn | ConsoleLevel::Error => Self::Error(line),
                    ConsoleLevel::Log | ConsoleLevel::Info | ConsoleLevel::Debug => {
                        Self::Output(line)
                    }
                }
            }
            Report::Exception { message, stack, .. } => {
                Self::Error(format!("[exception] {message}\n{stack}"))
            }
            // `@dekto/core` prints no line of its own for a batch over the operation limit,
            // so the stop says what was wrong with the batch.
            Report::Stopped(
                stop @ Stop::Ended {
                    reason: StopReason::Decode { message },
                    ..
                },
            ) => Self::Error(format!("[fatal] JS stopped: {stop}: {message}")),
            Report::Stopped(stop @ Stop::Ended { .. }) => {
                Self::Error(format!("[fatal] JS stopped: {stop}"))
            }
            Report::Stopped(stop @ (Stop::NotStarted(_) | Stop::Rejected(_))) => {
                Self::Error(format!("[fatal] {stop}"))
            }
            Report::Warning(text) => Self::Error(format!("[warn] {text}")),
            Report::JoinFailed(error) => Self::Error(format!("[fatal] shutdown: {error}")),
        })
    }
}
