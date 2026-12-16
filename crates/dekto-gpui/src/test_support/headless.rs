//! Optional deterministic harness for measuring protocol-driven render passes.
pub(crate) mod menu_keys;
mod sessions;

use super::{Command, Handle, application::Surface};
use dekto_core::{NodeId, Tree};
use gpui::{TestAppContext, TestDispatcher, VisualTestContext};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

pub use crate::status_item::recorded::{
    StatusCall, StatusImage, StatusItemShown, StatusRow, StatusTag, UNKNOWN_SYMBOL_PREFIX,
};
pub use sessions::Sessions;

/// Makes a test window key through the platform path and delivers the change before it
/// returns, so the activation lands here and not at an arbitrary later park. GPUI's
/// test window opens inactive and its surface starts that way. Delivering an activation
/// re-reads the platform's scale (GPUI `Window::bounds_changed`); a scale the caller
/// set on the window before this call is put back, so it stands as if no activation
/// had happened.
pub(crate) fn activate(context: &mut VisualTestContext) {
    let scale = context.update(|window, _| window.scale_factor());
    context.update(|window, _| window.activate_window());
    context.run_until_parked();
    let reset = context.update(|window, _| window.scale_factor().to_bits() != scale.to_bits());
    if reset {
        context.update(|window, _| window.set_scale_factor(scale));
        context.run_until_parked();
    }
}

/// [`Headless::painted_background`] of `node` in the frame `window` drew last for `surface`.
fn background(surface: &Surface, node: NodeId, window: &gpui::Window) -> Option<dekto_core::Color> {
    let bounds = surface
        .renderer
        .painted_bounds(node)?
        .scale(window.scale_factor());
    let quad = window
        .painted_quads()
        .into_iter()
        .find(|quad| quad.bounds == bounds && quad.border_widths == gpui::Edges::default())?;
    let rgba = gpui::Rgba::from(quad.background.as_solid()?);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "channels are in 0..=1, so the rounded products fit in u8"
    )]
    let channel = |value: f32| (value * 255.0).round() as u8;
    Some(dekto_core::Color::from([
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b),
        channel(rgba.a),
    ]))
}

/// Why a headless session could not take or select one of its windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WindowError {
    /// No platform window of the session draws this node: it is not a window root a
    /// commit opened, or its window closed.
    #[error("node {0:?} is not an open window root")]
    NotWindowRoot(NodeId),
    /// A window of the session already draws this root.
    #[error("a window already draws root {0:?}")]
    AlreadyOpen(NodeId),
    /// No window of the session draws this root.
    #[error("no window draws root {0:?}")]
    Unknown(NodeId),
}

/// One window of a headless session: the root it draws, its surface and its test context.
struct SessionWindow {
    root: NodeId,
    view: gpui::Entity<Surface>,
    context: VisualTestContext,
}

/// Failures from a single nonblocking headless commit application.
#[derive(Debug, thiserror::Error)]
pub enum ApplyNextError {
    /// No commit is queued yet.
    #[error("commit queue is empty")]
    Empty,
    /// The transport closed with no remaining commits.
    #[error("commit transport is closed")]
    Closed,
    /// The atomic commit was rejected.
    #[error(transparent)]
    Rejected(#[from] dekto_core::ApplyError),
}

/// Failures from applying a commit and selecting estimated extents for one list.
#[derive(Debug, thiserror::Error)]
pub enum EstimatedApplyError {
    /// The commit could not be taken or was rejected; no list mode changed.
    #[error(transparent)]
    Apply(#[from] ApplyNextError),
    /// The estimate is not finite, positive and at most `dekto_core::MAX_MAGNITUDE`;
    /// no commit was taken.
    #[error("estimate {0} is not a finite positive extent")]
    Estimate(f64),
    /// The commit applied, but `0` names no list, so its frame stayed fixed.
    #[error("node {0:?} is not a list")]
    NotList(NodeId),
}

/// A list's measurement window after the latest frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListWindow {
    /// Whether the list takes its extents from intrinsic row measurement.
    pub estimated: bool,
    /// Rows whose extent is a valid measurement; zero for a fixed list.
    pub measured: usize,
    /// Row islands realized in the window: ready rows the latest frame placed.
    pub realized: usize,
    /// Rows the viewport-first cursor visits at the current offset, at most 512;
    /// zero for a fixed list.
    pub candidates: usize,
    /// Intrinsic row computations this surface has completed, across all lists.
    pub computations: u64,
}

/// Benchmark-only work counters; query totals are cumulative on the calling thread.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default)]
pub struct StickyWork {
    /// Sticky selections, including selections yielding no displayed header.
    pub selections: usize,
    /// Largest comparison count of a single sticky placement selection since the last read.
    pub max_comparisons: usize,
    /// Mounted-index prefix queries (not logical chunk traversal steps).
    pub prefix_walks: usize,
    /// Logical-row prefix queries, including unknown rows.
    pub logical_prefix_queries: usize,
    /// Intrinsic computations in the latest surface frame.
    pub computations: usize,
    /// Largest per-list admission in the latest surface frame.
    pub admitted: usize,
}

/// Cumulative renderer work since the window was created, for benchmark gates.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderWork {
    /// Nodes whose layout style was converted for Taffy.
    pub styled: u64,
    /// Taffy writes that dirty layout: changed styles, child lists and text leaves.
    pub layout_writes: u64,
    /// Taffy measure callbacks for text leaves.
    pub measures: u64,
    /// Calls into GPUI's text shaper, date-field lines included.
    pub shapes: u64,
    /// Nodes visited by paint passes.
    pub painted: u64,
    /// Child subtree extents read by culled paint: binary-search probes, order checks
    /// and the per-child clip test.
    pub extent_reads: u64,
    /// Extra root computes toolbar overflow decisions spent.
    pub toolbar_computes: u64,
}

/// Per-decision placement work, separate from ordinary layout selections.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Default)]
pub struct RevealCounts {
    /// Reveal decisions completed on this thread, including metadata-free decisions.
    pub decisions: usize,
    /// Most placements in any single reveal since the previous read; excludes layout.
    pub maximum: usize,
}

#[cfg(feature = "test-support")]
thread_local! {
    static REVEAL_COUNTS: std::cell::Cell<RevealCounts> = const {
        std::cell::Cell::new(RevealCounts { decisions: 0, maximum: 0 })
    };
}

/// Counts actual placement calls inside one reveal, including early-return paths.
#[cfg(feature = "test-support")]
#[derive(Default)]
pub(crate) struct RevealWork(std::cell::Cell<usize>);

#[cfg(feature = "test-support")]
impl RevealWork {
    pub(crate) fn placement(&self) {
        self.0.set(self.0.get() + 1);
    }
}

#[cfg(feature = "test-support")]
impl Drop for RevealWork {
    fn drop(&mut self) {
        REVEAL_COUNTS.with(|work| {
            let counts = work.get();
            work.set(RevealCounts {
                decisions: counts.decisions + 1,
                maximum: counts.maximum.max(self.0.get()),
            });
        });
    }
}

/// Cumulative table work, read without walking cells or changing renderer state.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableWork {
    /// Headers read by the mirror.
    pub mirrors: u64,
    /// Cells queued for restyle by changed column geometry.
    pub cell_restyles: u64,
    /// Active cell style conversions.
    pub cell_styles: u64,
    /// Children inspected during table commits.
    pub commit_reads: u64,
}

/// Scroll position of a container, in logical points from the top-left of its content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollOffset {
    /// Horizontal offset.
    pub x: f32,
    /// Vertical offset.
    pub y: f32,
}

