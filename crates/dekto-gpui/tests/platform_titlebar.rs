//! The wash on a standard title bar in real `AppKit` windows that are never on the screen
//! (hue-11f): it dims the bar and the title as the page is dimmed, lies under the window's
//! buttons, meets no click, and goes without a trace. A macOS release that builds its title
//! bar another way fails here first.
//!
//! `AppKit` windows live on the main thread, and libtest runs every test on another, so
//! `dekto-gpui-platform-titlebar` does the checks as its own `main` and this test reads its
//! lines.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#![cfg(target_os = "macos")]

use std::process::Command;

/// Every check the process makes; a process that skipped one fails here.
const CHECKS: [&str; 8] = [
    "every step of a fade dims the whole bar with its title",
    "on a display of another gamma the wash is the same numbers",
    "the wash lies just below the buttons, for nobody to meet",
    "a wash given again stays the one view",
    "after a change of appearance the next frame dims the title again",
    "the wash grows with the bar",
    "a bar without its wash is as it was",
    "a bar over the content, and a window without one, get none",
];

#[test]
fn the_wash_dims_a_real_title_bar_and_leaves_it_as_it_was() {
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-gpui-platform-titlebar"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let passed: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ok "))
        .collect();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert_eq!(passed, CHECKS, "{stdout}");
}
