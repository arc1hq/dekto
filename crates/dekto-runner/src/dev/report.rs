//! What sessions report, as lines for the CLI.
use super::{
    message::{Message, Reason, RefreshFailure},
    output::Lines,
};
use crate::{
    Observation, Observer, RefreshEnd, RefreshRefusal, Report, SessionNumber, Stop,
    observer::{console_level, stop_reason},
};
use dekto_js::StopReason;
use std::{
    io::Write,
    sync::{Mutex, PoisonError},
};

/// Exceptions of one session that are never dropped. Its engine goes on after the first,
/// so a timer can report one for ever; the later ones are dropped as console lines are.
pub(crate) const KEPT_EXCEPTIONS: u32 = 16;

/// Sends every report to the CLI. A session keeps at most [`KEPT_EXCEPTIONS`] lines and
/// one of each other kind that is kept.
pub(crate) struct Reports {
    lines: Lines,
    /// Held while a session's line is queued, so that what it decides and the order of
    /// the lines agree.
    newest: Mutex<Option<Told>>,
}

/// What the CLI was told of the newest session that reported.
struct Told {
    session: SessionNumber,
    exceptions: u32,
    stopped: bool,
}

impl Reports {
    pub(crate) fn new(lines: Lines) -> Self {
        Self {
            lines,
            newest: Mutex::new(None),
        }
    }

    fn session(&self, number: SessionNumber, report: Report) {
        let mut newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner);
        let told = match newest.as_mut() {
            Some(told) if told.session >= number => told,
            _ => newest.insert(Told {
                session: number,
                exceptions: 0,
                stopped: false,
            }),
        };
        let session = number.get();
        match report {
            Report::Started => self.lines.keep(Message::Started { session }),
            Report::Loaded => self.lines.keep(Message::Loaded { session }),
            Report::Applied => self.lines.keep(Message::Applied { session }),
            Report::Console { level, text } => {
                self.lines
                    .offer(Message::console(session, console_level(level), text));
            }
            Report::Exception {
                name,
                message,
                stack,
                rejection,
            } => {
                let exception = Message::exception(session, name, message, stack, rejection);
                if told.exceptions < KEPT_EXCEPTIONS {
                    told.exceptions += 1;
                    self.lines.keep(exception);
                } else {
                    self.lines.offer(exception);
                }
            }
            Report::Stopped(stop) => {
                // A second one is the engine's end after the rejection that caused it.
                if !std::mem::replace(&mut told.stopped, true) {
                    let (reason, detail) = stopped(stop);
                    self.lines.keep(Message::stopped(session, reason, detail));
                }
            }
            Report::Warning(text) => self.lines.offer(Message::diagnostic(text)),
            // Also of an older session: only these are reported after a newer one started.
            Report::JoinFailed(error) => self
                .lines
                .offer(Message::diagnostic(format!("session {session}: {error}"))),
        }
    }
}

impl Observer for Reports {
    fn observe(&self, observation: Observation) {
        match observation {
            Observation::Window => self.lines.keep(Message::Window),
            // `--dev` takes no update settings, so nothing reports one.
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            Observation::Update(_) => {}
            Observation::Session { session, report } => self.session(session, report),
            // Kept, so that every refresh has its answer however slowly the CLI reads.
            Observation::Refresh {
                session,
                number,
                end,
            } => self.lines.keep(answer(session.get(), number.get(), end)),
            Observation::Refused { session, error } => self
                .lines
                .keep(Message::load_failed(session.get(), error.to_string())),
            // Not a line: the process ends with an error status. Nobody may be listening.
            Observation::Failed(error) => {
                let _ = writeln!(std::io::stderr(), "[fatal] {error}");
            }
        }
    }
}

/// The answer to refresh `refresh` of `session`.
fn answer(session: u64, refresh: u64, end: RefreshEnd) -> Message {
    let (reason, message) = match end {
        RefreshEnd::Done { result } => {
            return Message::Refreshed {
                session,
                refresh,
                result,
            };
        }
        RefreshEnd::Superseded => (
            RefreshFailure::Superseded,
            "a newer refresh or a load took its place".to_owned(),
        ),
        RefreshEnd::Failed => (
            RefreshFailure::Failed,
            "an exception failed the session first".to_owned(),
        ),
        RefreshEnd::Replaced => (
            RefreshFailure::Replaced,
            "another session took the window first".to_owned(),
        ),
        RefreshEnd::Stopped => (
            RefreshFailure::Stopped,
            "the session stopped or the app ended first".to_owned(),
        ),
        RefreshEnd::Refused(refusal) => (refused(&refusal), refusal.to_string()),
    };
    Message::refresh_failed(session, refresh, reason, message)
}

/// The code of a refusal. One that leaves the CLI in the same place as another end has that
/// end's code: a load is on its way, the session has failed, or its JS is gone.
fn refused(refusal: &RefreshRefusal) -> RefreshFailure {
    match refusal {
        RefreshRefusal::LoadWaiting => RefreshFailure::Superseded,
        RefreshRefusal::Failed => RefreshFailure::Failed,
        RefreshRefusal::Stopped => RefreshFailure::Stopped,
        RefreshRefusal::NotRunning => RefreshFailure::NotRunning,
        RefreshRefusal::Unreadable(_) => RefreshFailure::Unreadable,
        RefreshRefusal::Disabled => {
            unreachable!("`--dev`, whose lines these are, turns refresh scripts on")
        }
    }
}

/// Why a session stopped. The CLI shows the detail after a title that names the reason.
fn stopped(stop: Stop) -> (Reason, String) {
    match stop {
        Stop::NotStarted(error) => (Reason::Engine, error.to_string()),
        Stop::Rejected(error) => (Reason::Apply, error.to_string()),
        Stop::Ended {
            reason,
            development,
        } => match reason {
            StopReason::Decode { message } => (Reason::Decode, message),
            StopReason::Version { expected, actual } => (
                Reason::Version,
                format!("the bundle speaks protocol {actual}, the runner protocol {expected}"),
            ),
            StopReason::Engine { message } => (Reason::Engine, message),
            StopReason::OutOfMemory { limit_bytes } => (
                Reason::OutOfMemory,
                format!("the limit is {}", bytes(limit_bytes)),
            ),
            // The rejection was reported first, with its cause.
            reason @ StopReason::Apply => {
                (Reason::Apply, stop_reason(&reason, development).to_owned())
            }
            StopReason::Shutdown => unreachable!("a shutdown is not reported"),
        },
    }
}

fn bytes(count: usize) -> String {
    const MEBIBYTE: usize = 1024 * 1024;
    if count.is_multiple_of(MEBIBYTE) {
        format!("{} MiB", count / MEBIBYTE)
    } else {
        format!("{count} bytes")
    }
}

#[cfg(test)]
mod tests;
