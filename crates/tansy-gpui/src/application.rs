#[path = "environment.rs"]
pub(crate) mod environment;

use crate::{Callbacks, Command, Handle, Options, RunError, retained::Renderer};
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, Keystroke, ParentElement,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use std::{ops::Range, rc::Rc};
use tansy_core::{
    ApplyError, Batch, Event, EventKind, Kind, NodeId, NodeKind, Tree,
    editing::{self, EditCommand, EditEffect, InputEditError, Utf16Offset},
};

pub(crate) type EventCallback = Rc<dyn Fn(Event)>;

/// Main-thread chrome effect, replaceable by a counting implementation in tests.
pub(crate) type CloseButtonEffect = Rc<dyn Fn(&Window, bool)>;

/// How long a pending date digit buffer waits for another digit before it commits
/// by itself (A1).
const DATE_COMMIT_DELAY_MS: u64 = 500;

pub(crate) type DiagnosticCallback = Rc<dyn Fn(crate::RenderDiagnostic)>;

/// The one wake for the end of an overlay scroll indicator's hold: its task and the
/// deadline it was armed for.
#[derive(Default)]
pub(crate) struct IndicatorTimer {
    task: Option<gpui::Task<()>>,
    deadline: Option<std::time::Instant>,
    /// Wakes armed since the surface began.
    #[cfg(test)]
    pub(crate) starts: usize,
}

/// The one wake of a blinking caret (CARET-1): its task and the toggle it was armed for.
#[derive(Default)]
pub(crate) struct CaretTimer {
    task: Option<gpui::Task<()>>,
    deadline: Option<std::time::Instant>,
    /// Wakes armed since the surface began.
    #[cfg(test)]
    pub(crate) starts: usize,
}

/// The one pending-digit wake of the focused date field (A1): its task, and the
/// buffer generation it was armed for.
#[derive(Default)]
pub(crate) struct DateTimer {
    task: Option<gpui::Task<()>>,
    generation: Option<u64>,
    /// Wakes armed since the surface began.
    #[cfg(test)]
    pub(crate) starts: usize,
}

impl DateTimer {
    /// Drops the task, which cancels its wake. The test counter keeps counting.
    fn cancel(&mut self) {
        self.task = None;
        self.generation = None;
    }
}

pub(crate) struct Surface {
    #[cfg(test)]
    pub(crate) linking_adapter: Option<crate::linking::TestAdapter>,
    pub(crate) clipboard: crate::clipboard::Controller,
    pub(crate) environment: Option<environment::Controller>,
    /// Re-resolves the system selection colours until the window closes.
    pub(crate) selection_colors: Option<crate::selection_colors::Controller>,
    #[cfg(test)]
    pub(crate) controlled_images: Option<Vec<crate::image_loading::Job>>,
    #[cfg(test)]
    pub(crate) image_kind_reads: usize,
    pub(crate) images: crate::image_loading::Scheduler,
    pub(crate) dropped_files: crate::dropped_files::Shared,
    pub(crate) image_roots: Option<std::sync::Arc<tansy_assets::Roots>>,
    pub(crate) focus_handle: gpui::FocusHandle,
    pub(crate) alert_open: Rc<std::cell::Cell<bool>>,
    pub(crate) close_button_effect: CloseButtonEffect,
    close_button_enabled: Option<bool>,
    pub(crate) alerts: std::cell::RefCell<Option<crate::prompt::Controller>>,
    _activation_subscription: gpui::Subscription,
    motion: Option<crate::motion::Preference>,
    scroller: Option<crate::scroller::Preference>,
    pub(crate) tree: Tree,
    pub(crate) renderer: Renderer,
    pub(crate) root: NodeId,
    pub(crate) background: Option<tansy_core::Color>,
    pub(crate) failed: bool,
    pub(crate) event: EventCallback,
    pub(crate) retired: crate::transport::Retired,
    pub(crate) diagnostic: DiagnosticCallback,
    /// The window this surface draws in, for resets that run outside its updates.
    window: gpui::AnyWindowHandle,
    pub(crate) session: crate::input_method::Session,
    history_input: Option<NodeId>,
    pub(crate) menu_budget: crate::app_menu::RebuildBudget,
    menu_timer: Option<gpui::Task<()>>,
    pub(crate) launch_title: String,
    stepper_timer: Option<gpui::Task<()>>,
    stepper_timer_deadline: Option<(crate::retained::stepper::Generation, std::time::Instant)>,
    #[cfg(test)]
    pub(crate) stepper_timer_starts: usize,
    pub(crate) date_timer: DateTimer,
    modal_timer: Option<gpui::Task<()>>,
    tooltip_timer: Option<gpui::Task<()>>,
    tooltip_timer_deadline: Option<std::time::Instant>,
    #[cfg(test)]
    pub(crate) tooltip_timer_starts: usize,
    pub(crate) indicator_timer: IndicatorTimer,
    pub(crate) caret_timer: CaretTimer,
    #[cfg(test)]
    pub(crate) modal_timer_starts: usize,
    modal_timer_deadline: Option<std::time::Instant>,
}

impl Surface {
    pub(crate) fn execute_clipboard(
        &mut self,
        command: tansy_core::ClipboardCommand,
        stopped: &std::sync::atomic::AtomicBool,
        cx: &gpui::App,
    ) -> Result<tansy_core::ClipboardResult, tansy_core::HostApiError> {
        if self.failed {
            return Err(tansy_core::HostApiError::Stopped);
        }
        self.clipboard.execute(command, self.root, stopped, |text| {
            crate::clipboard::write(text, cx)
        })
    }

