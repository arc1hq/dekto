//! Refresh scripts in the runner (HOT-1): `dekto dev` asks for changed code to be evaluated
//! in the session that has the window, which keeps its state, and hears once how each
//! request ended.
//!
//! Each request is an [`Asked`], whose end is its one observation. The runner gives the
//! engine one script at a time and keeps the newest of the others itself: the engine's own
//! slot replaces a script that waits without saying so, and nobody could then tell a
//! replaced script from one that is still running.
use crate::{Error, Observation, Observer, SessionNumber, session::Script};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// A refresh's number, chosen by whoever asked for it. The runner reads no order from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RefreshNumber(u64);

impl RefreshNumber {
    /// A refresh numbered `number`.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A request to evaluate a script in the running session, whose state it keeps.
#[derive(Clone, Debug)]
pub struct Refresh {
    /// The session the script was made for. Another one that has the window refuses it.
    pub session: SessionNumber,
    /// The request's number, which its [`Observation::Refresh`] carries.
    pub number: RefreshNumber,
    /// The classic script, whose path as given is its name in stacks.
    pub script: PathBuf,
}

/// How a refresh ended. Each one asked for ends once.
#[derive(Debug)]
pub enum RefreshEnd {
    /// The script and its microtasks completed. Batches it committed may not be applied
    /// yet.
    Done {
        /// The script's value when it is a text, at most
        /// [`dekto_js::MAX_REFRESH_RESULT_BYTES`] of it.
        result: Option<String>,
    },
    /// A newer refresh or a load took its place before it was evaluated.
    Superseded,
    /// It was not evaluated.
    Refused(RefreshRefusal),
    /// An uncaught exception, reported before this, failed the session before the script
    /// was answered: the script's own, or one of another task while the script waited.
    Failed,
    /// Another session took the window before the script was answered.
    Replaced,
    /// The session stopped, or the app ended, before the script was answered.
    Stopped,
}

/// Why a refresh was not evaluated; the running session goes on as it was.
#[derive(Debug, thiserror::Error)]
pub enum RefreshRefusal {
    /// This run takes no refresh scripts: only `--dev` does.
    #[error("this run takes no refresh scripts")]
    Disabled,
    /// No session has the window, or another one has it.
    #[error("the session does not have the window")]
    NotRunning,
    /// An exception or a stop failed the session, which shows its last frame only.
    #[error("the session has failed")]
    Failed,
    /// The session's JS has stopped, which is not reported yet.
    #[error("the session's JS has stopped")]
    Stopped,
    /// A load that will replace the session waits to be read.
    #[error("a load waits that will replace the session")]
    LoadWaiting,
    /// The script could not be read, by the rules of [`crate::read_bundle`].
    #[error(transparent)]
    Unreadable(Error),
}

impl From<dekto_js::RefreshError> for RefreshRefusal {
    fn from(error: dekto_js::RefreshError) -> Self {
        match error {
            dekto_js::RefreshError::Disabled => Self::Disabled,
            dekto_js::RefreshError::Stopped => Self::Stopped,
        }
    }
}

/// A refresh that was asked for and has not ended. [`Asked::end`] takes it, so it cannot
/// end twice, and one that is dropped ends as [`RefreshEnd::Stopped`], so it cannot be lost.
/// Either calls the observer, so neither may happen under a lock of the runner.
pub(crate) struct Asked {
    refresh: Refresh,
    /// `None` once it has ended.
    observer: Option<Arc<dyn Observer>>,
}

impl Asked {
    pub(crate) fn end(mut self, end: RefreshEnd) {
        self.observe(end);
    }

