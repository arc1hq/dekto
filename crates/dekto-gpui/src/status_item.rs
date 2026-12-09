//! Status items: the icons an app puts in the macOS menu bar's status area, owned by the
//! process and shown from the main root's `status_items` declaration (TRAY-1).

#[cfg_attr(not(test), expect(dead_code, reason = "used by tray-3a2 (TRAY-1)"))]
pub(crate) mod model;
