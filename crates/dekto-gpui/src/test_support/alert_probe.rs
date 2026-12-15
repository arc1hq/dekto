//! Dekto's own alerts, "Quit Anyway" (QUIT-2) and an app's (HUE-1), built exactly as the
//! platform code builds them, but never begun, so nothing shows. `AppKit` objects need the
//! main thread, where no libtest test runs, so `dekto-gpui-platform-status-menu` uses this
//! from its own `main`.

use crate::prompt::{alert::macos, quit_alert::spec, split};
use crate::quit_gate::AlertReason;
use dekto_core::AlertRequest;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSAlert;

/// The alert over an app named `app_name` that has not finished closing, not shown.
#[must_use]
pub fn quit_alert(app_name: &str, mtm: MainThreadMarker) -> Retained<NSAlert> {
    macos::alert(&spec(app_name, AlertReason::NotFinished), mtm)
}

/// The alert of Dekto's own for `request`, not shown. A request with no destructive and no
/// preferred button is built the same way, though production shows it through GPUI's prompt.
#[must_use]
pub fn app_alert(request: AlertRequest, mtm: MainThreadMarker) -> Retained<NSAlert> {
    let (_, _, spec) = split(request);
    macos::alert(&spec, mtm)
}