/// Exact native logical scroll position, including subpixel offsets in long lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreciseScrollOffset {
    /// Horizontal logical offset.
    pub x: f64,
    /// Vertical logical offset.
    pub y: f64,
}

/// Logical-point rectangle a node was painted with, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintedBounds {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl PaintedBounds {
    /// The centre point, `(x, y)`.
    #[must_use]
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Invalid display scale supplied to the optional headless harness.
#[cfg(feature = "test-support")]
#[derive(Debug, thiserror::Error)]
#[error("headless display scale must be finite and positive")]
pub struct InvalidScale;

/// The oldest unanswered prompt GPUI's test platform holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAlert {
    /// The prompt's message, the alert's title.
    pub title: String,
    /// The prompt's detail text; empty when the alert has none.
    pub detail: String,
}

/// The oldest unanswered prompt on `context`'s test platform.
fn pending_alert(context: &VisualTestContext) -> Option<PendingAlert> {
    context
        .pending_prompt()
        .map(|(title, detail)| PendingAlert { title, detail })
}

/// Platform calls the default menu bar's app-level items and the status menus made. A
/// headless window counts them instead of hiding, quitting or activating, which GPUI's
/// test platform cannot do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuEffects {
    /// Quit requests.
    pub quit: usize,
    /// App activations: a status menu's `open`, and its commands that `activate`.
    pub activate: usize,
    /// Hide requests.
    pub hide: usize,
    /// Hide Others requests.
    pub hide_others: usize,
    /// Show All requests.
    pub show_all: usize,
}

/// A platform call that hides or shows the main window, or gives the front back and
/// returns from that, which a harness records in order. The show also activates the test
/// window, as production's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainWindowCall {
    /// The main window of a menu-bar-only app left the screen and kept running.
    Hide,
    /// The main window came to the front and became key.
    Show,
    /// A menu-bar-only app that was in front with no window on screen gave the front to the
    /// app behind it, and is hidden until [`MainWindowCall::Unhide`].
    GiveFront,
    /// The app that gave the front is no longer hidden, so its next window comes on screen;
    /// it is not activated by this.
    Unhide,
}

/// One alert completion as the production callback received it.
pub type AlertCompletion = (
    dekto_core::AlertRequestId,
    Result<dekto_core::AlertResult, dekto_core::AlertServiceError>,
);

/// A headless native window using the same renderer and submission handle as production.
/// Every constructor returns it active, as a frontmost app's key window is, before any
/// commit; [`Headless::deactivate`] makes it inactive.
pub struct Headless {
    /// The selected window's test context: input, probes and draws go to it.
    context: VisualTestContext,
    /// The selected window's surface.
    view: gpui::Entity<Surface>,
    /// The session's main window, which applies every commit and shows the stop notice
    /// and alerts, whichever window is selected.
    main: SessionWindow,
    /// The session's windows [`Headless::open_window`] took, in the order it took them.
    secondary: Vec<SessionWindow>,
    receiver: async_channel::Receiver<Command>,
    handle: Handle,
    alerts: crate::prompt::Controller,
    alert_results: Rc<std::cell::RefCell<Vec<AlertCompletion>>>,
    root: NodeId,
    hooks: super::RunHooks,
    error: Box<dyn Fn(dekto_core::ApplyError)>,
    diagnostics: Rc<std::cell::RefCell<Vec<super::RenderDiagnostic>>>,
    events: Rc<std::cell::RefCell<Vec<dekto_core::Event>>>,
    menu_effects: Rc<crate::app_menu::Recorded>,
    status_items: Rc<crate::status_item::recorded::Recorded>,
}

impl Headless {
    /// Advances the executor's fake clock and settles its tasks and drawn frames.
    pub fn advance_clock(&mut self, milliseconds: u64) {
        self.context
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        self.context.run_until_parked();
    }

    /// Returns the shown native tooltip owner and retained text, without posting events.
    pub fn tooltip(&mut self) -> Option<(NodeId, String)> {
        self.context.update(|_, cx| {
            let surface = self.view.read(cx);
            let (owner, _) = surface.renderer.shown_tooltip()?;
            let node = surface.tree(cx).get(owner)?;
            let declaration = crate::retained::props(node)?.accessibility.as_ref()?;
            Some((owner, declaration.tooltip.as_ref()?.as_str().to_owned()))
        })
    }

    /// Registers a root and creates a deterministic GPUI test window.
    ///
    /// # Errors
    /// Returns an identity or native root registration error.
    pub fn new() -> Result<Self, super::RunError> {
        Self::with_events(|_| {})
    }

    /// Creates a window whose pointer events use the production event callback path.
    ///
    /// # Errors
    /// Returns identity or native root registration failures.
    pub fn with_events(
        event: impl Fn(dekto_core::Event) + 'static,
    ) -> Result<Self, super::RunError> {
        Self::observed(event, |_| {}, super::RunHooks::default())
    }

    /// Creates a headless window with production apply/error observation semantics.
    ///
    /// # Errors
    /// Returns root identity or registration errors.
    pub fn observed(
        event: impl Fn(dekto_core::Event) + 'static,
        error: impl Fn(dekto_core::ApplyError) + 'static,
        hooks: super::RunHooks,
    ) -> Result<Self, super::RunError> {
        Self::build(TestAppContext::single(), event, error, hooks, |_, _| {})
    }

    /// Creates a window whose alert completions also reach `alert`, through the
    /// production controller and GPUI's test-platform prompt.
    ///
    /// # Errors
    /// Returns root identity or registration errors.
    pub fn with_alerts(
        alert: impl Fn(
            dekto_core::AlertRequestId,
            Result<dekto_core::AlertResult, dekto_core::AlertServiceError>,
        ) + 'static,
    ) -> Result<Self, super::RunError> {
        Self::build(
            TestAppContext::single(),
            |_| {},
            |_| {},
            super::RunHooks::default(),
            alert,
        )
    }

