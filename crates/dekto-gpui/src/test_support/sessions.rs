//! Runs [`crate::run_sessions`]'s wiring on a test window, so another crate's tests can
//! replace whole sessions in it without a platform window.
use super::activate;
use crate::{
    Options, ProcessHooks, RunError, Session, SessionSource,
    application::{Exit, environment::NativeLocale, install_shutdown},
    locale::Captured,
    quit_driver::QuitDriver,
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
/// platform: the same transport, callbacks, replacement, quit driver, exit and shutdown
/// hook. Nothing
/// runs between calls; [`Sessions::settle`] is the main thread's turn.
pub struct Sessions {
    context: VisualTestContext,
    process: Rc<Process>,
    /// Whether the platform was asked to quit.
    quitting: Rc<Cell<bool>>,
    stopped: bool,
    menu_effects: Rc<crate::app_menu::Recorded>,
    status_items: Rc<crate::status_item::recorded::Recorded>,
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
        let quits = QuitDriver::new(exit.clone(), &options.app_name);
        let menu_effects = Rc::new(crate::app_menu::Recorded::quitting(quits.clone()));
        let effects = menu_effects.clone();
        app.update(|cx| {
            crate::app_menu::develop::install(options.develop_menu.clone(), cx);
            crate::app_menu::install(cx, &options.app_name, effects)
        })?;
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
        // The slot only, with the production platform, as `run_process` makes it: the first
        // notification call takes the centre through its eligibility guard (NTF-1).
        app.update(|cx| crate::notifications::create(crate::notifications::native(), &options, cx));
        // On every platform, unlike `run_process`: the recorded effects and status items
        // stand for macOS's.
        let menu_bar_app = options.menu_bar_app.then(|| options.app_name.clone());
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
        app.update(|cx| {
            crate::main_window::install(window.into(), menu_bar_app, quits.clone(), cx);
        });
        // The status items belong to the process and outlive each session, as in
        // production.
        let status_items = Rc::new(crate::status_item::recorded::Recorded::default());
        let platform = status_items.clone();
        app.update(|cx| crate::status_item::install(|_| platform, window.into(), cx));
        let mut context = VisualTestContext::from_window(window.into(), &app);
        activate(&mut context);
        let process = Rc::new(Process {
            window,
            launch,
            exit,
            quits,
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
            menu_effects,
            status_items,
        })
    }

    /// The status items the running session's declarations show now, or the ones it
    /// took over, as the platform was told to show them.
    #[must_use]
    pub fn status_items(&self) -> Vec<super::StatusItemShown> {
        self.status_items.shown()
    }

    /// The platform calls the status items took since the previous call.
    pub fn take_status_calls(&mut self) -> Vec<super::StatusCall> {
        self.status_items.take_calls()
    }

    /// Chooses the status menu item tagged `tag`, as the person's click does, then
    /// settles. A choice that finds the queue full is dropped.
    pub fn select_status(&mut self, tag: super::StatusTag) {
        self.context.update(|_, cx| {
            cx.try_global::<crate::status_item::StatusBar>()
                .unwrap_or_else(|| unreachable!("Sessions::run installs the status bar"))
                .offer(tag.0);
        });
        self.settle();
    }

    /// The platform calls the default menu bar's app-level items and the status menus
    /// have made.
    #[must_use]
    pub fn menu_effects(&self) -> super::MenuEffects {
        self.menu_effects.counts()
    }

    /// Whether the main window is the active one.
    pub fn window_active(&mut self) -> bool {
        self.context.update(|window, _| window.is_window_active())
    }

    /// Deactivates the main window, as another app coming to the front does, unsettled: the
    /// app is not in front until it is activated.
    pub fn deactivate(&mut self) {
        self.menu_effects.in_front.set(false);
        self.context.deactivate_window();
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

    /// Runs the callbacks the main window queued for its next native frame, as
    /// [`super::Headless::next_frame`] does, and returns how many ran.
    pub fn next_frame(&mut self) -> usize {
        self.context.update(gpui::Window::simulate_next_frame)
    }

    /// The solid background the main window's latest frame draws for `node`, as
    /// [`super::Headless::painted_background`] reads it. Draws no frame of its own.
    pub fn painted_background(&mut self, node: NodeId) -> Option<dekto_core::Color> {
        self.process
            .window
            .update(&mut self.context.cx, |surface, window, _| {
                super::background(surface, node, window)
            })
            .ok()
            .flatten()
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

    /// Draws a frame, then returns what the strip over the running session's app says
    /// ([`crate::Handle::show_dev_notice`]); `None` when it drew none, or the window shows
    /// no session's own surface.
    pub fn dev_notice(&mut self) -> Option<String> {
        // The update's end draws the frame it made necessary.
        let notice = self
            .process
            .window
            .update(&mut self.context.cx, |surface, _, cx| {
                cx.notify();
                surface.dev_notice.clone()
            })
            .ok()??;
        self.context.debug_bounds(crate::dev_notice::STRIP)?;
        Some(notice.text().to_owned())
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

    /// Closes the window as the platform does once its close button was answered yes,
    /// unsettled: whatever the app's mode, nothing is asked.
    pub fn close_window(&mut self) {
        self.context.update(|window, _| window.remove_window());
    }

    /// Clicks the main window's close button, unsettled: the platform asks the window's
    /// close handler, and returns whether it may close. The test platform leaves a window
    /// that may close open: [`Sessions::close_window`] closes it.
    pub fn press_close_button(&mut self) -> bool {
        self.context.simulate_close()
    }

    /// Chooses Close Window, as its menu item and shortcut do with the main window key,
    /// then settles.
    pub fn choose_close_window(&mut self) {
        // A drawn frame registers the window's action listeners; the update's end draws
        // the frame it made necessary. A closed window has none to dispatch to.
        if self
            .process
            .window
            .update(&mut self.context.cx, |_, _, cx| cx.notify())
            .is_ok()
        {
            self.context.dispatch_action(crate::app_menu::CloseWindow);
        }
        self.settle();
    }

    /// Presses the shortcut `keys`, in the form `cmd-r`, in the active window; if the window
    /// does not take it, the menu item that shows it is chosen, as macOS does. Then settles.
    /// Returns the label of every item that shows it: more than one would be a fault of the bar.
    pub fn press_shortcut(&mut self, keys: &'static str) -> Vec<String> {
        let labels = self
            .context
            .cx
            .update(|cx| super::menu_keys::press(keys, cx));
        self.settle();
        labels
    }

    /// Chooses the menu item labelled `label`, as the person's click does, then settles.
    /// Returns false if the bar has none or shows it disabled.
    pub fn choose_menu_item(&mut self, label: &str) -> bool {
        let chosen = self
            .context
            .cx
            .update(|cx| super::menu_keys::choose(label, cx));
        self.settle();
        chosen
    }

    /// Opens the running app again, as Finder, Spotlight or Launchpad do while no window
    /// is visible, through the handler the process registers for that, then settles.
    pub fn reopen(&mut self) {
        // At app level, as the platform calls it: no window is being updated.
        self.context.cx.update(crate::main_window::reopen);
        self.settle();
    }

    /// The hides and shows of the main window, and each time the app gave the front back or
    /// returned, since the previous call, in order.
    pub fn take_main_window_calls(&mut self) -> Vec<super::MainWindowCall> {
        self.menu_effects.main_window.take()
    }
}
