//! The macOS side of [`super::SecureInput`]: Carbon's two secure event input calls and the
//! input source list of a window's text input context.
//!
//! `EnableSecureEventInput` and `DisableSecureEventInput` (`CarbonEventsCore.h`) have no
//! `AppKit` form, and no crate in `Cargo.lock` binds them. They are the only reason this
//! file leaves safe Rust. GPUI already links Carbon, so they add no framework.

#![expect(
    unsafe_code,
    reason = "Carbon's secure event input calls, which no safe binding reaches"
)]

use super::{EventInput, InputSources, Offer};
use crate::appkit::native_window;
use gpui::Window;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, ns_string};
use std::rc::Rc;

/// `OSStatus` (`MacTypes.h`).
type OsStatus = i32;

/// `noErr` (`MacTypes.h`).
const NO_ERR: OsStatus = 0;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> OsStatus;
    fn DisableSecureEventInput() -> OsStatus;
}

/// The system's own secure event input. Making or dropping one calls nothing.
struct Carbon {
    /// Carbon calls these functions "not thread safe". The marker exists only on the main
    /// thread and is neither `Send` nor `Sync`, so neither is this value.
    _main_thread: MainThreadMarker,
}

/// The system's secure event input, for `run_process` alone.
pub(super) fn native() -> Rc<dyn EventInput> {
    let Some(main_thread) = MainThreadMarker::new() else {
        unreachable!("GPUI runs the app's callbacks on the main thread")
    };
    Rc::new(Carbon {
        _main_thread: main_thread,
    })
}

impl EventInput for Carbon {
    fn enable(&self) -> bool {
        // SAFETY: the declaration matches `OSStatus EnableSecureEventInput(void)`. It takes
        // no pointer and keeps none, and its one requirement, the main thread, holds because
        // `self` exists only there. The system turns the mode off if this process dies.
        let status = unsafe { EnableSecureEventInput() };
        status == NO_ERR
    }

    fn disable(&self) {
        // SAFETY: the declaration matches `OSStatus DisableSecureEventInput(void)`. It takes
        // no pointer, and `self` exists only on the main thread. The owner calls it once
        // for each successful enable, so it never undoes one that other code made.
        let _refused = unsafe { DisableSecureEventInput() };
        // A refusal is not tried again: the second call could undo an enable that other
        // code in this process made, such as a system password panel.
    }

    fn offer(&self, window: &Window, sources: InputSources) -> Option<Offer> {
        let view = native_window(window)?.view;
        Some(Box::new(move || {
            let Some(context) = view.inputContext() else {
                return;
            };
            let locales = match sources {
                InputSources::All => None,
                // The value of `NSAllRomanInputSourcesLocaleIdentifier` equals its name
                // (PWD-1's probe), so the literal spares a binding feature.
                InputSources::Roman => Some(NSArray::from_slice(&[ns_string!(
                    "NSAllRomanInputSourcesLocaleIdentifier"
                )])),
            };
            context.setAllowedInputSourceLocales(locales.as_deref());
        }))
    }
}
