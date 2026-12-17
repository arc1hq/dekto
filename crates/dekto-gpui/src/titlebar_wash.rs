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
//!
//! # The view is there before the frame (hue-15)
//!
//! A frame in the transaction is drawn while Core Animation commits it, when `AppKit` may be
//! past drawing its views. So such a frame only ever changes how much an existing view covers:
//!
//! - the view is put in the bar, covering nothing, before the frame is asked for
//!   ([`TitlebarWash::seat`]), and only when a wash is about to come. `AppKit` then draws it
//!   as the turn ends, before the frame;
//! - a wash that ends covers nothing from that frame on, and its view leaves the bar in a
//!   later turn of the main thread ([`TitlebarWash::leave`]), which draws no frame for it.

use crate::application::Surface;
use gpui::{App, Context, Hsla, WeakEntity, Window};
use std::rc::Rc;

/// Lays a wash over a window's native title bar, or takes it away for `None`. A wash of alpha
/// 0 puts its view there, with nothing to see. Told the same thing again it only mends what
/// the platform changed, so it may run every frame.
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
    /// What the bar shows. With an alpha of 0 its view is there and covers nothing.
    given: Option<Hsla>,
    /// The wash of a frame that went out by itself, which the bar is given one frame later.
    due: Option<Due>,
    /// The view that covers nothing leaves the bar in a later turn, unless it is needed by
    /// then.
    leaving: bool,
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
            leaving: false,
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
        cx: &App,
    ) {
        let wash = shown(self.titlebar, page);
        // Only the strength waits. Another colour is another appearance, in which `AppKit`
        // draws its bar by now.
        if !differs(wash, self.given) || self.route.joined(window) {
            self.due = None;
            self.give(wash, surface, window, cx);
        } else {
            // The frame that gives it may be one in the transaction.
            self.seat(page, window);
            if self.due.replace(Due { wash }).is_none() {
                window.on_next_frame(move |window, cx| {
                    let bar = surface.clone();
                    // A surface that is gone handed its bar on (`successor`).
                    let _ = surface.update(cx, |surface, cx| {
                        surface.titlebar_wash.settle(bar, window, cx);
                    });
                });
            }
        }
    }

    /// Gives the bar the wash of the frame before this one, unless it has been given since.
    fn settle(&mut self, surface: WeakEntity<Surface>, window: &Window, cx: &App) {
        if let Some(Due { wash }) = self.due.take() {
            self.give(wash, surface, window, cx);
        }
    }

    /// Has the bar show `wash`. In the transaction the view of a wash that ends stays for now
    /// and covers nothing, so that no frame there takes a view away.
    fn give(
        &mut self,
        wash: Option<Hsla>,
        surface: WeakEntity<Surface>,
        window: &Window,
        cx: &App,
    ) {
        match (wash, self.given) {
            (None, None) => {}
            // A frame that asked for the view may still be on its way.
            (None, Some(last)) if last.a <= 0.0 => self.leave(surface, window, cx),
            (None, Some(last)) if self.route.joined(window) => {
                self.show(Some(last.alpha(0.0)), window);
                self.leave(surface, window, cx);
            }
            _ => self.show(wash, window),
        }
    }

    fn show(&mut self, wash: Option<Hsla>, window: &Window) {
        (self.effect)(window, wash);
        self.given = wash;
        self.leaving = false;
    }

    /// Puts the view of a wash like `page` in the bar, in its colour, before a frame that will
    /// show it. The bar looks as it did. Makes no platform call when the view is
    /// there in that colour, or when the bar shows no wash of its page. Not for use in a frame
    /// that is in the transaction.
    fn seat(&mut self, page: Option<Hsla>, window: &Window) {
        let Some(wash) = shown(self.titlebar, page) else {
            return;
        };
        self.leaving = false;
        let covers = self.given.map_or(0.0, |given| given.a);
        if self.given != Some(wash.alpha(covers)) {
            self.show(Some(wash.alpha(covers)), window);
        }
    }

    /// Takes the view that covers nothing out of the bar in a later turn, which is never in
    /// the transaction, unless it is put there again or covers something by then. Asks for no
    /// frame.
    fn leave(&mut self, surface: WeakEntity<Surface>, window: &Window, cx: &App) {
        if std::mem::replace(&mut self.leaving, true) {
            return;
        }
        let window = window.window_handle();
        cx.spawn(async move |cx| {
            // A window that has closed has no bar. A surface that is gone handed its bar on,
            // and the next one's frames take the view away.
            let _ = window.update(cx, |_, window, cx| {
                surface.update(cx, |surface, _| {
                    if surface.titlebar_wash.leaving {
                        surface.titlebar_wash.show(None, window);
                    }
                })
            });
        })
        .detach();
    }

    /// Whether a page washed with `page` changes what the bar shows.
    pub(crate) fn changes_with(&self, page: Option<Hsla>) -> bool {
        differs(shown(self.titlebar, page), self.given)
    }

    /// Has the frame just drawn, but not presented yet, go out together with the wash it
    /// owes the bar, if it owes one, or with the look of a standard bar that `turns` from
    /// Light to Dark or back in this turn.
    pub(crate) fn present(&self, turns: bool, window: &Window) {
        if self.due.is_some() || (turns && self.titlebar == crate::Titlebar::Standard) {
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
                let joined = route.joined(window);
                if !joined {
                    // Without its surface there is nothing to fade.
                    let _ = surface.update(cx, |surface, _| {
                        let wash = surface.renderer.selection_colors().sheet_backdrop;
                        surface.titlebar_wash.seat(Some(wash), window);
                    });
                }
                if joined || !route.ask(window) {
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
    /// together with the title bar, which has the view for it by then. Asks for nothing when
    /// the wash stays.
    pub(crate) fn draw_with_bar(&self, cx: &mut Context<Self>) {
        if !self.titlebar_wash.changes_with(self.standing_wash(cx)) {
            return;
        }
        let (route, window) = (self.titlebar_wash.route.clone(), self.window);
        let surface = cx.weak_entity();
        // The caller may hold the window. One that has closed needs no frame.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                // A surface that is gone has handed its bar on.
                let _ = surface.update(cx, |surface, cx| {
                    let wash = surface.standing_wash(cx);
                    surface.titlebar_wash.seat(wash, window);
                });
                route.ask(window)
            });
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