    pub(crate) fn execute_linking(
        &self,
        pending: &crate::linking::Pending,
    ) -> Result<tansy_core::LinkResult, tansy_core::HostApiError> {
        if self.failed {
            return Err(tansy_core::HostApiError::Stopped);
        }
        let ordinal = (*pending
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))?;
        crate::linking::execute(
            &pending.command,
            ordinal,
            self.root,
            &self.clipboard.policy,
            &pending.stopped,
            |checked, operation| {
                #[cfg(test)]
                if let Some(adapter) = self.linking_adapter {
                    return adapter(checked, operation);
                }
                crate::linking::native(checked, operation)
            },
        )
    }

    /// A surface drawing `tree` from its registered native root `root`.
    pub(crate) fn new(
        tree: Tree,
        root: NodeId,
        background: Option<tansy_core::Color>,
        event: EventCallback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut renderer = Renderer::new(&tree, root);
        renderer.tooltip_clock(cx.background_executor().clone());
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let activation_subscription =
            cx.observe_window_activation(window, Self::activation_changed);
        cx.set_global(crate::app_menu::CommandTarget {
            root,
            event: event.clone(),
        });
        let stepper_owner = cx.weak_entity();
        let stepper_window = window.window_handle().window_id();
        cx.on_window_closed(move |cx, closed| {
            if closed == stepper_window {
                let _ = stepper_owner.update(cx, |surface, _| surface.stop_stepper_timer());
            }
        })
        .detach();
        cx.on_app_quit(|surface, _| {
            surface.stop_stepper_timer();
            async {}
        })
        .detach();
        let mut surface = Self {
            #[cfg(test)]
            linking_adapter: None,
            clipboard: crate::clipboard::Controller::default(),
            environment: None,
            selection_colors: None,
            #[cfg(test)]
            controlled_images: None,
            #[cfg(test)]
            image_kind_reads: 0,
            images: crate::image_loading::Scheduler::default(),
            image_roots: None,
            dropped_files: std::sync::Arc::default(),
            focus_handle,
            alert_open: Rc::default(),
            close_button_effect: Rc::new(|window, enabled| {
                #[cfg(target_os = "macos")]
                crate::appkit::close_button_enabled(window, enabled);
                #[cfg(not(target_os = "macos"))]
                let _ = (window, enabled);
            }),
            close_button_enabled: Some(true),
            alerts: std::cell::RefCell::default(),
            _activation_subscription: activation_subscription,
            motion: None,
            scroller: None,
            tree,
            renderer,
            root,
            background,
            failed: false,
            event,
            retired: Box::new(|_| {}),
            diagnostic: Rc::new(|_| {}),
            window: window.window_handle(),
            session: crate::input_method::Session::new(crate::input_method::platform()),
            history_input: None,
            menu_budget: crate::app_menu::RebuildBudget {
                last: Some(cx.background_executor().now()),
                ..Default::default()
            },
            menu_timer: None,
            launch_title: String::new(),
            stepper_timer: None,
            stepper_timer_deadline: None,
            #[cfg(test)]
            stepper_timer_starts: 0,
            date_timer: DateTimer::default(),
            modal_timer: None,
            tooltip_timer: None,
            tooltip_timer_deadline: None,
            #[cfg(test)]
            tooltip_timer_starts: 0,
            indicator_timer: IndicatorTimer::default(),
            caret_timer: CaretTimer::default(),
            #[cfg(test)]
            modal_timer_starts: 0,
            modal_timer_deadline: None,
        };
        // A window shown while another app is frontmost is not key, and no activation
        // change reaches it until it becomes key, so its first frame must not draw the
        // active look. Before the colours install, so an active window reads them once.
        surface.activation_changed(window, cx);
        surface.install_selection_colors(window, cx);
        surface
    }

    /// Brings the surface in line with `window.is_window_active()`: once at creation,
    /// then on every activation change GPUI reports. At creation nothing is pressed,
    /// shown or pending, so the inactive branch only sets the flag the next frame reads.
    fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if active {
            self.refresh_preferences(cx);
            // Accent and contrast change in System Settings, while another app is
            // active.
            self.refresh_selection_colors(window, cx);
        } else {
            self.renderer.hide_tooltip(false);
            // The release of a held button goes to the window now active.
            self.cancel_press(cx);
            self.arm_tooltip_timer(cx);
        }
        self.renderer.window_active(&self.tree, active);
        self.arm_date_timer(cx);
        cx.notify();
    }

    /// Reads the motion preference at most once per batch, and only when the batch
    /// creates, attaches, detaches or re-declares a layer whose final declaration has
    /// entry or exit motion: a sheet, or a modal with `fade` or `slide`. Popovers,
    /// menus and tooltips have no layer motion. Runs before the executor arms motion.
    fn refresh_layer_motion(&self, changes: &tansy_core::ChangeSet, cx: &mut Context<Self>) {
        // Activation alone can miss preference changes made while this window
        // stays key. Read once at a layer boundary, never during drawing.
        if changes.live.iter().any(|change| {
            if !change.created && !change.layer() && !change.parent {
                return false;
            }
            let node = self
                .tree
                .get(change.id)
                .unwrap_or_else(|| unreachable!("live change identity must exist"));
            let NodeKind::Element(Kind::View(props)) = node.kind() else {
                return false;
            };
            match props.layer.as_deref() {
                Some(tansy_core::Layer::Sheet(_)) => true,
                Some(tansy_core::Layer::Modal(modal)) => {
                    modal.animation != tansy_core::LayerAnimation::None
                }
                Some(tansy_core::Layer::Popover(_)) | None => false,
            }
        }) && let Some(motion) = &self.motion
        {
            motion.refresh(cx);
        }
    }

    pub(crate) fn follow_motion(
        &mut self,
        preference: crate::motion::Preference,
        cx: &mut Context<Self>,
    ) {
        preference.refresh(cx);
        self.motion = Some(preference);
    }

    /// Follows the system scroller style from now on: read now and on every
    /// activation (the activation observer notifies), never per frame. Without a
    /// preference, or when it reports nothing, indicators are always shown.
    pub(crate) fn follow_scroller_style(
        &mut self,
        preference: crate::scroller::Preference,
        cx: &mut Context<Self>,
    ) {
        self.scroller = Some(preference);
        if self.refresh_scroller_style() {
            cx.notify();
        }
    }

    /// Re-reads the motion and scroller-style preferences, on activation.
    fn refresh_preferences(&mut self, cx: &mut Context<Self>) {
        if let Some(motion) = &self.motion {
            motion.refresh(cx);
        }
        self.refresh_scroller_style();
    }

    /// Reads the scroller style; returns whether the renderer's changed.
    fn refresh_scroller_style(&mut self) -> bool {
        let Some(overlay) = self
            .scroller
            .as_ref()
            .and_then(crate::scroller::Preference::overlay)
        else {
            return false;
        };
        self.renderer.set_overlay_scrollers(overlay)
    }

    /// Owns at most one wake for the end of an overlay scroll indicator's hold; the
    /// frame it requests starts the fade, whose own frames finish it. Dropping a
    /// replaced task cancels its timer. A window at rest arms nothing.
    pub(crate) fn arm_indicator_timer(&mut self, cx: &mut Context<Self>) {
        let deadline = self.renderer.indicator_deadline();
        if deadline == self.indicator_timer.deadline {
            return;
        }
        self.indicator_timer.task = None;
        self.indicator_timer.deadline = deadline;
        if let Some(deadline) = deadline {
            #[cfg(test)]
            {
                self.indicator_timer.starts += 1;
            }
            let timer = cx
                .background_executor()
                .timer(deadline.saturating_duration_since(cx.background_executor().now()));
            self.indicator_timer.task = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    // Cleared before the frame re-arms, so a wake that finds the hold
                    // still running (it was extended) arms again rather than stopping.
                    surface.indicator_timer.task = None;
                    surface.indicator_timer.deadline = None;
                    cx.notify();
                });
            }));
        }
    }

    /// Owns at most one wake, for the next toggle of the caret the latest frame blinked
    /// (`Renderer::caret_frame`). The wake only requests a frame, whose paint reads the
    /// phase from the clock and arms the toggle after it: no layout, batch or JS. A
    /// frame with no blinking caret (no focused editable input, an inactive window, a
    /// range selection, a caret scrolled or clipped out of view) drops the task, so an
    /// idle window has no wake. Dropping a replaced task cancels its timer.
    pub(crate) fn arm_caret_timer(&mut self, cx: &mut Context<Self>) {
        let deadline = self.renderer.caret_deadline();
        if deadline == self.caret_timer.deadline {
            return;
        }
        self.caret_timer.task = None;
        self.caret_timer.deadline = deadline;
        if let Some(deadline) = deadline {
            #[cfg(test)]
            {
                self.caret_timer.starts += 1;
            }
            let timer = cx
                .background_executor()
                .timer(deadline.saturating_duration_since(cx.background_executor().now()));
            self.caret_timer.task = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    // Cleared first, so the frame re-arms even for the same toggle (a
                    // window that drew no frame since keeps no stale deadline).
                    surface.caret_timer.task = None;
                    surface.caret_timer.deadline = None;
                    cx.notify();
                });
            }));
        }
    }

    fn image_events(&self, events: Vec<Event>, cx: &mut Context<Self>) {
        if !events.is_empty() {
            let callback = self.event.clone();
            cx.defer(move |_| {
                for event in events {
                    callback(event);
                }
            });
        }
    }

    fn start_image(&mut self, job: crate::image_loading::Job, cx: &mut Context<Self>) {
        let events = self
            .images
            .started(&job)
            .into_iter()
            .filter_map(|request| {
                request.event(
                    &self.tree,
                    EventKind::ImageLoadStart {
                        request: request.source.request,
                    },
                )
            })
            .collect();
        self.image_events(events, cx);
        #[cfg(test)]
        if let Some(jobs) = &mut self.controlled_images {
            jobs.push(job);
            return;
        }
        let roots = self.image_roots.clone();
        let worker_job = job.clone();
        let dropped = self.dropped_files.clone();
        let worker = cx.background_executor().spawn(async move {
            crate::image_loading::load_with_dropped(&worker_job, roots.as_deref(), &dropped)
        });
        cx.spawn(async move |surface, cx| {
            let result = worker.await;
            let _ = surface.update(cx, |surface, cx| surface.finish_image(&job, result, cx));
        })
        .detach();
    }

    pub(crate) fn finish_image(
        &mut self,
        job: &crate::image_loading::Job,
        result: Result<tansy_assets::DecodedImage, tansy_assets::LoadError>,
        cx: &mut Context<Self>,
    ) {
        let result = result
            .map_err(|error| crate::image_loading::error_code(&error))
            .and_then(|decoded| {
                let width = tansy_core::ImageDimension::try_from(decoded.width)
                    .map_err(|_| tansy_core::ImageErrorCode::Decode)?;
                let height = tansy_core::ImageDimension::try_from(decoded.height)
                    .map_err(|_| tansy_core::ImageErrorCode::Decode)?;
                crate::retained::image::ReadyImage::from_bgra(
                    decoded.width,
                    decoded.height,
                    decoded.bgra,
                )
                .map(|ready| crate::image_loading::CachedImage {
                    ready,
                    width,
                    height,
                })
                .map_err(|_| tansy_core::ImageErrorCode::Decode)
            });
        let deliveries = self.images.finish(job, result);
        self.clear_evicted_images(cx);
        for (request, result) in deliveries {
            self.deliver_image(&request, result, cx);
        }
        if let Some(next) = self.images.complete() {
            self.start_image(next, cx);
        }
    }

    fn clear_evicted_images(&mut self, cx: &mut Context<Self>) {
        for node in self.images.cleared.drain(..) {
            self.renderer.reset_image(node);
        }
        let retired = std::mem::take(&mut self.images.retired);
        if !retired.is_empty() {
            let window = self.window;
            #[cfg(test)]
            let drops = self.images.drops.clone();
            // Deferred effects run after the outer GPUI update, including any paint
            // it assembles. No sprite in the frame being assembled can be evicted.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    for ready in retired {
                        cx.drop_image(ready.bitmap, Some(window));
                        #[cfg(test)]
                        drops.set(drops.get() + 1);
                    }
                });
            });
        }
    }

    fn deliver_image(
        &mut self,
        job: &crate::image_loading::Job,
        result: crate::image_loading::Outcome,
        cx: &mut Context<Self>,
    ) {
        if self.failed || job.current(&self.tree).is_none() {
            return;
        }
        let request = job.source.request;
        let kind = match result {
            Ok(image) => {
                self.renderer.set_ready_image(job.node, image.ready);
                cx.notify();
                EventKind::ImageLoad {
                    request,
                    width: image.width,
                    height: image.height,
                }
            }
            Err(code) => EventKind::ImageError { request, code },
        };
        self.image_events(job.event(&self.tree, kind).into_iter().collect(), cx);
    }

    pub(crate) fn apply_observed(
        &mut self,
        batch: Batch,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, ApplyError> {
        let active = !self.failed;
        self.apply(batch, cx)
            .map(|()| active.then(|| self.tree.revision()))
    }

    pub(crate) fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) -> Result<(), ApplyError> {
        if !self.failed {
            let stepper_config_patch = self.renderer.stepper_config_patch(&batch);
            match self.tree.apply(batch) {
                Ok(changes) => {
                    if stepper_config_patch {
                        self.renderer.stop_stepper(&self.tree);
                    }
                    self.apply_declarations(&changes, cx);
                    for id in &changes.destroyed {
                        self.images.retire(*id);
                    }
                    let mut jobs = Vec::new();
                    let mut events = Vec::new();
                    for change in changes
                        .live
                        .iter()
                        .filter(|change| (change.created && changes.created_images) || change.image)
                    {
                        #[cfg(test)]
                        {
                            self.image_kind_reads += 1;
                        }
                        if let NodeKind::Element(Kind::Image(props)) = self
                            .tree
                            .get(change.id)
                            .unwrap_or_else(|| unreachable!("live change identity must exist"))
                            .kind()
                            && let Some(job) = self.images.changed(change.id, props)
                        {
                            self.renderer.reset_image(change.id);
                            match self.images.admit_with_dropped(job, &self.dropped_files) {
                                Ok(crate::image_loading::Admission::Work(job)) => jobs.push(job),
                                Ok(crate::image_loading::Admission::Waiting) => {}
                                Ok(crate::image_loading::Admission::Started(job)) => {
                                    if let Some(event) = job.event(
                                        &self.tree,
                                        EventKind::ImageLoadStart {
                                            request: job.source.request,
                                        },
                                    ) {
                                        events.push(event);
                                    }
                                }
                                Ok(crate::image_loading::Admission::Hit(job, result)) => {
                                    self.image_events(
                                        job.event(
                                            &self.tree,
                                            EventKind::ImageLoadStart {
                                                request: job.source.request,
                                            },
                                        )
                                        .into_iter()
                                        .collect(),
                                        cx,
                                    );
                                    self.deliver_image(&job, result, cx);
                                }
                                Err(job) => {
                                    if let Some(event) = job.event(
                                        &self.tree,
                                        EventKind::ImageError {
                                            request: job.source.request,
                                            code: tansy_core::ImageErrorCode::ResourceLimit,
                                        },
                                    ) {
                                        events.push(event);
                                    }
                                }
                            }
                        }
                    }
                    self.clear_evicted_images(cx);
                    // Replies and range re-snaps describe the state this batch left, so
                    // they precede the focus events the renderer derives from it below.
                    self.renderer.post_input_replies(&self.tree, &changes);
                    self.renderer.post_slider_events(&changes);
                    self.renderer.post_selection_events(&changes);
                    self.refresh_layer_motion(&changes, cx);
                    self.renderer.prepare_modal_commit(cx);
                    self.renderer.apply(&self.tree, &changes);
                    self.arm_stepper_timer(cx);
                    self.arm_modal_timer(cx);
                    self.arm_tooltip_timer(cx);
                    self.image_events(events, cx);
                    for job in jobs {
                        self.start_image(job, cx);
                    }
                    if !changes.retired_channels.is_empty() {
                        (self.retired)(&changes.retired_channels);
                    }
                }
                Err(error) => {
                    // The tree rolled back and the renderer never saw the batch, so
                    // frames keep drawing the last accepted tree.
                    self.failed = true;
                    self.stop_stepper_timer();
                    self.environment = None;
                    self.images.stop();
                    return Err(error);
                }
            }
            self.finish_commit(cx);
        }
        Ok(())
    }

    fn finish_commit(&mut self, cx: &mut Context<Self>) {
        // A commit can destroy, hide, detach or unfocus the composing input.
        self.settle_composition(cx);
        let events = self.renderer.focus_events();
        if !events.is_empty() {
            let callback = self.event.clone();
            cx.defer(move |_| {
                for event in events {
                    callback(event);
                }
            });
        }
        cx.notify();
    }

    fn apply_declarations(&mut self, changes: &tansy_core::ChangeSet, cx: &mut Context<Self>) {
        if changes.menu_bar {
            self.update_menu(cx);
        }
        if changes.window {
            self.update_window_declaration(cx);
        }
    }

    /// Applies the retained window state, restoring the launch state when absent.
    fn update_window_declaration(&self, cx: &mut Context<Self>) {
        let declaration = self.tree.window_declaration(self.root);
        let title =
            declaration.map_or_else(|| self.launch_title.clone(), |value| value.title.clone());
        let edited = declaration.is_some_and(|value| value.edited);
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(menu) = cx.try_global::<crate::app_menu::WindowMenu>() {
                    menu.effects.window_declaration(window, &title, edited);
                } else {
                    window.set_window_title(&title);
                    window.set_window_edited(edited);
                }
            });
        });
    }

    fn menu_diagnostic(&self, diagnostic: crate::RenderDiagnostic, cx: &mut Context<Self>) {
        let callback = self.diagnostic.clone();
        cx.defer(move |_| callback(diagnostic));
    }

    fn update_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu_budget.exhausted {
            return;
        }
        let now = cx.background_executor().now();
        if let Some(deadline) = self.menu_budget.deadline()
            && now < deadline
        {
            if self.menu_timer.is_none() {
                let timer = cx.background_executor().timer(deadline - now);
                self.menu_timer = Some(cx.spawn(async move |surface, cx| {
                    timer.await;
                    let _ = surface.update(cx, |surface, cx| {
                        surface.menu_timer = None;
                        surface.update_menu(cx);
                    });
                }));
            }
            return;
        }
        self.menu_timer = None;
        let app_name = cx
            .try_global::<crate::app_menu::WindowMenu>()
            .map_or("Tansy", |menu| menu.app_name.as_str());
        let result = crate::app_menu::declared_menus(self.tree.menu_bar(self.root), app_name, cx);
        debug_assert!(result.is_ok(), "validated menu shortcuts must load");
        let Ok((mut menus, mut bindings)) = result else {
            self.menu_budget.exhausted = true;
            self.menu_diagnostic(crate::RenderDiagnostic::MenuShortcut, cx);
            return;
        };
        let count = crate::app_menu::action_count(&menus);
        if count > crate::app_menu::RebuildBudget::CAP - self.menu_budget.rebuilt {
            self.menu_budget.exhausted = true;
            // One fixed-cost final rebuild removes commands whose JS tokens are stale.
            let defaults = crate::app_menu::declared_menus(None, app_name, cx);
            debug_assert!(defaults.is_ok(), "default shortcuts must load");
            let Ok(defaults) = defaults else {
                self.menu_diagnostic(crate::RenderDiagnostic::MenuShortcut, cx);
                return;
            };
            (menus, bindings) = defaults;
            self.menu_diagnostic(crate::RenderDiagnostic::MenuBudget, cx);
        }
        cx.clear_key_bindings();
        cx.bind_keys(bindings);
        self.menu_budget.rebuilt += crate::app_menu::action_count(&menus);
        cx.set_menus(menus);
        self.menu_budget.last = Some(now);
    }

    fn stop_stepper_timer(&mut self) {
        self.renderer.stop_stepper(&self.tree);
        self.stepper_timer = None;
        self.stepper_timer_deadline = None;
        self.date_timer.cancel();
    }

    /// Owns one cancellable repeat wake for the one native held Stepper, and settles
    /// the date field's segment cursor and pending-digit wake (`arm_date_timer`),
    /// since every input and commit that can move a hold can also move focus.
    pub(crate) fn arm_stepper_timer(&mut self, cx: &mut Context<Self>) {
        self.arm_date_timer(cx);
        if self.failed || self.alert_open.get() {
            self.renderer.stop_stepper(&self.tree);
        }
        if self.renderer.revalidate_stepper(&self.tree) {
            cx.notify();
        }
        let deadline = self.renderer.stepper_deadline();
        if deadline == self.stepper_timer_deadline {
            return;
        }
        self.stepper_timer = None;
        self.stepper_timer_deadline = deadline;
        if let Some(expected) = deadline {
            #[cfg(test)]
            {
                self.stepper_timer_starts += 1;
            }
            let timer = cx.background_executor().timer(
                expected
                    .1
                    .saturating_duration_since(cx.background_executor().now()),
            );
            self.stepper_timer = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    if surface.stepper_timer_deadline != Some(expected)
                        || surface.renderer.stepper_deadline() != Some(expected)
                    {
                        return;
                    }
                    surface.stepper_timer = None;
                    surface.stepper_timer_deadline = None;
                    if surface.failed || surface.alert_open.get() {
                        surface.renderer.stop_stepper(&surface.tree);
                    }
                    let changed = surface
                        .renderer
                        .expire_stepper(cx.background_executor().now(), &mut surface.tree);
                    surface.arm_stepper_timer(cx);
                    surface.deliver_deferred(cx);
                    surface.deliver_frame_output(cx);
                    if changed {
                        cx.notify();
                    }
                });
            }));
        }
    }

    /// Settles the date segment cursor with focus (a blur or deactivation commits the
    /// buffer, a controlled replacement drops it), then owns the one 500 ms wake of a
    /// pending digit buffer (A1): armed for an armed buffer's generation, replaced when
    /// a digit (accepted or rejected, NP-1 R2) moves it, cancelled when a Backspace
    /// leaves the buffer unarmed (R1) or the buffer commits or is dropped.
    /// An idle field arms nothing and requests no frame. The activation observer calls
    /// it after `window_active`, so deactivation commits; the frame its notify
    /// requests delivers the `value_change`.
    pub(crate) fn arm_date_timer(&mut self, cx: &mut Context<Self>) {
        if self.failed {
            self.date_timer.cancel();
            return;
        }
        if self.renderer.settle_date(&mut self.tree) {
            cx.notify();
        }
        let generation = self.renderer.date_deadline();
        if generation == self.date_timer.generation {
            return;
        }
        // Dropping the replaced task cancels its wake.
        self.date_timer.cancel();
        let Some(expected) = generation else {
            return;
        };
        #[cfg(test)]
        {
            self.date_timer.starts += 1;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(DATE_COMMIT_DELAY_MS));
        self.date_timer.generation = Some(expected);
        self.date_timer.task = Some(cx.spawn(async move |surface, cx| {
            timer.await;
            let _ = surface.update(cx, |surface, cx| {
                if surface.date_timer.generation != Some(expected) {
                    return;
                }
                surface.date_timer.cancel();
                if surface.failed {
                    return;
                }
                let changed = surface.renderer.expire_date(&mut surface.tree, expected);
                surface.arm_date_timer(cx);
                surface.deliver_deferred(cx);
                if changed {
                    cx.notify();
                }
            });
        }));
    }

    /// Keeps one cancellable timer for all closing layers, including occluded windows.
    pub(crate) fn arm_modal_timer(&mut self, cx: &mut Context<Self>) {
        self.renderer.expire_modals(cx);
        let deadline = self.renderer.modal_deadline();
        if deadline == self.modal_timer_deadline {
            return;
        }
        // Dropping the old task cancels its wake; layer generations also invalidate reopen deadlines.
        self.modal_timer = None;
        self.modal_timer_deadline = deadline;
        if let Some(deadline) = deadline {
            #[cfg(test)]
            {
                self.modal_timer_starts += 1;
            }
            let timer = cx
                .background_executor()
                .timer(deadline.saturating_duration_since(cx.background_executor().now()));
            self.modal_timer = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    surface.modal_timer_deadline = None;
                    surface.modal_timer = None;
                    surface.arm_modal_timer(cx);
                    let events = surface.renderer.focus_events();
                    surface.image_events(events, cx);
                    cx.notify();
                });
            }));
        }
    }

    /// Owns at most one tooltip wake; dropping a replaced task cancels its timer.
    pub(crate) fn arm_tooltip_timer(&mut self, cx: &mut Context<Self>) {
        let deadline = self.renderer.tooltip_deadline();
        if deadline == self.tooltip_timer_deadline {
            return;
        }
        self.tooltip_timer = None;
        self.tooltip_timer_deadline = deadline;
        if let Some(deadline) = deadline {
            #[cfg(test)]
            {
                self.tooltip_timer_starts += 1;
            }
            let timer = cx
                .background_executor()
                .timer(deadline.saturating_duration_since(cx.background_executor().now()));
            self.tooltip_timer = Some(cx.spawn(async move |surface, cx| {
                timer.await;
                let _ = surface.update(cx, |surface, cx| {
                    surface.tooltip_timer = None;
                    surface.tooltip_timer_deadline = None;
                    surface.renderer.tooltip_due(cx.background_executor().now());
                    cx.notify();
                });
            }));
        }
    }

    /// Ends a held press without completing it when its release will go elsewhere (an
    /// alert sheet or another window takes the input). Also ends a file session whose
    /// exit may go unseen. The `slide_end` it may queue is delivered after the current
    /// entity lease, like other surface events.
    pub(crate) fn cancel_press(&mut self, cx: &mut Context<Self>) {
        let mut repaint = self.renderer.end_file_drag(&self.tree);
        repaint |= self.renderer.cancel_press(&self.tree);
        self.arm_stepper_timer(cx);
        if repaint {
            cx.notify();
        }
        self.deliver_deferred(cx);
    }

    /// Completes a pointer release. Returns the press to deliver and its callback, so
    /// the caller can invoke user code after its entity lease ends, and whether ending
    /// the press needs a frame to remove pressed overlays.
    pub(crate) fn release(
        &mut self,
        position: Point<Pixels>,
        primary: bool,
    ) -> (Option<(Event, EventCallback)>, bool) {
        let consumed = self.renderer.take_consumed_pointer();
        let release = self
            .renderer
            .release(&self.tree, position, primary && !consumed);
        let press = release
            .target
            .filter(|&node| {
                self.deliverable(node) && self.renderer.in_pointer_scope(&self.tree, node)
            })
            .map(|node| {
                (
                    Event {
                        node,
                        kind: EventKind::Press,
                    },
                    self.event.clone(),
                )
            });
        (press, release.repaint)
    }

    /// Applies `command` to input `id` through core's single native edit path, which
    /// enforces read-only, length and budget rules for every route. On a change it
    /// queues the input's snapshot, schedules a frame and moves the IME candidate
    /// window. A refused command (read-only, over a limit) is a native no-op.
    fn edit_input(
        &mut self,
        id: NodeId,
        command: EditCommand<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> EditEffect {
        let effect = match self.tree.edit_input(id, command) {
            Ok(effect) => effect,
            Err(refusal) => {
                // Callers route only to the live focused input, so just the field's own
                // rules (read-only, length, budget, revision) can refuse.
                debug_assert!(
                    !matches!(
                        refusal,
                        InputEditError::UnknownNode { .. } | InputEditError::NotInput { .. }
                    ),
                    "{refusal}"
                );
                EditEffect::Unchanged
            }
        };
        if effect != EditEffect::Unchanged {
            let marked = self
                .tree
                .edit_state(id)
                .is_some_and(|edit| edit.marked_range().is_some());
            self.session.track(id, marked);
            self.renderer.post_text_change(
                &mut self.tree,
                id,
                matches!(effect, EditEffect::Changed { text: true, .. }),
            );
            window.invalidate_character_coordinates();
            cx.notify();
        }
        effect
    }

    /// Runs a key-down's editing meaning on focused input `id`. Returns whether the
    /// key was consumed, so GPUI stops propagating it to platform text input.
    fn input_key(
        &mut self,
        id: NodeId,
        keystroke: &Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tansy_core::NodeKind::Element(tansy_core::Kind::TextInput(input))) =
            self.tree.get(id).map(tansy_core::NodeRef::kind)
        else {
            unreachable!("keys route only to the live focused TextInput");
        };
        let multiline = input.multiline;
        let action = match multiline {
            Some(config) => crate::retained::multiline_key_action(
                &keystroke.key,
                keystroke.modifiers,
                config.enter(),
            ),
            None => crate::retained::key_action(&keystroke.key, keystroke.modifiers),
        };
        let Some(action) = action else {
            return false;
        };
        self.run_input_action(id, action, window, cx);
        true
    }

    /// Runs Copy or Select All on the window's text selection, with no input focused:
    /// the one path for both a key and an Edit menu item. Copy writes the selected
    /// text, across spans and LFs, to the clipboard; a collapsed or absent selection
    /// writes nothing. Returns whether it acted, which is whether a key is consumed.
    fn run_selection_action(
        &mut self,
        action: &crate::retained::KeyAction,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            crate::retained::KeyAction::Copy { cut: false } => {
                let Some(text) = self.renderer.text_to_copy() else {
                    return false;
                };
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
                true
            }
            crate::retained::KeyAction::Edit(EditCommand::SelectAll) => {
                self.renderer.select_all_text()
            }
            _ => false,
        }
    }

    /// Runs `action` on focused input `id`: the one path for both a key and an Edit
    /// menu item, so an item does exactly what its key does (minus the key events).
    fn run_input_action(
        &mut self,
        id: NodeId,
        action: crate::retained::KeyAction,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            crate::retained::KeyAction::Edit(command) => {
                self.input_edit_command(id, command, window, cx);
            }
            crate::retained::KeyAction::Copy { cut } => {
                let selected = self.tree.edit_state(id).and_then(|edit| {
                    let selected = edit.selected_text();
                    (!selected.is_empty()).then(|| selected.to_owned())
                });
                let has_selection = selected.is_some();
                if let Some(text) = selected {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
                if cut {
                    let command = if has_selection {
                        EditCommand::Cut
                    } else {
                        EditCommand::CloseHistory
                    };
                    self.input_edit_command(id, command, window, cx);
                }
            }
            crate::retained::KeyAction::Paste => {
                if let Some(text) = cx
                    .read_from_clipboard()
                    .as_ref()
                    .and_then(crate::retained::KeyAction::clipboard_text)
                {
                    self.input_edit_command(id, EditCommand::Paste { text: &text }, window, cx);
                }
            }
            crate::retained::KeyAction::Submit => self.renderer.post_submit(&self.tree, id),
            crate::retained::KeyAction::Traverse => {}
            crate::retained::KeyAction::Caret { motion, extend } => {
                if let Some(plan) = self.renderer.caret_plan(&mut self.tree, id, motion, window) {
                    let command = EditCommand::MoveTo {
                        offset: editing::ByteOffset(plan.offset),
                        extend,
                    };
                    self.input_edit_command(id, command, window, cx);
                    if self.renderer.finish_caret_move(&self.tree, id, &plan) {
                        window.invalidate_character_coordinates();
                    }
                }
            }
            crate::retained::KeyAction::DeleteToLineStart => {
                if let Some(command) = self
                    .renderer
                    .line_start_deletion(&mut self.tree, id, window)
                {
                    self.input_edit_command(id, command, window, cx);
                }
            }
        }
    }

    /// Applies an app command and notifies the platform of the resulting state.
    fn input_edit_command(
        &mut self,
        id: NodeId,
        command: EditCommand<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // These edits come from the app, not the platform text system; the macOS
        // backend currently ignores both notifications.
        if let EditEffect::Changed { text, .. } = self.edit_input(id, command, window, cx) {
            if text {
                window.notify_text_input_changed(&self.focus_handle);
            } else {
                window.notify_text_selection_changed(&self.focus_handle);
            }
        }
    }

    /// Queues final-frame range events and rendering diagnostics for delivery after the
    /// current entity lease and the frame end. GPUI draws inside `App::update`, whose
    /// final `flush_effects` runs deferred effects once the window is restored
    /// (gpui `app.rs` `update_window_erased`, `finish_update`, `apply_defer_effect`), so
    /// the callback never runs inside layout or paint and may re-enter handles.
    pub(crate) fn deliver_frame_output(&mut self, cx: &mut Context<Self>) {
        let events = self.renderer.list_requests(&self.tree);
        if !events.is_empty() {
            let callback = self.event.clone();
            cx.defer(move |_| {
                for event in events {
                    callback(event);
                }
            });
        }
        self.deliver_diagnostics(cx);
    }

    /// Queues the renderer's pending diagnostics for delivery after the current entity
    /// lease; costs nothing when none is pending.
    fn deliver_diagnostics(&mut self, cx: &mut Context<Self>) {
        let diagnostics = self.renderer.take_diagnostics();
        if !diagnostics.is_empty() {
            let callback = self.diagnostic.clone();
            cx.defer(move |_| {
                for diagnostic in diagnostics {
                    callback(diagnostic);
                }
            });
        }
    }

    /// Queues the renderer's pending events for delivery after the current entity
    /// lease ends, so a callback may re-enter the surface. Deferred effects run when
    /// GPUI's current update finishes, before the next platform event.
    fn deliver_deferred(&mut self, cx: &mut Context<Self>) {
        let events = self.renderer.focus_events();
        if !events.is_empty() {
            let callback = self.event.clone();
            cx.defer(move |_| {
                for event in events {
                    callback(event);
                }
            });
        }
    }

    /// Ends the composition if its input is no longer the routed input, or no longer
    /// holds the mark (a commit replaced it). Call after anything that can move focus or
    /// change an input outside the platform handler.
    pub(crate) fn settle_composition(&mut self, cx: &mut Context<Self>) {
        let focused = self.renderer.focused_input(&self.tree);
        if self.history_input != focused {
            for id in self.history_input.into_iter().chain(focused) {
                // The previous target may have been destroyed by this commit.
                if self.tree.edit_state(id).is_some() {
                    let _ = self.tree.edit_input(id, EditCommand::CloseHistory);
                }
            }
            self.history_input = focused;
        }
        let Some(owner) = self.session.owner() else {
            return;
        };
        let composing = self.renderer.focused_input(&self.tree) == Some(owner)
            && self
                .tree
                .edit_state(owner)
                .is_some_and(|edit| edit.marked_range().is_some());
        if !composing {
            self.commit_composition(cx);
        }
    }

    /// Commits the composing input's marked text as plain text in that input, posting
    /// its snapshot, then has the platform discard its session. Until the discard has
    /// run, input-method callbacks are dropped, so the old composition can never reach
    /// whichever input is routed next. A no-op without a composition.
    pub(crate) fn commit_composition(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.session.owner() else {
            return;
        };
        if self
            .tree
            .edit_state(owner)
            .is_some_and(|edit| edit.marked_range().is_some())
        {
            // Unmark changes no text, so only an exhausted edit revision can refuse it;
            // the mark then stays in the model and the platform session still ends.
            if let Ok(EditEffect::Changed { .. }) = self.tree.edit_input(owner, EditCommand::Unmark)
            {
                self.renderer.post_text_change(&mut self.tree, owner, false);
            }
            cx.notify();
        }
        let Some(reset) = self.session.end() else {
            return;
        };
        let window = self.window;
        cx.spawn(async move |surface, cx| {
            // A foreground task runs between GPUI updates, with nothing leased, so an
            // input-method callback AppKit makes from inside the discard reaches the
            // surface and is dropped there instead of failing to borrow the app.
            let discard = cx
                .update_window(window, |_, window, _| reset(window))
                .ok()
                .flatten();
            if let Some(discard) = discard {
                discard();
            }
            // A closed window has no surface left to reopen the gate on.
            let _ = cx.update_window(window, |_, window, cx| {
                window.invalidate_character_coordinates();
                surface.update(cx, |surface, cx| {
                    surface.session.finish();
                    cx.notify();
                })
            });
        })
        .detach();
    }

    /// An input-method edit (set, commit or end marked text): dropped while a session
    /// reset is pending, because it belongs to the composition being discarded and
    /// would otherwise land in whichever input is routed now.
    fn composition_edit(
        &mut self,
        command: EditCommand<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session.resetting() {
            self.platform_edit(command, window, cx);
        }
    }

    /// The edit state of the input the platform handler may address now, if any.
    fn routed(&self) -> Option<(NodeId, &editing::EditState)> {
        let id = self.renderer.focused_input(&self.tree)?;
        Some((id, self.tree.edit_state(id)?))
    }

    /// Whether focused input `id` accepts text; only called with a routed input.
    fn editable(&self, id: NodeId) -> bool {
        matches!(
            self.tree.get(id).map(tansy_core::NodeRef::kind),
            Some(NodeKind::Element(Kind::TextInput(input))) if input.editable
        )
    }

    /// A platform edit: routed to the focused input, or dropped when none is focused
    /// (the handler outlives the field it was registered for).
    fn platform_edit(&mut self, command: EditCommand<'_>, window: &Window, cx: &mut Context<Self>) {
        if let Some(id) = self.renderer.focused_input(&self.tree) {
            self.edit_input(id, command, window, cx);
            self.deliver_deferred(cx);
        }
    }

    /// A press reaches only a live, interested node that is attached to this surface's
    /// root with no hidden ancestor. Geometry can be a frame older than the tree.
    fn deliverable(&self, node: NodeId) -> bool {
        let Some(target) = self.tree.get(node) else {
            return false;
        };
        let interested = crate::retained::props(target).is_some_and(|props| props.press);
        let mut ancestor = Some(target);
        while let Some(node) = ancestor {
            if crate::retained::props(node).is_some_and(|props| props.hidden) {
                return false;
            }
            if node.id() == self.root {
                return interested;
            }
            ancestor = node.parent();
        }
        false
    }
}

