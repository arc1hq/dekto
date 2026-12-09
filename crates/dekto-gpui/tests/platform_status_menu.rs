//! The `AppKit` status item code on the main thread (TRAY-1): menus built from the model
//! carry its rows and tags, every choice offers its tag through the bounded queue, and a
//! button shows the chrome's image, text, tooltip and label, never empty.
//!
//! `AppKit` objects live on the main thread, and libtest runs every test on another, so
//! `dekto-gpui-platform-status-menu` does the checks as its own `main` and this test reads
//! its lines. Nothing is put in the menu bar.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#![cfg(target_os = "macos")]

use std::process::Command;

/// Every check the process makes; a process that skipped one fails here.
const CHECKS: [&str; 12] = [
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