    /// Creates a headless window that shapes text with the platform's real font system
    /// instead of GPUI's fixed-advance test shaper. Call it from the main thread.
    ///
    /// # Errors
    /// Returns root identity or registration errors.
    pub fn with_platform_text() -> Result<Self, super::RunError> {
        let platform = gpui_platform::current_platform(true);
        let context = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            None,
            platform.text_system(),
        );
        Self::build(
            context,
            |_| {},
            |_| {},
            super::RunHooks::default(),
            |_, _| {},
        )
    }

    fn build(
        mut context: TestAppContext,
        event: impl Fn(dekto_core::Event) + 'static,
        error: impl Fn(dekto_core::ApplyError) + 'static,
        hooks: super::RunHooks,
        alert: impl Fn(
            dekto_core::AlertRequestId,
            Result<dekto_core::AlertResult, dekto_core::AlertServiceError>,
        ) + 'static,
    ) -> Result<Self, super::RunError> {
        let root = NodeId::new(0)?;
        let mut tree = Tree::default();
        tree.add_root(root)?;
        let menu_effects = Rc::new(crate::app_menu::Recorded::default());
        let effects = menu_effects.clone();
        let app_name = super::Options::default().app_name;
        context.update(|cx| crate::app_menu::install(cx, &app_name, effects))?;
        let diagnostics = Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = diagnostics.clone();
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded_events = events.clone();
        let window = context.open_window(
            gpui::size(gpui::px(640.0), gpui::px(480.0)),
            move |window, cx| {
                let surface = Surface::new(
                    tree,
                    root,
                    super::Options::default().background,
                    Rc::new(move |native_event| {
                        recorded_events.borrow_mut().push(native_event.clone());
                        event(native_event);
                    }),
                    window,
                    cx,
                );
                surface.core.update(cx, |core, _| {
                    core.diagnostic = Rc::new(move |diagnostic| {
                        captured.borrow_mut().push(diagnostic);
                    });
                });
                surface
            },
        );
        let view = window
            .root(&mut context)
            .unwrap_or_else(|_| unreachable!("new test window has a root"));
        let status_items = Rc::new(crate::status_item::recorded::Recorded::default());
        let platform = status_items.clone();
        context.update(|cx| crate::status_item::install(|_| platform, window.into(), cx));
        let alert_results = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded_alerts = alert_results.clone();
        let alerts = context.update(|cx| {
            crate::prompt::Controller::install(
                cx,
                window,
                root,
                crate::prompt::native(),
                Rc::new(move |id, result| {
                    recorded_alerts.borrow_mut().push((id, result));
                    alert(id, result);
                }),
            )
        });
        let linking = std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            root,
            dekto_core::HostApiPolicy::default(),
        )));
        let limiter = linking
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .limiter
            .clone();
        view.update(&mut context, |surface, cx| {
            surface
                .core
                .update(cx, |core, _| core.clipboard.limiter = limiter);
        });
        let mut context = VisualTestContext::from_window(window.into(), &context);
        // A test window opens inactive. This harness stands for a frontmost app, so it
        // activates the window before the first commit.
        activate(&mut context);
        let (commands, receiver) = async_channel::bounded(64);
        let (quit, _) = async_channel::bounded(1);
        Ok(Self {
            main: SessionWindow {
                root,
                view: view.clone(),
                context: context.clone(),
            },
            secondary: Vec::new(),
            context,
            view,
            receiver,
            handle: Handle::new(commands, quit, linking),
            alerts,
            alert_results,
            root,
            hooks,
            error: Box::new(error),
            diagnostics,
            events,
            menu_effects,
            status_items,
        })
    }

    /// The status items the session's declarations show now, as the platform was told
    /// to show them. A commit's declaration shows once the executor runs its sync
    /// ([`Headless::advance_clock`]).
    #[must_use]
    pub fn status_items(&self) -> Vec<StatusItemShown> {
        self.status_items.shown()
    }

    /// Grants the session's image and status icon loads `roots`.
    pub fn set_image_roots(&mut self, roots: std::sync::Arc<dekto_assets::Roots>) {
        let view = self.main.view.clone();
        view.update(&mut self.main.context, |surface, cx| {
            surface
                .core
                .update(cx, |core, _| core.image_roots = Some(roots));
        });
    }

    /// The platform calls the status items took since the previous call.
    pub fn take_status_calls(&mut self) -> Vec<StatusCall> {
        self.status_items.take_calls()
    }

    /// Chooses the status menu item tagged `tag`, as the person's click does: it queues
    /// the choice and returns, and the executor delivers it
    /// ([`Headless::advance_clock`]). A choice that finds the queue full is dropped.
    pub fn select_status(&mut self, tag: StatusTag) {
        self.main.context.update(|_, cx| {
            cx.try_global::<crate::status_item::StatusBar>()
                .unwrap_or_else(|| unreachable!("Headless::build installs the status bar"))
                .offer(tag.0);
        });
    }

    /// The platform calls the default menu bar's app-level items and the status menus
    /// have made.
    #[must_use]
    pub fn menu_effects(&self) -> MenuEffects {
        self.menu_effects.counts()
    }

    /// Takes native events delivered through the production callback path since
    /// the previous call, including deferred range requests after each frame.
    pub fn take_events(&mut self) -> Vec<dekto_core::Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    /// Takes the rendering diagnostics delivered since the last call, in delivery
    /// order. They arrive through the production deferred path after each frame.
    pub fn take_render_diagnostics(&mut self) -> Vec<super::RenderDiagnostic> {
        std::mem::take(&mut *self.diagnostics.borrow_mut())
    }

    /// Takes the alert completions delivered since the previous call, in order.
    pub fn take_alert_results(&mut self) -> Vec<AlertCompletion> {
        std::mem::take(&mut *self.alert_results.borrow_mut())
    }

    /// Draws a frame, then returns where it drew the notice that the app stopped
    /// ([`crate::Handle::show_stopped`]); `None` when it drew none.
    pub fn stop_notice(&mut self) -> Option<PaintedBounds> {
        // The update's end draws the frame it made necessary.
        self.context
            .update(|_, cx| self.view.update(cx, |_, cx| cx.notify()));
        let bounds = self.context.debug_bounds(crate::stopped::NOTICE)?;
        Some(PaintedBounds {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        })
    }

    /// Title and detail (empty when absent) of the oldest unanswered test-platform
    /// prompt this window's controller presented.
    #[must_use]
    pub fn pending_alert(&self) -> Option<PendingAlert> {
        pending_alert(&self.context)
    }

    /// Answers the oldest unanswered prompt with the button labelled `label`, then
    /// settles the resulting completion.
    ///
    /// # Panics
    /// GPUI's test platform panics when no prompt is pending or no button has `label`.
    pub fn answer_alert(&mut self, label: &str) {
        self.context.simulate_prompt_answer(label);
        self.context.run_until_parked();
    }

    /// Shows the stop notice, as the main window does for a queued [`Command::Stopped`].
    fn show_stopped(&mut self) {
        let main = &self.main.view;
        self.main
            .context
            .update(|_, cx| main.update(cx, Surface::show_stopped));
    }

    /// Opens queued alerts and file panels, and the stop notice, in order, until a
    /// commit is found and returns that commit.
    fn next_commit(&mut self) -> Result<dekto_core::Batch, ApplyNextError> {
        loop {
            match self.receiver.try_recv() {
                Ok(Command::Commit(batch)) => return Ok(batch),
                Ok(Command::Alert(request)) => self.open_alert(request),
                Ok(Command::Dialog(pending)) => self.open_dialog(pending),
                Ok(Command::Stopped) => self.show_stopped(),
                Ok(Command::Notification(pending)) => self.notification(pending),
                Ok(Command::Link(pending)) => {
                    let result = self.context.update(|_, cx| {
                        self.view.update(cx, |surface, cx| {
                            surface.core.read(cx).execute_linking(&pending)
                        })
                    });
                    (pending.complete)(result);
                }
                Ok(Command::Clipboard(pending)) => {
                    let result = self.context.update(|_, cx| {
                        self.view.update(cx, |surface, cx| {
                            surface.core.update(cx, |core, cx| {
                                core.execute_clipboard(pending.command, &pending.stopped, cx)
                            })
                        })
                    });
                    (pending.complete)(result);
                }
                Err(async_channel::TryRecvError::Empty) => return Err(ApplyNextError::Empty),
                Err(async_channel::TryRecvError::Closed) => return Err(ApplyNextError::Closed),
            }
        }
    }

    fn open_alert(&mut self, request: dekto_core::AlertRequest) {
        let alerts = self.alerts.clone();
        self.context.cx.update(|cx| alerts.open(request, cx));
        self.context.run_until_parked();
    }

    /// Runs a queued notification call as the main window does: the process's centre
    /// settles its reply, maybe later.
    fn notification(&mut self, pending: crate::notifications::Pending) {
        self.context
            .cx
            .update(|cx| crate::notifications::execute(pending, cx));
    }

    /// Opens a queued file panel request on its root's window through the production
    /// controller and the platform's panel, as the main window does.
    fn open_dialog(&mut self, pending: crate::file_dialog::Pending) {
        let alerts = self.alerts.clone();
        self.context.cx.update(|cx| alerts.open_dialog(pending, cx));
        self.context.run_until_parked();
    }

    /// Selects native estimated extents for `list` until the protocol exposes them.
    #[cfg(test)]
    pub(crate) fn estimate_list(&mut self, list: NodeId, estimate: f64) {
        self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.renderer.estimate_list(list, estimate);
                cx.notify();
            });
        });
    }

    /// Applies one queued commit and, in the same update, selects estimated extents
    /// for `list`, so the commit's single drawn frame is the list's first estimated
    /// frame. Every row starts unmeasured at `estimate` points. Returns the time the
    /// selection itself took, an O(rows log rows) pass a wire-selected list never pays,
    /// so benchmarks can subtract it from the frame.
    ///
    /// # Errors
    /// Returns an invalid estimate before taking a commit, an empty, closed or
    /// rejected commit, or a commit after which `list` is not a list.
    pub fn apply_next_estimated(
        &mut self,
        list: NodeId,
        estimate: f64,
    ) -> Result<Duration, EstimatedApplyError> {
        if !(estimate.is_finite() && estimate > 0.0 && estimate <= dekto_core::MAX_MAGNITUDE) {
            return Err(EstimatedApplyError::Estimate(estimate));
        }
        let batch = self.next_commit()?;
        let (result, listed, selection) = self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                let result = surface.apply_observed(batch, cx);
                let listed = surface.renderer.has_list_index(list);
                let start = Instant::now();
                if result.is_ok() && listed {
                    surface.renderer.estimate_list(list, estimate);
                    cx.notify();
                }
                (result, listed, start.elapsed())
            })
        });
        super::application::observe_result(
            result.clone(),
            &*self.error,
            self.hooks.applied.as_deref(),
        );
        result.map_err(ApplyNextError::Rejected)?;
        if listed {
            Ok(selection)
        } else {
            Err(EstimatedApplyError::NotList(list))
        }
    }

    /// Runs the callbacks queued for the next native frame, as a display link would,
    /// and returns how many ran; a renderer continuation draws exactly one frame.
    /// Zero means nothing asked for another frame.
    pub fn next_frame(&mut self) -> usize {
        self.context.update(gpui::Window::simulate_next_frame)
    }

    /// Measurement window of `list` after the latest frame, or `None` when `list`
    /// has no realized list state. Counts measured rows in O(rows).
    pub fn list_window(&mut self, list: NodeId) -> Option<ListWindow> {
        self.context.update(|_, cx| {
            let surface = self.view.read(cx);
            surface.renderer.measurement_window(surface.tree(cx), list)
        })
    }

    /// Bytes windowed list `list` remembers for measured extents after the latest
    /// frame, as charged against its 4 MiB cap, or `None` when `list` is not a
    /// realized windowed list. O(1).
    pub fn list_remembered_bytes(&mut self, list: NodeId) -> Option<usize> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.remembered_bytes(list))
    }

    /// Simulates the requested positive display scale through GPUI's resize path;
    /// affects this test window only and leaves its logical viewport size unchanged.
    ///
    /// # Errors
    /// Rejects nonfinite and nonpositive scales without changing the window.
    #[cfg(feature = "test-support")]
    pub fn set_scale_factor(&mut self, scale: f32) -> Result<(), InvalidScale> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(InvalidScale);
        }
        self.context.simulate_scale_factor_change(scale);
        Ok(())
    }

    /// Reads benchmark counters without changing renderer state or walking rows.
    #[cfg(feature = "test-support")]
    pub fn sticky_work(&mut self) -> StickyWork {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.sticky_benchmark_work())
    }

    /// Reads cumulative renderer work counters without changing renderer state.
    #[cfg(feature = "test-support")]
    pub fn render_work(&mut self) -> RenderWork {
        let counters = self
            .context
            .update(|_, cx| self.view.read(cx).renderer.counters());
        RenderWork {
            styled: counters.styled,
            layout_writes: counters.layout_writes,
            measures: counters.measures,
            shapes: counters.shapes,
            painted: counters.painted,
            extent_reads: counters.extent_reads,
            toolbar_computes: counters.toolbar_computes,
        }
    }

    /// Reads cumulative table counters without changing renderer state or walking cells.
    #[cfg(feature = "test-support")]
    pub fn table_work(&mut self) -> TableWork {
        let counters: crate::retained::TableCounters = self
            .context
            .update(|_, cx| self.view.read(cx).renderer.table_counters());
        TableWork {
            mirrors: counters.mirrors,
            cell_restyles: counters.cell_restyles,
            cell_styles: counters.cell_styles,
            commit_reads: counters.commit_reads,
        }
    }

    /// Resizes only this test window through GPUI's platform resize path and drains
    /// the resulting frame work; other windows and the default size are unchanged.
    #[cfg(feature = "test-support")]
    pub fn resize(&mut self, width: f32, height: f32) {
        self.context
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        self.context.run_until_parked();
    }

    /// Reads per-decision reveal work and resets only its placement high-water mark.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn sticky_reveal_work(&self) -> RevealCounts {
        REVEAL_COUNTS.with(|counts| {
            let current = counts.get();
            counts.set(RevealCounts {
                maximum: 0,
                ..current
            });
            current
        })
    }

    /// What the session's window router (mw-5) has done since the session began: the
    /// commits it split by window and the nodes its walks visited. A session with no
    /// secondary window, and no node one holds, stays at zero.
    pub fn router_work(&mut self) -> RouterWork {
        let main = self.main.view.clone();
        let counters = self
            .main
            .context
            .update(|_, cx| main.read(cx).core.read(cx).router.counters());
        RouterWork {
            splits: counters.splits,
            walk_steps: counters.walk_steps,
            moved: counters.moved,
        }
    }

    /// Returns the already registered native root.
    #[must_use]
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Takes the platform window the session opened for the window root `root`, as
    /// production opens one: the commit that opened `root` opened it, at its declared
    /// size, with the commit's content in its first frame (mw-6a). It opens inactive and
    /// unselected: [`Headless::select_window`] sends later input, probes and draws to it,
    /// and [`Headless::activate`] then makes it key. Commits still go through the main
    /// window, whose session routes each window's share of them to the window that
    /// draws it (mw-5). A commit that closes the window lets go of it.
    ///
    /// # Errors
    /// [`WindowError::AlreadyOpen`] when this harness already took the window that draws
    /// `root` (it always has the main window, which draws the native root),
    /// [`WindowError::NotWindowRoot`] when no platform window of the session draws `root`.
    /// Nothing changes on an error.
    pub fn open_window(&mut self, root: NodeId) -> Result<(), WindowError> {
        if self.window(root).is_some() {
            return Err(WindowError::AlreadyOpen(root));
        }
        let main = self.main.view.clone();
        let opened = self.main.context.cx.update(|cx| {
            let core = main.read(cx).core.read(cx);
            let window = core.windows.iter().find(|window| window.root == root)?;
            Some((window.surface.upgrade()?, window.window))
        });
        let Some((view, window)) = opened else {
            return Err(WindowError::NotWindowRoot(root));
        };
        let context = VisualTestContext::from_window(window, &self.main.context.cx);
        self.secondary.push(SessionWindow {
            root,
            view,
            context,
        });
        Ok(())
    }

    /// Lets go of every window the session no longer has, after a commit that closed
    /// windows; the main window is selected again when the selected one is gone.
    fn release_closed_windows(&mut self) {
        let main = self.main.view.clone();
        let open: Vec<NodeId> = self.main.context.cx.update(|cx| {
            let core = main.read(cx).core.read(cx);
            core.windows.iter().map(|window| window.root).collect()
        });
        self.secondary.retain(|window| open.contains(&window.root));
        let selected = &self.view;
        if !self.secondary.iter().any(|window| window.view == *selected) {
            self.view = self.main.view.clone();
            self.context = self.main.context.clone();
        }
    }

    /// Sends later input, probes, draws and [`Headless::activate`] to the window that
    /// draws `root`: the main window for [`Headless::root`], or one
    /// [`Headless::open_window`] opened. Commits, the stop notice and alerts stay with
    /// the main window.
    ///
    /// # Errors
    /// [`WindowError::Unknown`] when no window of the session draws `root`; the
    /// selection does not change.
    pub fn select_window(&mut self, root: NodeId) -> Result<(), WindowError> {
        let (view, context) = self
            .window(root)
            .map(|window| (window.view.clone(), window.context.clone()))
            .ok_or(WindowError::Unknown(root))?;
        self.view = view;
        self.context = context;
        Ok(())
    }

    /// Closes the platform window that draws `root` as the user's close does, outside
    /// any commit, and lets go of it; the session keeps the root open with no window to
    /// draw it. Settles the executor.
    ///
    /// # Errors
    /// [`WindowError::Unknown`] when this harness has not taken a window for `root`.
    pub fn remove_platform_window(&mut self, root: NodeId) -> Result<(), WindowError> {
        let index = self
            .secondary
            .iter()
            .position(|window| window.root == root)
            .ok_or(WindowError::Unknown(root))?;
        let mut window = self.secondary.remove(index);
        window.context.update(|window, _| window.remove_window());
        window.context.run_until_parked();
        if self.view == window.view {
            self.view = self.main.view.clone();
            self.context = self.main.context.clone();
        }
        Ok(())
    }

    fn window(&self, root: NodeId) -> Option<&SessionWindow> {
        std::iter::once(&self.main)
            .chain(&self.secondary)
            .find(|window| window.root == root)
    }

    /// Returns a clone of the production nonblocking transport handle. Its appearance
    /// requests ([`Handle::set_color_scheme`]) do nothing here; [`Sessions`] applies them.
    #[must_use]
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    /// Applies all currently queued commits and opens queued alerts and file panels, in
    /// submission order, without drawing.
    ///
    /// # Errors
    /// Returns the first rejected atomic commit and freezes the session.
    pub fn apply_pending(&mut self) -> Result<(), dekto_core::ApplyError> {
        while let Ok(command) = self.receiver.try_recv() {
            match command {
                Command::Commit(batch) => self.apply(batch)?,
                Command::Alert(request) => self.open_alert(request),
                Command::Dialog(pending) => self.open_dialog(pending),
                Command::Stopped => self.show_stopped(),
                Command::Notification(pending) => self.notification(pending),
                Command::Link(pending) => {
                    let result = self.context.update(|_, cx| {
                        self.view.update(cx, |surface, cx| {
                            surface.core.read(cx).execute_linking(&pending)
                        })
                    });
                    (pending.complete)(result);
                }
                Command::Clipboard(pending) => {
                    let result = self.context.update(|_, cx| {
                        self.view.update(cx, |surface, cx| {
                            surface.core.update(cx, |core, cx| {
                                core.execute_clipboard(pending.command, &pending.stopped, cx)
                            })
                        })
                    });
                    (pending.complete)(result);
                }
            }
        }
        Ok(())
    }

    /// Applies `batch` through the main window's surface, the session's commit path,
    /// whichever window is selected, then opens and closes the windows it asks for as
    /// production does, after the commit's update ([`crate::windows::settle`]).
    fn apply(&mut self, batch: dekto_core::Batch) -> Result<(), dekto_core::ApplyError> {
        let main = &self.main.view;
        let result = self
            .main
            .context
            .update(|_, cx| main.update(cx, |view, cx| view.apply_observed(batch, cx)));
        if result.is_ok() {
            self.main
                .context
                .cx
                .update(|cx| crate::windows::settle(main, cx));
            if !self.secondary.is_empty() {
                self.release_closed_windows();
            }
        }
        super::application::observe_result(
            result.clone(),
            &*self.error,
            self.hooks.applied.as_deref(),
        );
        result.map(|_| ())
    }

    /// Applies one queued commit, failing promptly when the producer has not submitted.
    /// Alerts queued before it are opened first, in order.
    /// Synchronize with the producer before calling; this method never blocks.
    ///
    /// # Errors
    /// Returns an empty/closed transport or rejected commit.
    pub fn apply_next(&mut self) -> Result<(), ApplyNextError> {
        let batch = self.next_commit()?;
        self.apply(batch)?;
        Ok(())
    }

    /// Reads the retained tree without exposing renderer types.
    pub fn inspect<R>(&mut self, read: impl FnOnce(&Tree) -> R) -> R {
        self.context
            .update(|_, cx| read(self.view.read(cx).tree(cx)))
    }

    /// Draws a frame, then clicks the center of the bounds `node` was painted with.
    /// Returns false when `node` was not painted (absent, hidden, detached or inline).
    pub fn click_node(&mut self, node: NodeId) -> bool {
        self.render_pass();
        let bounds = self
            .context
            .update(|_, cx| self.view.read(cx).renderer.painted_bounds(node));
        let Some(bounds) = bounds else {
            return false;
        };
        self.context
            .simulate_click(bounds.center(), gpui::Modifiers::default());
        true
    }

    /// Sends one precise (trackpad) wheel event of `delta_x`, `delta_y` logical points at
    /// the centre of the bounds `node` was painted with, through GPUI's input dispatch.
    /// Positive deltas reveal content above and to the left. A moved offset draws exactly
    /// one frame. Returns false when `node` was not painted in the latest frame.
    pub fn scroll_node(&mut self, node: NodeId, delta_x: f32, delta_y: f32) -> bool {
        let bounds = self
            .context
            .update(|_, cx| self.view.read(cx).renderer.painted_bounds(node));
        let Some(bounds) = bounds else {
            return false;
        };
        self.context.simulate_event(gpui::ScrollEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(delta_x), gpui::px(delta_y))),
            ..Default::default()
        });
        true
    }

    /// Sends one precise wheel event of `delta_x`, `delta_y` logical points at window
    /// point `(x, y)` through GPUI's input dispatch, as `scroll_node` does.
    pub fn scroll_at(&mut self, (x, y): (f32, f32), delta_x: f32, delta_y: f32) {
        self.context.simulate_event(gpui::ScrollEvent {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(delta_x), gpui::px(delta_y))),
            ..Default::default()
        });
    }

    #[cfg(test)]
    pub(crate) fn layout_writes(&mut self) -> u64 {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.counters().layout_writes)
    }

    #[cfg(test)]
    pub(crate) fn focus_steps(&mut self, steps: usize, reverse: bool) {
        self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    for _ in 0..steps {
                        renderer.key(
                            &mut core.tree,
                            "tab",
                            dekto_core::Modifiers {
                                shift: reverse,
                                ..Default::default()
                            },
                            true,
                            false,
                        );
                        renderer.focus_events();
                    }
                });
            });
        });
    }

    /// Activates the native test window through the platform activation path.
    pub fn activate(&mut self) {
        self.context.update(|window, _| window.activate_window());
        self.context.run_until_parked();
    }

    /// Deactivates the native test window without changing node focus.
    pub fn deactivate(&mut self) {
        self.context.deactivate_window();
    }

    /// Nodes examined by native Tab traversal since this window was created.
    pub fn focus_visits(&mut self) -> u64 {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.focus_visits())
    }

    /// Applies a native key transition and draws its frame, excluding GPUI dispatch.
    /// This isolates renderer work for benchmarks; behavior tests should use `key`.
    pub fn native_key_frame(&mut self, name: &str) {
        let (events, callback) = self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                surface.lease(cx, |renderer, core, _| {
                    renderer.key(
                        &mut core.tree,
                        name,
                        dekto_core::Modifiers::default(),
                        true,
                        false,
                    );
                });
                cx.notify();
                (
                    surface.renderer.focus_events(),
                    surface.core.read(cx).event.clone(),
                )
            })
        });
        for event in events {
            callback(event);
        }
    }

    /// Edits through core's native editing path and draws exactly one notified frame.
    /// Returns core edit time; the call also completes layout and paint before returning.
    /// Excludes platform dispatch and JS event delivery.
    ///
    /// # Errors
    /// Returns core's typed error if the node or edit is invalid.
    pub fn native_edit_frame(
        &mut self,
        id: NodeId,
        command: dekto_core::editing::EditCommand<'_>,
    ) -> Result<Duration, dekto_core::editing::InputEditError> {
        self.context.update(|_, cx| {
            self.view.update(cx, |surface, cx| {
                let start = Instant::now();
                surface
                    .core
                    .update(cx, |core, _| core.tree.edit_input(id, command))?;
                let editing = start.elapsed();
                cx.notify();
                Ok(editing)
            })
        })
    }

    /// Types `text` into the focused element, one keystroke per character, through
    /// GPUI's test platform: each keystroke the key bindings leave unhandled reaches the
    /// focused input handler as inserted text, as typing does in a window. Returns once
    /// the executor is parked and the window's effects have run, so every event the
    /// typing posts has been posted. Panics if GPUI cannot parse a character as a
    /// keystroke (test support; GPUI's own `simulate_input` unwraps it).
    pub fn type_text(&mut self, text: &str) {
        self.context.simulate_input(text);
        self.context.update(|_, _| {});
    }

    /// Dispatches a native key event through GPUI's test platform.
    pub fn key(&mut self, name: &str, modifiers: dekto_core::Modifiers, down: bool, repeat: bool) {
        let keystroke = gpui::Keystroke {
            key: name.to_owned(),
            modifiers: gpui::Modifiers {
                control: modifiers.control,
                alt: modifiers.alt,
                shift: modifiers.shift,
                platform: modifiers.platform,
                function: modifiers.function,
            },
            ..Default::default()
        };
        if down {
            self.context.simulate_event(gpui::KeyDownEvent {
                keystroke,
                is_held: repeat,
                prefer_character_input: false,
            });
        } else {
            self.context.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        // Flush entity notifications before returning, as pointer helpers do.
        self.context.update(|_, _| {});
    }

    /// Dispatches one key-down through GPUI's input dispatch, as `key` does, and draws
    /// the frame it causes before returning. Returns the dispatch alone: GPUI's key
    /// routing plus the production key handler (caret planning, the core command and
    /// its snapshot), without the frame. For benchmarks; behaviour tests use `key`.
    pub fn timed_key_down(&mut self, name: &str, modifiers: dekto_core::Modifiers) -> Duration {
        self.timed_dispatch(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                key: name.to_owned(),
                modifiers: gpui::Modifiers {
                    control: modifiers.control,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                    platform: modifiers.platform,
                    function: modifiers.function,
                },
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        })
    }

    /// Times a validated native accessibility Focus request through its drawn frame.
    /// Uses the production action listener; snapshot publication and adapter delivery
    /// are excluded. A rejected target may draw no frame; callers check `frames()`.
    #[cfg(feature = "test-support")]
    pub fn timed_focus_reveal(&mut self, node: NodeId) -> Duration {
        let start = Instant::now();
        self.context.update(|window, cx| {
            super::application::accessibility_action(
                &self.view.downgrade(),
                node,
                crate::retained::a11y::AccessibilityAction::Focus,
                window,
                cx,
            );
        });
        self.context.run_until_parked();
        start.elapsed()
    }

    /// Times production `ScrollIntoView` for an arithmetic placeholder through its frame.
    /// Target validation uses the live binding; publication and adapter delivery are excluded.
    #[cfg(feature = "test-support")]
    pub fn timed_placeholder_reveal(&mut self, list: NodeId, row: u32) -> Duration {
        let start = Instant::now();
        self.context.update(|window, cx| {
            super::application::accessibility_action(
                &self.view.downgrade(),
                crate::retained::a11y::ActionTarget::placeholder(list, row),
                crate::retained::a11y::AccessibilityAction::ScrollIntoView,
                window,
                cx,
            );
        });
        self.context.run_until_parked();
        start.elapsed()
    }

    /// Moves the pointer to window point `(x, y)` with the primary button held (one
    /// drag step) through GPUI's input dispatch, and draws the frame it causes before
    /// returning. Returns the dispatch alone, without the frame. For benchmarks.
    pub fn timed_drag(&mut self, (x, y): (f32, f32)) -> Duration {
        self.timed_dispatch(gpui::MouseMoveEvent {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            pressed_button: Some(gpui::MouseButton::Left),
            modifiers: gpui::Modifiers::default(),
        })
    }

    /// The platform input callback's own call, `Window::dispatch_event`, timed inside
    /// one update; GPUI's test harness draws the dirty window when that update returns.
    fn timed_dispatch(&mut self, event: impl gpui::InputEvent) -> Duration {
        let input = event.to_platform_input();
        let dispatch = self.context.update(|window, cx| {
            let start = Instant::now();
            window.dispatch_event(input, cx);
            start.elapsed()
        });
        self.context.run_until_parked();
        dispatch
    }

    /// Times a real unheld pointer move through native input dispatch, excluding the
    /// resulting frame. Flushes notifications and draws before returning, as other
    /// pointer helpers do; the returned duration covers only `Window::dispatch_event`.
    pub fn timed_move_pointer(&mut self, (x, y): (f32, f32)) -> Duration {
        self.timed_dispatch(gpui::MouseMoveEvent {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            pressed_button: None,
            modifiers: gpui::Modifiers::default(),
        })
    }

    /// Moves the pointer to window point `(x, y)` with no button held, through GPUI's
    /// input dispatch. A move that changes what is drawn draws exactly one frame.
    pub fn move_pointer(&mut self, (x, y): (f32, f32)) {
        self.context.simulate_mouse_move(
            gpui::point(gpui::px(x), gpui::px(y)),
            None,
            gpui::Modifiers::default(),
        );
    }

    /// Moves the pointer out of the window, as the platform reports it.
    pub fn exit_pointer(&mut self) {
        self.context.simulate_event(gpui::MouseExitEvent {
            position: gpui::point(gpui::px(-1.0), gpui::px(-1.0)),
            pressed_button: None,
            modifiers: gpui::Modifiers::default(),
        });
    }

    /// Primary-button press-down at window point `(x, y)`, with no release.
    pub fn press_down(&mut self, (x, y): (f32, f32)) {
        self.context.simulate_mouse_down(
            gpui::point(gpui::px(x), gpui::px(y)),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
    }

    /// Presses selectable text with the platform click count and Shift modifier.
    pub fn press_down_with(&mut self, (x, y): (f32, f32), clicks: usize, shift: bool) {
        self.context.simulate_event(gpui::MouseDownEvent {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            button: gpui::MouseButton::Left,
            modifiers: gpui::Modifiers {
                shift,
                ..gpui::Modifiers::default()
            },
            click_count: clicks,
            first_mouse: false,
        });
    }

    /// Returns the native paragraph selection and its selected UTF-8 text.
    pub fn text_selection(&mut self) -> Option<(NodeId, std::ops::Range<usize>, String)> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.selected_text())
    }

    /// Primary-button release at window point `(x, y)`; a completed press reaches the
    /// event callback.
    pub fn release(&mut self, (x, y): (f32, f32)) {
        self.context.simulate_mouse_up(
            gpui::point(gpui::px(x), gpui::px(y)),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
    }

    /// Bounds `node` was painted with in the latest frame, if it was painted.
    pub fn painted_bounds(&mut self, node: NodeId) -> Option<PaintedBounds> {
        self.context.update(|_, cx| {
            self.view
                .read(cx)
                .renderer
                .painted_bounds(node)
                .map(|bounds| PaintedBounds {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    width: f32::from(bounds.size.width),
                    height: f32::from(bounds.size.height),
                })
        })
    }

    /// The solid background the latest frame's scene draws for `node`: the first quad
    /// with exactly `node`'s painted bounds and no border, which is the background quad
    /// a node draws before its border and its descendants. `None` when `node` was not
    /// painted or draws no background. Channels are rounded to 8 bits.
    pub fn painted_background(&mut self, node: NodeId) -> Option<dekto_core::Color> {
        let view = &self.view;
        self.context
            .update(|window, cx| background(view.read(cx), node, window))
    }

    /// The hovered nodes, root first: the node under the pointer and its ancestors.
    pub fn hovered(&mut self) -> Vec<NodeId> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.hovered())
    }

    /// The pressed nodes, root first: a held press's target and its ancestors.
    pub fn pressed(&mut self) -> Vec<NodeId> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.pressed())
    }

    /// The cursor resolved for the pointer, which every frame requests from GPUI.
    pub fn cursor(&mut self) -> dekto_core::Cursor {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.cursor())
    }

    /// Native scroll offset of `node`, if it is a scroll container.
    pub fn scroll_offset(&mut self, node: NodeId) -> Option<ScrollOffset> {
        self.context.update(|_, cx| {
            self.view
                .read(cx)
                .renderer
                .scroll_offset(node)
                .map(|offset| ScrollOffset {
                    x: f32::from(offset.x),
                    y: f32::from(offset.y),
                })
        })
    }

    /// Native logical offset without f32 conversion, preserving subpixel list state.
    pub fn precise_scroll_offset(&mut self, node: NodeId) -> Option<PreciseScrollOffset> {
        self.context.update(|_, cx| {
            self.view
                .read(cx)
                .renderer
                .logical_scroll_offset(node)
                .map(|offset| PreciseScrollOffset {
                    x: offset.x,
                    y: offset.y,
                })
        })
    }

    /// Reads the GPUI window, for observing GPUI-owned state the harness does not model
    /// (for example its frame profiler). Like every harness call it runs in one GPUI update,
    /// which draws only a window that is already dirty.
    pub fn read_window<R>(&mut self, read: impl FnOnce(&gpui::Window) -> R) -> R {
        self.context.update(|window, _| read(window))
    }

    /// Frames the renderer has painted so far. Applying a commit draws exactly one
    /// frame, because GPUI's test harness draws dirty windows when an update ends.
    pub fn frames(&mut self) -> u64 {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.frames())
    }

    /// Measures one full root render, layout, prepaint and paint, including frame cleanup.
    /// Excludes commit application, native GPU presentation and real font shaping.
    pub fn render_pass(&mut self) -> Duration {
        self.context.update(|window, _| window.refresh());
        let start = Instant::now();
        self.context.update(|window, cx| window.draw(cx).clear(cx));
        start.elapsed()
    }
}