impl Surface {
    /// Registers the listener of each Edit menu item that applies now, by
    /// `edit_availability`. The native menu validates an item by whether its action
    /// has a listener on the focused path, so an item this frame leaves out is greyed
    /// out; one it adds re-resolves its target when it runs.
    fn edit_items(
        &self,
        host: gpui::Stateful<gpui::Div>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::app_menu::{Copy, Cut, Paste, Redo, SelectAll, Undo};
        use crate::retained::KeyAction;
        if self.alert_open.get() {
            return host;
        }
        let availability = self.renderer.edit_availability(&self.tree);
        let surface = cx.entity().downgrade();
        let host = edit_item::<Undo>(
            host,
            availability.undo(),
            &surface,
            KeyAction::Edit(EditCommand::Undo),
        );
        let host = edit_item::<Redo>(
            host,
            availability.redo(),
            &surface,
            KeyAction::Edit(EditCommand::Redo),
        );
        let host = edit_item::<Cut>(
            host,
            availability.cut(),
            &surface,
            KeyAction::Copy { cut: true },
        );
        let host = edit_item::<Copy>(
            host,
            availability.copy(),
            &surface,
            KeyAction::Copy { cut: false },
        );
        let host = edit_item::<Paste>(host, availability.paste(), &surface, KeyAction::Paste);
        edit_item::<SelectAll>(
            host,
            availability.select_all(),
            &surface,
            KeyAction::Edit(EditCommand::SelectAll),
        )
    }
}

