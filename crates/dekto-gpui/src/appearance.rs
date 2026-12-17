//! The app's own appearance (`Appearance.setColorScheme`): what the running session forces,
//! the effective appearance every per-appearance reader resolves with, and the lane that
//! carries a session's newest request to the main thread without waiting.
//!
//! GPUI's `App::set_window_appearance` sets the platform's app-wide appearance
//! (`NSApplication.appearance` on macOS, nothing elsewhere), and GPUI refreshes a window's
//! cached `Window::appearance` only in a task after the platform's change notice. So the
//! renderer reads [`effective`]: the forced appearance while one is forced, else the
//! platform's live app-wide value, which the window inherits (GPUI sets none per window).
//! A forced appearance then reaches the environment snapshot, the resolved system colours
//! and the tooltip palette in the same main-thread turn, on every platform, and the
//! platform's own notice, where one follows, finds nothing changed.

use crate::application::Surface;
use dekto_core::ColorScheme;
use gpui::{App, AsyncApp, Context, Window, WindowAppearance, WindowHandle};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

/// What the session on the screen forces; absent until a session forces one. Set only when
/// the platform is told.
pub(crate) struct Forced(Option<WindowAppearance>);

impl gpui::Global for Forced {}

/// The appearance windows have now: the forced one, else the platform's.
pub(crate) fn effective(cx: &App) -> WindowAppearance {
    match cx.try_global::<Forced>() {
        Some(Forced(Some(forced))) => *forced,
        _ => cx.window_appearance(),
    }
}

/// Forces `appearance`, or follows the platform again for `None`, and returns what was
/// forced before. The platform is told only when it changes. Readers do not re-resolve
/// here; [`Surface::follow_appearance`] does.
pub(crate) fn force(
    cx: &mut App,
    appearance: Option<WindowAppearance>,
) -> Option<WindowAppearance> {
    let previous = cx.try_global::<Forced>().and_then(|Forced(forced)| *forced);
    if previous != appearance {
        cx.set_global(Forced(appearance));
        cx.set_window_appearance(appearance);
    }
    previous
}

/// Runs `read` while the app follows the system, and then forces again what was forced, in
/// the one call: nothing is drawn in between. Where nothing is forced the platform is told
/// nothing.
pub(crate) fn as_system<R>(cx: &mut App, read: impl FnOnce(&mut App) -> R) -> R {
    let forced = force(cx, None);
    let result = read(cx);
    force(cx, forced);
    result
}

/// The scheme an appearance is, as JS names it.
pub(crate) fn scheme(appearance: WindowAppearance) -> ColorScheme {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
    }
}

/// The appearance a scheme forces.
fn forced(scheme: Option<ColorScheme>) -> Option<WindowAppearance> {
    scheme.map(|scheme| match scheme {
        ColorScheme::Light => WindowAppearance::Light,
        ColorScheme::Dark => WindowAppearance::Dark,
    })
}

/// Applies a session's request on the main thread: forces it, then re-resolves what
/// `window`'s surface reads per appearance, as a platform appearance change does. A
/// request equal to what is forced does nothing. Nor does one of a session whose surface
/// does not exist yet: the window keeps the look of the frame it shows, and
/// [`Newest::begin`] takes the request when the session is shown (hue-15).
pub(crate) fn apply(window: WindowHandle<Surface>, scheme: Option<ColorScheme>, cx: &mut App) {
    if window.entity(cx).is_err() {
        return;
    }
    let appearance = forced(scheme);
    if force(cx, appearance) == appearance {
        return;
    }
    let _ = window.update(cx, |surface, window, cx| {
        surface.follow_appearance(window, cx);
    });
}

impl Surface {
    /// Re-resolves the environment sample, the system colours and the tooltip palette
    /// under [`effective`]; each publishes or redraws only what changed.
    pub(crate) fn follow_appearance(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.sample_environment(window, cx);
        self.refresh_selection_colors(window, cx);
    }
}

/// [`Option<ColorScheme>`] in one byte, so a request is stored without a lock.
#[derive(Clone, Copy)]
struct Encoded(u8);

impl Encoded {
    const SYSTEM: u8 = 0;
    const LIGHT: u8 = 1;
    const DARK: u8 = 2;

    fn of(scheme: Option<ColorScheme>) -> Self {
        Self(match scheme {
            None => Self::SYSTEM,
            Some(ColorScheme::Light) => Self::LIGHT,
            Some(ColorScheme::Dark) => Self::DARK,
        })
    }

    fn scheme(self) -> Option<ColorScheme> {
        match self.0 {
            Self::SYSTEM => None,
            Self::LIGHT => Some(ColorScheme::Light),
            Self::DARK => Some(ColorScheme::Dark),
            _ => unreachable!("only Encoded::of writes a request"),
        }
    }
}

/// What one session asked for last, which follows the system until it asks.
#[derive(Clone)]
pub(crate) struct Newest(Arc<AtomicU8>);

impl Newest {
    fn scheme(&self) -> Option<ColorScheme> {
        Encoded(self.0.load(Ordering::Acquire)).scheme()
    }

    /// Ends what the session before forced and forces what this one asked for so far, as it
    /// is about to be shown. Returns whether that changes the look. Equal requests of the two
    /// tell the platform nothing.
    pub(crate) fn begin(&self, cx: &mut App) -> bool {
        let before = scheme(effective(cx));
        force(cx, forced(self.scheme()));
        scheme(effective(cx)) != before
    }
}

/// The sending end of one session's lane, which its handles share: the newest request
/// and a one-slot wake.
#[derive(Clone)]
pub(crate) struct Requests {
    newest: Newest,
    wake: async_channel::Sender<()>,
}

/// The main thread's end of one session's lane.
pub(crate) struct Receiver {
    pub(crate) newest: Newest,
    wake: async_channel::Receiver<()>,
}

/// A connected lane whose newest request follows the system.
pub(crate) fn lane() -> (Requests, Receiver) {
    let newest = Newest(Arc::new(AtomicU8::new(Encoded::of(None).0)));
    let (wake, woken) = async_channel::bounded(1);
    (
        Requests {
            newest: newest.clone(),
            wake,
        },
        Receiver {
            newest,
            wake: woken,
        },
    )
}

impl Requests {
    /// Makes `scheme` the newest request and wakes the main thread, without waiting: a
    /// wake already pending will read it, and a closed lane (its session replaced, its
    /// window gone) drops it.
    pub(crate) fn post(&self, scheme: Option<ColorScheme>) {
        self.newest
            .0
            .store(Encoded::of(scheme).0, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

impl Receiver {
    /// Applies each newest request to `window` as it arrives, until the lane closes or
    /// the task is dropped with its session.
    pub(crate) async fn run(self, window: WindowHandle<Surface>, cx: &mut AsyncApp) {
        while self.wake.recv().await.is_ok() {
            cx.update(|cx| apply(window, self.newest.scheme(), cx));
        }
    }
}
