//! What a menu-bar-only app decides at launch (TRAY-1 Stage B), before the run loop and
//! the main window exist. The process wiring that consumes it runs only on the real
//! platform; on-screen checks 17 and 18 cover it.
use crate::Options;
use crate::main_window::LaunchMode;

#[test]
fn a_menu_bar_app_is_one_only_on_macos() {
    let asked = Options {
        menu_bar_app: true,
        ..Options::default()
    };
    let expected = if cfg!(target_os = "macos") {
        LaunchMode::MenuBarOnly
    } else {
        LaunchMode::Windowed
    };
    assert_eq!(LaunchMode::of(&asked), expected);
    assert_eq!(LaunchMode::of(&Options::default()), LaunchMode::Windowed);
}

#[test]
fn a_menu_bar_app_launches_accessory_hidden_and_without_activating() {
    let windowed = gpui::WindowOptions::default();
    assert!(windowed.show && windowed.focus);
    let launched = LaunchMode::MenuBarOnly.window_options(windowed);
    assert!(!launched.show);
    assert!(!launched.focus);
    assert!(LaunchMode::MenuBarOnly.accessory());
    assert!(!LaunchMode::MenuBarOnly.activates());
}

#[test]
fn a_windowed_app_launches_as_before() {
    let options = gpui::WindowOptions {
        show: true,
        focus: true,
        ..gpui::WindowOptions::default()
    };
    let launched = LaunchMode::Windowed.window_options(options);
    assert!(launched.show);
    assert!(launched.focus);
    assert!(!LaunchMode::Windowed.accessory());
    assert!(LaunchMode::Windowed.activates());
}
