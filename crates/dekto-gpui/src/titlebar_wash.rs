//! The wash an open sheet (hue-11f) or the notice of a stopped app (hue-13) lays over a
//! standard title bar.
//!
//! `AppKit` dims a window behind its sheet with the title bar. Dekto's sheet paints its
//! wash inside the content, which a standard title bar lies above, so the platform dims
//! the bar with a view of its own ([`crate::appkit::wash_titlebar`]). What it shows is
//! what the frame just recorded laid over the page ([`crate::application::Surface::page_wash`]),
//! handed over while that frame paints, so the two fade together with no clock of the
//! bar's own.

use gpui::{Hsla, Window};
use std::rc::Rc;

/// Lays a wash over a window's native title bar, or takes it away for `None`. Told the same
/// thing again it only mends what the platform changed, so it may run every frame.
pub(crate) type Effect = Rc<dyn Fn(&Window, Option<Hsla>)>;

/// One window's title bar as the wash of its page reaches it.
pub(crate) struct TitlebarWash {
    pub(crate) effect: Effect,
    titlebar: crate::Titlebar,
    /// The bar may show a wash: the last one given was one, or a session before this one
    /// may have left one.
    washed: bool,
}

impl TitlebarWash {
    /// The platform's own title bar, which shows no wash yet.
    pub(crate) fn native() -> Self {
        Self {
            effect: Rc::new(|window, wash| {
                #[cfg(target_os = "macos")]
                crate::appkit::wash_titlebar(window, wash);
                #[cfg(not(target_os = "macos"))]
                let _ = (window, wash);
            }),
            titlebar: crate::Titlebar::Standard,
            washed: false,
        }
    }

    /// The title bar of another window of the process, opened with `titlebar`, reached by
    /// the same effect. It shows no wash yet.
    pub(crate) fn beside(&self, titlebar: crate::Titlebar) -> Self {
        Self {
            effect: self.effect.clone(),
            titlebar,
            washed: false,
        }
    }

    /// The same window's title bar for the surface of its next session, whose first frame
    /// takes away a wash this one left.
    pub(crate) fn successor(&self) -> Self {
        Self {
            effect: self.effect.clone(),
            titlebar: self.titlebar,
            washed: true,
        }
    }

    /// The title bar the window was opened with.
    pub(crate) fn opened_with(&mut self, titlebar: crate::Titlebar) {
        self.titlebar = titlebar;
    }

    /// Gives the bar what the frame being painted laid over the page. While that is a wash
    /// every painted frame gives it, also an unchanged one: `AppKit` moves its title above
    /// the wash when the appearance changes, and the next frame moves it back. A window
    /// without a wash makes no platform call.
    pub(crate) fn follow(&mut self, page: Option<Hsla>, window: &Window) {
        let wash = shown(self.titlebar, page);
        if wash.is_some() || self.washed {
            (self.effect)(window, wash);
            self.washed = wash.is_some();
        }
    }
}

/// What a `titlebar` shows over a page washed with `page`: the same wash, unless the page
/// lies under the bar and so has the wash there already.
pub(crate) fn shown(titlebar: crate::Titlebar, page: Option<Hsla>) -> Option<Hsla> {
    match titlebar {
        crate::Titlebar::Standard => page,
        crate::Titlebar::Transparent { .. } => None,
    }
}
