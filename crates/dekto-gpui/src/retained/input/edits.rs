//! Renderer-side edits of a `TextInput`: pointer selection, multiline caret moves and
//! the `change_text` and `submit` events they post.
use super::{InputState, Motion, live_offset, multiline::CaretPlan};
use crate::retained::{
    Renderer,
    first_click::command_alone,
    input_caret::{InputDrag, PressOrigin},
};
use dekto_core::{
    Event, EventKind, NodeId, TextChange, Tree,
    editing::{self, ByteOffset, EditCommand, EditState, Selection},
};
use gpui::{Modifiers, Pixels, Point, Window, WindowTextSystem};

impl Renderer {
    /// Queues a `change_text` snapshot of input `id` when it subscribes or is
    /// controlled: a controlled input's JS wrapper needs every revision to compute its
    /// `set_input_state` requests, with or without a user handler. Call after any
    /// native change of its text, selection or mark; the event joins the same queue as
    /// focus and key events, so post order is preserved. A multiline input also asks
    /// the next layout to reveal its caret row in its scroll ancestors.
    pub(crate) fn post_text_change(&mut self, tree: &mut Tree, id: NodeId, text_changed: bool) {
        if text_changed {
            self.clear_combobox_on_type(tree, id);
        }
        if self.inputs.multiline.contains(&id) {
            // The next layout shows the moved caret in the input's scroll ancestors.
            self.focus.caret = Some(id);
        }
        let Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) =
            tree.get(id).map(dekto_core::NodeRef::kind)
        else {
            unreachable!("snapshots are posted only after an edit of a live input");
        };
        if input.change_text || input.value.is_some() {
            self.post_snapshot(tree, id, false);
        }
    }

    /// Queues one `sync: true` snapshot for each `set_input_state` reply (an
    /// acknowledgement or a resync) of commit `changes`, whether or not the input
    /// subscribes: the wrapper that sent the request waits for it. Call once per
    /// accepted batch, before anything else posts for it.
    pub(crate) fn post_input_replies(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
        for change in changes
            .live
            .iter()
            .filter(|change| change.input_reply.is_some())
        {
            self.post_snapshot(tree, change.id, true);
        }
    }

    fn post_snapshot(&mut self, tree: &Tree, id: NodeId, sync: bool) {
        let Some(edit) = tree.edit_state(id) else {
            unreachable!("snapshots are posted only for a live TextInput, which owns edit state");
        };
        self.focus.post(Event {
            node: id,
            kind: EventKind::ChangeText(TextChange::from_edit_state(edit).with_sync(sync)),
        });
    }

    /// Queues `submit` for input `id` when it subscribes.
    pub(crate) fn post_submit(&mut self, tree: &Tree, id: NodeId) {
        if let Some(dekto_core::NodeKind::Element(dekto_core::Kind::TextInput(input))) =
            tree.get(id).map(dekto_core::NodeRef::kind)
            && input.submit
        {
            self.focus.post(Event {
                node: id,
                kind: EventKind::Submit,
            });
        }
    }

    /// The grapheme boundary of input `id` under window point `position` in the latest
    /// frame: by x alone on a single line; when multiline, on the row under it at the
    /// live offset, painted or scrolled away (`MultilineState::hit`). The flag is
    /// whether the point lies past its row's end. `None` when the input did not
    /// record the latest frame.
    fn input_offset(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        position: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> Option<(usize, bool, Selection)> {
        let frame = self.frame;
        let node = self.nodes.get_mut(self.nodes.slot(id)?);
        let offset = live_offset(node.scroll.as_deref());
        let state = node.input_mut()?;
        if let Some(multiline) = &mut state.multiline {
            // An edit since the last frame must reach the wrap index before its rows
            // are read against the live text.
            let damage = tree.take_input_damage(id);
            let edit = tree.edit_state(id)?;
            multiline.sync(edit, damage, &state.look, text);
            multiline
                .frame
                .as_ref()
                .filter(|recorded| recorded.number == frame)?;
            let hit = multiline.hit(edit, position, &state.look, text, offset)?;
            return Some((hit.byte, hit.row_end, edit.selection()));
        }
        let edit = tree.edit_state(id)?;
        let (placement, shaped) = state.current(edit, frame)?;
        Some((
            shaped
                .byte_at(InputState::offset_for_x(placement, shaped, position.x))
                .0,
            false,
            edit.selection(),
        ))
    }

    /// After a pointer selection of input `id`: a multiline caret placed past a row's
    /// end draws at that row's end (upstream at a soft wrap) for this revision, and a
    /// pointer move drops any vertical goal.
    fn finish_pointer(&mut self, tree: &Tree, id: NodeId, row_end: bool) {
        let (revision, input) = self.live_input(tree, id);
        // A single-line input has no rows, so neither a goal nor an affinity.
        if let Some(multiline) = &mut input.multiline {
            multiline.goal = None;
            multiline.set_affinity(row_end, revision);
        }
    }

    /// The edit revision and retained state of input `id`, which the caller has just
    /// resolved a pointer or key against, so both exist.
    fn live_input(&mut self, tree: &Tree, id: NodeId) -> (u64, &mut InputState) {
        let revision = tree.edit_state(id).map_or_else(
            || unreachable!("a resolved input is live"),
            EditState::revision,
        );
        let input = self
            .nodes
            .slot(id)
            .and_then(|slot| self.nodes.get_mut(slot).input_mut())
            .unwrap_or_else(|| unreachable!("a live TextInput owns input state"));
        (revision, input)
    }

    /// Resolves caret `motion` on focused multiline input `id`. Core's pending damage
    /// first reaches the wrap index, and the scroll offset takes the clamp and reveal
    /// the next layout would apply, exactly as for an IME query (`sync_input_ime`),
    /// so the plan reads the rows the next paint draws. A page is the content box
    /// height less one row, at least one row. `None` for a single-line or unpainted
    /// input.
    pub(crate) fn caret_plan(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        motion: Motion,
        window: &Window,
    ) -> Option<CaretPlan> {
        self.sync_input_ime(tree, id, window);
        let slot = self.nodes.slot(id)?;
        let scale = window.scale_factor();
        let viewport = self.input_viewport(slot, self.is_row_root(slot), scale);
        let input = self.nodes.get_mut(slot).input_mut()?;
        let multiline = input.multiline.as_mut()?;
        let line = f64::from(input.look.metrics.snapped_line_height(scale));
        #[expect(clippy::cast_possible_truncation, reason = "saturates, plan clamps it")]
        #[expect(clippy::cast_sign_loss, reason = "viewport height >= 0 over line > 0")]
        let page_rows = if line > 0.0 {
            ((viewport.height / line).floor() as usize).saturating_sub(1)
        } else {
            0
        };
        multiline.caret_plan(
            tree.edit_state(id)?,
            motion,
            page_rows,
            &input.look,
            window.text_system(),
        )
    }

    /// Cmd+Backspace on focused multiline input `id` (`line_start_deletion`), after
    /// the same synchronisation as `caret_plan`.
    pub(crate) fn line_start_deletion(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        window: &Window,
    ) -> Option<EditCommand<'static>> {
        self.sync_input_ime(tree, id, window);
        let input = self.nodes.get_mut(self.nodes.slot(id)?).input_mut()?;
        let multiline = input.multiline.as_mut()?;
        multiline.line_start_deletion(tree.edit_state(id)?, &input.look, window.text_system())
    }

    /// Records the caret move core just applied for `plan` on input `id`: its goal x
    /// and affinity hold for the resulting revision, and a page move scrolls the input
    /// by the rows it moved, so the caret keeps its place in the viewport. Returns
    /// whether the offset moved.
    pub(crate) fn finish_caret_move(&mut self, tree: &Tree, id: NodeId, plan: &CaretPlan) -> bool {
        let (revision, input) = self.live_input(tree, id);
        input
            .multiline
            .as_mut()
            .unwrap_or_else(|| unreachable!("only a multiline input makes a caret plan"))
            .finish_move(plan, revision);
        if plan.scroll == 0.0 {
            return false;
        }
        let slot = self
            .nodes
            .slot(id)
            .unwrap_or_else(|| unreachable!("a live input has a slot"));
        let scroll = self.nodes.get_mut(slot).scroll.as_deref_mut();
        debug_assert!(scroll.is_some(), "a multiline input scrolls vertically");
        // A positive delta decreases the offset; the state clamps into its extent.
        let moved = scroll.is_some_and(|scroll| {
            scroll.consume_drawing(crate::retained::Axes {
                x: 0.0,
                y: -plan.scroll,
            })
        });
        self.a11y_dirty |= moved;
        if moved {
            self.animation.indicator_scrolled(id);
        }
        moved
    }

    /// A primary press at `position`, after focus moved: when it focused the input
    /// under it, places the caret at the closest grapheme boundary, or extends the
    /// selection there with Shift held, and starts a drag. With Command alone held it
    /// leaves the caret and the selection of a multiline input as they are, as an
    /// `NSTextView` does (prs-2). Returns whether the selection changed, in which case a
    /// snapshot was queued.
    pub(crate) fn press_input(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        modifiers: Modifiers,
        text: &WindowTextSystem,
    ) -> bool {
        self.pointer.take::<InputDrag>();
        let Some(id) = self
            .focus
            .target
            .filter(|&id| self.hits.hover_target(position) == Some(id))
        else {
            return false;
        };
        // A pointer caret command closes grouping even when it lands on the same caret.
        if tree.edit_state(id).is_some() {
            let _ = tree.edit_input(id, EditCommand::CloseHistory);
        }
        let Some((offset, row_end, current)) = self.input_offset(tree, id, position, text) else {
            return false;
        };
        let offset = ByteOffset(offset);
        let keeps = command_alone(modifiers) && self.inputs.multiline.contains(&id);
        let (revision, _) = self.live_input(tree, id);
        let drag = InputDrag {
            input: id,
            origin: keeps.then_some(PressOrigin { offset, revision }),
        };
        self.start_claim(tree, drag);
        if keeps {
            return false;
        }
        let anchor = if modifiers.shift {
            current.anchor
        } else {
            offset
        };
        let changed = select(tree, id, anchor, offset);
        self.finish_pointer(tree, id, row_end);
        if changed {
            self.post_text_change(tree, id, false);
        }
        changed
    }

    /// A pointer move with the primary button held: a drag that began on the focused
    /// input moves the head to the closest boundary, keeping the anchor, or anchoring
    /// where a press that left the selection came down. Positions beyond either end clamp
    /// to it; a multiline drag above or below the viewport selects into the scrolled-away
    /// rows there, revealed on the next frame.
    /// Returns whether the selection changed, in which case a snapshot was queued.
    pub(crate) fn drag_input(
        &mut self,
        tree: &mut Tree,
        position: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> bool {
        let Some(&InputDrag { input: id, origin }) = self.pointer.get::<InputDrag>() else {
            return false;
        };
        if self.focus.target != Some(id) {
            self.pointer.take::<InputDrag>();
            return false;
        }
        let Some((offset, row_end, current)) = self.input_offset(tree, id, position, text) else {
            return false;
        };
        let offset = ByteOffset(offset);
        // JS or a key may have edited the text since the press.
        let (revision, _) = self.live_input(tree, id);
        let origin = origin
            .filter(|origin| origin.revision == revision)
            .map(|origin| origin.offset);
        if origin == Some(offset) {
            return false;
        }
        if let Some(drag) = self.pointer.get_mut::<InputDrag>() {
            drag.origin = None;
        }
        let changed = select(tree, id, origin.unwrap_or(current.anchor), offset);
        self.finish_pointer(tree, id, row_end);
        if changed {
            self.post_text_change(tree, id, false);
        }
        changed
    }
}

/// Applies a pointer selection. Endpoints come from grapheme snapping within the
/// current text, so only revision exhaustion can refuse it, and then the selection
/// stays as it was.
fn select(tree: &mut Tree, id: NodeId, anchor: ByteOffset, head: ByteOffset) -> bool {
    match tree.set_selection(id, Selection { anchor, head }) {
        Ok(effect) => effect != editing::EditEffect::Unchanged,
        Err(error) => {
            debug_assert_eq!(error, editing::SelectionError::RevisionExhausted);
            false
        }
    }
}