#[cfg(all(test, feature = "test-support"))]
mod scale_tests {
    #[test]
    fn reveal_work_counts_each_scope_and_resets_only_the_maximum()
    -> Result<(), Box<dyn std::error::Error>> {
        let window = super::Headless::new()?;
        let before = window.sticky_reveal_work().decisions;
        {
            let work = super::RevealWork::default();
            for _ in 0..3 {
                work.placement();
            }
        }
        // A later early-return decision must not erase the preceding maximum.
        drop(super::RevealWork::default());
        let counts = window.sticky_reveal_work();
        assert_eq!(counts.decisions - before, 2);
        assert_eq!(counts.maximum, 3);
        let reset = window.sticky_reveal_work();
        assert_eq!(reset.decisions, counts.decisions);
        assert_eq!(reset.maximum, 0);
        Ok(())
    }

    #[test]
    fn file_drag_hooks_resolve_the_target_and_count_its_restyles()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut window = super::Headless::new()?;
        let target = crate::shapes::node(0)?;
        let side = dekto_core::Length::Points(dekto_core::NonNegative::new(50.0)?);
        window.handle().submit(dekto_core::Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops: vec![
                dekto_core::Op::Create {
                    id: target,
                    kind: dekto_core::Kind::View(dekto_core::Props {
                        style: dekto_core::Style {
                            width: Some(side),
                            height: Some(side),
                            ..dekto_core::Style::default()
                        }
                        .into(),
                        view: dekto_core::ViewDeclarations {
                            drop: Some(dekto_core::Drop { files: true }),
                            drop_style: dekto_core::Overlay::new(dekto_core::Style {
                                background: Some(
                                    dekto_core::Color::from([10, 132, 255, 255]).into(),
                                ),
                                ..dekto_core::Style::default()
                            }),
                            ..dekto_core::ViewDeclarations::default()
                        }
                        .into(),
                        ..dekto_core::Props::default()
                    }),
                },
                dekto_core::Op::Append {
                    parent: window.root(),
                    child: target,
                },
            ],
        })?;
        window.apply_next()?;
        let _ = window.take_restyles();
        window.file_drag_enter((10.0, 10.0));
        assert_eq!(window.drop_target(), Some(target));
        assert_eq!(window.take_restyles(), 1);
        // A move that keeps the target restyles nothing; the read cleared the count.
        window.timed_file_drag((20.0, 20.0));
        assert_eq!(window.drop_target(), Some(target));
        assert_eq!(window.take_restyles(), 0);
        // Leaving the target restyles it once more.
        window.timed_file_drag((200.0, 200.0));
        assert_eq!(window.drop_target(), None);
        assert_eq!(window.take_restyles(), 1);
        window.file_drag_exit();
        assert_eq!(window.drop_target(), None);
        Ok(())
    }

    #[test]
    fn headless_reports_requested_display_scale() -> Result<(), Box<dyn std::error::Error>> {
        let mut window = super::Headless::new()?;
        window.set_scale_factor(1.0)?;
        assert_eq!(
            window.read_window(gpui::Window::scale_factor).to_bits(),
            1.0_f32.to_bits()
        );
        for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(window.set_scale_factor(invalid).is_err());
        }
        assert_eq!(
            window.read_window(gpui::Window::scale_factor).to_bits(),
            1.0_f32.to_bits()
        );
        window.set_scale_factor(2.0)?;
        assert_eq!(
            window.read_window(gpui::Window::scale_factor).to_bits(),
            2.0_f32.to_bits()
        );
        Ok(())
    }
}

