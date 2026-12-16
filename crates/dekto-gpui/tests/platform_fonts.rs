//! App fonts on macOS's real text system (FONTS-1): faces dekto-assets renamed resolve
//! through GPUI under their `DektoFace-…` names and draw with their own advances, a mixed
//! family draws the face the CSS rule picks, and registering never changes system text. The
//! bullets of a secure input are `NSSecureTextField`'s (PWD-1).
//!
//! GPUI's macOS text system starts only on the main thread, and libtest runs every test on
//! another, so `dekto-gpui-platform-fonts` does the checks as its own `main` and this test
//! reads its lines.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#![cfg(target_os = "macos")]

use std::process::Command;

/// Every check the process makes; a process that skipped one fails here.
const CHECKS: [&str; 26] = [
    "every face registers",
    "Inter resolves under its face name",
    "Inter shapes with its own advances",
    "Fira resolves under its face name",
    "Fira shapes with its own advances",
    "Hebrew resolves under its face name",
    "Hebrew shapes with its own advances",
    "Garamond resolves under its face name",
    "Garamond shapes with its own advances",
    "Mixed None None draws Inter-Regular.ttf",
    "Mixed Some(Semibold) None draws FiraMono-Medium.ttf",
    "Mixed Some(Bold) None draws FiraMono-Medium.ttf",
    "Mixed None Some(Italic) draws EBGaramond12-Italic.otf",
    "Mixed Some(Bold) Some(Italic) draws EBGaramond12-Italic.otf",
    "the Claims file names itself .SFNS and registers as a face of its own",
    "system and monospace text are unchanged",
    "a name the text system lacks fails verification",
    "a secure input in the system font draws AppKit's character",
    "a secure input in the bold system font draws AppKit's character",
    "a secure input in the italic system font draws AppKit's character",
    "a secure input in the monospaced system font draws AppKit's character",
    "a secure input in Inter draws AppKit's character",
    "bullets at 11 pt are AppKit's",
    "bullets at 13 pt are AppKit's",
    "bullets at 17 pt are AppKit's",
    "bullets at 24 pt are AppKit's",
];

#[test]
fn renamed_faces_resolve_and_draw_with_their_own_advances_on_the_platform_text_system() {
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-gpui-platform-fonts"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let passed: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ok "))
        .collect();
    assert!(output.status.success(), "{stdout}");
    for check in CHECKS {
        assert!(passed.contains(&check), "{check} did not pass:\n{stdout}");
    }
}
