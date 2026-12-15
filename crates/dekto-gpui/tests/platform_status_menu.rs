//! The `AppKit` status item code on the main thread (TRAY-1): menus built from the model
//! carry its rows and tags, every choice offers its tag through the bounded queue, a
//! button shows the chrome's image, text, tooltip and label, never empty, and a bundle
//! icon's image is its checked pixels, 18 points tall.
//!
//! `AppKit` objects live on the main thread, and libtest runs every test on another, so
//! `dekto-gpui-platform-status-menu` does the checks as its own `main` and this test reads
//! its lines. Nothing is put in the menu bar. The same process checks the buttons, keys
//! and first focus of Dekto's "Quit Anyway" alert (QUIT-2) and of an app's alerts with a
//! destructive or a preferred button (HUE-1), built but never shown.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#![cfg(target_os = "macos")]

use std::process::Command;

/// Every check the process makes; a process that skipped one fails here.
const CHECKS: [&str; 26] = [
    "the menu has the model's rows",
    "every menu leaves enabling to the declaration",
    "choosing each enabled row offers its tag once",
    "choosing a disabled row offers nothing",
    "a full selection queue drops further choices",
    "an item without a menu gets none",
    "a symbol shows as a template image before the title, with the tooltip and label",
    "new chrome replaces every part of the old",
    "an unknown symbol shows the app's name",
    "an asset icon shows the app's name until it loads",
    "without an app name a button is never empty",
    "a symbol without a title shows the image alone",
    "a 36 px template icon is an 18-point template image of its pixels, 2x sharp",
    "an icon with template false keeps its colours, as wide as its aspect",
    "an unknown symbol is reported and a known one is not",
    "the keyboard focus of the quit alert starts on Cancel",
    "Escape is the quit alert's only key and belongs to Cancel",
    "Delete, Cancel: Return deletes, Escape and Space cancel",
    "destructive Delete, Cancel: no Return, Escape and Space cancel",
    "Cancel, Delete: no Return, Escape cancels, Space deletes",
    "Cancel, destructive Delete: no Return, Escape and Space cancel",
    "Cancel, preferred Delete: Return and Space delete, Escape cancels",
    "Keep, preferred Save: Return moves from the first button",
    "Save, destructive Don't Save, Cancel: the title keeps Command-D",
    "Save, preferred Don't Save: Return alone, not Command-Return",
    "destructive Delete alone: no key answers it",
];

#[test]
fn status_menus_and_buttons_built_through_appkit_match_the_model() {
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-gpui-platform-status-menu"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let passed: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ok "))
        .collect();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    for check in CHECKS {
        assert!(passed.contains(&check), "{check} did not pass:\n{stdout}");
    }
    assert_eq!(passed.len(), CHECKS.len(), "{stdout}");
}
