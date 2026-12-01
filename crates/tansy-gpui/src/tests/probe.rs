//! Test-only underline probe. GPUI's headless scene records underlines but no glyphs
//! (the no-op text system rasterizes nothing), so underlining every run exposes each
//! run's painted origin, width and colour to `Window::painted_underlines`.
use std::cell::Cell;

thread_local! {
    static TEXT_OPACITY_SCOPES: Cell<usize> = const { Cell::new(0) };

    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// A paragraph run's strokes: while the probe is enabled, the probe underline alone,
/// so every run paints exactly one underline and no declared stroke reaches the oracle;
/// otherwise the declared ones.
pub(crate) fn strokes(
    underline: Option<gpui::UnderlineStyle>,
    strikethrough: Option<gpui::StrikethroughStyle>,
) -> (
    Option<gpui::UnderlineStyle>,
    Option<gpui::StrikethroughStyle>,
) {
    if ENABLED.get() {
        let probe = gpui::UnderlineStyle {
            thickness: gpui::px(1.0),
            ..Default::default()
        };
        (Some(probe), None)
    } else {
        (underline, strikethrough)
    }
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

/// Records entry into the paragraph opacity adapter on this test thread.
pub(crate) fn record_text_opacity_scope() {
    TEXT_OPACITY_SCOPES.set(TEXT_OPACITY_SCOPES.get() + 1);
}

/// Returns the cumulative paragraph adapter entries on this test thread.
pub(crate) fn text_opacity_scopes() -> usize {
    TEXT_OPACITY_SCOPES.get()
}
