//! Constant-space native environment sampling, independent of rendering and JS.
use crate::application::Surface;
use gpui::{Context, Window, WindowAppearance};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use tansy_core::{EnvironmentError, EnvironmentSnapshot, Locale, NodeId, WindowDimensions};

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
    timer: Option<gpui::Task<()>>,
    armed: Option<Instant>,
    /// The fallback last reported, so an unchanged one is reported once.
    reported: Option<crate::locale::Fallback>,
    /// The system time zone the published locale was read under.
    time_zone: String,
    /// Re-reads the locale and time zone when the window becomes active.
    _locale_watch: Option<gpui::Subscription>,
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
        let FirstSample {
            state,
            titlebar,
            locale,
        } = first;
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
        let mut controller = Controller {
            state,
            titlebar,
            callback,
            diagnostic,
            timer: None,
            armed: None,
            reported: None,
            time_zone: locale.time_zone,
            _locale_watch: locale.live.then(|| {
                // System Settings changes reach an app that is not frontmost, so the
                // next activation sees them. Observing Foundation's change
                // notifications directly needs `unsafe`, which this crate may not use.
                cx.observe_window_activation(window, |surface, window, cx| {
                    if window.is_window_active() {
                        surface.locale_sample(
                            crate::locale::current(),
                            crate::locale::system_time_zone(),
                            cx,
                        );
                    }
                })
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
        let now = cx.background_executor().now();
        if let Some(error) = controller.state.replace_locale(captured.locale, now) {
            (controller.diagnostic)(error);
        }
        self.flush_environment(cx);
    }

    /// Samples the window under [`crate::appearance::effective`] and publishes the
    /// sample when it is due.
    pub(crate) fn sample_environment(&mut self, window: &Window, cx: &mut Context<Self>) {
        let appearance = crate::appearance::effective(cx);
        if let Some(controller) = &mut self.environment {
            let sample = capture(
                self.root,
                window,
                appearance,
                controller.titlebar,
                controller.state.locale(),
            );
            if let Some(error) = controller.state.sample(sample) {
                (controller.diagnostic)(error);
            }
            self.flush_environment(cx);
        }
    }

    pub(crate) fn flush_environment(&mut self, cx: &mut Context<Self>) {
        let Some(controller) = &mut self.environment else {
            return;
        };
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
) -> tansy_core::Titlebar {
    match titlebar {
        crate::Titlebar::Standard => tansy_core::Titlebar::default(),
        crate::Titlebar::Transparent { height } => tansy_core::Titlebar {
            style: tansy_core::TitlebarStyle::Transparent,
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
