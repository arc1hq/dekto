#[path = "accessibility_request.rs"]
mod accessibility_request;
#[path = "environment.rs"]
pub(crate) mod environment;

pub(crate) use accessibility_request::{accessibility_action, accessibility_request};

use crate::{
    Callbacks, Handle, Options, RunError,
    retained::Renderer,
    session::{ProcessHooks, RunResult, Session, Submissions, run_process},
    session_core::SessionCore,
};
use dekto_core::{
    ApplyError, Batch, Event, Kind, NodeId, NodeKind, Tree,
    editing::{self, EditCommand, EditEffect, InputEditError, Utf16Offset},
};
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, Keystroke, ParentElement,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px,
};
use std::{ops::Range, rc::Rc};

pub(crate) type EventCallback = Rc<dyn Fn(Event)>;

/// Receives a session's fatal apply error, outside every entity lease.
pub(crate) type CommandFailure = Box<dyn Fn(ApplyError)>;

/// Main-thread chrome effect, replaceable by a counting implementation in tests.
pub(crate) type CloseButtonEffect = Rc<dyn Fn(&Window, bool)>;

/// How long a pending date digit buffer waits for another digit before it commits
/// by itself (A1).
const DATE_COMMIT_DELAY_MS: u64 = 500;

pub(crate) type DiagnosticCallback = Rc<dyn Fn(crate::RenderDiagnostic)>;

/// One of the surface's wakes: at most one task, armed for one key (a deadline or a
/// generation). Its firing only updates the surface on the main thread, so no wake
/// waits on JS or runs per frame, and a surface with nothing pending holds no task.
pub(crate) struct Wake<K> {
    task: Option<gpui::Task<()>>,
    pub(crate) key: Option<K>,
    /// Wakes armed since the surface began.
    #[cfg(test)]
    pub(crate) starts: usize,
}

impl<K> Default for Wake<K> {
    fn default() -> Self {
        Self {
            task: None,
            key: None,
            #[cfg(test)]
            starts: 0,
        }
    }
}

impl<K: Copy + PartialEq + 'static> Wake<K> {
    /// Arms the wake for `key`; nothing changes when it is already armed for `key`.
    /// Otherwise it drops the armed task, which cancels that wake, and for `Some` key
    /// spawns the one task that waits `delay(key)` (read now), then disarms `slot` and
    /// runs `on_wake`. Because `on_wake` runs disarmed, a wake that arms again for the
    /// same key (an extended hold, the caret's next frame) gets a task rather than none.
    fn arm(
        &mut self,
        key: Option<K>,
        delay: fn(K, &gpui::BackgroundExecutor) -> std::time::Duration,
        cx: &mut Context<Surface>,
        slot: fn(&mut Surface) -> &mut Self,
        on_wake: fn(&mut Surface, K, &mut Context<Surface>),
    ) {
        if key == self.key {
            return;
        }
        self.task = None;
        self.key = key;
        let Some(expected) = key else {
            return;
        };
        test_count!(self.starts);
        let timer = cx
            .background_executor()
            .timer(delay(expected, cx.background_executor()));
        self.task = Some(cx.spawn(async move |surface, cx| {
            timer.await;
            let _ = surface.update(cx, |surface, cx| {
                let wake = slot(surface);
                // Re-arming drops the old task, so GPUI never runs a replaced wake; the
                // check keeps a stale one inert without relying on that.
                if wake.key != Some(expected) {
                    return;
                }
                wake.cancel();
                on_wake(surface, expected, cx);
            });
        }));
    }

    /// Drops the task, which cancels its wake. The test counter keeps counting.
    pub(crate) fn cancel(&mut self) {
        self.task = None;
        self.key = None;
    }
}

/// How long until `deadline` on `executor`'s clock; zero once it has passed.
fn until(deadline: std::time::Instant, executor: &gpui::BackgroundExecutor) -> std::time::Duration {
    deadline.saturating_duration_since(executor.now())
}

