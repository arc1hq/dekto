//! The wash an open sheet (hue-11f) or the notice of a stopped app (hue-13) lays over a
//! standard title bar.
//!
//! `AppKit` dims a window behind its sheet with the title bar. Dekto's sheet paints its
//! wash inside the content, which a standard title bar lies above, so the platform dims
//! the bar with a view of its own ([`crate::appkit::wash_titlebar`]). What it shows is
//! what the frame just recorded laid over the page ([`crate::application::Surface::page_wash`]),
//! so the two fade together with no clock of the bar's own.
//!
//! # One picture (hue-14)
//!
//! The bar's wash goes out with the Core Animation transaction that ends the main thread's
//! turn. GPUI presents a frame it draws in an update of its display link by itself, one or
//! two pictures later, so a bar washed while such a frame paints runs ahead of its page. A
//! frame `AppKit` asks for (`displayLayer:`) is presented inside that transaction instead.
//! So while the wash changes, and only then, the frames are asked for that way ([`Route`]):
//!
//! - a fade has its next frame drawn so ([`TitlebarWash::next_frame`]), still one for each
//!   update of the display;
//! - a wash that changes at one stroke has the one frame drawn so
//!   ([`crate::application::Surface::draw_with_bar`]).
//!
//! That a frame is in the transaction is read from its layer and never assumed. When a wash
//! changes in one that is not, the bar is given it one frame later, as the page is late too.

use crate::application::Surface;
use gpui::{App, Hsla, WeakEntity, Window};
use std::rc::Rc;

/// Lays a wash over a window's native title bar, or takes it away for `None`. Told the same
/// thing again it only mends what the platform changed, so it may run every frame.
pub(crate) type Effect = Rc<dyn Fn(&Window, Option<Hsla>)>;

/// How a window's frame reaches the screen.
pub(crate) trait Route {
    /// Whether the frame being drawn is presented in the transaction the title bar's change
    /// goes out with. A window without a native view has no such bar to wait for: `true`.
    fn joined(&self, window: &Window) -> bool;

    /// Has the platform draw a frame in that transaction as the main thread's turn ends, for
    /// whatever asks for one by then. `false` when the window has no native view.
    fn ask(&self, window: &Window) -> bool;

    /// Whether GPUI holds the frames of `window` apart now. It would put a frame asked for
    /// right after an update of the display link off by two more updates.
    fn holds_back(&self, window: &Window, cx: &App) -> bool;
}

/// The platform's own.
struct Native;

impl Route for Native {
    fn joined(&self, window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        return crate::appkit::presents_with_transaction(window);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            true
        }
    }

    fn ask(&self, window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        return crate::appkit::display_view(window);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            false
        }
    }

    // What GPUI's `minimum_frame_interval` goes by (`gpui/src/window.rs`).
    fn holds_back(&self, window: &Window, cx: &App) -> bool {
        !window.is_window_active()
            || cx.power_mode() == gpui::PowerMode::LowPower
            || matches!(
                cx.thermal_state(),
                gpui::ThermalState::Serious | gpui::ThermalState::Critical
            )
    }
}

/// What a title bar is owed: a wash, or none.
struct Due {
    wash: Option<Hsla>,
}

/// One window's title bar as the wash of its page reaches it.
pub(crate) struct TitlebarWash {
    pub(crate) effect: Effect,
    pub(crate) route: Rc<dyn Route>,
    titlebar: crate::Titlebar,
    /// What the bar shows.
    given: Option<Hsla>,
    /// The wash of a frame that went out by itself, which the bar is given one frame later.
    due: Option<Due>,
    /// The fade's next frame is asked for and not drawn yet.
    asked: bool,
    /// A frame of this fade that was asked for in the transaction was not drawn in it, so
    /// the rest of the fade asks for none. With GPUI and `AppKit` as they are none is refused;
    /// this keeps a fade whole should either change.
    refused: bool,
}

impl TitlebarWash {
    /// The platform's own title bar, which shows no wash yet.
    pub(crate) fn native() -> Self {
        Self::shows_none(
            Rc::new(|window, wash| {
                #[cfg(target_os = "macos")]
                crate::appkit::wash_titlebar(window, wash);
                #[cfg(not(target_os = "macos"))]
                let _ = (window, wash);
            }),
            Rc::new(Native),
            crate::Titlebar::Standard,
        )
    }

    fn shows_none(effect: Effect, route: Rc<dyn Route>, titlebar: crate::Titlebar) -> Self {
        Self {
            effect,
            route,
            titlebar,
            given: None,
            due: None,
            asked: false,
            refused: false,
        }
    }

    /// The title bar of another window of the process, opened with `titlebar`, reached by
    /// the same effect. It shows no wash yet.
    pub(crate) fn beside(&self, titlebar: crate::Titlebar) -> Self {
        Self::shows_none(self.effect.clone(), self.route.clone(), titlebar)
    }