#[cfg(all(test, feature = "test-support"))]
impl Headless {
    /// Applies a batch and dispatches input inside the same outer update, before draw.
    pub(crate) fn blocking_test_before_paint(
        &mut self,
        batch: dekto_core::Batch,
        key: Option<&str>,
        release_before_paint: bool,
        press_before_commit: bool,
    ) -> Result<(), dekto_core::ApplyError> {
        use gpui::InputEvent;
        self.context.update(|window, cx| {
            let before = self.view.read(cx).renderer.frames();
            let down = gpui::MouseDownEvent {
                position: gpui::point(gpui::px(10.0), gpui::px(10.0)),
                button: gpui::MouseButton::Left,
                modifiers: gpui::Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            };
            if press_before_commit {
                window.dispatch_event(down.clone().to_platform_input(), cx);
            }
            self.view
                .update(cx, |surface, cx| surface.apply(batch, cx))?;
            assert_eq!(self.view.read(cx).renderer.frames(), before);
            let committed_focus = self.view.read(cx).renderer.blocking_test_focus_target();
            if let Some(key) = key {
                window.dispatch_event(
                    gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke {
                            key: key.to_owned(),
                            ..Default::default()
                        },
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
            } else {
                let position = gpui::point(gpui::px(10.0), gpui::px(10.0));
                if !press_before_commit {
                    window.dispatch_event(down.to_platform_input(), cx);
                }
                if release_before_paint {
                    window.dispatch_event(
                        gpui::MouseUpEvent {
                            position,
                            button: gpui::MouseButton::Left,
                            modifiers: gpui::Modifiers::default(),
                            click_count: 1,
                        }
                        .to_platform_input(),
                        cx,
                    );
                }
            }
            let after = self.view.read(cx).renderer.frames();
            if key.is_none() {
                assert_eq!(after, before);
            }
            let renderer = &self.view.read(cx).renderer;
            if !press_before_commit || release_before_paint {
                assert!(renderer.pressed().is_empty());
            }
            if key.is_none() {
                assert_eq!(renderer.blocking_test_focus_target(), committed_focus);
            }
            Ok(())
        })
    }

    /// Reads native focus without drawing a frame.
    pub(crate) fn blocking_test_focus(&mut self) -> Option<NodeId> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.blocking_test_focus_target())
    }
}

