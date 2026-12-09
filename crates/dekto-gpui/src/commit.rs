//! A window's commit path: [`Surface::apply`] takes one accepted batch into the
//! session's tree and this window's renderer, then arms the window's wakes, posts the
//! batch's events and settles the input method, in that order.

use crate::application::Surface;
use dekto_core::{ApplyError, Batch, Kind, NodeId, NodeKind, Tree};
use gpui::{App, Context};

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
