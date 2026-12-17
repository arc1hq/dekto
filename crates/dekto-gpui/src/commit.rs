//! A window's commit path: [`Surface::apply`] takes one accepted batch into the
//! session's tree and this window's renderer, then arms the window's wakes, posts the
//! batch's events and settles the input method, in that order. When the session has a
//! secondary window, the session's router (mw-5) splits the batch's changes first: each
//! other window with a surface takes its slice inside the same session lease, before
//! the main window takes its own. A commit that opens or closes windows records that,
//! with the slices of the windows it opens, for [`crate::windows::settle`] to act on
//! once the commit's update returns (mw-6a).

use crate::application::{Leased, Surface, Wake, settle_history};
use crate::retained::{Renderer, stepper::Generation};
use crate::session_core::SessionCore;
use crate::window_router::{Adopted, Routed, Slice, Split};
use crate::windows::{app_name, declaration};
use dekto_core::{ApplyError, Batch, ChangeSet, Kind, NodeId, NodeKind, Tree, WindowChange};
use gpui::{App, Context, Entity, EntityId, WeakEntity};
use std::time::Instant;

impl Surface {
    pub(crate) fn apply_observed(
        &mut self,
        batch: Batch,
        cx: &mut Context<Self>,
    ) -> Result<Option<u64>, ApplyError> {
        let active = !self.core.read(cx).failed;
        self.apply(batch, cx)
            .map(|()| active.then(|| self.tree(cx).revision()))
    }

    /// Applies one batch. The whole commit takes one session lease: inside it, the
    /// steps run in the order the surface's own `arm_stepper_timer`, `arm_modal_timer`,
    /// `arm_tooltip_timer` and `settle_composition` run them, reaching the surface's
    /// notifications and wakes through its handle. Only a composition the commit ended
    /// takes a second lease, to commit its marked text.
    pub(crate) fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) -> Result<(), ApplyError> {
        if self.core.read(cx).failed {
            return Ok(());
        }
        debug_assert!(
            self.core.read(cx).windows.settled(),
            "each commit's windows are settled before the next commit applies"
        );
        let stepper_config_patch = self.renderer.stepper_config_patch(&batch);
        let held_steppers = secondary_stepper_patches(&self.core, &batch, cx);
        let mut secondary = Vec::new();
        let surface = cx.weak_entity();
        let surface_id = cx.entity_id();
        let Self {
            core,
            renderer,
            root,
            launch_title,
            window,
            motion,
            history_input,
            session,
            stepper_timer,
            date_timer,
            modal_timer,
            tooltip_timer,
            ..
        } = self;
        let composing = core.update(cx, |core, cx| {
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
            core.told_ends.commit(&core.tree, &changes);
            core.told_frames.commit(&core.tree, &changes);
            let changes = route(changes, &held_steppers, renderer, core, &mut secondary, cx);
            if stepper_config_patch {
                renderer.stop_stepper(&core.tree);
            }
            update_declarations(core, &changes, surface_id, cx);
            if changes.window {
                let (title, edited) = declaration(&core.tree, *root, launch_title);
                defer_window_declaration(*window, title, edited, cx);
                retitle_secondary(core, cx);
            }
            let (jobs, events, repaint) = core.admit_images(renderer, *window, &changes, cx);
            // Replies and range re-snaps describe the state this batch left, so they
            // precede the focus events the renderer derives from it below.
            renderer.post_input_replies(&core.tree, &changes);
            renderer.post_slider_events(&changes);
            renderer.post_selection_events(&changes);
            refresh_layer_motion(&core.tree, motion.as_ref(), &changes, cx);
            renderer.prepare_modal_commit(cx);
            renderer.apply(&core.tree, &changes);
            if repaint {
                App::notify(cx, surface_id);
            }
            CommitWakes {
                surface: &surface,
                surface_id,
                stepper: stepper_timer,
                date: date_timer,
                modal: modal_timer,
                tooltip: tooltip_timer,
            }
            .arm(renderer, core, cx);
            core.post_events(events, cx);
            for job in jobs {
                core.start_image(job, surface.clone(), cx);
            }
            if !changes.retired_channels.is_empty() {
                (core.retired)(&changes.retired_channels);
            }
            // `settle_composition`: a commit can destroy, hide, detach or unfocus the
            // composing input.
            Ok(settle_history(
                renderer,
                history_input,
                session,
                &mut core.tree,
            ))
        });
        let composing = match composing {
            Ok(composing) => composing,
            Err(error) => {
                self.stepper_timer.cancel();
                self.date_timer.cancel();
                self.environment = None;
                self.end_secure_input(cx);
                self.core.update(cx, |core, _| core.images.stop());
                return Err(error);
            }
        };
        if composing == Some(false) {
            self.commit_composition(cx);
        }
        self.deliver_deferred(cx);
        self.draw_with_bar(cx);
        cx.notify();
        finish_secondary(secondary, cx);
        Ok(())
    }

    /// Applies `slice`, this secondary window's share of a commit, from inside a session
    /// lease (the main window's, or the new window's own build), so it reads the session
    /// only through `core`; `surface` and `surface_id` name this surface's entity. The
    /// steps are the main window's, in its order. Returns what `settle_history` returns;
    /// the caller ends a composition the commit ended and delivers the window's events
    /// after the lease.
    pub(crate) fn apply_slice(
        &mut self,
        core: &mut SessionCore,
        slice: Slice,
        stop_stepper: bool,
        surface: &WeakEntity<Surface>,
        surface_id: EntityId,
        cx: &mut App,
    ) -> Option<bool> {
        let changes = slice.changes;
        let Self {
            renderer,
            window,
            motion,
            history_input,
            session,
            stepper_timer,
            date_timer,
            modal_timer,
            tooltip_timer,
            ..
        } = self;
        if stop_stepper {
            renderer.stop_stepper(&core.tree);
        }
        renderer.adopt_subtrees(&core.tree, slice.adopted);
        let (jobs, events, repaint) = core.admit_images(renderer, *window, &changes, cx);
        renderer.post_input_replies(&core.tree, &changes);
        renderer.post_slider_events(&changes);
        renderer.post_selection_events(&changes);
        refresh_layer_motion(&core.tree, motion.as_ref(), &changes, cx);
        renderer.prepare_modal_commit(cx);
        renderer.apply(&core.tree, &changes);
        if repaint {
            App::notify(cx, surface_id);
        }
        CommitWakes {
            surface,
            surface_id,
            stepper: stepper_timer,
            date: date_timer,
            modal: modal_timer,
            tooltip: tooltip_timer,
        }
        .arm(renderer, core, cx);
        core.post_events(events, cx);
        for job in jobs {
            core.start_image(job, surface.clone(), cx);
        }
        settle_history(renderer, history_input, session, &mut core.tree)
    }

    /// Applies the retained window state, restoring the launch state when absent.
    pub(crate) fn update_window_declaration(&self, cx: &mut Context<Self>) {
        let tree = &self.core.read(cx).tree;
        let (title, edited) = declaration(tree, self.root, &self.launch_title);
        defer_window_declaration(self.window, title, edited, cx);
    }
}