/// Adds Edit item `A`'s listener to `host` when the item is `available`.
fn edit_item<A: gpui::Action>(
    host: gpui::Stateful<gpui::Div>,
    available: bool,
    surface: &WeakEntity<Surface>,
    action: crate::retained::KeyAction,
) -> gpui::Stateful<gpui::Div> {
    if !available {
        return host;
    }
    let surface = surface.clone();
    host.on_action(move |_: &A, window, cx| menu_edit(&surface, action.clone(), window, cx))
}

/// Runs an Edit menu item through the input key path, on the input focused when it
/// runs: the frame that registered the item may be older than the tree. It is not a
/// key, so it posts no `key_down`; the edit's own events are delivered after the
/// entity lease, as for a key.
fn menu_edit(
    surface: &WeakEntity<Surface>,
    action: crate::retained::KeyAction,
    window: &Window,
    cx: &mut App,
) {
    let delivery = surface.update(cx, |surface, cx| {
        // The target is resolved now, not when the item was offered: a focused input
        // wins, else the text selection; with neither the item does nothing, as its
        // key would.
        if !surface.alert_open.get() {
            match surface.renderer.focused_input(&surface.tree) {
                Some(id) => surface.run_input_action(id, action, window, cx),
                None => {
                    surface.run_selection_action(&action, cx);
                }
            }
        }
        surface.settle_composition(cx);
        cx.notify();
        (surface.renderer.focus_events(), surface.event.clone())
    });
    if let Ok((events, callback)) = delivery {
        for event in events {
            callback(event);
        }
    }
}

