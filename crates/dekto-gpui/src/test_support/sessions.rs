//! Runs [`crate::run_sessions`]'s wiring on a test window, so another crate's tests can
//! replace whole sessions in it without a platform window.
use super::activate;
use crate::{
    Options, ProcessHooks, RunError, Session, SessionSource,
    application::{Exit, environment::NativeLocale, install_shutdown},
    locale::Captured,
    session::{Launch, Platform, Process, RunResult, Submissions, Transport, serve},
};
use dekto_core::{NodeId, Tree};
use gpui::{TestAppContext, VisualTestContext};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// A process and its window as [`crate::run_sessions`] wires them, on GPUI's test
/// platform: the same transport, callbacks, replacement, exit and shutdown hook. Nothing
/// runs between calls; [`Sessions::settle`] is the main thread's turn.
pub struct Sessions {
    context: VisualTestContext,
    process: Rc<Process>,
    /// Whether the platform was asked to quit.
    quitting: Rc<Cell<bool>>,
    stopped: bool,
}

impl Sessions {
    /// Opens an active 640 × 480 window with `first` in it and serves `source`.
    ///
    /// # Errors
    /// Returns the failures [`crate::run_sessions`] reports before its first session is
    /// ready.
    pub fn run<T: 'static>(
        options: Options,
        first: Session,
        hooks: ProcessHooks,
        source: SessionSource<T>,
    ) -> Result<Self, RunError> {
        let Transport {
            root,
            tree,
            receiver,
            limiter,
            ends,
        } = Transport::new(&options.host_api_policy)?;
        let mut app = TestAppContext::single();
        // JS threads wake the window's tasks, as they do in production.
        app.executor().allow_parking();
        app.executor().forbid_parking();
        let submissions = Submissions::of(receiver);
        let result: RunResult = Rc::new(RefCell::new(Err(RunError::Startup)));
        if let Some(shutdown) = hooks.shutdown {
            app.update(|cx| install_shutdown(cx, submissions.clone(), result.clone(), shutdown));
        }
        let quitting = Rc::new(Cell::new(false));
        let quit = quitting.clone();
        let exit = Exit::new(Rc::new(move |_: &mut gpui::App| quit.set(true)));
        let effects = Rc::new(crate::app_menu::Recorded::default());
        app.update(|cx| crate::app_menu::install(cx, &options.app_name, effects))?;
        let platform = Platform {
            motion: || crate::motion::Preference::new(|| None),
            scroller: || crate::scroller::Preference::new(|| None),
            locale: || NativeLocale {
                current: Captured {
                    locale: Arc::new(dekto_core::Locale::en_us()),
                    fallback: None,
                },
                time_zone: String::new(),
                live: false,
            },
            presenter: crate::prompt::native(),
            panel: crate::file_dialog::native(),
        };
        let launch = Rc::new(Launch::new(options, platform));
        let (view, link) = first.split();
        let window = app.open_window(
            gpui::size(gpui::px(640.0), gpui::px(480.0)),
            |window, cx| {
                let clipboard = launch.clipboard(limiter);
                let mut surface = launch.surface(root, tree, clipboard, view, window, cx);
                surface.close_button_effect = Rc::new(|_, _| {});
                surface
            },
        );
        let mut context = VisualTestContext::from_window(window.into(), &app);
        activate(&mut context);
        let process = Rc::new(Process {
            window,
            launch,
            exit,
            submissions,
            result,
            live: RefCell::default(),
        });
        app.update(|cx| process.start(root, ends, link, cx))?;
        app.update(|cx| serve(&process, source, cx));
        if let Some(mark) = hooks.startup {
            app.update(|cx| {
                cx.spawn(async move |_| mark("foreground task entered"))
                    .detach();
            });
        }
        Ok(Self {
            context,
            process,
            quitting,
            stopped: false,
        })
    }

    /// Runs everything queued for the main thread, then, once a quit was asked for, the
    /// app's shutdown, whose hook may join the running session's JS thread.
    pub fn settle(&mut self) {
        self.context.run_until_parked();
        if self.quitting.get() && !self.stopped {
            self.stopped = true;
            self.context.cx.quit();
        }
    }

    /// Whether the app quit and its shutdown hook ran.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Reads the running session's tree; `None` once the window closed.
    pub fn inspect<R>(&mut self, read: impl FnOnce(&Tree) -> R) -> Option<R> {
        self.process
            .window
            .update(&mut self.context.cx, |surface, _, cx| {
                read(surface.tree(cx))
            })
            .ok()
    }

    /// Draws a frame, then clicks the centre of the bounds `node` was painted with.
    /// Returns false when the running session painted no `node`.
    pub fn click_node(&mut self, node: NodeId) -> bool {
        let window = self.process.window;
        let context = &mut self.context.cx;
        // The update's end draws the frame it made necessary.
        let drawn = window.update(context, |_, _, cx| cx.notify());
        let bounds = drawn.and_then(|()| {
            window.read_with(context, |surface, _| surface.renderer.painted_bounds(node))
        });
        let Ok(Some(bounds)) = bounds else {
            return false;
        };
        self.context
            .simulate_click(bounds.center(), gpui::Modifiers::default());
        true
    }

    /// Draws a frame, then returns where it drew the notice that the running session's
    /// app stopped ([`crate::Handle::show_stopped`]); `None` when it drew none, or the
    /// window shows no session's own surface.
    pub fn stop_notice(&mut self) -> Option<super::PaintedBounds> {
        // The update's end draws the frame it made necessary.
        self.process
            .window
            .update(&mut self.context.cx, |_, _, cx| cx.notify())
            .ok()?;
        let bounds = self.context.debug_bounds(crate::stopped::NOTICE)?;
        Some(super::PaintedBounds {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        })
    }

    /// Title and detail (empty when absent) of the oldest unanswered prompt, whichever
    /// session presented it: the test platform has no sheet a replacement could end.
    #[must_use]
    pub fn pending_alert(&self) -> Option<super::PendingAlert> {
        super::pending_alert(&self.context)
    }

    /// Answers the oldest unanswered prompt with the button labelled `label`, then
    /// settles.
    ///
    /// # Panics
    /// GPUI's test platform panics when no prompt is pending or no button has `label`.
    pub fn answer_alert(&mut self, label: &str) {
        self.context.simulate_prompt_answer(label);
        self.settle();
    }

    /// The text the platform clipboard holds.
    #[must_use]
    pub fn clipboard(&self) -> Option<String> {
        self.context.read_from_clipboard()?.text()
    }

    /// The scheme the window's appearance has now: what the running session forced
    /// ([`crate::Handle::set_color_scheme`]), else the platform's, which is Light on
    /// GPUI's test platform.
    #[must_use]
    pub fn color_scheme(&mut self) -> dekto_core::ColorScheme {
        let appearance = self
            .context
            .update(|_, cx| crate::appearance::effective(cx));
        crate::appearance::scheme(appearance)
    }

    /// Resizes the window through GPUI's platform resize path, unsettled.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.context
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
    }

    /// Advances the executor's fake clock, then settles.
    pub fn advance_clock(&mut self, milliseconds: u64) {
        self.context
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        self.settle();
    }

    /// Sets the window's display scale unchecked, so a test can make its environment
    /// invalid.
    pub fn set_scale(&mut self, scale: f32) {
        self.context
            .update(|window, _| window.set_scale_factor(scale));
    }

    /// Closes the window as its close button does, unsettled.
    pub fn close_window(&mut self) {
        self.context.update(|window, _| window.remove_window());
    }
}