/// Gives each window the session opened its declared title and edited state, or the
/// app's name and a clean state: O(open windows), after a commit changed a declaration.
#[inline(never)]
fn retitle_secondary(core: &SessionCore, cx: &mut App) {
    if core.windows.is_empty() {
        return;
    }
    let name = app_name(cx);
    for open in core.windows.iter() {
        let (title, edited) = declaration(&core.tree, open.root, &name);
        defer_window_declaration(open.window, title, edited, cx);
    }
}

/// What a slice whose window has no surface still owes the session: its destroyed nodes'
/// image requests retired, and the replies and events it carries posted through
/// `renderer`, the main window's, so JS still receives them.
pub(crate) fn unrendered(renderer: &mut Renderer, core: &mut SessionCore, changes: &ChangeSet) {
    for &id in &changes.destroyed {
        core.images.retire(id);
    }
    renderer.post_input_replies(&core.tree, changes);
    renderer.post_slider_events(changes);
    renderer.post_selection_events(changes);
}

/// Splits a commit's `changes` by window (mw-5), hands each other window its slice
/// ([`apply_split`]) and records the windows the commit opened or closed, with the slices
/// of those it opened, for [`crate::windows::settle`]. Returns the main window's slice.
fn route(
    changes: ChangeSet,
    held_steppers: &[NodeId],
    renderer: &mut Renderer,
    core: &mut SessionCore,
    secondary: &mut Vec<(Entity<Surface>, Option<bool>)>,
    cx: &mut Context<SessionCore>,
) -> ChangeSet {
    let (changes, opened) = match core.router.route(&core.tree, changes) {
        Routed::Main(changes) => (changes, Vec::new()),
        Routed::Split(split) => apply_split(split, held_steppers, renderer, core, secondary, cx),
    };
    if !changes.windows.is_empty() {
        core.windows.record(&changes.windows, opened);
    }
    changes
}

/// Arms the native updates of the session-wide declarations `changes` changed: the menu
/// bar, and the status items (TRAY-1) of the session whose main surface is `session`,
/// which its first commit also takes over from a session it replaced.
fn update_declarations(
    core: &mut SessionCore,
    changes: &ChangeSet,
    session: EntityId,
    cx: &mut Context<SessionCore>,
) {
    if changes.menu_bar {
        core.update_menu(cx);
    }
    core.status_items_committed(changes.status_items, session, cx);
}

/// The secondary window roots whose renderer holds a Stepper press that `batch` patches
/// in a way that ends the hold; read before the batch applies, as the main window's
/// `stepper_config_patch` is. Empty, with no surface read, without secondary windows.
fn secondary_stepper_patches(core: &Entity<SessionCore>, batch: &Batch, cx: &App) -> Vec<NodeId> {
    let windows = &core.read(cx).windows;
    if windows.is_empty() {
        return Vec::new();
    }
    windows
        .iter()
        .filter(|window| {
            window
                .surface
                .upgrade()
                .is_some_and(|surface| surface.read(cx).renderer.stepper_config_patch(batch))
        })
        .map(|window| window.root)
        .collect()
}