pub(crate) struct Surface {
    /// The session this window draws; only surfaces hold it strongly.
    pub(crate) core: gpui::Entity<crate::session_core::SessionCore>,
    pub(crate) environment: Option<environment::Controller>,
    /// Re-resolves the system selection colours until the window closes.
    pub(crate) selection_colors: Option<crate::selection_colors::Controller>,
    pub(crate) focus_handle: gpui::FocusHandle,
    pub(crate) close_button_effect: CloseButtonEffect,
    /// The state last applied; `None` when the button's state is not known.
    pub(crate) close_button_enabled: Option<bool>,
    /// Follows the window's activation and stops native holds when the window closes or
    /// the app quits.
    pub(crate) subscriptions: gpui::Subscription,
    motion: Option<crate::motion::Preference>,
    scroller: Option<crate::scroller::Preference>,
    pub(crate) renderer: Renderer,
    pub(crate) root: NodeId,
    pub(crate) background: Option<dekto_core::Color>,
    /// The window this surface draws in, for resets that run outside its updates.
    pub(crate) window: gpui::AnyWindowHandle,
    pub(crate) session: crate::input_method::Session,
    history_input: Option<NodeId>,
    pub(crate) launch_title: String,
    /// The one held native Stepper's repeat wake, keyed by its session and deadline.
    pub(crate) stepper_timer: Wake<(crate::retained::stepper::Generation, std::time::Instant)>,
    /// The focused date field's pending-digit wake (A1), keyed by buffer generation.
    pub(crate) date_timer: Wake<u64>,
    /// The one wake for all closing layers.
    pub(crate) modal_timer: Wake<std::time::Instant>,
    /// The one tooltip wake.
    pub(crate) tooltip_timer: Wake<std::time::Instant>,
    /// The wake for the end of an overlay scroll indicator's hold.
    pub(crate) indicator_timer: Wake<std::time::Instant>,
    /// The wake for a blinking caret's next toggle (CARET-1).
    pub(crate) caret_timer: Wake<std::time::Instant>,
}

impl Surface {
    /// A surface drawing `tree` from its registered native root `root`.
    pub(crate) fn new(
        tree: Tree,
        root: NodeId,
        background: Option<dekto_core::Color>,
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
        let session = cx.entity_id();
        cx.set_global(crate::app_menu::CommandTarget {
            session,
            root,
            event: event.clone(),
        });
        let stepper_owner = cx.weak_entity();
        let stepper_window = window.window_handle().window_id();
        let closed_subscription = cx.on_window_closed(move |cx, closed| {
            if closed == stepper_window {
                let _ = stepper_owner.update(cx, |surface, cx| surface.stop_stepper_timer(cx));
            }
        });
        let quit_subscription = cx.on_app_quit(|surface, cx| {
            surface.stop_stepper_timer(cx);
            async {}
        });
        let core = cx.new(|cx| crate::session_core::SessionCore::new(tree, root, event, cx));
        let mut surface = Self {
            core,
            environment: None,
            selection_colors: None,
            focus_handle,
            close_button_effect: Rc::new(|window, enabled| {
                #[cfg(target_os = "macos")]
                crate::appkit::close_button_enabled(window, enabled);
                #[cfg(not(target_os = "macos"))]
                let _ = (window, enabled);
            }),
            close_button_enabled: Some(true),
            subscriptions: gpui::Subscription::join(
                activation_subscription,
                gpui::Subscription::join(closed_subscription, quit_subscription),
            ),
            motion: None,
            scroller: None,
            renderer,
            root,
            background,
            window: window.window_handle(),
            session: crate::input_method::Session::new(crate::input_method::platform()),
            history_input: None,
            launch_title: String::new(),
            stepper_timer: Wake::default(),
            date_timer: Wake::default(),
            modal_timer: Wake::default(),
            tooltip_timer: Wake::default(),
            indicator_timer: Wake::default(),
            caret_timer: Wake::default(),
        };
        // A window shown while another app is frontmost is not key, and no activation
        // change reaches it until it becomes key, so its first frame must not draw the
        // active look. Before the colours install, so an active window reads them once.
        surface.activation_changed(window, cx);
        surface.install_selection_colors(window, cx);
        surface
    }