/// Per-solve maxima since the last benchmark read; excludes ordinary layout.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollWork {
    /// Number of destination solves, including measured hold corrections.
    pub solves: usize,
    /// Maximum logical summary nodes read by one solve.
    pub tree_visits: usize,
    /// Maximum mounted prefix walks by one solve.
    pub prefix_walks: usize,
    /// Maximum sticky placements by one solve.
    pub placements: usize,
}

#[cfg(feature = "test-support")]
thread_local! {
    static SCROLL_TOTAL: std::cell::Cell<ScrollWork> = const {
        std::cell::Cell::new(ScrollWork { solves: 0, tree_visits: 0, prefix_walks: 0, placements: 0 })
    };
}

#[cfg(feature = "test-support")]
pub(crate) fn record_scroll_work(prefix_walks: usize, placements: usize, tree_visits: usize) {
    SCROLL_TOTAL.with(|total| {
        let previous = total.get();
        total.set(ScrollWork {
            solves: previous.solves + 1,
            tree_visits: previous.tree_visits.max(tree_visits),
            prefix_walks: previous.prefix_walks.max(prefix_walks),
            placements: previous.placements.max(placements),
        });
    });
}

#[cfg(feature = "test-support")]
thread_local! {
    static RESTYLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one node restyled for an interaction state (hover, pressed, focus or drop
/// target) on the calling thread.
#[cfg(feature = "test-support")]
pub(crate) fn record_restyle() {
    RESTYLES.with(|count| count.set(count.get() + 1));
}

/// The work a session's window router did ([`Headless::router_work`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouterWork {
    /// Commits split by window; the rest took the fast path, with no lookup.
    pub splits: usize,
    /// Nodes owner walks visited, at most one per distinct node per commit.
    pub walk_steps: usize,
    /// Nodes moved between windows by transplants.
    pub moved: usize,
}

/// Pending layout request and measured settling hold for a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListScrollState {
    /// An accepted `scroll_list` request waits for the list's next layout.
    pub waiting: bool,
    /// A measured list keeps re-solving an index or end scroll while its rows settle;
    /// a newer navigation or user scroll ends it.
    pub holding: bool,
}

