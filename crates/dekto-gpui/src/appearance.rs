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

/// What the running session forces; absent until a session forces one.
struct Forced(Option<WindowAppearance>);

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
/// request equal to what is forced does nothing. While the window shows a replaced
/// session's last frame, nothing re-resolves: the next surface resolves when it is shown.
pub(crate) fn apply(window: WindowHandle<Surface>, scheme: Option<ColorScheme>, cx: &mut App) {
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

/// The sending end of one session's lane, which its handles share: the newest request
/// and a one-slot wake.
#[derive(Clone)]
pub(crate) struct Requests {
    newest: Arc<AtomicU8>,
    wake: async_channel::Sender<()>,
}

/// The main thread's end of one session's lane.
pub(crate) struct Receiver {
    newest: Arc<AtomicU8>,
    wake: async_channel::Receiver<()>,
}

/// A connected lane whose newest request follows the system.
pub(crate) fn lane() -> (Requests, Receiver) {
    let newest = Arc::new(AtomicU8::new(Encoded::of(None).0));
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
        self.newest.store(Encoded::of(scheme).0, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

impl Receiver {
    /// Applies each newest request to `window` as it arrives, until the lane closes or
    /// the task is dropped with its session.
    pub(crate) async fn run(self, window: WindowHandle<Surface>, cx: &mut AsyncApp) {
        while self.wake.recv().await.is_ok() {
            let scheme = Encoded(self.newest.load(Ordering::Acquire)).scheme();
            cx.update(|cx| apply(window, scheme, cx));
        }
    }
}