impl Surface {
    fn window_items(
        &mut self,
        host: gpui::Stateful<gpui::Div>,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use crate::app_menu::{About, CloseWindow, Minimize, WindowMenu, Zoom};

        // AppKit owns this control while its native alert sheet is attached. Its
        // teardown can restore the button, invalidating our last applied value.
        if self.alert_open.get() {
            self.close_button_enabled = None;
        } else {
            let enabled = !self.renderer.sheet_presented(&self.tree);
            if self.close_button_enabled != Some(enabled) {
                (self.close_button_effect)(window, enabled);
                self.close_button_enabled = Some(enabled);
            }
        }
        let Some(menu) = cx.try_global::<WindowMenu>() else {
            return host;
        };
        let minimize = menu.effects.clone();
        let zoom = menu.effects.clone();
        let host = host
            .on_action(move |_: &Minimize, window, _| minimize.minimize(window))
            .on_action(move |_: &Zoom, window, _| zoom.zoom(window));
        if self.alert_open.get() {
            return host;
        }
        // An in-window sheet withdraws only Close Window, as AppKit does while a sheet
        // is attached, until the sheet is dismissed. Read at render from the renderer,
        // so the item follows the frame that shows (or stops showing) the sheet.
        let host = if self.renderer.sheet_presented(&self.tree) {
            host
        } else {
            let surface = cx.entity().downgrade();
            host.on_action(move |_: &CloseWindow, window, cx| {
                // A commit may have opened a sheet since this listener was rendered.
                let can_close = surface.upgrade().is_some_and(|entity| {
                    let surface = entity.read(cx);
                    !surface.alert_open.get() && !surface.renderer.sheet_presented(&surface.tree)
                });
                if can_close {
                    window.remove_window();
                }
            })
        };
        let Some(alerts) = self.alerts.borrow().clone() else {
            return host;
        };
        let name = menu.app_name.clone();
        host.on_action(move |_: &About, _, cx| {
            // The action holds the window lease; prompt presentation needs its own update.
            let alerts = alerts.clone();
            let name = name.clone();
            cx.defer(move |cx| alerts.about(&name, cx));
        })
    }
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renderer.consume_input_damage(&mut self.tree, window);
        // A GPUI read, no platform call: selections show their active colour only
        // while the surface holds GPUI focus.
        self.renderer
            .set_surface_focused(self.focus_handle.is_focused(window));
        let key_down_surface = cx.entity().downgrade();
        let key_up_surface = key_down_surface.clone();
        let drop_surface = key_down_surface.clone();
        let snapshot = window
            .is_a11y_active()
            .then(crate::retained::a11y::SharedSnapshot::default);
        let host = div()
            .id("tansy-surface")
            .size_full()
            .track_focus(&self.focus_handle)
            .role(gpui::Role::Group)
            // No tab_index: Tansy traverses its own tree behind this one handle.
            .on_key_down(move |event, window, cx| {
                dispatch_key(
                    &key_down_surface,
                    &event.keystroke,
                    true,
                    event.is_held,
                    window,
                    cx,
                );
            })
            .on_key_up(move |event, window, cx| {
                dispatch_key(&key_up_surface, &event.keystroke, false, false, window, cx);
            })
            // GPUI hands a file drop's paths only to a div's drop listener. The surface
            // element ignores the drop's release while GPUI holds the drag, so the
            // outcome does not depend on which listener runs first.
            .on_drop(move |paths: &gpui::ExternalPaths, window, cx| {
                let delivery = drop_surface.update(cx, |surface, cx| {
                    let (event, repaint) =
                        surface.finish_file_drop(paths.paths(), window.mouse_position());
                    if repaint {
                        cx.notify();
                    }
                    (event, surface.event.clone())
                });
                if let Ok((Some(event), callback)) = delivery {
                    callback(event);
                }
            });
        let host = self.window_items(host, window, cx);
        let host = self
            .edit_items(host, cx)
            .child(crate::retained::SurfaceElement::new(
                cx.entity(),
                snapshot.clone(),
            ));
        if let Some(snapshot) = snapshot {
            let root = self.root;
            let blur_surface = cx.entity().downgrade();
            host.a11y_synthetic_children(move |builder| snapshot.emit(builder))
                // The host is the AccessKit focus while a node is its active
                // descendant. Without a listener GPUI's fallback blurs the window.
                .on_a11y_action(gpui::accesskit::Action::Blur, move |_, window, cx| {
                    accessibility_action(
                        &blur_surface,
                        root,
                        crate::retained::a11y::AccessibilityAction::Blur,
                        window,
                        cx,
                    );
                })
        } else {
            host
        }
    }
}

