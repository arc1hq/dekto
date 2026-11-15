//! Constant-space native environment sampling, independent of rendering and JS.
use crate::application::Surface;
use gpui::{Context, Window, WindowAppearance};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use tansy_core::{ColorScheme, EnvironmentError, EnvironmentSnapshot, NodeId, WindowDimensions};

const INTERVAL: Duration = Duration::from_millis(100);

pub(crate) fn capture(
    root: NodeId,
    window: &Window,
    titlebar: crate::Titlebar,
) -> EnvironmentSnapshot {
    let viewport = window.viewport_size();
    EnvironmentSnapshot {
        root,
        revision: 0,
        color_scheme: Some(match window.appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
        }),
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
}

pub(crate) struct Controller {
    pub(crate) state: State,
    titlebar: crate::Titlebar,
    callback: Rc<dyn Fn(EnvironmentSnapshot)>,
    diagnostic: Rc<dyn Fn(EnvironmentError)>,
    timer: Option<gpui::Task<()>>,
    armed: Option<Instant>,
    _subscriptions: [gpui::Subscription; 3],
}

impl Surface {
    pub(crate) fn install_environment(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        callback: Rc<dyn Fn(EnvironmentSnapshot)>,
        diagnostic: Rc<dyn Fn(EnvironmentError)>,
        titlebar: crate::Titlebar,
    ) -> Result<EnvironmentSnapshot, EnvironmentError> {
        let initial = capture(self.root, window, titlebar);
        let state = State::new(initial.clone(), cx.background_executor().now())?;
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
        self.environment = Some(Controller {
            state,
            titlebar,
            callback,
            diagnostic,
            timer: None,
            armed: None,
            _subscriptions: [bounds, appearance, closed],
        });
        Ok(initial)
    }

    fn sample_environment(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(controller) = &mut self.environment {
            if let Some(error) =
                controller
                    .state
                    .sample(capture(self.root, window, controller.titlebar))
            {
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
            Ok(Some(snapshot)) => (controller.callback)(snapshot),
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