/// Windowed-list logical index work on the calling thread so far; callers bound the
/// difference between two reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogicalWork {
    /// Chunks an edit of the index pushed or took, one step each.
    pub chunk_steps: usize,
    /// Batched measurement writes (`set_extents` calls). Counted in this crate's own
    /// tests only: 0 in a `test-support` build.
    pub extent_passes: usize,
}

/// O(1) logical chunk storage information for checking logarithmic bounds.
#[cfg(feature = "test-support")]
pub struct LogicalChunks {
    /// Number of occupied chunks.
    pub chunks: usize,
    /// Number of summary-tree leaves.
    pub capacity: usize,
}

#[cfg(feature = "test-support")]
impl Headless {
    /// Returns and clears per-solve scroll maxima on the calling thread.
    #[must_use]
    pub fn take_scroll_work(&self) -> ScrollWork {
        SCROLL_TOTAL.with(std::cell::Cell::take)
    }

    /// Reads waiting and holding state without changing layout.
    pub fn list_scroll_state(&mut self, list: NodeId) -> ListScrollState {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.list_scroll_state(list))
    }

    /// Returns and clears the number of nodes restyled for an interaction state
    /// (hover, pressed, focus or drop target) on the calling thread since the last read.
    #[must_use]
    pub fn take_restyles(&self) -> usize {
        RESTYLES.with(std::cell::Cell::take)
    }

    /// A file drag from another app enters the window at window point `(x, y)`, as
    /// GPUI's platform layer reports it, carrying no paths. Draws the frame it causes.
    pub fn file_drag_enter(&mut self, (x, y): (f32, f32)) {
        self.context.simulate_event(gpui::FileDropEvent::Entered {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            paths: gpui::ExternalPaths::default(),
        });
    }

    /// Moves an entered file drag to window point `(x, y)` through GPUI's input
    /// dispatch and draws the frame it causes before returning. Returns the dispatch
    /// alone, without the frame, as `timed_drag` does.
    pub fn timed_file_drag(&mut self, (x, y): (f32, f32)) -> Duration {
        self.timed_dispatch(gpui::FileDropEvent::Pending {
            position: gpui::point(gpui::px(x), gpui::px(y)),
        })
    }

    /// The file drag leaves the window, as GPUI's platform layer reports it.
    pub fn file_drag_exit(&mut self) {
        self.context.simulate_event(gpui::FileDropEvent::Exited);
    }

    /// The node a file drag over the window resolves to now; `None` with no drag or
    /// over no target.
    pub fn drop_target(&mut self) -> Option<NodeId> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.drop_target())
    }

    /// Reads logical chunk storage sizes without traversing rows.
    pub fn logical_chunks(&mut self, list: NodeId) -> Option<LogicalChunks> {
        self.context
            .update(|_, cx| self.view.read(cx).renderer.logical_chunks(list))
    }
}