/// Runs an assistive-technology request for `node` from a GPUI action listener: the
/// renderer re-validates the target inside the surface lease, and the events it queued
/// are delivered after the lease ends, so a callback may re-enter the surface. Never
/// calls into JS synchronously; the event callback only posts to the JS queue.
pub(crate) fn accessibility_action(
    surface: &WeakEntity<Surface>,
    node: impl Into<crate::retained::a11y::ActionTarget>,
    action: crate::retained::a11y::AccessibilityAction,
    window: &mut Window,
    cx: &mut App,
) {
    let node = node.into();
    let delivery = surface.update(cx, |surface, cx| {
        let Surface { tree, renderer, .. } = surface;
        if renderer.accessibility_action(tree, node, action) {
            // Tansy focus reaches keys only while the surface holds GPUI focus. Blur
            // never touches GPUI focus, so keys keep reaching the surface.
            if action == crate::retained::a11y::AccessibilityAction::Focus
                && !surface.focus_handle.is_focused(window)
            {
                window.focus(&surface.focus_handle, cx);
            }
            // Moving focus can end a composition, as Tab does.
            surface.settle_composition(cx);
            cx.notify();
        }
        // A refused Stepper step (revision exhaustion) queues a diagnostic but draws no
        // frame, so deliver it now rather than at the next unrelated frame.
        surface.deliver_diagnostics(cx);
        (surface.renderer.focus_events(), surface.event.clone())
    });
    if let Ok((events, callback)) = delivery {
        for event in events {
            callback(event);
        }
    }
}

fn utf16_range(range: Range<usize>) -> Range<Utf16Offset> {
    Utf16Offset(range.start)..Utf16Offset(range.end)
}

fn plain_range(range: Range<Utf16Offset>) -> Range<usize> {
    range.start.0..range.end.0
}

