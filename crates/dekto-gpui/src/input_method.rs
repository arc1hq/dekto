//! Ending the platform's input-method session when a composition leaves its field.
//!
//! One GPUI focus handle serves every `TextInput`, so a Dekto focus move is invisible
//! to the platform: its input context keeps the old field's composition, and its next
//! marked or committed text would reach whichever field the handler routes to then.
//! GPUI has no call that ends the session. The surface therefore commits the old mark
//! in core first, then asks the platform, through the hook here, to drop its session,
//! and drops input-method callbacks until that has run.
//!
//! macOS: `[[view inputContext] discardMarkedText]` on the window's GPUI view. Other
//! backends at this pin keep no composition the surface could leak, so no reset exists.
use dekto_core::NodeId;
use gpui::Window;
use std::rc::Rc;

/// Work that ends the session. It runs outside every GPUI update, because `AppKit` may
/// call the input handler back from inside it, and that callback must be able to lease
/// the surface (and then meet the closed gate).
pub(crate) type Discard = Box<dyn FnOnce()>;

/// Prepares a reset inside a window update: `None` when this window has no session to
/// reset. The surface holds one so tests can observe requests without a platform.
pub(crate) type Reset = Rc<dyn Fn(&Window) -> Option<Discard>>;

/// How this platform prepares a reset, if it keeps a session to reset.
#[cfg(target_os = "macos")]
const PLATFORM: Option<fn(&Window) -> Option<Discard>> = Some(macos::prepare);

/// How this platform prepares a reset, if it keeps a session to reset.
#[cfg(not(target_os = "macos"))]
const PLATFORM: Option<fn(&Window) -> Option<Discard>> = None;

/// The platform's reset, or `None` where the platform keeps no session.
pub(crate) fn platform() -> Option<Reset> {
    PLATFORM.map(|prepare| -> Reset { Rc::new(prepare) })
}

/// The input holding the mark the platform composes into.
#[derive(Clone, Copy)]
struct Composition {
    input: NodeId,
    /// Whether the input was `secure` when the mark was last edited.
    secure: bool,
}

/// The surface's model of the platform composition session.
pub(crate) struct Session {
    /// The platform's composition, if any.
    composition: Option<Composition>,
    /// Resets requested and not yet finished. While nonzero, input-method callbacks
    /// are dropped: they belong to the composition being discarded.
    pending: u32,
    reset: Option<Reset>,
}

impl Session {
    /// A session with no composition, ending sessions through `reset`.
    pub(crate) fn new(reset: Option<Reset>) -> Self {
        Self {
            composition: None,
            pending: 0,
            reset,
        }
    }

    /// The session a replacing surface of the same window starts with.
    pub(crate) fn successor(&self) -> Self {
        debug_assert!(
            !self.composing(),
            "a replaced surface's composition is discarded"
        );
        Self::new(self.reset.clone())
    }

    /// Whether the platform may still hold a composition of this session.
    pub(crate) fn composing(&self) -> bool {
        self.composition.is_some() || self.resetting()
    }

    /// Records whether input `id`, declared `secure` or not, holds a mark after an edit
    /// of it.
    pub(crate) fn track(&mut self, id: NodeId, marked: bool, secure: bool) {
        if marked {
            debug_assert!(
                self.owner().is_none_or(|owner| owner == id),
                "a composition ends before another field is routed"
            );
            self.composition = Some(Composition { input: id, secure });
        } else if self.owner() == Some(id) {
            self.composition = None;
        }
    }

    /// The input whose composition the platform is in, if any.
    pub(crate) fn owner(&self) -> Option<NodeId> {
        self.composition.map(|composition| composition.input)
    }

    /// Whether the composition was last edited while its input was declared the other way
    /// than `secure`. A toggle ends the composition (PWD-1), so a mark an input method
    /// may still show in a window of its own never outlasts the change.
    pub(crate) fn toggled(&self, secure: bool) -> bool {
        self.composition
            .is_some_and(|composition| composition.secure != secure)
    }

    /// Forgets the composition and returns the reset to run, if the platform has one.
    /// The caller must call [`Session::finish`] once for every reset it was handed.
    pub(crate) fn end(&mut self) -> Option<Reset> {
        self.composition = None;
        let reset = self.reset.clone()?;
        self.pending += 1;
        Some(reset)
    }

    /// One requested reset has run (or could not run); reopens the gate after the last.
    pub(crate) fn finish(&mut self) {
        debug_assert!(self.pending > 0, "every finish follows an end");
        self.pending = self.pending.saturating_sub(1);
    }

    /// Whether input-method callbacks must be dropped now.
    pub(crate) fn resetting(&self) -> bool {
        self.pending > 0
    }

    /// Replaces the platform hook.
    #[cfg(test)]
    pub(crate) fn set_reset(&mut self, reset: Option<Reset>) {
        self.reset = reset;
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::Discard;
    use crate::appkit::native_window;
    use gpui::Window;

    /// Finds this window's GPUI view now, and discards its input context's marked text
    /// when the returned work runs. `None` for a window without an `AppKit` view, such as
    /// GPUI's test window: then there is no session to end.
    pub(super) fn prepare(window: &Window) -> Option<Discard> {
        let view = native_window(window)?.view;
        Some(Box::new(move || {
            // Both calls are safe in objc2-app-kit 0.3.2 (NSView.rs:1057,
            // NSTextInputContext.rs:89); a `Retained<NSView>` is not `Send`, so this
            // closure runs on the main thread that found the view.
            if let Some(context) = view.inputContext() {
                context.discardMarkedText();
            }
        }))
    }
}