    fn observe(&mut self, end: RefreshEnd) {
        if let Some(observer) = self.observer.take() {
            observer.observe(Observation::Refresh {
                session: self.refresh.session,
                number: self.refresh.number,
                end,
            });
        }
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.observe(RefreshEnd::Stopped);
    }
}

/// Where a process's refreshes and the notices over its app go: the session that has the
/// window. Clones share it.
#[derive(Clone)]
pub(crate) struct RefreshTarget {
    observer: Arc<dyn Observer>,
    /// `None` in a run that takes no refresh scripts.
    current: Option<Arc<Mutex<Option<SessionRefreshes>>>>,
}

impl RefreshTarget {
    /// Refuses every refresh without reading its script: what every run but `--dev` has.
    pub(crate) fn off(observer: Arc<dyn Observer>) -> Self {
        Self {
            observer,
            current: None,
        }
    }

    /// Takes refreshes for the session [`RefreshTarget::route`] names; for `--dev` only.
    pub(crate) fn on(observer: Arc<dyn Observer>) -> Self {
        Self {
            observer,
            current: Some(Arc::default()),
        }
    }

    /// Whether the process's engines take refresh scripts: [`dekto_js::Options::refresh`].
    pub(crate) fn is_on(&self) -> bool {
        self.current.is_some()
    }

    /// Sends later refreshes to `session`'s, or refuses them as no session with `None`.
    pub(crate) fn route(&self, session: Option<SessionRefreshes>) {
        if let Some(current) = &self.current {
            let replaced = std::mem::replace(&mut *lock(current), session);
            drop(replaced);
        }
    }

    /// `refresh`, from here on owed its one observation.
    pub(crate) fn ask(&self, refresh: Refresh) -> Asked {
        Asked {
            refresh,
            observer: Some(self.observer.clone()),
        }
    }

    /// Reads the script on this thread and gives it to its session without waiting for JS.
    /// A refresh the session would refuse is refused before its script is read.
    pub(crate) fn serve(&self, asked: Asked) {
        let readable = self
            .session(asked.refresh.session)
            .and_then(|session| session.accepts().map(|()| session))
            .and_then(
                |session| match crate::session::Script::read(&asked.refresh.script) {
                    Ok(script) => Ok((session, script)),
                    Err(error) => Err(RefreshRefusal::Unreadable(error)),
                },
            );
        match readable {
            // The session may have ended during the read; its latches say so.
            Ok((session, script)) => session.post(asked, script),
            Err(refusal) => asked.end(RefreshEnd::Refused(refusal)),
        }
    }

    /// Shows `notice` over session `number`'s app, or nothing any more, if it has the
    /// window; a notice for another one came too late to matter.
    pub(crate) fn show_notice(&self, number: SessionNumber, notice: Option<dekto_gpui::DevNotice>) {
        if let Ok(session) = self.session(number) {
            session.window.show_dev_notice(notice);
        }
    }

    fn session(&self, number: SessionNumber) -> Result<SessionRefreshes, RefreshRefusal> {
        let current = self.current.as_ref().ok_or(RefreshRefusal::Disabled)?;
        lock(current)
            .as_ref()
            .filter(|session| session.number == number)
            .cloned()
            .ok_or(RefreshRefusal::NotRunning)
    }
}

/// One session as any thread reaches it with a refresh.
#[derive(Clone)]
pub(crate) struct SessionRefreshes {
    pub(crate) number: SessionNumber,
    pub(crate) engine: dekto_js::Refreshes,
    pub(crate) unanswered: Arc<Unanswered>,
    /// The session's failure latch. An engine goes on after an exception that escaped a
    /// task and would still take scripts; what they commit is dropped.
    pub(crate) failed: Arc<AtomicBool>,
    /// Set once the session is replaced or the app ends.
    pub(crate) stopping: Arc<AtomicBool>,
    /// Its window, for what `dekto dev` shows over the app.
    pub(crate) window: dekto_gpui::Handle,
}

impl SessionRefreshes {
    fn accepts(&self) -> Result<(), RefreshRefusal> {
        if self.stopping.load(Ordering::Acquire) {
            Err(RefreshRefusal::NotRunning)
        } else if self.failed.load(Ordering::Acquire) {
            Err(RefreshRefusal::Failed)
        } else {
            Ok(())
        }
    }

