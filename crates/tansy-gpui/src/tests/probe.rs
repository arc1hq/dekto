//! Test-only underline probe. GPUI's headless scene records underlines but no glyphs
//! (the no-op text system rasterizes nothing), so underlining every run exposes each
//! run's painted origin, width and colour to `Window::painted_underlines`.
use std::cell::Cell;

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// The underline every paragraph run carries while the probe is enabled.
pub(crate) fn underline() -> Option<gpui::UnderlineStyle> {
    ENABLED.get().then(|| gpui::UnderlineStyle {
        thickness: gpui::px(1.0),
        ..Default::default()
    })
}

/// Enables the probe on this thread until the guard drops.
pub(crate) fn enable() -> Guard {
    ENABLED.set(true);
    Guard
}

pub(crate) struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        ENABLED.set(false);
    }
}