    /// The tree of the session this window draws.
    pub(crate) fn tree<'a>(&self, cx: &'a App) -> &'a Tree {
        &self.core.read(cx).tree
    }

    /// Runs `update` on this window's renderer and its session, leased together. Never
    /// inside an update of the session itself.
    pub(crate) fn lease<R>(
        &mut self,
        cx: &mut App,
        update: impl FnOnce(&mut Renderer, &mut SessionCore, &mut Context<SessionCore>) -> R,
    ) -> R {
        let Self { core, renderer, .. } = self;
        core.update(cx, |core, cx| update(renderer, core, cx))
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
        self.renderer.window_active(self.tree(cx), active);
        self.arm_date_timer(cx);
        cx.notify();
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
        // Disarmed before the frame re-arms, so a wake that finds the hold still
        // running (it was extended) arms again rather than stopping.
        self.indicator_timer.arm(
            deadline,
            until,
            cx,
            |surface| &mut surface.indicator_timer,
            |_, _, cx| cx.notify(),
        );
    }

    /// Owns at most one wake, for the next toggle of the caret the latest frame blinked
    /// (`Renderer::caret_frame`). The wake only requests a frame, whose paint reads the
    /// phase from the clock and arms the toggle after it: no layout, batch or JS. A
    /// frame with no blinking caret (no focused editable input, an inactive window, a
    /// range selection, a caret scrolled or clipped out of view) drops the task, so an
    /// idle window has no wake. Dropping a replaced task cancels its timer.
    pub(crate) fn arm_caret_timer(&mut self, cx: &mut Context<Self>) {
        let deadline = self.renderer.caret_deadline();
        // Disarmed first, so the frame re-arms even for the same toggle (a window that
        // drew no frame since keeps no stale deadline).
        self.caret_timer.arm(
            deadline,
            until,
            cx,
            |surface| &mut surface.caret_timer,
            |_, _, cx| cx.notify(),
        );
    }

    pub(crate) fn finish_image(
        &mut self,
        job: &crate::image_loading::Job,
        result: Result<dekto_assets::DecodedImage, dekto_assets::LoadError>,
        cx: &mut Context<Self>,
    ) {
        let window = self.window;
        let surface = cx.weak_entity();
        let repaint = self.lease(cx, |renderer, core, cx| {
            let (repaint, next) = core.finish_image(renderer, window, job, result, cx);
            if let Some(next) = next {
                core.start_image(next, surface, cx);
            }
            repaint
        });
        if repaint {
            cx.notify();
        }
    }

    pub(crate) fn apply_observed(
        &mut self,
        batch: Batch,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, ApplyError> {
        let active = !self.core.read(cx).failed;
        self.apply(batch, cx)
            .map(|()| active.then(|| self.tree(cx).revision()))
    }

    pub(crate) fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) -> Result<(), ApplyError> {
        if self.core.read(cx).failed {
            return Ok(());
        }
        let stepper_config_patch = self.renderer.stepper_config_patch(&batch);
        let Self {
            core,
            renderer,
            root,
            launch_title,
            window,
            motion,
            ..
        } = self;
        let applied = core.update(cx, |core, cx| {
            let changes = match core.tree.apply(batch) {
                Ok(changes) => changes,
                Err(error) => {
                    // The tree rolled back and the renderer never saw the batch, so
                    // frames keep drawing the last accepted tree.
                    core.failed = true;
                    renderer.stop_stepper(&core.tree);
                    return Err(error);
                }
            };
            if stepper_config_patch {
                renderer.stop_stepper(&core.tree);
            }
            if changes.menu_bar {
                core.update_menu(cx);
            }
            if changes.window {
                let (title, edited) = window_declaration(&core.tree, *root, launch_title);
                defer_window_declaration(*window, title, edited, cx);
            }
            let images = core.admit_images(renderer, *window, &changes, cx);
            // Replies and range re-snaps describe the state this batch left, so they
            // precede the focus events the renderer derives from it below.
            renderer.post_input_replies(&core.tree, &changes);
            renderer.post_slider_events(&changes);
            renderer.post_selection_events(&changes);
            refresh_layer_motion(&core.tree, motion.as_ref(), &changes, cx);
            renderer.prepare_modal_commit(cx);
            renderer.apply(&core.tree, &changes);
            Ok((changes, images))
        });
        let (changes, (jobs, events, repaint)) = match applied {
            Ok(applied) => applied,
            Err(error) => {
                self.stepper_timer.cancel();
                self.date_timer.cancel();
                self.environment = None;
                self.core.update(cx, |core, _| core.images.stop());
                return Err(error);
            }
        };
        if repaint {
            cx.notify();
        }
        self.arm_stepper_timer(cx);
        self.arm_modal_timer(cx);
        self.arm_tooltip_timer(cx);
        let surface = cx.weak_entity();
        self.core.update(cx, |core, cx| {
            core.post_events(events, cx);
            for job in jobs {
                core.start_image(job, surface.clone(), cx);
            }
            if !changes.retired_channels.is_empty() {
                (core.retired)(&changes.retired_channels);
            }
        });
        self.finish_commit(cx);
        Ok(())
    }

    fn finish_commit(&mut self, cx: &mut Context<Self>) {
        // A commit can destroy, hide, detach or unfocus the composing input.
        self.settle_composition(cx);
        self.deliver_deferred(cx);
        cx.notify();
    }

    /// Applies the retained window state, restoring the launch state when absent.
    pub(crate) fn update_window_declaration(&self, cx: &mut Context<Self>) {
        let tree = &self.core.read(cx).tree;
        let (title, edited) = window_declaration(tree, self.root, &self.launch_title);
        defer_window_declaration(self.window, title, edited, cx);
    }

    fn stop_stepper_timer(&mut self, cx: &App) {
        self.renderer.stop_stepper(self.tree(cx));
        self.stepper_timer.cancel();
        self.date_timer.cancel();
    }

    /// Owns one cancellable repeat wake for the one native held Stepper, and settles
    /// the date field's segment cursor and pending-digit wake (`arm_date_timer`),
    /// since every input and commit that can move a hold can also move focus.
    pub(crate) fn arm_stepper_timer(&mut self, cx: &mut Context<Self>) {
        self.arm_date_timer(cx);
        let core = self.core.read(cx);
        if core.failed || core.alert_open.get() {
            self.renderer.stop_stepper(&core.tree);
        }
        if self.renderer.revalidate_stepper(&core.tree) {
            cx.notify();
        }
        let deadline = self.renderer.stepper_deadline();
        self.stepper_timer.arm(
            deadline,
            |(_, deadline), executor| until(deadline, executor),
            cx,
            |surface| &mut surface.stepper_timer,
            |surface, expected, cx| {
                // A hold that moved on without a re-arm leaves this wake stale. Its
                // deadline only grows within a session and a stop is final, so the
                // disarmed slot never misses a later arm for `expected`.
                if surface.renderer.stepper_deadline() != Some(expected) {
                    return;
                }
                let now = cx.background_executor().now();
                let changed = surface.lease(cx, |renderer, core, _| {
                    if core.failed || core.alert_open.get() {
                        renderer.stop_stepper(&core.tree);
                    }
                    renderer.expire_stepper(now, &mut core.tree)
                });
                surface.arm_stepper_timer(cx);
                surface.deliver_deferred(cx);
                surface.deliver_frame_output(cx);
                if changed {
                    cx.notify();
                }
            },
        );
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
        let settled = self.lease(cx, |renderer, core, _| {
            (!core.failed).then(|| renderer.settle_date(&mut core.tree))
        });
        let Some(settled) = settled else {
            self.date_timer.cancel();
            return;
        };
        if settled {
            cx.notify();
        }
        let generation = self.renderer.date_deadline();
        self.date_timer.arm(
            generation,
            |_, _| std::time::Duration::from_millis(DATE_COMMIT_DELAY_MS),
            cx,
            |surface| &mut surface.date_timer,
            |surface, expected, cx| {
                let expired = surface.lease(cx, |renderer, core, _| {
                    (!core.failed).then(|| renderer.expire_date(&mut core.tree, expected))
                });
                let Some(changed) = expired else {
                    return;
                };
                surface.arm_date_timer(cx);
                surface.deliver_deferred(cx);
                if changed {
                    cx.notify();
                }
            },
        );
    }

    /// Keeps one cancellable timer for all closing layers, including occluded windows.
    pub(crate) fn arm_modal_timer(&mut self, cx: &mut Context<Self>) {
        self.renderer.expire_modals(cx);
        let deadline = self.renderer.modal_deadline();
        // Layer generations also invalidate reopen deadlines.
        self.modal_timer.arm(
            deadline,
            until,
            cx,
            |surface| &mut surface.modal_timer,
            |surface, _, cx| {
                surface.arm_modal_timer(cx);
                surface.deliver_deferred(cx);
                cx.notify();
            },
        );
    }

    /// Owns at most one tooltip wake; dropping a replaced task cancels its timer.
    pub(crate) fn arm_tooltip_timer(&mut self, cx: &mut Context<Self>) {
        let deadline = self.renderer.tooltip_deadline();
        self.tooltip_timer.arm(
            deadline,
            until,
            cx,
            |surface| &mut surface.tooltip_timer,
            |surface, _, cx| {
                surface.renderer.tooltip_due(cx.background_executor().now());
                cx.notify();
            },
        );
    }

    /// Ends a held press without completing it when its release will go elsewhere (an
    /// alert sheet or another window takes the input). Also ends a file session whose
    /// exit may go unseen. The `slide_end` it may queue is delivered after the current
    /// entity lease, like other surface events.
    pub(crate) fn cancel_press(&mut self, cx: &mut Context<Self>) {
        let tree = self.tree(cx);
        let mut repaint = self.renderer.end_file_drag(tree);
        repaint |= self.renderer.cancel_press(tree);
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
        cx: &App,
    ) -> (Option<(Event, EventCallback)>, bool) {
        let core = self.core.read(cx);
        let consumed = self.renderer.take_consumed_pointer();
        let release = self
            .renderer
            .release(&core.tree, position, primary && !consumed);
        let press = release
            .target
            .filter(|&node| {
                deliverable(&core.tree, self.root, node)
                    && self.renderer.in_pointer_scope(&core.tree, node)
            })
            .map(|node| {
                (
                    Event {
                        node,
                        kind: Renderer::activation(&core.tree, node),
                    },
                    core.event.clone(),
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
        let Self {
            core,
            renderer,
            session,
            ..
        } = self;
        let effect = core.update(cx, |core, _| {
            let effect = match core.tree.edit_input(id, command) {
                Ok(effect) => effect,
                Err(refusal) => {
                    // Callers route only to a live input (focused, or a validated
                    // assistive set's target), so only its rules (read-only, length,
                    // budget, revision) refuse.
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
                let marked = core
                    .tree
                    .edit_state(id)
                    .is_some_and(|edit| edit.marked_range().is_some());
                session.track(id, marked);
                renderer.post_text_change(
                    &mut core.tree,
                    id,
                    matches!(effect, EditEffect::Changed { text: true, .. }),
                );
            }
            effect
        });
        if effect != EditEffect::Unchanged {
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
        let Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) =
            self.tree(cx).get(id).map(dekto_core::NodeRef::kind)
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
                let selected = self.tree(cx).edit_state(id).and_then(|edit| {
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
            crate::retained::KeyAction::Submit => self.renderer.post_submit(self.tree(cx), id),
            crate::retained::KeyAction::Traverse => {}
            crate::retained::KeyAction::Caret { motion, extend } => {
                let plan = self.lease(cx, |renderer, core, _| {
                    renderer.caret_plan(&mut core.tree, id, motion, window)
                });
                if let Some(plan) = plan {
                    let command = EditCommand::MoveTo {
                        offset: editing::ByteOffset(plan.offset),
                        extend,
                    };
                    self.input_edit_command(id, command, window, cx);
                    if self.renderer.finish_caret_move(self.tree(cx), id, &plan) {
                        window.invalidate_character_coordinates();
                    }
                }
            }
            crate::retained::KeyAction::DeleteToLineStart => {
                let command = self.lease(cx, |renderer, core, _| {
                    renderer.line_start_deletion(&mut core.tree, id, window)
                });
                if let Some(command) = command {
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
        let events = self.renderer.list_requests(self.tree(cx));
        if !events.is_empty() {
            let callback = self.core.read(cx).event.clone();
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
    pub(crate) fn deliver_diagnostics(&mut self, cx: &mut Context<Self>) {
        let diagnostics = self.renderer.take_diagnostics();
        if !diagnostics.is_empty() {
            let callback = self.core.read(cx).diagnostic.clone();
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
    pub(crate) fn deliver_deferred(&mut self, cx: &mut Context<Self>) {
        let events = self.renderer.focus_events();
        if !events.is_empty() {
            let callback = self.core.read(cx).event.clone();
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
        let Self {
            core,
            renderer,
            history_input,
            session,
            ..
        } = self;
        let composing = core.update(cx, |core, _| {
            let tree = &mut core.tree;
            let focused = renderer.focused_input(tree);
            if *history_input != focused {
                for id in (*history_input).into_iter().chain(focused) {
                    // The previous target may have been destroyed by this commit.
                    if tree.edit_state(id).is_some() {
                        let _ = tree.edit_input(id, EditCommand::CloseHistory);
                    }
                }
                *history_input = focused;
            }
            let owner = session.owner()?;
            Some(
                renderer.focused_input(tree) == Some(owner)
                    && tree
                        .edit_state(owner)
                        .is_some_and(|edit| edit.marked_range().is_some()),
            )
        });
        if composing == Some(false) {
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
        let marked = self.lease(cx, |renderer, core, _| {
            let tree = &mut core.tree;
            let marked = tree
                .edit_state(owner)
                .is_some_and(|edit| edit.marked_range().is_some());
            // Unmark changes no text, so only an exhausted edit revision can refuse it;
            // the mark then stays in the model and the platform session still ends.
            if marked
                && let Ok(EditEffect::Changed { .. }) = tree.edit_input(owner, EditCommand::Unmark)
            {
                renderer.post_text_change(tree, owner, false);
            }
            marked
        });
        if marked {
            cx.notify();
        }
        self.discard_composition(cx);
    }

    /// Has the platform discard its composition, dropping input-method callbacks to this
    /// surface until it has.
    pub(crate) fn discard_composition(&mut self, cx: &mut Context<Self>) {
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
    fn routed<'a>(&self, tree: &'a Tree) -> Option<(NodeId, &'a editing::EditState)> {
        let id = self.renderer.focused_input(tree)?;
        Some((id, tree.edit_state(id)?))
    }

    /// A platform edit: routed to the focused input, or dropped when none is focused
    /// (the handler outlives the field it was registered for).
    fn platform_edit(&mut self, command: EditCommand<'_>, window: &Window, cx: &mut Context<Self>) {
        if let Some(id) = self.renderer.focused_input(self.tree(cx)) {
            self.edit_input(id, command, window, cx);
            self.deliver_deferred(cx);
        }
    }
}

/// Whether focused input `id` accepts text; only called with a routed input.
fn editable(tree: &Tree, id: NodeId) -> bool {
    matches!(
        tree.get(id).map(dekto_core::NodeRef::kind),
        Some(NodeKind::Element(Kind::TextInput(input))) if input.editable
    )
}

/// A press reaches only a live, interested node that is attached to the window's `root`
/// with no hidden ancestor. Geometry can be a frame older than the tree.
fn deliverable(tree: &Tree, root: NodeId, node: NodeId) -> bool {
    let Some(target) = tree.get(node) else {
        return false;
    };
    let interested = crate::retained::props(target).is_some_and(|props| props.press);
    let mut ancestor = Some(target);
    while let Some(node) = ancestor {
        if crate::retained::props(node).is_some_and(|props| props.hidden) {
            return false;
        }
        if node.id() == root {
            return interested;
        }
        ancestor = node.parent();
    }
    false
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
        let core = self.core.read(cx);
        if core.alert_open.get() {
            return host;
        }
        let availability = self.renderer.edit_availability(&core.tree);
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
        let core = surface.core.read(cx);
        if !core.alert_open.get() {
            let focused = surface.renderer.focused_input(&core.tree);
            match focused {
                Some(id) => surface.run_input_action(id, action, window, cx),
                None => {
                    surface.run_selection_action(&action, cx);
                }
            }
        }
        surface.settle_composition(cx);
        cx.notify();
        (
            surface.renderer.focus_events(),
            surface.core.read(cx).event.clone(),
        )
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

        let core = self.core.read(cx);
        // AppKit owns this control while its native alert sheet is attached. Its
        // teardown can restore the button, invalidating our last applied value.
        if core.alert_open.get() {
            self.close_button_enabled = None;
        } else {
            let enabled = !self.renderer.sheet_presented(&core.tree);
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
        if core.alert_open.get() {
            return host;
        }
        // An in-window sheet withdraws only Close Window, as AppKit does while a sheet
        // is attached, until the sheet is dismissed. Read at render from the renderer,
        // so the item follows the frame that shows (or stops showing) the sheet.
        let host = if self.renderer.sheet_presented(&core.tree) {
            host
        } else {
            let surface = cx.entity().downgrade();
            host.on_action(move |_: &CloseWindow, window, cx| {
                // A commit may have opened a sheet since this listener was rendered.
                let can_close = surface.upgrade().is_some_and(|entity| {
                    let surface = entity.read(cx);
                    let core = surface.core.read(cx);
                    !core.alert_open.get() && !surface.renderer.sheet_presented(&core.tree)
                });
                if can_close {
                    window.remove_window();
                }
            })
        };
        let Some(alerts) = core.alerts.borrow().clone() else {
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
        self.lease(cx, |renderer, core, _| {
            renderer.consume_input_damage(&mut core.tree, window);
        });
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
            .id("dekto-surface")
            .size_full()
            .track_focus(&self.focus_handle)
            .role(gpui::Role::Group)
            // No tab_index: Dekto traverses its own tree behind this one handle.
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
                        surface.finish_file_drop(paths.paths(), window.mouse_position(), cx);
                    if repaint {
                        cx.notify();
                    }
                    (event, surface.core.read(cx).event.clone())
                });
                if let Ok((Some(event), callback)) = delivery {
                    callback(event);
                }
            });
        let host = self.window_items(host, window, cx);
        let element = crate::retained::SurfaceElement::new(cx.entity(), snapshot.clone());
        let host = self.edit_items(host, cx).child(element);
        let host = host.children(self.stop_notice(cx));
        if let Some(snapshot) = snapshot {
            let (root, notice) = (self.root, self.stop_announcement(cx));
            let blur_surface = cx.entity().downgrade();
            host.a11y_synthetic_children(move |builder| snapshot.emit(builder, notice))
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

/// Reads the motion preference at most once per batch, and only when the batch
/// creates, attaches, detaches or re-declares a layer whose final declaration has
/// entry or exit motion: a sheet, or a modal with `fade` or `slide`. Popovers,
/// menus and tooltips have no layer motion. Runs before the executor arms motion.
fn refresh_layer_motion(
    tree: &Tree,
    motion: Option<&crate::motion::Preference>,
    changes: &dekto_core::ChangeSet,
    cx: &mut App,
) {
    // Activation alone can miss preference changes made while this window
    // stays key. Read once at a layer boundary, never during drawing.
    if changes.live.iter().any(|change| {
        if !change.created && !change.layer() && !change.parent {
            return false;
        }
        let node = tree
            .get(change.id)
            .unwrap_or_else(|| unreachable!("live change identity must exist"));
        let NodeKind::Element(Kind::View(props)) = node.kind() else {
            return false;
        };
        match props.layer.as_deref() {
            Some(dekto_core::Layer::Sheet(_)) => true,
            Some(dekto_core::Layer::Modal(modal)) => {
                modal.animation != dekto_core::LayerAnimation::None
            }
            Some(dekto_core::Layer::Popover(_)) | None => false,
        }
    }) && let Some(motion) = motion
    {
        motion.refresh(cx);
    }
}

/// The title and edited state `root`'s window declaration asks for, or the launch
/// title and a clean state when it declares none.
fn window_declaration(tree: &Tree, root: NodeId, launch_title: &str) -> (String, bool) {
    let declaration = tree.window_declaration(root);
    let title = declaration.map_or_else(|| launch_title.to_owned(), |value| value.title.clone());
    (title, declaration.is_some_and(|value| value.edited))
}

/// Gives `window` `title` and `edited` after the current update.
fn defer_window_declaration(
    window: gpui::AnyWindowHandle,
    title: String,
    edited: bool,
    cx: &mut App,
) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            if let Some(menu) = cx.try_global::<crate::app_menu::WindowMenu>() {
                menu.effects.window_declaration(window, &title, edited);
            } else {
                window.set_window_title(&title);
                window.set_window_edited(edited);
            }
        });
    });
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
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (_, edit) = self.routed(self.tree(cx))?;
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
        cx: &mut Context<Self>,
    ) -> Option<gpui::UTF16Selection> {
        let tree = self.tree(cx);
        let (id, edit) = self.routed(tree)?;
        if !ignore_disabled_input && !editable(tree, id) {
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

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let (_, edit) = self.routed(self.tree(cx))?;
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
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (id, _) = self.routed(self.tree(cx))?;
        self.lease(cx, |renderer, core, _| {
            renderer.sync_input_ime(&mut core.tree, id, window);
            renderer
                .input_ime_bounds(
                    &core.tree,
                    id,
                    utf16_range(range_utf16),
                    window.text_system(),
                    false,
                )
                .into_iter()
                .next()
        })
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some((id, _)) = self.routed(self.tree(cx)) else {
            return Vec::new();
        };
        self.lease(cx, |renderer, core, _| {
            renderer.sync_input_ime(&mut core.tree, id, window);
            renderer.input_ime_bounds(
                &core.tree,
                id,
                utf16_range(range_utf16),
                window.text_system(),
                true,
            )
        })
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (id, _) = self.routed(self.tree(cx))?;
        self.lease(cx, |renderer, core, _| {
            renderer.sync_input_ime(&mut core.tree, id, window);
            renderer
                .input_ime_index(&core.tree, id, point, window.text_system())
                .map(|offset| offset.0)
        })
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

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let (_, edit) = self.routed(self.tree(cx))?;
        Some(edit.text().encode_utf16().count())
    }

    fn accepts_text_input(&self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let tree = self.tree(cx);
        self.routed(tree).is_some_and(|(id, _)| editable(tree, id))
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
            .then(|| surface.renderer.focused_input(surface.tree(cx)))
            .flatten();
        let modifiers = keystroke.modifiers;
        let modifiers = dekto_core::Modifiers {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
            function: modifiers.function,
        };
        // The router's final stage, the editing key below, needs the window and the
        // clipboard, so it runs here (`retained::focus::keys`).
        let routed = surface.lease(cx, |renderer, core, _| {
            renderer.key_with_character(&mut core.tree, keystroke, modifiers, down, repeat)
        });
        surface.arm_stepper_timer(cx);
        // Without a focused input, Copy and Select All act on the text selection; a
        // focused Pressable still received its key events above.
        let consumed = routed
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
            surface.core.read(cx).event.clone(),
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
    ready: impl FnOnce(NodeId, Handle, dekto_core::EnvironmentSnapshot) + 'static,
    hooks: crate::RunHooks,
) -> Result<(), RunError> {
    let mut options = options;
    let session = Session {
        callbacks,
        image_roots: options.image_roots.take(),
        environment: hooks.environment,
        environment_error: hooks.environment_error,
        applied: hooks.applied,
        ready: Box::new(ready),
    };
    let hooks = ProcessHooks {
        startup: hooks.startup,
        shutdown: hooks.shutdown,
    };
    run_process(options, session, hooks, |_, _| {})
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

    /// Makes every later quit tear down `alerts` first, in place of the controller of
    /// the session it replaces.
    pub(crate) fn attach(&self, alerts: crate::prompt::Controller) {
        let replaced = self.alerts.borrow_mut().replace(alerts);
        debug_assert!(
            replaced.is_none_or(|replaced| replaced.closed()),
            "the runner has one window and one running session"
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

pub(crate) fn close_on_window_exit(cx: &mut gpui::App, submissions: Submissions, exit: Exit) {
    cx.on_window_closed(move |cx, _| {
        submissions.end();
        exit.quit(cx);
    })
    .detach();
}

pub(crate) fn receive_quit(
    cx: &gpui::App,
    quit: async_channel::Receiver<()>,
    submissions: Submissions,
    exit: Exit,
) -> gpui::Task<()> {
    cx.spawn(async move |cx| {
        if quit.recv().await.is_ok() {
            submissions.end();
            cx.update(|cx| exit.quit(cx));
        }
    })
}

/// Makes `AppKit`'s quit Apple Event quit through `exit`. Runs inside
/// `applicationDidFinishLaunching:`, after `AppKit` registered its own handler for the
/// event, so this one replaces it.
#[cfg(target_os = "macos")]
pub(crate) fn install_system_quit(cx: &gpui::App, exit: Exit) {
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
    submissions: Submissions,
    result: RunResult,
    shutdown: crate::Shutdown,
) {
    let mut shutdown = Some(shutdown);
    cx.on_app_quit(move |_| {
        submissions.end();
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

/// Builds launch geometry and minimum content size without opening a platform window.
pub(crate) fn window_options(options: &Options, bounds: Bounds<Pixels>) -> WindowOptions {
    let transparent = matches!(options.titlebar, crate::Titlebar::Transparent { .. });
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: options.min_content_size(),
        titlebar: Some(TitlebarOptions {
            title: Some(options.title.clone().into()),
            appears_transparent: transparent,
            traffic_light_position: match options.titlebar {
                crate::Titlebar::Standard => None,
                crate::Titlebar::Transparent { height } => {
                    Some(traffic_lights(height, TRAFFIC_LIGHT_HEIGHT))
                }
            },
        }),
        app_owns_titlebar_drag: transparent,
        ..Default::default()
    }
}

/// The close button's origin in a `bar_height` titlebar, for a button `button_height` tall.
fn traffic_lights(bar_height: f32, button_height: f32) -> Point<Pixels> {
    let y = environment::traffic_light_y(bar_height, button_height);
    gpui::point(px(TRAFFIC_LIGHT_X), px(y))
}

pub(crate) fn correct_traffic_lights(window: &Window, titlebar: crate::Titlebar) {
    #[cfg(target_os = "macos")]
    if let crate::Titlebar::Transparent { height } = titlebar {
        // Bootstrap from TL-0's painted NSView frame, before querying live geometry.
        window.set_traffic_light_position(traffic_lights(height, TRAFFIC_LIGHT_HEIGHT));
        if let Some(button_height) = crate::appkit::close_button_height(window)
            && button_height.is_finite()
            && button_height > 0.0
            && button_height <= height
        {
            // The open_window callback runs before the run loop can paint a frame.
            window.set_traffic_light_position(traffic_lights(height, button_height));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, titlebar);
}
