//! `__dekto.quitRequests(listener)` (host interface 10, QUIT-2): what the engine knows of the
//! app's one quit listener, and the answer to each question JS takes. The listener itself
//! stays in the prelude, `host.js`, which calls it.

use std::cell::Cell;
use std::rc::Rc;

use dekto_core::QuitRequestId;
use rquickjs::{Ctx, Function};

use super::Session;
use crate::Output;

/// Whether the app has a quit listener, and what native was told of it.
#[derive(Default)]
pub(crate) struct QuitListener {
    mounted: Cell<bool>,
    told: Cell<bool>,
}

impl QuitListener {
    fn tell(&self, mounted: bool, sink: &dyn Fn(Output)) {
        if self.told.replace(mounted) != mounted {
            sink(Output::QuitRequests(mounted));
        }
    }
}

impl Session {
    /// Tells native that the app has no quit listener, if it was told of one that has gone or
    /// whose session has stopped. Call it when a task and its microtasks have ended, and
    /// before a stopped session runs its fatal handler.
    ///
    /// Only here is the loss of a listener told, never as it happens: an app that takes one
    /// listener away and sets the next in the same task would otherwise have none in between,
    /// and a person who quits right then would lose what the app wanted to ask about.
    pub(crate) fn settle_quit_listener(&self, sink: &dyn Fn(Output)) {
        if !self.quit_listener.mounted.get() || self.stopped() {
            self.quit_listener.tell(false, sink);
        }
    }
}

/// The prelude's `quitListening(mounted)`: the app has a listener now, or none. A new one is
/// told at once; [`Session::settle_quit_listener`] tells the rest. It does nothing once the
/// session has stopped.
pub(crate) fn listening<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |mounted: bool| {
        if state.stopped() {
            return;
        }
        state.quit_listener.mounted.set(mounted);
        if mounted {
            state.quit_listener.tell(true, sink.as_ref());
        }
    })
}

/// The function with which the prelude answers `request`: `(quit: boolean) => void`. Its first
/// call sends [`Output::QuitAnswer`]; every other does nothing, as does any call once the
/// session has stopped.
///
/// Each question has a function of its own, and JS gets no name for the question. A stack
/// trace hands the bundle every function its listener was called through, so a function that
/// took the name would let it answer questions the listener was never asked.
pub(crate) fn answer<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
    request: QuitRequestId,
) -> rquickjs::Result<Function<'js>> {
    let open = Cell::new(Some(request));
    Function::new(ctx.clone(), move |quit: bool| {
        if let Some(request) = open.take()
            && !state.stopped()
        {
            sink(Output::QuitAnswer { request, quit });
        }
    })
}
