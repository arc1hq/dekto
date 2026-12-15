//! The system's protection of a password field while it has focus (PWD-1): secure event
//! input, so no other process reads the keys, and only Roman input sources offered, as
//! `NSSecureTextField` has.
//!
//! The person may be typing a secret in a window when all of this holds: the window is
//! key, its session runs, and its focus target is an editable `secure` `TextInput`.
//! `Renderer::settle_secure_input` decides that, and each window's [`Claim`] tells the
//! process's one owner, [`SecureInput`], which holds both settings for at most one window.
//! The system counts the calls that turn secure event input on, so the owner calls only
//! when the first window takes it and when the last one gives it up: the count is 0 or 1.
//!
//! Nothing here asks JS or waits for it, so a hung app still gives the keyboard back.
//! Secure event input changes inside the call that moves focus. The input sources follow
//! in a task, because `AppKit` may call the input handler back from inside that change.
//!
//! Without an installed owner, as in every test that does not install a recorder, nothing
//! is claimed and the system is never called.
use gpui::{AnyWindowHandle, App, AppContext as _, AsyncApp, Window};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[cfg(all(target_os = "macos", not(test)))]
mod macos;

/// Makes this platform's [`EventInput`]. Absent under `cfg(test)`, so no unit test can turn
/// on the real secure event input of the machine it runs on.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) const NATIVE: Option<fn() -> Rc<dyn EventInput>> = Some(macos::native);

/// No platform protection here: `None` off macOS and in unit tests.
#[cfg(not(all(target_os = "macos", not(test))))]
pub(crate) const NATIVE: Option<fn() -> Rc<dyn EventInput>> = None;

/// Which keyboard input sources a window offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputSources {
    /// Every one the person enabled.
    All,
    /// Roman layouts only, as a system password field offers.
    Roman,
}

/// Work that changes a window's input sources. It runs outside every GPUI update.
pub(crate) type Offer = Box<dyn FnOnce()>;

/// What the system does for a password field; tests record it.
pub(crate) trait EventInput {
    /// Turns secure event input on. The owner calls it only while it is off. Returns
    /// whether the system did; after a refusal the owner owes no [`EventInput::disable`].
    fn enable(&self) -> bool;

    /// Turns secure event input off, once for each [`EventInput::enable`] that succeeded.
    fn disable(&self);

    /// Finds `window`'s input context now and returns what makes it offer `sources`;
    /// `None` for a window without one.
    fn offer(&self, window: &Window, sources: InputSources) -> Option<Offer>;
}

/// One surface's identity as a claimant. A window's next surface is another one, so the
/// late drop of the surface it replaced releases nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClaimId(u64);

/// The window that has the system's protection.
struct Holder {
    claim: ClaimId,
    window: AnyWindowHandle,
    /// Whether the system turned secure event input on for it. A refusal is not asked
    /// about again until a window takes the protection anew: a call that fails every time
    /// would otherwise run on every commit.
    enabled: bool,
}

enum State {
    Free,
    Held(Holder),
    /// The app is quitting; no window holds it again.
    Ended,
}

struct Owner {
    platform: Rc<dyn EventInput>,
    state: RefCell<State>,
    claims: Cell<u64>,
    /// Wakes the task that brings the windows' input sources in line. One pending message
    /// covers every change before it is taken.
    changes: async_channel::Sender<()>,
}

/// The process's one owner of both settings, a GPUI global.
#[derive(Clone)]
pub(crate) struct SecureInput(Rc<Owner>);

impl gpui::Global for SecureInput {}

