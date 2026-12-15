//! The senders of the platform's quit requests that wait to hear whether the app quits
//! (QUIT-2). A log out asks every app to quit and goes on only when none of them refuses,
//! so a sender is answered once the person, or the app, has decided.
//!
//! Every way to quit answers them: [`crate::application::Exit`] owns the one
//! [`QuitReplies`] of the process and says [`Reply::Quits`] before it does anything else,
//! and [`crate::quit_driver::QuitDriver`] says [`Reply::StaysOpen`] as soon as no question
//! is open any more. So no sender is left waiting by an app that stays open or goes.

use std::{cell::RefCell, rc::Rc};

/// How many senders wait at most. A log out, the Dock and a script or two are all there
/// are in practice; a process that sends more than this is answered at once, as every
/// sender is when the app has no handler.
#[cfg(any(target_os = "macos", test))]
pub(crate) const MAX_WAITING: usize = 32;

/// What the sender of a quit request hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reply {
    /// The app is quitting.
    Quits,
    /// The app stays open, so what the sender wanted to go on with is off.
    StaysOpen,
}

/// One sender that waits, answered by calling it. Dropping it uncalled must answer
/// [`Reply::StaysOpen`], so that nothing can leave a sender waiting.
pub(crate) type Waiting = Box<dyn FnOnce(Reply)>;

/// The senders that wait. Cloning shares them.
#[derive(Clone, Default)]
pub(crate) struct QuitReplies(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    /// Their requests have not been put to the quit gate yet.
    arrived: Vec<Waiting>,
    /// They hear how the gate's open question ends, whoever asked it.
    open: Vec<Waiting>,
    /// The app is quitting. It is final.
    quitting: bool,
}

impl QuitReplies {
    /// Has one more sender wait, through `suspend`, which is called only if there is room
    /// and the app is not quitting already, and which may find that nobody waits.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn hold(&self, suspend: impl FnOnce() -> Option<Waiting>) {
        {
            let state = self.0.borrow();
            if state.quitting || state.arrived.len() + state.open.len() >= MAX_WAITING {
                return;
            }
        }
        if let Some(waiting) = suspend() {
            self.0.borrow_mut().arrived.push(waiting);
        }
    }

    /// The request of everyone who waits is being decided: from now on they hear how the
    /// open question ends.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn join_open(&self) {
        let State { arrived, open, .. } = &mut *self.0.borrow_mut();
        open.append(arrived);
    }

    /// No question is open any more and the app stays open. Whoever waits for a request
    /// that has not been decided goes on waiting.
    pub(crate) fn stay_open(&self) {
        let open = std::mem::take(&mut self.0.borrow_mut().open);
        answer(open, Reply::StaysOpen);
    }

    /// The app is quitting, by whatever route: everyone who waits hears it now, and nobody
    /// waits from now on.
    pub(crate) fn quit(&self) {
        let (open, arrived) = {
            let mut state = self.0.borrow_mut();
            state.quitting = true;
            (
                std::mem::take(&mut state.open),
                std::mem::take(&mut state.arrived),
            )
        };
        answer(open, Reply::Quits);
        answer(arrived, Reply::Quits);
    }
}

/// Answers `senders`, oldest first, with nothing leased.
fn answer(senders: Vec<Waiting>, reply: Reply) {
    for sender in senders {
        sender(reply);
    }
}
