//! Main-thread desktop renderer with owned, bounded protocol transport.

/// Adds to a work counter that tests read: `test_count!(counter)` adds one and
/// `test_count!(counter, amount)` adds `amount`. `counter` is an integer place, a
/// `Cell<usize>` or a `thread_local!` `Cell<usize>`. Outside `cfg(test)` it expands to
/// nothing and its arguments are never compiled, so they may name test-only items.
/// Defined before every `mod` line because `macro_rules!` scope is textual.
#[cfg(test)]
macro_rules! test_count {
    ($counter:expr) => {
        test_count!($counter, 1)
    };
    ($counter:expr, $amount:expr) => {{
        use $crate::test_count::Tally as _;
        $counter.tally($amount);
    }};
}

#[cfg(not(test))]
macro_rules! test_count {
    ($($ignored:tt)*) => {};
}

/// The counter shapes `test_count!` accepts. Method-call autoref picks the impl: a
/// plain integer place borrows mutably, a `Cell` or thread-local shares.
#[cfg(test)]
mod test_count {
    use std::cell::Cell;
    use std::thread::LocalKey;

    pub(crate) trait Tally {
        fn tally(self, amount: usize);
    }

    impl Tally for &mut usize {
        fn tally(self, amount: usize) {
            *self += amount;
        }
    }

    impl Tally for &mut u64 {
        fn tally(self, amount: usize) {
            *self += u64::try_from(amount).expect("test counts fit u64");
        }
    }

    impl Tally for &Cell<usize> {
        fn tally(self, amount: usize) {
            self.set(self.get() + amount);
        }
    }

    impl Tally for &'static LocalKey<Cell<usize>> {
        fn tally(self, amount: usize) {
            self.set(self.get() + amount);
        }
    }
}

mod app_menu;
mod appearance;
#[cfg(target_os = "macos")]
mod appkit;
mod application;
mod clipboard;
mod commit;
mod dev_notice;
mod dropped_files;
mod file_dialog;
mod fonts;
mod image_loading;
mod input_method;
mod linking;
mod locale;
mod main_window;
mod motion;
#[cfg(target_os = "macos")]
mod non_blinking;
mod notifications;
mod overlay;
mod paragraph;
mod prompt;
mod quit_driver;
#[cfg(target_os = "macos")]
mod quit_event;
mod quit_gate;
mod quit_lane;
mod quit_replies;
mod retained;
mod scroller;
mod secure_input;
mod selection_colors;
mod session;
mod session_core;
mod status_item;
mod stopped;
mod style;
mod system_colors;
mod titlebar_wash;
mod transport;
mod window_router;
mod windows;

pub use app_menu::{MenuError, develop::DevelopMenu};
pub use application::run;
pub use dev_notice::DevNotice;
pub use notifications::NotificationResponses;
pub use quit_lane::QuitQuestions;
pub use transport::*;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "test_support/headless.rs"]
pub mod headless;

#[cfg(any(test, feature = "test-support"))]
#[path = "test_support/shapes.rs"]
pub mod shapes;

#[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
#[path = "test_support/alert_probe.rs"]
pub mod alert_probe;

#[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
#[path = "test_support/quit_event_probe.rs"]
pub mod quit_event_probe;

#[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
#[path = "test_support/status_probe.rs"]
pub mod status_probe;

#[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
#[path = "test_support/titlebar_probe.rs"]
pub mod titlebar_probe;

#[cfg(all(target_os = "macos", any(test, feature = "test-support")))]
#[path = "test_support/titlebar_frames_probe.rs"]
pub mod titlebar_frames_probe;
