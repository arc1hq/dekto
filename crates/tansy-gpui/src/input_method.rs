//! Ending the platform's input-method session when a composition leaves its field.
//!
//! One GPUI focus handle serves every `TextInput`, so a Tansy focus move is invisible
//! to the platform: its input context keeps the old field's composition, and its next
//! marked or committed text would reach whichever field the handler routes to then.
//! GPUI has no call that ends the session. The surface therefore commits the old mark
//! in core first, then asks the platform, through the hook here, to drop its session,
//! and drops input-method callbacks until that has run.
//!
//! macOS: `[[view inputContext] discardMarkedText]` on the window's GPUI view. Other
//! backends at this pin keep no composition the surface could leak, so no reset exists.
use gpui::Window;
use std::rc::Rc;
use tansy_core::NodeId;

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

/// The surface's model of the platform composition session.
pub(crate) struct Session {
    /// The input holding the mark the platform composes into, if any.
    owner: Option<NodeId>,
    /// Resets requested and not yet finished. While nonzero, input-method callbacks
    /// are dropped: they belong to the composition being discarded.
    pending: u32,
    reset: Option<Reset>,
}

impl Session {
    /// A session with no composition, ending sessions through `reset`.
    pub(crate) fn new(reset: Option<Reset>) -> Self {
        Self {
            owner: None,
            pending: 0,
            reset,
        }
    }

    /// Records whether input `id` holds a mark after an edit of it.
    pub(crate) fn track(&mut self, id: NodeId, marked: bool) {
        if marked {
            debug_assert!(
                self.owner.is_none_or(|owner| owner == id),
                "a composition ends before another field is routed"
            );
            self.owner = Some(id);
        } else if self.owner == Some(id) {
            self.owner = None;
        }
    }

    /// The input whose composition the platform is in, if any.
    pub(crate) fn owner(&self) -> Option<NodeId> {
        self.owner
    }

    /// Forgets the composition and returns the reset to run, if the platform has one.
    /// The caller must call [`Session::finish`] once for every reset it was handed.
    pub(crate) fn end(&mut self) -> Option<Reset> {
        self.owner = None;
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
    use gpui::Window;
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSApplication, NSView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// Finds this window's GPUI view now, and discards its input context's marked text
    /// when the returned work runs. `None` for a window without an `AppKit` view, such as
    /// GPUI's test window: then there is no session to end.
    pub(super) fn prepare(window: &Window) -> Option<Discard> {
        let view = gpui_view(window)?;
        Some(Box::new(move || {
            // Both calls are safe in objc2-app-kit 0.3.2 (NSView.rs:1057,
            // NSTextInputContext.rs:89); a `Retained<NSView>` is not `Send`, so this
            // closure runs on the main thread that found the view.
            if let Some(context) = view.inputContext() {
                context.discardMarkedText();
            }
        }))
    }

    /// The `GPUIView` behind `window`, found by identity among the application's
    /// windows instead of retaining the raw handle's pointer, so no `unsafe` is needed.
    /// GPUI adds that view as a subview of its window's content view
    /// (`gpui_macos/src/window.rs`, `addSubview: native_view`); the content view itself
    /// is also checked in case a later GPUI installs it directly.
    fn gpui_view(window: &Window) -> Option<Retained<NSView>> {
        // Fully qualified: the inherent `Window::window_handle` returns GPUI's own handle.
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let target = appkit.ns_view.as_ptr().cast_const();
        let main_thread = MainThreadMarker::new()?;
        NSApplication::sharedApplication(main_thread)
            .windows()
            .to_vec()
            .into_iter()
            .filter_map(|native| native.contentView())
            .flat_map(|content| {
                let mut views = content.subviews().to_vec();
                views.push(content);
                views
            })
            .find(|view| Retained::as_ptr(view).cast::<std::ffi::c_void>() == target)
    }
}