/// A session's app fonts as [`Headless::register_fonts`] registered them.
pub struct RegisteredFonts {
    fonts: crate::fonts::SessionFonts,
    warnings: Vec<String>,
}

impl RegisteredFonts {
    /// The GPUI font a session's text in `family` at `weight` and `style` draws in; `None`
    /// for an undeclared family or one with no verified face.
    #[must_use]
    pub fn font(
        &self,
        family: dekto_core::FamilyName,
        weight: Option<dekto_core::FontWeight>,
        style: Option<dekto_core::FontStyle>,
    ) -> Option<gpui::Font> {
        self.fonts.font(family, weight, style).cloned()
    }

    /// Each face that is not used, as its warning reads.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

impl Headless {
    /// Registers `set` with this window's text system as a session does.
    pub fn register_fonts(&mut self, set: &dekto_assets::fonts::FontSet) -> RegisteredFonts {
        let registration = self.context.update(|_, cx| crate::fonts::register(cx, set));
        RegisteredFonts {
            fonts: registration.fonts,
            warnings: registration
                .warnings
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }

    /// The character a secure `TextInput` in `font` draws for each grapheme cluster of its
    /// text in this window.
    pub fn secure_bullet(&mut self, font: &gpui::Font) -> char {
        self.read_window(|window| crate::retained::secure_bullet(font, window.text_system()))
    }

    /// Whether this window's text system resolves `family` to a face of that family, the
    /// check a face passes before a session uses it.
    pub fn resolves_font(&mut self, family: &str) -> bool {
        self.context
            .update(|window, _| crate::fonts::resolves(window.text_system(), family))
    }
}
