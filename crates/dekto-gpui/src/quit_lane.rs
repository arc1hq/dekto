//! What passes between the quit driver and one session's app (QUIT-2): whether the app has
//! a handler to ask, the question, and its answer. None of it goes through the command
//! queue, so a bundle that fills that queue holds up none of it.
//!
//! Each session has a lane of its own. The driver lets go of it when the session is
//! replaced, stops or fails, and what its JS says from then on reaches nothing.

use dekto_core::QuitRequestId;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// How native asks one session's app whether it may quit, and takes the question back.
///
/// Native calls both on the main thread, outside every render, layout and paint, only while
/// the session runs and says it has a handler ([`crate::Handle::set_quit_requests`]). Both
/// must return at once, without waiting on the JS thread, and may use nothing of this crate
/// but a [`crate::Handle`].
pub struct QuitQuestions {
    /// Puts the named request where the app's JS finds it, in a slot that a full queue of
    /// other work cannot hold up. JS must find every alert and file panel result native
    /// delivered before this call first: native ends a sheet that is up before it asks, and
    /// a handler that shows an alert would otherwise be refused because the old one still
    /// counts as open. At most one request is open at a time, and none is asked twice.
    pub ask: Box<dyn Fn(QuitRequestId)>,
    /// Takes the named request back and returns whether JS had not taken it yet. It must
    /// decide that under the one short lock JS takes a request under: after true JS never
    /// sees the request, and after false it has it and may answer. Once the session's JS has
    /// ended, a request it never took is still to be taken back, so this returns true.
    pub take_back: Box<dyn Fn(QuitRequestId) -> bool>,
}

impl QuitQuestions {
    /// The questions of a session whose app never has a handler: nothing hears them, and
    /// each can be taken back.
    #[must_use]
    pub fn unheard() -> Self {
        Self {
            ask: Box::new(|_| {}),
            take_back: Box::new(|_| true),
        }
    }
}

/// The app's decision on one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) request: QuitRequestId,
    pub(crate) quit: bool,
}

/// What both ends of a lane share.
struct Shared {
    /// The newest word on whether the app has a handler.
    handler: AtomicBool,
    question: Mutex<Question>,
}

/// The lane's one question.
enum Question {
    /// Nothing is asked, or the answer was taken.
    None,
    /// Asked and not answered.
    Open(QuitRequestId),
    /// Answered; the main thread has not taken it yet.
    Answered(Answer),
}

impl Shared {
    /// Held only to move a question in or out.
    fn question(&self) -> MutexGuard<'_, Question> {
        // Nothing panics while the question is leased, so a poisoned one is still whole.
        self.question.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The end a session's handles share.
#[derive(Clone)]
pub(crate) struct AppEnd {
    shared: Arc<Shared>,
    answered: async_channel::Sender<()>,
}

/// The main thread's end.
#[derive(Clone)]
pub(crate) struct NativeEnd {
    shared: Arc<Shared>,
    answered: async_channel::Receiver<()>,
}

/// A connected lane of an app with no handler.
pub(crate) fn lane() -> (AppEnd, NativeEnd) {
    let shared = Arc::new(Shared {
        handler: AtomicBool::new(false),
        question: Mutex::new(Question::None),
    });
    let (answered, answers) = async_channel::bounded(1);
    (
        AppEnd {
            shared: shared.clone(),
            answered,
        },
        NativeEnd {
            shared,
            answered: answers,
        },
    )
}

impl AppEnd {
    /// Says whether the app has a handler. The main thread reads the newest word when the
    /// person asks to quit, so no number of these wakes it.
    pub(crate) fn set_handler(&self, mounted: bool) {
        self.shared.handler.store(mounted, Ordering::Release);
    }

    /// Answers `request`, if it is the open question; any other answer is spent and goes
    /// nowhere, so it neither wakes the main thread nor takes the place of a good one.
    pub(crate) fn answer(&self, request: QuitRequestId, quit: bool) {
        {
            let mut question = self.shared.question();
            if !matches!(*question, Question::Open(open) if open == request) {
                return;
            }
            *question = Question::Answered(Answer { request, quit });
        }
        // A wake already pending finds this answer, and a lane nobody listens on drops it.
        let _ = self.answered.try_send(());
    }
}

impl NativeEnd {
    /// Whether the app has a handler, by its newest word.
    pub(crate) fn has_handler(&self) -> bool {
        self.shared.handler.load(Ordering::Acquire)
    }

    /// Makes `request` the open question, in place of any before it. Call before JS can
    /// see the request, or its answer could come too early to count.
    pub(crate) fn open(&self, request: QuitRequestId) {
        *self.shared.question() = Question::Open(request);
    }

    /// Waits for the next answer. `None` once every handle of the session is gone.
    pub(crate) async fn answer(&self) -> Option<Answer> {
        while self.answered.recv().await.is_ok() {
            let mut question = self.shared.question();
            if let Question::Answered(answer) = *question {
                *question = Question::None;
                return Some(answer);
            }
        }
        None
    }
}
