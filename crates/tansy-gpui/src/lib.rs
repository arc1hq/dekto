//! Main-thread desktop renderer with owned, bounded protocol transport.
mod app_menu;
#[cfg(target_os = "macos")]
mod appkit;
mod application;
mod clipboard;
mod dropped_files;
mod image_loading;
mod input_method;
mod linking;
mod locale;
mod motion;
#[cfg(target_os = "macos")]
mod non_blinking;
mod overlay;
mod paragraph;
mod prompt;
#[cfg(target_os = "macos")]
mod quit_event;
mod retained;
mod scroller;
mod selection_colors;
mod style;
mod transport;

pub use app_menu::MenuError;
pub use application::run;
pub use transport::*;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "test_support/headless.rs"]
pub mod headless;

#[cfg(any(test, feature = "test-support"))]
#[path = "test_support/shapes.rs"]
pub mod shapes;