/// Has the windows opened from now on claim the protection of `platform`. Call it once,
/// before the first window opens and before any quit hook that may end the process, so a
/// quit gives the keyboard back first.
pub(crate) fn install(platform: Rc<dyn EventInput>, cx: &mut App) {
    debug_assert!(!cx.has_global::<SecureInput>(), "one owner per process");
    let (changes, woken) = async_channel::bounded(1);
    let owner = SecureInput(Rc::new(Owner {
        platform,
        state: RefCell::new(State::Free),
        claims: Cell::new(0),
        changes,
    }));
    let quitting = owner.clone();
    cx.on_app_quit(move |_| {
        quitting.end();
        async {}
    })
    .detach();
    let offered = owner.clone();
    cx.spawn(async move |cx| offered.follow(woken, cx).await)
        .detach();
    cx.set_global(owner);
}

impl SecureInput {
    /// Gives `window` the protection for `claim`. Moving between two windows turns
    /// nothing off and on.
    fn hold(&self, claim: ClaimId, window: AnyWindowHandle) {
        let mut state = self.0.state.borrow_mut();
        let enabled = match &*state {
            State::Ended => return,
            State::Held(holder) if holder.claim == claim => return,
            State::Held(holder) => holder.enabled,
            State::Free => self.0.platform.enable(),
        };
        *state = State::Held(Holder {
            claim,
            window,
            enabled,
        });
        self.changed();
    }

    /// Takes the protection from `claim`; nothing when another claim has it.
    fn release(&self, claim: ClaimId) {
        let mut state = self.0.state.borrow_mut();
        if let State::Held(holder) = &*state
            && holder.claim == claim
        {
            self.turn_off(holder);
            *state = State::Free;
            self.changed();
        }
    }

    /// Takes the protection from whichever window has it, for good.
    fn end(&self) {
        let mut state = self.0.state.borrow_mut();
        if let State::Held(holder) = &*state {
            self.turn_off(holder);
        }
        *state = State::Ended;
    }

    fn turn_off(&self, holder: &Holder) {
        if holder.enabled {
            self.0.platform.disable();
        }
    }

    fn changed(&self) {
        // A full channel already holds a wake, which reads the state this left. The task
        // that receives lives as long as the app.
        let _ = self.0.changes.try_send(());
    }

    fn window(&self) -> Option<AnyWindowHandle> {
        match &*self.0.state.borrow() {
            State::Held(holder) => Some(holder.window),
            State::Free | State::Ended => None,
        }
    }

    /// Keeps the holding window, and no other, offering Roman input sources only.
    async fn follow(self, woken: async_channel::Receiver<()>, cx: &mut AsyncApp) {
        let mut roman: Option<AnyWindowHandle> = None;
        while woken.recv().await.is_ok() {
            let holding = self.window();
            if holding == roman {
                continue;
            }
            let steps = [(roman, InputSources::All), (holding, InputSources::Roman)];
            for (window, sources) in steps {
                let Some(window) = window else { continue };
                // A window that closed meanwhile has no input context left.
                let offer = cx
                    .update_window(window, |_, window, _| {
                        self.0.platform.offer(window, sources)
                    })
                    .ok()
                    .flatten();
                // Between GPUI updates, so a callback AppKit makes from inside the change
                // can lease the surface.
                if let Some(offer) = offer {
                    offer();
                }
            }
            roman = holding;
        }
    }
}

/// One surface's way to the owner, held while its session runs and its window is open.
/// Dropping it releases what it holds.
pub(crate) struct Claim {
    owner: SecureInput,
    id: ClaimId,
    window: AnyWindowHandle,
}

impl Claim {
    /// A claim for the surface that draws `window`, holding nothing yet; `None` when the
    /// process has no owner.
    pub(crate) fn new(window: AnyWindowHandle, cx: &App) -> Option<Self> {
        let owner = cx.try_global::<SecureInput>()?.clone();
        let id = owner.0.claims.get();
        owner.0.claims.set(id + 1);
        Some(Self {
            owner,
            id: ClaimId(id),
            window,
        })
    }

    /// Tells the owner whether the person may be typing a secret in this window now.
    pub(crate) fn set(&self, wanted: bool) {
        if wanted {
            self.owner.hold(self.id, self.window);
        } else {
            self.owner.release(self.id);
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.owner.release(self.id);
    }
}