    /// The same window's title bar for the surface of its next session, which knows what
    /// this one left on it.
    pub(crate) fn successor(&self) -> Self {
        Self {
            given: self.given,
            ..self.beside(self.titlebar)
        }
    }

    /// The title bar the window was opened with.
    pub(crate) fn opened_with(&mut self, titlebar: crate::Titlebar) {
        self.titlebar = titlebar;
    }

    /// Gives the bar what the frame being painted laid over the page: at once when the two
    /// go out together or the bar's wash is as strong already, and with the next frame
    /// otherwise. While that is a wash every painted frame gives it, also an unchanged one:
    /// `AppKit` moves its title above the wash when the appearance changes, and the next
    /// frame moves it back. A window without a wash makes no platform call.
    pub(crate) fn follow(
        &mut self,
        page: Option<Hsla>,
        surface: WeakEntity<Surface>,
        window: &Window,
    ) {
        let wash = shown(self.titlebar, page);
        // Only the strength waits. Another colour is another appearance, in which `AppKit`
        // draws its bar by now.
        if !differs(wash, self.given) || self.route.joined(window) {
            self.due = None;
            self.give(wash, window);
        } else if self.due.replace(Due { wash }).is_none() {
            window.on_next_frame(move |window, cx| {
                // A surface that is gone handed its bar on (`successor`).
                let _ = surface.update(cx, |surface, _| surface.titlebar_wash.settle(window));
            });
        }
    }

    /// Gives the bar the wash of the frame before this one, unless it has been given since.
    fn settle(&mut self, window: &Window) {
        if let Some(Due { wash }) = self.due.take() {
            self.give(wash, window);
        }
    }

    fn give(&mut self, wash: Option<Hsla>, window: &Window) {
        if wash.is_some() || self.given.is_some() {
            (self.effect)(window, wash);
            self.given = wash;
        }
    }

    /// Whether a page washed with `page` changes what the bar shows.
    pub(crate) fn changes_with(&self, page: Option<Hsla>) -> bool {
        differs(shown(self.titlebar, page), self.given)
    }

    /// Has the frame just drawn, but not presented yet, go out together with the wash it
    /// owes the bar, if it owes one.
    pub(crate) fn present(&self, window: &Window) {
        if self.due.is_some() {
            self.route.ask(window);
        }
    }

    /// Asks for the next frame of a fade, as `Window::request_animation_frame` does for
    /// `surface`, but has it drawn together with the bar. Where GPUI holds frames apart the
    /// display link draws it, and the bar follows one frame later.
    pub(crate) fn next_frame(&mut self, surface: WeakEntity<Surface>, window: &Window, cx: &App) {
        if self.refused
            || self.titlebar != crate::Titlebar::Standard
            || self.route.holds_back(window, cx)
        {
            window.request_animation_frame();
        } else if !self.asked {
            self.asked = true;
            let route = self.route.clone();
            // The display link's next update, which draws nothing unless the surface is
            // dirty for another reason: it paces the fade.
            window.on_next_frame(move |window, cx| {
                if route.joined(window) || !route.ask(window) {
                    return draw_next(&surface, true, cx);
                }
                // Run by the frame `AppKit` asks for as this turn ends. If none came, or GPUI
                // put it off, the link's next update runs it, so the fade goes on.
                window.on_next_frame(move |window, cx| {
                    draw_next(&surface, route.joined(window), cx);
                });
            });
        }
    }

    /// Ends what was learnt about the fade that is over.
    pub(crate) fn rest(&mut self) {
        self.refused = false;
    }
}

/// Has `surface` draw in the frame this runs in, which is `joined` or not.
fn draw_next(surface: &WeakEntity<Surface>, joined: bool, cx: &mut App) {
    // Without its surface there is nothing to fade.
    let _ = surface.update(cx, |surface, cx| {
        surface.titlebar_wash.asked = false;
        surface.titlebar_wash.refused |= !joined;
        cx.notify();
    });
}

/// Whether one wash covers more of what lies below it than the other.
fn differs(one: Option<Hsla>, other: Option<Hsla>) -> bool {
    let strength = |wash: Option<Hsla>| wash.map_or(0.0, |wash| wash.a);
    // The sum of two washes depends on their order in its last digits. A quarter of a level
    // is nothing to see.
    (strength(one) - strength(other)).abs() > 1e-3
}

impl Surface {
    /// Called after the session's state changed outside a frame: when that changes the
    /// window's wash at one stroke (Reduce Motion, the end of an exit, a sheet taken away,
    /// the notice of a stopped app), the frame that shows it is drawn as this turn ends,
    /// together with the title bar. Asks for nothing when the wash stays.
    pub(crate) fn draw_with_bar(&self, cx: &mut App) {
        if !self.titlebar_wash.changes_with(self.standing_wash(cx)) {
            return;
        }
        let (route, window) = (self.titlebar_wash.route.clone(), self.window);
        // The caller may hold the window. One that has closed needs no frame.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| route.ask(window));
        });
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
