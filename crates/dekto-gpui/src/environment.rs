//! Constant-space native environment sampling, independent of rendering and JS.
use crate::application::Surface;
use dekto_core::{EnvironmentError, EnvironmentSnapshot, Locale, NodeId, WindowDimensions};
use gpui::{AnyWindowHandle, App, Context, Entity, WeakEntity, Window, WindowAppearance};
use std::{
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(100);

/// Samples the window, whose appearance is `appearance` ([`crate::appearance::effective`]).
/// The locale is the one last captured, shared rather than read again: bounds and
/// appearance samples never touch Foundation.
pub(crate) fn capture(
    root: NodeId,
    window: &Window,
    appearance: WindowAppearance,
    titlebar: crate::Titlebar,
    locale: &Arc<Locale>,
) -> EnvironmentSnapshot {
    let viewport = window.viewport_size();
    EnvironmentSnapshot {
        root,
        revision: 0,
        color_scheme: Some(crate::appearance::scheme(appearance)),
        titlebar: titlebar_metrics(
            titlebar,
            window.is_fullscreen(),
            if matches!(titlebar, crate::Titlebar::Transparent { .. }) && !window.is_fullscreen() {
                native_button_frames(window)
            } else {
                None
            },
        ),
        window: WindowDimensions {
            width: f64::from(f32::from(viewport.width)),
            height: f64::from(f32::from(viewport.height)),
            scale: f64::from(window.scale_factor()),
            font_scale: 1.0,
        },
        locale: locale.clone(),
    }
}

pub(crate) struct State {
    pub(crate) published: EnvironmentSnapshot,
    latest: EnvironmentSnapshot,
    last_publish: Instant,
    pub(crate) deadline: Option<Instant>,
    invalid: bool,
    exhausted: bool,
}

impl State {
    pub(crate) fn new(
        initial: EnvironmentSnapshot,
        now: Instant,
    ) -> Result<Self, EnvironmentError> {
        initial.validate(&[initial.root])?;
        Ok(Self {
            latest: initial.clone(),
            published: initial,
            last_publish: now,
            deadline: None,
            invalid: false,
            exhausted: false,
        })
    }

    pub(crate) fn sample(&mut self, mut sample: EnvironmentSnapshot) -> Option<EnvironmentError> {
        sample.revision = self.published.revision;
        if let Err(error) = sample.validate(&[self.published.root]) {
            let diagnostic = (!self.invalid).then_some(error);
            self.invalid = true;
            return diagnostic;
        }
        self.invalid = false;
        self.latest = sample;
        self.deadline = (self.latest != self.published && !self.exhausted)
            .then_some(self.last_publish + INTERVAL);
        None
    }

    pub(crate) fn publish(
        &mut self,
        now: Instant,
    ) -> Result<Option<EnvironmentSnapshot>, EnvironmentError> {
        if self.deadline.is_none_or(|deadline| now < deadline) {
            return Ok(None);
        }
        self.deadline = None;
        match self.published.next_revision() {
            Ok(revision) => self.latest.revision = revision,
            Err(error) => {
                self.exhausted = true;
                return Err(error);
            }
        }
        self.published = self.latest.clone();
        self.last_publish = now;
        Ok(Some(self.published.clone()))
    }

    /// The locale later samples carry.
    pub(crate) fn locale(&self) -> &Arc<Locale> {
        &self.latest.locale
    }

    /// Adopts a fresh locale capture and makes the next [`State::publish`] at or after
    /// `now` publish at once, outside the bounds interval, even when no value changed:
    /// a time-zone change republishes so JS recomputes "today". Returns a diagnostic,
    /// and keeps the previous locale, if the result would not validate.
    pub(crate) fn replace_locale(
        &mut self,
        locale: Arc<Locale>,
        now: Instant,
    ) -> Option<EnvironmentError> {
        let mut candidate = self.latest.clone();
        candidate.locale = locale;
        if let Err(error) = candidate.validate(&[self.published.root]) {
            return Some(error);
        }
        self.latest = candidate;
        if !self.exhausted {
            self.deadline = Some(now);
        }
        None
    }
}

/// Where the locale comes from: its first capture, the system time zone it was read
/// under, and whether window activation reads both again.
pub(crate) struct NativeLocale {
    pub(crate) current: crate::locale::Captured,
    pub(crate) time_zone: String,
    pub(crate) live: bool,
}

impl NativeLocale {
    /// A fixed capture that never changes by itself; tests drive
    /// [`Surface::locale_sample`] and [`Surface::locale_changed`] directly.
    #[cfg(test)]
    pub(crate) fn fixed(current: crate::locale::Captured) -> Self {
        Self {
            current,
            time_zone: String::new(),
            live: false,
        }
    }

    /// The current user locale and system time zone, re-read on each activation.
    pub(crate) fn live() -> Self {
        Self {
            current: crate::locale::current(),
            time_zone: crate::locale::system_time_zone(),
            live: true,
        }
    }
}

pub(crate) struct Controller {
    pub(crate) state: State,
    titlebar: crate::Titlebar,
    callback: Rc<dyn Fn(EnvironmentSnapshot)>,
    diagnostic: Rc<dyn Fn(EnvironmentError)>,
    /// The main window's callback, for a window beside it that borrows its delivery: once
    /// it is gone, the session's delivery has ended and this window's ends too (mw-7).
    lender: Option<Weak<dyn Fn(EnvironmentSnapshot)>>,
    timer: Option<gpui::Task<()>>,
    armed: Option<Instant>,
    /// The fallback last reported, so an unchanged one is reported once.
    reported: Option<crate::locale::Fallback>,
    /// The system time zone the published locale was read under.
    time_zone: String,
    /// Re-reads the locale and time zone when the window becomes active: the main
    /// window itself, for its session; a window beside it, by asking the main window.
    locale_watch: Option<gpui::Subscription>,
    _subscriptions: [gpui::Subscription; 3],
}

impl Controller {
    fn report(&mut self, fallback: Option<crate::locale::Fallback>) {
        if fallback == self.reported {
            return;
        }
        for error in fallback.iter().flat_map(|fallback| &fallback.errors) {
            (self.diagnostic)(EnvironmentError::Locale(*error));
        }
        self.reported = fallback;
    }
}

/// A validated first sample of a session's window, taken before anything is installed.
pub(crate) struct FirstSample {
    state: State,
    titlebar: crate::Titlebar,
    locale: NativeLocale,
}

impl FirstSample {
    /// Samples `window` under [`crate::appearance::effective`] for a session whose root
    /// is `root`, at revision zero.
    ///
    /// # Errors
    /// Returns why the native sample is invalid.
    pub(crate) fn take(
        root: NodeId,
        window: &Window,
        cx: &gpui::App,
        titlebar: crate::Titlebar,
        locale: NativeLocale,
    ) -> Result<Self, EnvironmentError> {
        let appearance = crate::appearance::effective(cx);
        let now = cx.background_executor().now();
        let initial = capture(root, window, appearance, titlebar, &locale.current.locale);
        Ok(Self {
            state: State::new(initial, now)?,
            titlebar,
            locale,
        })
    }

    /// The sample, as the session receives it.
    pub(crate) fn snapshot(&self) -> &EnvironmentSnapshot {
        &self.state.published
    }
}

/// A window the session opened beside its main window, as its environment reaches it.
struct Beside {
    surface: WeakEntity<Surface>,
    window: AnyWindowHandle,
}

/// Where a window's snapshots and diagnostics go.
struct Delivery {
    callback: Rc<dyn Fn(EnvironmentSnapshot)>,
    diagnostic: Rc<dyn Fn(EnvironmentError)>,
    /// What a window beside the main window borrows from it; `None` for the main window.
    lender: Option<Lender>,
}

/// The main window a window beside it borrows its delivery and locale from.
struct Lender {
    callback: Weak<dyn Fn(EnvironmentSnapshot)>,
    main: WeakEntity<Surface>,
}

/// What a session's main window lends a window the session opens beside it (mw-7): its
/// delivery, held weakly so it ends with the main window's (a closed window, a rejected
/// batch, an ended or replaced session), and the locale it publishes, captured once for
/// the session.
pub(crate) struct Lent {
    callback: Weak<dyn Fn(EnvironmentSnapshot)>,
    diagnostic: Weak<dyn Fn(EnvironmentError)>,
    locale: Arc<Locale>,
    /// Whether the main window re-reads the locale when it becomes active; then a window
    /// beside it asks the main window to re-read when it becomes active.
    live: bool,
    main: WeakEntity<Surface>,
}

/// What a window opened beside `main`, a session's main window, borrows of its
/// environment: `None` while `main` follows none, and then the window follows none either.
pub(crate) fn lend(main: &Entity<Surface>, cx: &App) -> Option<Lent> {
    let controller = main.read(cx).environment.as_ref()?;
    Some(Lent {
        callback: Rc::downgrade(&controller.callback),
        diagnostic: Rc::downgrade(&controller.diagnostic),
        locale: controller.state.locale().clone(),
        live: controller.locale_watch.is_some(),
        main: main.downgrade(),
    })
}

impl Surface {
    pub(crate) fn install_environment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        callback: Rc<dyn Fn(EnvironmentSnapshot)>,
        diagnostic: Rc<dyn Fn(EnvironmentError)>,
        titlebar: crate::Titlebar,
        locale: NativeLocale,
    ) -> Result<EnvironmentSnapshot, EnvironmentError> {
        let first = FirstSample::take(self.root, window, cx, titlebar, locale)?;
        Ok(self.install_sampled(window, cx, callback, diagnostic, first))
    }

    /// Publishes `first`, taken for this surface's root and window, and follows the
    /// window from it on.
    pub(crate) fn install_sampled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        callback: Rc<dyn Fn(EnvironmentSnapshot)>,
        diagnostic: Rc<dyn Fn(EnvironmentError)>,
        first: FirstSample,
    ) -> EnvironmentSnapshot {
        let delivery = Delivery {
            callback,
            diagnostic,
            lender: None,
        };
        self.follow(window, cx, delivery, first)
    }

    /// Follows this window, which its session opened beside its main window, under its
    /// own root, with its own revisions and `titlebar`, and publishes its first sample at
    /// once (mw-7). Called as the window opens, after the commit that opened it applied,
    /// so JS already keeps a copy for the root. An invalid first sample is reported, and
    /// the window then follows nothing.
    pub(crate) fn install_beside(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        lent: Lent,
        titlebar: crate::Titlebar,
    ) {
        let Lent {
            callback,
            diagnostic,
            locale,
            live,
            main,
        } = lent;
        let lender = Lender {
            callback: callback.clone(),
            main,
        };
        let delivery = Delivery {
            callback: Rc::new(move |snapshot| {
                if let Some(callback) = callback.upgrade() {
                    callback(snapshot);
                }
            }),
            diagnostic: Rc::new(move |error| {
                if let Some(diagnostic) = diagnostic.upgrade() {
                    diagnostic(error);
                }
            }),
            lender: Some(lender),
        };
        let appearance = crate::appearance::effective(cx);
        let now = cx.background_executor().now();
        let initial = capture(self.root, window, appearance, titlebar, &locale);
        let state = match State::new(initial, now) {
            Ok(state) => state,
            Err(error) => return (delivery.diagnostic)(error),
        };
        let first = FirstSample {
            state,
            titlebar,
            locale: NativeLocale {
                current: crate::locale::Captured {
                    locale,
                    // The main window reports the session's locale fallbacks.
                    fallback: None,
                },
                time_zone: String::new(),
                live,
            },
        };
        let callback = delivery.callback.clone();
        callback(self.follow(window, cx, delivery, first));
    }

    /// Follows this window from `first` on, publishing through `delivery`; returns
    /// `first`'s snapshot.
    fn follow(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        delivery: Delivery,
        first: FirstSample,
    ) -> EnvironmentSnapshot {
        let FirstSample {
            state,
            titlebar,
            locale,
        } = first;
        let Delivery {
            callback,
            diagnostic,
            lender,
        } = delivery;
        let initial = state.published.clone();
        debug_assert_eq!(initial.root, self.root);
        if self.renderer.set_locale(&initial.locale) {
            cx.notify();
        }
        let bounds = cx.observe_window_bounds(window, |surface, window, cx| {
            surface.sample_environment(window, cx);
        });
        let appearance = cx.observe_window_appearance(window, |surface, window, cx| {
            surface.sample_environment(window, cx);
        });
        let surface = cx.weak_entity();
        let id = window.window_handle().window_id();
        let closed = cx.on_window_closed(move |cx, closed| {
            // Fires for every window; only this surface's own close ends its delivery.
            if closed == id {
                let _ = surface.update(cx, |surface, _| surface.environment = None);
            }
        });
        let main = lender.as_ref().map(|lender| lender.main.clone());
        let mut controller = Controller {
            state,
            titlebar,
            callback,
            diagnostic,
            lender: lender.map(|lender| lender.callback),
            timer: None,
            armed: None,
            reported: None,
            time_zone: locale.time_zone,
            // System Settings changes reach an app that is not frontmost, so the next
            // activation sees them. Observing Foundation's change notifications directly
            // needs `unsafe`, which this crate may not use.
            locale_watch: locale.live.then(|| match main {
                None => cx.observe_window_activation(window, |surface, window, cx| {
                    if window.is_window_active() {
                        surface.locale_sample(
                            crate::locale::current(),
                            crate::locale::system_time_zone(),
                            cx,
                        );
                    }
                }),
                // The main window re-reads for its whole session, this window included,
                // which is in an update now.
                Some(main) => cx.observe_window_activation(window, move |_, window, cx| {
                    if window.is_window_active() {
                        let main = main.clone();
                        cx.defer(move |cx| {
                            let _ = main.update(cx, |main, cx| {
                                main.locale_sample(
                                    crate::locale::current(),
                                    crate::locale::system_time_zone(),
                                    cx,
                                );
                            });
                        });
                    }
                }),
            }),
            _subscriptions: [bounds, appearance, closed],
        };
        controller.report(locale.current.fallback);
        self.environment = Some(controller);
        initial
    }

    /// Publishes what changed since the first sample was taken, if this surface did not
    /// follow its window from then on.
    pub(crate) fn resample(
        &mut self,
        window: &Window,
        locale: NativeLocale,
        cx: &mut Context<Self>,
    ) {
        self.locale_sample(locale.current, locale.time_zone, cx);
        self.sample_environment(window, cx);
    }

    /// Compares a fresh platform reading with the published one and, when the locale
    /// or the system time zone differs, publishes through [`Surface::locale_changed`].
    /// An unchanged reading publishes nothing.
    pub(crate) fn locale_sample(
        &mut self,
        captured: crate::locale::Captured,
        time_zone: String,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = &mut self.environment else {
            // The window closed before the activation callback ran.
            return;
        };
        if *captured.locale == **controller.state.locale() && time_zone == controller.time_zone {
            controller.report(captured.fallback);
            return;
        }
        controller.time_zone = time_zone;
        self.locale_changed(captured, cx);
    }

    /// Adopts a new locale capture and publishes a new environment revision at once,
    /// whether or not any value changed: [`Surface::locale_sample`] calls it for a
    /// time-zone change with an equal locale, so JS recomputes "today". Nothing here
    /// waits on JS.
    pub(crate) fn locale_changed(
        &mut self,
        captured: crate::locale::Captured,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = &mut self.environment else {
            // The window closed before this reading arrived.
            return;
        };
        controller.report(captured.fallback);
        self.adopt_locale(captured.locale.clone(), cx);
        // Every window of the session shows its main window's locale (mw-7).
        for beside in self.windows_beside(cx) {
            let _ = beside.surface.update(cx, |surface, cx| {
                surface.adopt_locale(captured.locale.clone(), cx);
            });
        }
    }

    fn adopt_locale(&mut self, locale: Arc<Locale>, cx: &mut Context<Self>) {
        let Some(controller) = &mut self.environment else {
            return;
        };
        let now = cx.background_executor().now();
        if let Some(error) = controller.state.replace_locale(locale, now) {
            (controller.diagnostic)(error);
        }
        self.flush_environment(cx);
    }

    /// The windows the session opened beside this one when this is its main window, else
    /// none. O(open windows).
    fn windows_beside(&self, cx: &App) -> Vec<Beside> {
        let core = self.core.read(cx);
        if core.root != self.root {
            return Vec::new();
        }
        core.windows
            .iter()
            .map(|open| Beside {
                surface: open.surface.clone(),
                window: open.window,
            })
            .collect()
    }

    /// Samples the window under [`crate::appearance::effective`] and publishes the
    /// sample when it is due.
    ///
    /// The appearance is the app's, not one window's: when the main window's sample finds
    /// it changed, every window beside it samples too (mw-7), so a forced appearance
    /// reaches each of them in the same turn.
    pub(crate) fn sample_environment(&mut self, window: &Window, cx: &mut Context<Self>) {
        let appearance = crate::appearance::effective(cx);
        let Some(controller) = &mut self.environment else {
            return;
        };
        let sample = capture(
            self.root,
            window,
            appearance,
            controller.titlebar,
            controller.state.locale(),
        );
        let restyled = sample.color_scheme != controller.state.latest.color_scheme;
        if let Some(error) = controller.state.sample(sample) {
            (controller.diagnostic)(error);
        }
        self.flush_environment(cx);
        if restyled {
            for beside in self.windows_beside(cx) {
                let _ = beside.window.update(cx, |_, window, cx| {
                    beside
                        .surface
                        .update(cx, |surface, cx| surface.sample_environment(window, cx))
                });
            }
        }
    }

    pub(crate) fn flush_environment(&mut self, cx: &mut Context<Self>) {
        let Some(controller) = &mut self.environment else {
            return;
        };
        if controller
            .lender
            .as_ref()
            .is_some_and(|lender| lender.strong_count() == 0)
        {
            // The session's delivery ended: this window publishes nothing more.
            self.environment = None;
            return;
        }
        let now = cx.background_executor().now();
        match controller.state.publish(now) {
            Ok(Some(snapshot)) => {
                if self.renderer.set_locale(&snapshot.locale) {
                    cx.notify();
                }
                (controller.callback)(snapshot);
            }
            Err(error) => (controller.diagnostic)(error),
            Ok(None) => {}
        }
        let deadline = controller.state.deadline;
        if deadline == controller.armed {
            return;
        }
        controller.timer = None;
        controller.armed = deadline;
        if let Some(deadline) = deadline {
            let timer = cx
                .background_executor()
                .timer(deadline.saturating_duration_since(now));
            controller.timer = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    if let Some(controller) = &mut surface.environment {
                        controller.timer = None;
                        controller.armed = None;
                    }
                    surface.flush_environment(cx);
                });
            }));
        }
    }
}