/// One handler for the whole surface; GPUI registers it each frame only while a
/// `TextInput` is the focus target (see `SurfaceElement::paint`). Every callback first
/// re-resolves that target, because the same GPUI focus handle serves every field and
/// the platform may call after focus moved or the field was destroyed; then it is a
/// no-op or `None`. All offsets here are UTF-16 and go through core's checked
/// conversions, which round a surrogate-pair interior forward and clamp to EOF.
impl gpui::EntityInputHandler for Surface {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (_, edit) = self.routed()?;
        let text = edit.text();
        let bytes = editing::utf16_range_to_utf8(text, utf16_range(range));
        *adjusted_range = Some(plain_range(editing::utf8_range_to_utf16(
            text,
            bytes.clone(),
        )));
        text.get(bytes.start.0..bytes.end.0).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::UTF16Selection> {
        let (id, edit) = self.routed()?;
        if !ignore_disabled_input && !self.editable(id) {
            return None;
        }
        let selection = edit.selection();
        let anchor = editing::utf8_to_utf16(edit.text(), selection.anchor).0;
        let head = editing::utf8_to_utf16(edit.text(), selection.head).0;
        Some(gpui::UTF16Selection {
            range: anchor.min(head)..anchor.max(head),
            reversed: head < anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (_, edit) = self.routed()?;
        let marked = edit.marked_range()?;
        Some(plain_range(editing::utf8_range_to_utf16(
            edit.text(),
            marked,
        )))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composition_edit(EditCommand::Unmark, window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(utf16_range);
        self.composition_edit(EditCommand::Replace { range, text }, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(utf16_range);
        let selected = new_selected_range.map(utf16_range);
        self.composition_edit(
            EditCommand::ReplaceAndMark {
                range,
                text: new_text,
                selected,
            },
            window,
            cx,
        );
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (id, _) = self.routed()?;
        self.renderer.sync_input_ime(&mut self.tree, id, window);
        self.renderer
            .input_ime_bounds(
                &self.tree,
                id,
                utf16_range(range_utf16),
                window.text_system(),
                false,
            )
            .into_iter()
            .next()
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some((id, _)) = self.routed() else {
            return Vec::new();
        };
        self.renderer.sync_input_ime(&mut self.tree, id, window);
        self.renderer.input_ime_bounds(
            &self.tree,
            id,
            utf16_range(range_utf16),
            window.text_system(),
            true,
        )
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (id, _) = self.routed()?;
        self.renderer.sync_input_ime(&mut self.tree, id, window);
        self.renderer
            .input_ime_index(&self.tree, id, point, window.text_system())
            .map(|offset| offset.0)
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = EditCommand::Select {
            anchor: Utf16Offset(range_utf16.start),
            head: Utf16Offset(range_utf16.end),
        };
        self.platform_edit(command, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let (_, edit) = self.routed()?;
        Some(edit.text().encode_utf16().count())
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.routed().is_some_and(|(id, _)| self.editable(id))
    }
}

/// Delivers after the entity lease ends so callbacks may re-enter the surface.
fn dispatch_key(
    surface: &WeakEntity<Surface>,
    keystroke: &Keystroke,
    down: bool,
    repeat: bool,
    window: &Window,
    cx: &mut App,
) {
    let delivery = surface.update(cx, |surface, cx| {
        if down {
            surface.renderer.hide_tooltip(false);
            surface.arm_tooltip_timer(cx);
            cx.notify();
        }
        // The input focused when the key went down owns its editing meaning, even
        // when the key (Tab) moves focus away.
        let input = down
            .then(|| surface.renderer.focused_input(&surface.tree))
            .flatten();
        let modifiers = keystroke.modifiers;
        let modifiers = tansy_core::Modifiers {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
            function: modifiers.function,
        };
        let menu_consumed = surface.renderer.key_with_character(
            &mut surface.tree,
            keystroke,
            modifiers,
            down,
            repeat,
        );
        // After the key's own events, so JS sees `key_down` before the value it caused.
        if down && !menu_consumed {
            surface
                .renderer
                .slider_key(&mut surface.tree, &keystroke.key, modifiers);
        }
        if down && !menu_consumed {
            surface
                .renderer
                .stepper_key(&mut surface.tree, &keystroke.key, modifiers);
        }
        surface.arm_stepper_timer(cx);
        // Without a focused input, Copy and Select All act on the text selection; a
        // focused Pressable still received its key events above.
        let consumed = menu_consumed
            || match input {
                Some(id) => surface.input_key(id, keystroke, window, cx),
                None => {
                    down && crate::retained::key_action(&keystroke.key, keystroke.modifiers)
                        .is_some_and(|action| surface.run_selection_action(&action, cx))
                }
            };
        surface.settle_composition(cx);
        cx.notify();
        (
            surface.renderer.focus_events(),
            surface.event.clone(),
            consumed,
        )
    });
    if let Ok((events, callback, consumed)) = delivery {
        if consumed {
            cx.stop_propagation();
        }
        for event in events {
            callback(event);
        }
    }
}

/// Runs the native application on the calling main thread until quit/window close.
/// The ready callback runs after root registration and receives everything the runner needs.
///
/// # Errors
/// Returns geometry, root registration, startup, window creation, or the first fatal
/// render/apply failure. Fatal sessions discard subsequent queued batches until exit.
pub fn run(
    options: Options,
    callbacks: Callbacks,
    ready: impl FnOnce(NodeId, Handle) + 'static,
    hooks: crate::RunHooks,
) -> Result<(), RunError> {
    run_with_environment(
        options,
        callbacks,
        move |root, handle, _| ready(root, handle),
        hooks,
    )
}

/// Runs with the validated actual window snapshot captured before the ready callback.
/// Later snapshots use [`crate::RunHooks::environment`], independently of commits.
///
/// # Errors
/// Returns the same failures as [`run`], including invalid initial native samples.
pub fn run_with_environment(
    options: Options,
    callbacks: Callbacks,
    ready: impl FnOnce(NodeId, Handle, tansy_core::EnvironmentSnapshot) + 'static,
    hooks: crate::RunHooks,
) -> Result<(), RunError> {
    options.validate_size()?;
    let root = NodeId::new(0)?;
    let mut tree = Tree::default();
    tree.add_root(root)?;
    let (commands, receiver) = async_channel::bounded(64);
    let (quit, quit_receiver) = async_channel::bounded(1);
    let result = Rc::new(std::cell::RefCell::new(Err(RunError::Startup)));
    let result_out = result.clone();
    gpui_platform::application().run(move |cx| {
        if let Some(shutdown) = hooks.shutdown {
            install_shutdown(cx, receiver.clone(), result.clone(), shutdown);
        }
        let exit = Exit::new(Rc::new(|cx: &mut gpui::App| cx.quit()));
        #[cfg(target_os = "macos")]
        install_system_quit(cx, exit.clone());
        let effects = Rc::new(crate::app_menu::Native { exit: exit.clone() });
        if let Err(error) = crate::app_menu::install(cx, &options.app_name, effects) {
            *result.borrow_mut() = Err(error.into());
            exit.quit(cx);
            return;
        }
        // Before the window opens: the surface takes its first activation state from
        // whether the window is key when it is built, and only an active app's window is.
        cx.activate(true);
        let event: Rc<dyn Fn(Event)> = Rc::from(callbacks.event);
        let completion: crate::prompt::Completion = Rc::from(callbacks.alert);
        let bounds = Bounds::centered(None, size(px(options.width), px(options.height)), cx);
        let linking = crate::linking::Admission::shared(root, options.host_api_policy.clone());
        let limiter = crate::linking::Admission::shared_limiter(&linking);
        let launch_title = options.title.clone();
        let window = cx.open_window(window_options(&options, bounds), |window, cx| {
            correct_traffic_lights(window, options.titlebar);
            window.set_window_title(&options.title);
            cx.new(|cx| {
                let mut surface = Surface::new(tree, root, options.background, event, window, cx);
                surface.clipboard.policy = options.host_api_policy;
                surface.clipboard.limiter = limiter;
                surface.launch_title = launch_title;
                surface.follow_motion(crate::motion::Preference::platform(), cx);
                surface.follow_scroller_style(crate::scroller::Preference::platform(), cx);
                surface.retired = callbacks.retired;
                surface.diagnostic = Rc::from(callbacks.diagnostic);
                surface.image_roots = options.image_roots;
                surface
            })
        });
        let window = match window {
            Ok(window) => window,
            Err(error) => {
                *result.borrow_mut() = Err(RunError::Window(error.into()));
                exit.quit(cx);
                return;
            }
        };
        let initial = match environment::install(
            window,
            cx,
            options.titlebar,
            hooks.environment,
            hooks.environment_error,
        ) {
            Ok(initial) => initial,
            Err(error) => {
                *result.borrow_mut() = Err(error);
                exit.quit(cx);
                return;
            }
        };
        *result.borrow_mut() = Ok(());
        close_on_window_exit(cx, receiver.clone(), exit.clone());
        let alerts = crate::prompt::Controller::install(
            cx,
            window,
            root,
            crate::prompt::native(),
            completion,
        );
        exit.attach(alerts.clone());
        let failure_result = result.clone();
        receive_commands_observed(
            cx,
            window,
            receiver.clone(),
            alerts,
            Box::new(move |failure| {
                if failure_result.borrow().is_ok() {
                    *failure_result.borrow_mut() = Err(RunError::Apply(failure.clone()));
                }
                (callbacks.error)(failure);
            }),
            hooks.applied,
        );
        receive_quit(cx, quit_receiver, receiver.clone(), exit);
        ready(root, Handle::new(commands, quit, linking), initial);
        if let Some(mark) = hooks.startup {
            cx.spawn(async move |_| mark("foreground task entered"))
                .detach();
        }
    });
    result_out.replace(Ok(()))
}

/// Applies commits and opens alerts in submission order, so an alert is presented only
/// after every earlier commit applied. Alerts never touch the tree. After the window
/// goes, the remaining queue still drains so each queued alert resolves `window_closed`.
pub(crate) fn receive_commands_observed(
    cx: &gpui::App,
    window: gpui::WindowHandle<Surface>,
    receiver: async_channel::Receiver<Command>,
    alerts: crate::prompt::Controller,
    error: Box<dyn Fn(ApplyError)>,
    applied: Option<Box<dyn Fn(u64)>>,
) {
    cx.spawn(async move |cx| {
        while let Ok(command) = receiver.recv().await {
            match command {
                Command::Commit(batch) => {
                    let result =
                        window.update(cx, |surface, _, cx| surface.apply_observed(batch, cx));
                    if let Ok(result) = result {
                        observe_result(result, &*error, applied.as_deref());
                    } else {
                        // The window was removed; wake any backpressured JS sender.
                        receiver.close();
                    }
                }
                Command::Alert(request) => cx.update(|cx| alerts.open(request, cx)),
                Command::Link(pending) => {
                    let result = if receiver.is_closed() {
                        Err(tansy_core::HostApiError::WindowClosed)
                    } else {
                        window
                            .update(cx, |surface, _, _| surface.execute_linking(&pending))
                            .unwrap_or(Err(tansy_core::HostApiError::WindowClosed))
                    };
                    (pending.complete)(result);
                }
                Command::Clipboard(pending) => {
                    let result = if receiver.is_closed() {
                        Err(tansy_core::HostApiError::WindowClosed)
                    } else {
                        window
                            .update(cx, |surface, _, cx| {
                                surface.execute_clipboard(pending.command, &pending.stopped, cx)
                            })
                            .unwrap_or(Err(tansy_core::HostApiError::WindowClosed))
                    };
                    (pending.complete)(result);
                }
            }
        }
        let _ = window.update(cx, |surface, _, _| surface.environment = None);
    })
    .detach();
}

pub(crate) fn observe_result(
    result: Result<Option<u64>, ApplyError>,
    error: &dyn Fn(ApplyError),
    applied: Option<&dyn Fn(u64)>,
) {
    match result {
        Err(failure) => error(failure),
        Ok(Some(revision)) => {
            if let Some(callback) = applied {
                callback(revision);
            }
        }
        Ok(None) => {}
    }
}

/// The one way the runner quits. `AppKit` will not terminate while an alert sheet is
/// attached, so a quit first tears down the window's alert controller, once one is
/// attached, and asks the platform to quit only after that.
#[derive(Clone)]
pub(crate) struct Exit {
    alerts: Rc<std::cell::RefCell<Option<crate::prompt::Controller>>>,
    /// The platform quit: `App::quit` in production, a recorder in tests, because the
    /// test platform's quit does nothing.
    platform: Rc<dyn Fn(&mut gpui::App)>,
}

impl Exit {
    /// An exit with no alert controller yet, quitting through `platform`.
    pub(crate) fn new(platform: Rc<dyn Fn(&mut gpui::App)>) -> Self {
        Self {
            alerts: Rc::default(),
            platform,
        }
    }

    /// Makes every later quit tear down `alerts` first.
    pub(crate) fn attach(&self, alerts: crate::prompt::Controller) {
        let replaced = self.alerts.borrow_mut().replace(alerts);
        debug_assert!(
            replaced.is_none(),
            "the runner has one window and one controller"
        );
    }

    /// Resolves a pending alert and ends its native sheet, then asks the platform to
    /// quit. Never waits on JS.
    pub(crate) fn quit(&self, cx: &mut gpui::App) {
        let alerts = self.alerts.borrow().clone();
        let platform = self.platform.clone();
        match alerts {
            Some(alerts) => alerts.tear_down(cx, move |cx| platform(cx)),
            None => platform(cx),
        }
    }
}

pub(crate) fn close_on_window_exit(
    cx: &mut gpui::App,
    receiver: async_channel::Receiver<Command>,
    exit: Exit,
) {
    cx.on_window_closed(move |cx, _| {
        receiver.close();
        exit.quit(cx);
    })
    .detach();
}

pub(crate) fn receive_quit(
    cx: &gpui::App,
    quit: async_channel::Receiver<()>,
    batches: async_channel::Receiver<Command>,
    exit: Exit,
) {
    cx.spawn(async move |cx| {
        if quit.recv().await.is_ok() {
            batches.close();
            cx.update(|cx| exit.quit(cx));
        }
    })
    .detach();
}

/// Makes `AppKit`'s quit Apple Event quit through `exit`. Runs inside
/// `applicationDidFinishLaunching:`, after `AppKit` registered its own handler for the
/// event, so this one replaces it.
#[cfg(target_os = "macos")]
fn install_system_quit(cx: &gpui::App, exit: Exit) {
    let (quit_events, quit_requests) = async_channel::bounded(1);
    let hook = crate::quit_event::install(quit_events);
    receive_system_quit(cx, quit_requests, exit, hook);
}

/// Routes quits the platform starts on its own (`AppKit`'s quit Apple Event: a
/// scripted quit and logout's reason-tagged quit, and Dock Quit as expected but not
/// measured) into `exit`, exactly once: the first request runs
/// [`Exit::quit`], and later ones change nothing while the platform quits. `hook` is
/// what posts the requests; the route owns it for as long as the app runs, so a later
/// request still finds a live handler. Never waits on JS. Only macOS has a platform
/// quit event; tests drive the route on every platform.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn receive_system_quit<Hook: 'static>(
    cx: &gpui::App,
    requests: async_channel::Receiver<()>,
    exit: Exit,
    hook: Hook,
) {
    cx.spawn(async move |cx| {
        let _hook = hook;
        if requests.recv().await.is_ok() {
            cx.update(|cx| exit.quit(cx));
        }
        while requests.recv().await.is_ok() {}
    })
    .detach();
}

pub(crate) fn install_shutdown(
    cx: &gpui::App,
    receiver: async_channel::Receiver<Command>,
    result: Rc<std::cell::RefCell<Result<(), RunError>>>,
    shutdown: crate::Shutdown,
) {
    let mut shutdown = Some(shutdown);
    cx.on_app_quit(move |_| {
        receiver.close();
        let callback = shutdown.take();
        let outcome = result.replace(Ok(()));
        // Synchronous teardown precedes GPUI's bounded wait for quit futures.
        // GPUI removes quit observers before invocation, so this is one-shot.
        if let Some(callback) = callback {
            callback(outcome);
        }
        async {}
    })
    .detach();
}

/// Leading inset of the close button in a transparent titlebar, in points (TL-0,
/// macOS 26 unified toolbar).
const TRAFFIC_LIGHT_X: f32 = 19.0;

/// Height of a traffic-light button's painted `NSView` frame, in points (TL-0); the
/// live frame corrects it before the first paint.
const TRAFFIC_LIGHT_HEIGHT: f32 = 14.0;

/// Builds launch geometry without opening a platform window.
pub(crate) fn window_options(options: &Options, bounds: Bounds<Pixels>) -> WindowOptions {
    let transparent = matches!(options.titlebar, crate::Titlebar::Transparent { .. });
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(options.title.clone().into()),
            appears_transparent: transparent,
            traffic_light_position: match options.titlebar {
                crate::Titlebar::Standard => None,
                crate::Titlebar::Transparent { height } => Some(gpui::point(
                    px(TRAFFIC_LIGHT_X),
                    px(environment::traffic_light_y(height, TRAFFIC_LIGHT_HEIGHT)),
                )),
            },
        }),
        app_owns_titlebar_drag: transparent,
        ..Default::default()
    }
}

fn correct_traffic_lights(window: &Window, titlebar: crate::Titlebar) {
    #[cfg(target_os = "macos")]
    if let crate::Titlebar::Transparent { height } = titlebar {
        // Bootstrap from TL-0's painted NSView frame, before querying live geometry.
        window.set_traffic_light_position(gpui::point(
            px(TRAFFIC_LIGHT_X),
            px(environment::traffic_light_y(height, TRAFFIC_LIGHT_HEIGHT)),
        ));
        if let Some(button_height) = crate::appkit::close_button_height(window)
            && button_height.is_finite()
            && button_height > 0.0
            && button_height <= height
        {
            // The open_window callback runs before the run loop can paint a frame.
            window.set_traffic_light_position(gpui::point(
                px(TRAFFIC_LIGHT_X),
                px(environment::traffic_light_y(height, button_height)),
            ));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, titlebar);
}
