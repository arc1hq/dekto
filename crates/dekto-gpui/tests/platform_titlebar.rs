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

/// Every check of the process run with `frames`.
const FRAMES: [&str; 5] = [
    "a window at rest draws nothing, and its frames are not in the transaction",
    "a wash that comes and goes at one stroke has its frame in the transaction",
    "the view of a wash that ended goes with no frame, and nothing asks for more",
    "each update of a fade draws one frame, in the transaction",
    "the notice of a stopped app has its frame in the transaction",
];

#[test]
fn the_wash_dims_a_real_title_bar_and_leaves_it_as_it_was() {
    holds(&[], &CHECKS);
}

/// GPUI's own window shows the frame `AppKit` asks for with the bar's change (hue-14). A
/// GPUI or macOS that draws it another way fails here first.
#[test]
fn a_changing_wash_is_drawn_in_one_transaction_with_the_title_bar() {
    holds(&["frames"], &FRAMES);
}

fn holds(arguments: &[&str], checks: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-gpui-platform-titlebar"))
        .args(arguments)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let passed: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ok "))
        .collect();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert_eq!(passed, checks, "{stdout}");
}