pub(crate) fn install(
    window: gpui::WindowHandle<Surface>,
    cx: &mut gpui::App,
    titlebar: crate::Titlebar,
    locale: NativeLocale,
    callback: Option<Box<dyn Fn(EnvironmentSnapshot)>>,
    diagnostic: Option<Box<dyn Fn(EnvironmentError)>>,
) -> Result<EnvironmentSnapshot, crate::RunError> {
    window
        .update(cx, |surface, window, cx| {
            surface.install_environment(
                window,
                cx,
                Rc::from(callback.unwrap_or_else(|| Box::new(|_| {}))),
                Rc::from(diagnostic.unwrap_or_else(|| Box::new(|_| {}))),
                titlebar,
                locale,
            )
        })
        .map_err(|error| crate::RunError::Window(error.into()))?
        .map_err(crate::RunError::Environment)
}

/// Window-relative horizontal button geometry, copied from live `NSView` frames.
#[derive(Clone, Copy)]
pub(crate) struct ButtonFrame {
    pub(crate) x: f64,
    pub(crate) width: f64,
}

/// Computes native leading space; missing controls and full screen reserve nothing.
pub(crate) fn titlebar_metrics(
    titlebar: crate::Titlebar,
    fullscreen: bool,
    frames: Option<[ButtonFrame; 3]>,
) -> dekto_core::Titlebar {
    match titlebar {
        crate::Titlebar::Standard => dekto_core::Titlebar::default(),
        crate::Titlebar::Transparent { height } => dekto_core::Titlebar {
            style: dekto_core::TitlebarStyle::Transparent,
            height: f64::from(height),
            leading: if fullscreen {
                0.0
            } else {
                frames.map_or(0.0, |frames| {
                    if frames.iter().any(|frame| {
                        !frame.x.is_finite()
                            || frame.x < 0.0
                            || !frame.width.is_finite()
                            || frame.width <= 0.0
                    }) {
                        return f64::NAN;
                    }
                    let [_, _, zoom] = frames;
                    // TL-0 measured the unified item gap as 8.5pt, independent of window width.
                    (zoom.x + zoom.width + 8.5).ceil()
                })
            },
        },
    }
}

/// Centres the `NSView` button frame, rather than its larger accessibility bounds.
pub(crate) fn traffic_light_y(height: f32, button_height: f32) -> f32 {
    (height - button_height) / 2.0
}

fn native_button_frames(window: &Window) -> Option<[ButtonFrame; 3]> {
    #[cfg(target_os = "macos")]
    {
        crate::appkit::traffic_light_frames(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        None
    }
}