/// Hands each secondary window with a surface its slice of a routed commit, inside the
/// main window's session lease, and returns the main window's slice after adopting the
/// subtrees moved into it, with the slices of the windows this commit opened, which
/// their new surfaces apply once the platform opens them (mw-6a). The slice of a window
/// the commit closed, and any slice whose window has no surface (its platform open
/// failed, or the platform closed it), reaches no renderer ([`unrendered`]). Each surface that took a slice is pushed to
/// `secondary` with its composition verdict, for the steps after the lease. A window
/// in `held_steppers` that the commit gave no slice takes an empty one, so its hold ends.
#[inline(never)]
fn apply_split(
    split: Split,
    held_steppers: &[NodeId],
    renderer: &mut Renderer,
    core: &mut SessionCore,
    secondary: &mut Vec<(Entity<Surface>, Option<bool>)>,
    cx: &mut Context<SessionCore>,
) -> (ChangeSet, Vec<Slice>) {
    // A configuration patch core takes unchanged gives its window no slice; the window
    // still ends its hold, as the main window does, through an empty one.
    let unsliced: Vec<Slice> = held_steppers
        .iter()
        .filter(|&&root| !split.windows.iter().any(|slice| slice.root == root))
        .map(|&root| Slice {
            root,
            changes: ChangeSet::default(),
            adopted: Adopted::default(),
        })
        .collect();
    let mut opened = Vec::new();
    for slice in split.windows.into_iter().chain(unsliced) {
        let changed = split
            .main
            .changes
            .windows
            .iter()
            .find(|change| match **change {
                WindowChange::Opened { root, .. } | WindowChange::Closed { root } => {
                    root == slice.root
                }
            });
        if let Some(WindowChange::Opened { .. }) = changed {
            opened.push(slice);
        } else if let Some(WindowChange::Closed { .. }) = changed {
            // The window closes once this commit settles and its renderer drops whole;
            // its root is gone from the tree, so the renderer must not take the slice.
            unrendered(renderer, core, &slice.changes);
        } else if let Some(surface) = core.windows.surface(slice.root) {
            let stop_stepper = held_steppers.contains(&slice.root);
            let composing = surface.update(cx, |surface, cx| {
                let handle = cx.weak_entity();
                let id = cx.entity_id();
                surface.apply_slice(core, slice, stop_stepper, &handle, id, cx)
            });
            secondary.push((surface, composing));
        } else {
            unrendered(renderer, core, &slice.changes);
        }
    }
    renderer.adopt_subtrees(&core.tree, split.main.adopted);
    (split.main.changes, opened)
}

/// The steps after the session lease for each secondary window that took a slice, in
/// the main window's order: end a composition the commit ended, deliver the window's
/// events, redraw.
fn finish_secondary(secondary: Vec<(Entity<Surface>, Option<bool>)>, cx: &mut App) {
    for (surface, composing) in secondary {
        surface.update(cx, |surface, cx| {
            if composing == Some(false) {
                surface.commit_composition(cx);
            }
            surface.deliver_deferred(cx);
            surface.draw_with_bar(cx);
            cx.notify();
        });
    }
}

/// A surface's wakes and handle, borrowed apart from its renderer, so the commit can arm
/// the wakes from inside the session's lease.
struct CommitWakes<'a> {
    surface: &'a WeakEntity<Surface>,
    surface_id: EntityId,
    stepper: &'a mut Wake<(Generation, Instant)>,
    date: &'a mut Wake<u64>,
    modal: &'a mut Wake<Instant>,
    tooltip: &'a mut Wake<Instant>,
}

impl CommitWakes<'_> {
    /// What `arm_stepper_timer` (which starts with `arm_date_timer`), `arm_modal_timer`
    /// and `arm_tooltip_timer` do after a commit, in their order, on the leased session.
    fn arm(self, renderer: &mut Renderer, core: &mut SessionCore, cx: &mut App) {
        let host = &mut Leased {
            surface: self.surface,
            cx,
        };
        // The batch applied, so the session has not failed and the date field settles.
        debug_assert!(!core.failed, "an applied batch leaves the session running");
        if renderer.settle_date(&mut core.tree) {
            App::notify(host.cx, self.surface_id);
        }
        Surface::arm_date_wake(self.date, renderer.date_deadline(), host);
        if core.failed || core.sheet_open.get() {
            renderer.stop_stepper(&core.tree);
        }
        if renderer.revalidate_stepper(&core.tree) {
            App::notify(host.cx, self.surface_id);
        }
        Surface::arm_stepper_wake(self.stepper, renderer.stepper_deadline(), host);
        renderer.expire_modals(host.cx);
        Surface::arm_modal_wake(self.modal, renderer.modal_deadline(), host);
        Surface::arm_tooltip_wake(self.tooltip, renderer.tooltip_deadline(), host);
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
