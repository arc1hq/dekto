//! Dekto's "Quit Anyway" alert built exactly as the platform code builds it, but never
//! begun, so nothing shows (QUIT-2). `AppKit` objects need the main thread, where no
//! libtest test runs, so `dekto-gpui-platform-status-menu` uses this from its own `main`.

use crate::prompt::quit_alert::{macos, spec};
use crate::quit_gate::AlertReason;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSAlert;

/// The alert over an app named `app_name` that has not finished closing, not shown.
#[must_use]
pub fn quit_alert(app_name: &str, mtm: MainThreadMarker) -> Retained<NSAlert> {
    macos::alert(&spec(app_name, AlertReason::NotFinished), mtm)
}