    /// Gives `script` to the engine, or keeps it as the next one while another is
    /// unanswered, in place of one that waits already.
    fn post(&self, asked: Asked, script: Script) {
        let (ended, end) = {
            let mut taken = self.unanswered.taken();
            // Under the lock: whoever sets a latch ends what is unanswered only afterwards,
            // so a refresh kept here is seen then.
            match self.accepts() {
                Err(refusal) => (asked, RefreshEnd::Refused(refusal)),
                Ok(()) if taken.running.is_some() => {
                    let newest = Waiting {
                        asked,
                        script,
                        engine: self.engine.clone(),
                    };
                    let Some(older) = taken.waiting.replace(newest) else {
                        return;
                    };
                    (older.asked, RefreshEnd::Superseded)
                }
                Ok(()) => match taken.run(&self.engine, asked, script) {
                    Ok(()) => return,
                    Err((asked, refusal)) => (asked, RefreshEnd::Refused(refusal)),
                },
            }
        };
        ended.end(end);
    }
}

/// The refreshes a session has taken and not answered, shared with its JS thread.
#[derive(Default)]
pub(crate) struct Unanswered(Mutex<Taken>);

#[derive(Default)]
struct Taken {
    /// The one its engine was given.
    running: Option<Asked>,
    /// The newest of those asked for since, which the engine gets once `running` is
    /// answered; only while there is one.
    waiting: Option<Waiting>,
}

struct Waiting {
    asked: Asked,
    script: Script,
    engine: dekto_js::Refreshes,
}

impl Taken {
    /// Gives `script` to `engine`, which never waits for JS, or returns why it refused.
    fn run(
        &mut self,
        engine: &dekto_js::Refreshes,
        asked: Asked,
        script: Script,
    ) -> Result<(), (Asked, RefreshRefusal)> {
        debug_assert!(self.running.is_none(), "one script at a time");
        let posted = engine.post(dekto_js::Refresh {
            number: asked.refresh.number.get(),
            name: script.name,
            source: script.source,
        });
        match posted {
            Ok(()) => {
                self.running = Some(asked);
                Ok(())
            }
            Err(error) => Err((asked, error.into())),
        }
    }
}

impl Unanswered {
    /// Ends the refresh the engine was given, `number`, as done with `result`, and gives it
    /// the one that waits. Called on the JS thread. Does nothing when a failure has ended the
    /// refresh already: the engine answers a script that threw, too.
    pub(crate) fn answered(&self, number: u64, result: Option<String>) {
        let (answered, refused) = {
            let mut taken = self.taken();
            let Some(answered) = taken.running.take() else {
                return;
            };
            debug_assert_eq!(
                answered.refresh.number.get(),
                number,
                "the engine was given one script only, and a failed session gives it no other"
            );
            let next = taken.waiting.take();
            let refused = next.and_then(|next| {
                let Waiting {
                    asked,
                    script,
                    engine,
                } = next;
                taken.run(&engine, asked, script).err()
            });
            (answered, refused)
        };
        answered.end(RefreshEnd::Done { result });
        if let Some((asked, refusal)) = refused {
            asked.end(RefreshEnd::Refused(refusal));
        }
    }

    /// Ends every unanswered refresh as `end`. The caller has set the latch that refuses
    /// later ones.
    pub(crate) fn end_all(&self, end: fn() -> RefreshEnd) {
        let Taken { running, waiting } = std::mem::take(&mut *self.taken());
        for asked in running
            .into_iter()
            .chain(waiting.map(|waiting| waiting.asked))
        {
            asked.end(end());
        }
    }

    fn taken(&self) -> MutexGuard<'_, Taken> {
        lock(&self.0)
    }
}

/// Every critical section here moves whole values in or out, so a panic elsewhere while a
/// lock was held leaves nothing half written.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests;
