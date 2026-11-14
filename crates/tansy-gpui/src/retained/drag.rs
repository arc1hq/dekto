//! Native drag sessions, run on the main thread: a file drag from another app over the
//! window (`FileDrag`, below), and a pointer reorder of a list's rows
//! (`ReorderSession`, after the file-drag code). The two never overlap: a press-down
//! ends a file drag, and a file drag entering the window cancels a reorder.
//!
//! GPUI turns an `AppKit` file drag into ordinary pointer input: entering and each move
//! arrive as a `MouseMoveEvent` with the primary button held while GPUI holds an
//! active drag, the drop arrives as a primary `MouseUpEvent`, and leaving or the end
//! of the platform session arrive as `FileDropEvent::Exited` or `Ended`. Tansy never
//! starts a GPUI drag itself, so an active drag over the surface is a file drag.
//!
//! While one runs, hover, the cursor and tooltips are off, as GPUI turns hover off in
//! its own elements during a drag, and moves change no input, slider or selection
//! drag. Each move resolves the drop target: the topmost hit region under the pointer
//! (so the topmost modal and an open popover's dismiss region hide targets behind
//! them), then the nearest ancestor-or-self that declares `drop` and is shown. Only
//! that node takes its `drop_style`, after every other overlay. A frame re-resolves
//! the target at the still pointer, so content that a commit moved, hid or stopped
//! declaring `drop` stops being the target. Under a native policy without
//! `file_drops` the session still suppresses hover but never resolves a target.
//!
//! The session ends on the drop, on `Exited` or `Ended`, and on the first move after
//! GPUI dropped its drag. With no session every hook is one `Option` check, and the
//! session itself holds no per-node state.
use super::{Renderer, interaction::Effect, props};
use crate::overlay::State;
use gpui::{Bounds, Pixels, Point};
use tansy_core::{NodeId, NodeRef, Tree};

/// The state of one file drag over the window.
pub(super) struct FileDrag {
    /// Whether the native policy lets file drags resolve drop targets.
    resolves: bool,
    /// The node whose `drop_style` applies; `None` over no target.
    target: Option<NodeId>,
}

impl Renderer {
    /// Whether a file drag from another app is over the window.
    pub(crate) fn file_dragging(&self) -> bool {
        self.file_drag.is_some()
    }

    /// The node a file drag resolves to now, whose `drop_style` applies.
    pub(crate) fn drop_target(&self) -> Option<NodeId> {
        self.file_drag.as_ref().and_then(|drag| drag.target)
    }

    /// The pointer moved to `position` while GPUI holds a file drag. The first such
    /// move starts the session, which turns hover, the cursor and tooltips off. Every
    /// move resolves the drop target; `file_drops` is the native policy grant, read
    /// once per session. Returns whether a frame must be drawn.
    pub(crate) fn file_drag_moved(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        file_drops: bool,
    ) -> bool {
        let mut repaint = false;
        if self.file_drag.is_none() {
            repaint = self.cancel_press(tree);
            self.file_drag = Some(FileDrag {
                resolves: file_drops,
                target: None,
            });
            repaint |= self.clear_hover(tree);
            repaint |= self.hide_tooltip(false);
        }
        self.pointer_at(position);
        let hit = self.hits.hover_target(position);
        let effect = self.retarget_drop(tree, hit);
        repaint || effect.repaint || effect.relayout
    }

    /// Ends the file drag, if one runs, without delivering anything: its target loses
    /// `drop_style`. Hover resolves again unless the caller also clears the pointer.
    /// Returns whether a frame must be drawn, which is whenever a session ended.
    #[inline(never)]
    pub(crate) fn end_file_drag(&mut self, tree: &Tree) -> bool {
        let Some(drag) = self.file_drag.take() else {
            return false;
        };
        if let Some(target) = drag.target {
            let mut pending = super::Pending::default();
            let mut effect = Effect::default();
            self.restyle_state(tree, target, State::DropTarget, &mut pending, &mut effect);
            self.settle(tree, &pending, &mut effect);
        }
        true
    }

    /// Moves the drop target to the one `hit`, the node hover resolution found under
    /// the pointer, lies in. Restyles at most the old and the new target.
    pub(super) fn retarget_drop(&mut self, tree: &Tree, hit: Option<NodeId>) -> Effect {
        let target = self.resolve_drop_target(tree, hit);
        let Some(drag) = self.file_drag.as_mut() else {
            return Effect::default();
        };
        let old = std::mem::replace(&mut drag.target, target);
        if old == target {
            return Effect::default();
        }
        let mut pending = super::Pending::default();
        let mut effect = Effect::default();
        for id in [old, target].into_iter().flatten() {
            self.restyle_state(tree, id, State::DropTarget, &mut pending, &mut effect);
        }
        self.settle(tree, &pending, &mut effect);
        effect
    }

    /// The nearest ancestor-or-self of `hit` that declares `drop` and is shown, under a
    /// policy that permits file drops. O(depth), which core bounds.
    fn resolve_drop_target(&self, tree: &Tree, hit: Option<NodeId>) -> Option<NodeId> {
        if !self.file_drag.as_ref()?.resolves {
            return None;
        }
        let target = std::iter::successors(tree.get(hit?), |node| node.parent())
            .find(|node| props(*node).is_some_and(|props| props.drop.is_some()))
            .map(NodeRef::id)?;
        // Regions are a frame old: a target hidden since then takes no drop.
        self.shown(tree, target).then_some(target)
    }
}

/// Distance in logical points a pressed pointer must travel, measured straight from
/// the press-down, before a press in a reorderable row becomes a drag. Twice GPUI's
/// 2-pixel drag threshold, so a small slip during a click in a dense list stays a
/// click.
pub(super) const REORDER_THRESHOLD: f32 = 4.0;

/// Opacity factor of the source row in place while it is dragged.
pub(super) const REORDER_SOURCE_OPACITY: f32 = 0.4;

/// Opacity factor of the preview that follows the pointer, on top of the source's
/// accumulated opacity.
pub(super) const REORDER_PREVIEW_OPACITY: f32 = 0.75;

/// The row a reorder gesture moves and what it was pressed under.
#[derive(Clone, Copy)]
pub(super) struct ReorderSource {
    list: NodeId,
    row: NodeId,
    /// The topmost blocking layer at press-down; a different one cancels the gesture.
    blocking: Option<NodeId>,
}

/// A primary press in a row of a list declaring `reorder`, run natively on the main
/// thread. Only the outcome reaches JS, as one ordered `reorder` event.
///
/// The source is tracked by node identity and its logical index recomputed whenever
/// it is needed, so a commit that inserts rows above it does not confuse `from`.
/// Every check that a commit can invalidate runs again at each move, each frame and
/// the release: a source or list that was destroyed, detached or hidden, a list that
/// stopped declaring `reorder`, a source that became a header or decoration, a new
/// topmost blocking layer or an inactive window ends the session with no event. With
/// no session every hook is one `Option` check.
pub(super) enum ReorderSession {
    /// Pressed; the pointer has not yet travelled `REORDER_THRESHOLD` points. The press
    /// behaves as any press, and a release here completes it.
    Armed {
        source: ReorderSource,
        origin: Point<Pixels>,
    },
    /// Dragging: the press was cancelled, the source paints dimmed in place, an
    /// indicator marks the gap a release would insert it at, and a preview of the
    /// source follows the pointer.
    Dragging {
        source: ReorderSource,
        pointer: Point<Pixels>,
        /// The gap under `pointer`, at the latest move or frame.
        gap: Option<super::list::ReorderGap>,
        preview: ReorderPreview,
        scroll: ReorderScroll,
    },
}

/// Auto-scroll of a reorder drag: while the pointer rests in a scroll container's
/// trigger band (`autoscroll::Trigger::Band`, starting inside the viewport because
/// the drop must land over the list) and that container can move, the list or its
/// nearest movable ancestor scrolls once per animation frame, and the frame finds
/// the gap again under the still pointer.
#[derive(Default)]
pub(super) struct ReorderScroll {
    /// Present while autoscrolling.
    clock: Option<super::autoscroll::Clock>,
    /// Frames that stepped this drag's autoscroll.
    #[cfg(test)]
    steps: usize,
}

/// Where the preview of a dragged row paints and what it paints with.
pub(super) struct ReorderPreview {
    /// The press-down position relative to the source's painted origin at drag start,
    /// so the row stays under the pointer where it was grabbed.
    pub(super) grab: Point<Pixels>,
    /// The source's latest painted size: a source that has no layout to paint (an
    /// unrealized or unmeasured row) previews as a placeholder of this size.
    pub(super) size: gpui::Size<Pixels>,
    /// Buffers reused by every frame of this drag, allocated when the drag starts (an
    /// armed press has none) and boxed so the session itself stays small.
    pub(super) buffers: Box<super::paint::PreviewBuffers>,
}

/// Logical index the source at `from` takes after a drop into `gap`, or `None` when
/// the drop would leave the order unchanged. Of the logical boundaries that show as
/// this gap (hidden rows between its two rows), the one nearest the source is used,
/// so a gap next to the source never moves it past hidden rows.
pub(super) fn reorder_to(from: u32, gap: super::list::ReorderGap) -> Option<u32> {
    let to = match (gap.before, gap.after) {
        (Some(before), _) if from <= before => before,
        (_, Some(after)) if from >= after => after,
        // The source lies inside the gap: a zero-extent or hidden row.
        _ => return None,
    };
    (to != from).then_some(to)
}

/// What one frame paints for a reorder drag.
pub(super) struct ReorderPaint {
    /// The source row, painted at `REORDER_SOURCE_OPACITY` of its opacity.
    pub(super) source: Option<super::nodes::Slot>,
    /// The list and the gap its indicator marks.
    pub(super) line: Option<(super::nodes::Slot, super::list::ReorderGap)>,
}

/// The preview a frame paints last, above every layer, and the buffers it records
/// into; borrowed from the session for one frame.
pub(super) struct PreviewFrame<'a> {
    pub(super) list: NodeId,
    pub(super) row: NodeId,
    /// Where the source's top-left corner goes: the pointer minus the grab offset.
    pub(super) origin: Point<Pixels>,
    pub(super) size: &'a mut gpui::Size<Pixels>,
    pub(super) buffers: &'a mut super::paint::PreviewBuffers,
}

impl Renderer {
    /// Whether a reorder press is armed or dragging.
    #[inline]
    pub(crate) fn reordering(&self) -> bool {
        self.reorder.is_some()
    }

    /// The source row of a reorder drag over `list`, which its range requests pin.
    pub(super) fn reorder_source(&self, list: NodeId) -> Option<NodeId> {
        match self.reorder.as_deref()? {
            ReorderSession::Dragging { source, .. } if source.list == list => Some(source.row),
            _ => None,
        }
    }

    /// After a primary press-down without Control at `position` did everything a
    /// press does, arms a reorder gesture when the press landed in a row of a list
    /// declaring `reorder` and no input, slider or text selection took the drag.
    pub(crate) fn arm_reorder(&mut self, tree: &Tree, position: Point<Pixels>) {
        if !self.lists.is_empty() {
            self.arm_reorder_in_list(tree, position);
        }
    }

    #[cold]
    #[inline(never)]
    fn arm_reorder_in_list(&mut self, tree: &Tree, position: Point<Pixels>) {
        self.reorder = None;
        if self.input_drag.is_some() || self.slider_drag.is_some() {
            return;
        }
        let Some((list, row)) = self.reorder_press_target(tree, position) else {
            return;
        };
        let source = ReorderSource {
            list,
            row,
            blocking: self.topmost_blocking,
        };
        if self.reorder_from(tree, source).is_some() {
            self.reorder = Some(Box::new(ReorderSession::Armed {
                source,
                origin: position,
            }));
        }
    }

    /// The list and direct row a press at `position` lands in: the nearest list around
    /// the topmost region under the pointer, or, when no region of a row lies there
    /// (rows without pointer interest), the innermost scroll container under it if
    /// that is a list and the region, if any, encloses it. Regions honour occluders,
    /// so a modal or popover above the list hides it. Text inputs, sliders and
    /// selectable text keep their own drags. O(depth) plus one O(log n) row lookup.
    fn reorder_press_target(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
    ) -> Option<(NodeId, NodeId)> {
        use tansy_core::{Kind, NodeKind};
        let hit = self.hits.hover_target(position);
        let mut child: Option<NodeId> = None;
        let mut cursor = hit.and_then(|id| tree.get(id));
        while let Some(node) = cursor {
            match node.kind() {
                NodeKind::Element(Kind::TextInput(_) | Kind::Slider(_)) => return None,
                NodeKind::Element(Kind::Text(_))
                    if props(node).is_some_and(|props| props.selectable) =>
                {
                    return None;
                }
                _ => {}
            }
            if self.lists.contains(&node.id()) {
                let row = match child {
                    Some(row) => row,
                    None => self.list_row_at(tree, node.id(), position)?,
                };
                return Some((node.id(), row));
            }
            child = Some(node.id());
            cursor = node.parent();
        }
        let ticket = self.hits.scroll_chain(position).into_iter().next()?;
        let list = self.nodes.get(self.nodes.redeem(ticket)?).id;
        if !self.lists.contains(&list) {
            return None;
        }
        // A region that does not enclose the list lies above it, as a floating button.
        if let Some(hit) = hit
            && !std::iter::successors(tree.get(list), |node| node.parent())
                .any(|node| node.id() == hit)
        {
            return None;
        }
        Some((list, self.list_row_at(tree, list, position)?))
    }

    /// The source's logical index while the gesture may go on, else `None`.
    fn reorder_from(&self, tree: &Tree, source: ReorderSource) -> Option<u32> {
        if self.focus.inactive || self.topmost_blocking != source.blocking {
            return None;
        }
        let config = tree
            .get(source.list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .filter(|config| config.reorder)?;
        let attached = tree
            .get(source.row)
            .and_then(NodeRef::parent)
            .is_some_and(|parent| parent.id() == source.list);
        if !attached || !self.shown(tree, source.row) {
            return None;
        }
        let from = self.list_row_index(source.list, source.row)?;
        let entries = config.row_metadata.entries();
        let item = entries
            .binary_search_by_key(&from, |entry| entry.index())
            .ok()
            .and_then(|position| entries.get(position))
            .is_none_or(|entry| entry.kind() == tansy_core::ListRowKind::Item);
        item.then_some(from)
    }

    /// A pointer move to `position` during a reorder press; `held` is whether the
    /// primary button is still down. Past the threshold an armed press starts the drag:
    /// it ends the press without delivering it, as GPUI does when its drags start.
    /// Returns whether a frame must be drawn.
    pub(crate) fn reorder_moved(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        held: bool,
    ) -> bool {
        let Some(session) = self.reorder.as_deref() else {
            return false;
        };
        if !held {
            // The release went elsewhere; nothing completes.
            return self.cancel_reorder();
        }
        match *session {
            ReorderSession::Armed { source, origin } => {
                let along = f32::from(position.x - origin.x);
                let across = f32::from(position.y - origin.y);
                if along * along + across * across < REORDER_THRESHOLD * REORDER_THRESHOLD {
                    return false;
                }
                self.start_reorder(tree, source, origin, position)
            }
            ReorderSession::Dragging { source, .. } => self.drag_reorder(tree, source, position),
        }
    }

    #[cold]
    #[inline(never)]
    fn start_reorder(
        &mut self,
        tree: &Tree,
        source: ReorderSource,
        origin: Point<Pixels>,
        position: Point<Pixels>,
    ) -> bool {
        if self.reorder_from(tree, source).is_none() {
            self.reorder = None;
            return false;
        }
        self.cancel_press(tree);
        // The press landed in the source, so a frame painted it; a row armed before any
        // frame stamped it would grab at its corner and preview at zero size.
        let painted = self
            .nodes
            .slot(source.row)
            .and_then(|slot| self.nodes.get(slot).painted)
            .map_or_else(Bounds::default, |painted| painted.bounds);
        self.reorder = Some(Box::new(ReorderSession::Dragging {
            source,
            pointer: position,
            gap: self
                .reorder_gap(tree, source.list, position)
                .map(|(gap, _)| gap),
            preview: ReorderPreview {
                grab: origin - painted.origin,
                size: painted.size,
                buffers: Box::default(),
            },
            scroll: ReorderScroll::default(),
        }));
        self.track_reorder_autoscroll(tree, source.list, position);
        true
    }

    fn drag_reorder(
        &mut self,
        tree: &Tree,
        source: ReorderSource,
        position: Point<Pixels>,
    ) -> bool {
        if self.reorder_from(tree, source).is_none() {
            return self.cancel_reorder();
        }
        let gap = self
            .reorder_gap(tree, source.list, position)
            .map(|(gap, _)| gap);
        let Some(ReorderSession::Dragging {
            pointer,
            gap: current,
            ..
        }) = self.reorder.as_deref_mut()
        else {
            unreachable!("drag_reorder runs for a dragging session");
        };
        *pointer = position;
        let changed = std::mem::replace(current, gap) != gap;
        self.track_reorder_autoscroll(tree, source.list, position) || changed
    }

    /// Starts autoscroll when the dragging pointer lies in a trigger band of the list
    /// or an ancestor that can move towards it, and stops it otherwise. Returns
    /// whether it started, which needs a frame.
    fn track_reorder_autoscroll(
        &mut self,
        tree: &Tree,
        list: NodeId,
        pointer: Point<Pixels>,
    ) -> bool {
        use super::autoscroll::{Clock, Trigger};
        let wanted = self.autoscroll_pass(tree.get(list), pointer, Trigger::Band, None);
        let Some(ReorderSession::Dragging { scroll, .. }) = self.reorder.as_deref_mut() else {
            unreachable!("autoscroll is tracked for a dragging session");
        };
        let started = wanted && scroll.clock.is_none();
        if !wanted {
            scroll.clock = None;
        } else if started {
            scroll.clock = Some(Clock::default());
        }
        started
    }

    /// Advances a reorder drag's autoscroll by the executor time since its previous
    /// frame, before layout so the frame draws the new offsets; the frame's paint then
    /// finds the gap under the still pointer. One `Option` check without a session.
    #[inline]
    pub(crate) fn autoscroll_reorder(&mut self, tree: &Tree, cx: &gpui::App) {
        if self.reorder.is_some() {
            self.reorder_autoscroll_step(tree, cx);
        }
    }

    // Steps only a dragging session that autoscrolls and is still valid; the same
    // frame's `reorder_frame` cancels a session a commit invalidated.
    #[cold]
    #[inline(never)]
    fn reorder_autoscroll_step(&mut self, tree: &Tree, cx: &gpui::App) {
        let Some(ReorderSession::Dragging {
            source, pointer, ..
        }) = self.reorder.as_deref()
        else {
            return;
        };
        let (source, pointer) = (*source, *pointer);
        if self.reorder_from(tree, source).is_none() {
            return;
        }
        let Some(ReorderSession::Dragging { scroll, .. }) = self.reorder.as_deref_mut() else {
            unreachable!("validation keeps the session");
        };
        let Some(clock) = scroll.clock.as_mut() else {
            return;
        };
        let elapsed = clock.tick(cx.background_executor().now());
        #[cfg(test)]
        {
            scroll.steps += 1;
        }
        // Whether autoscroll goes on is the frame's `reorder_frame` to decide, from the
        // offsets this step reached: past the extent nothing can move and it stops.
        self.autoscroll_pass(
            tree.get(source.list),
            pointer,
            super::autoscroll::Trigger::Band,
            Some(elapsed),
        );
    }

    /// Whether a reorder drag autoscrolls, so its frame must request the next one.
    #[inline]
    pub(crate) fn reorder_autoscrolling(&self) -> bool {
        matches!(
            self.reorder.as_deref(),
            Some(ReorderSession::Dragging {
                scroll: ReorderScroll { clock: Some(_), .. },
                ..
            })
        )
    }

    /// A button release at `position`. An armed press ends and the release completes
    /// it as usual. A drag ends; a primary release over a gap that changes the order
    /// posts `reorder` to the list, any other release nothing. Native never moves the
    /// row: JS commits the new order. Returns whether a frame must be drawn.
    pub(crate) fn reorder_released(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        primary: bool,
    ) -> bool {
        let Some(session) = self.reorder.take() else {
            return false;
        };
        let ReorderSession::Dragging { source, .. } = *session else {
            return false;
        };
        self.drop_reorder(tree, source, position, primary);
        true
    }

    #[cold]
    #[inline(never)]
    fn drop_reorder(
        &mut self,
        tree: &Tree,
        source: ReorderSource,
        position: Point<Pixels>,
        primary: bool,
    ) {
        if !primary {
            return;
        }
        let Some(from) = self.reorder_from(tree, source) else {
            return;
        };
        let Some(to) = self
            .reorder_gap(tree, source.list, position)
            .and_then(|(gap, _)| reorder_to(from, gap))
        else {
            return;
        };
        self.focus.post(tansy_core::Event {
            node: source.list,
            kind: tansy_core::EventKind::Reorder(tansy_core::Reorder {
                row: source.row,
                from,
                to,
                input: tansy_core::ReorderInput::Pointer,
            }),
        });
    }

    /// Ends any reorder press without an event. Returns whether a drag ended, whose
    /// dimmed source and indicator need a frame to disappear.
    pub(crate) fn cancel_reorder(&mut self) -> bool {
        self.reorder
            .take()
            .is_some_and(|session| matches!(*session, ReorderSession::Dragging { .. }))
    }

    /// Whether a reorder drag (past the threshold) is running.
    pub(super) fn reorder_dragging(&self) -> bool {
        matches!(
            self.reorder.as_deref(),
            Some(ReorderSession::Dragging { .. })
        )
    }

    /// Revalidates the session against the tree a commit may have changed and finds
    /// the gap under the still pointer for content that scrolled or moved, before a
    /// frame records. The list's bounds are the latest frame's.
    #[cold]
    #[inline(never)]
    pub(super) fn reorder_frame(&mut self, tree: &Tree) {
        let Some(session) = self.reorder.as_deref() else {
            return;
        };
        match *session {
            ReorderSession::Armed { source, .. } => {
                if self.reorder_from(tree, source).is_none() {
                    self.reorder = None;
                }
            }
            ReorderSession::Dragging {
                source, pointer, ..
            } => {
                self.drag_reorder(tree, source, pointer);
            }
        }
    }

    /// What this frame paints for a reorder drag, if one runs.
    #[cold]
    #[inline(never)]
    pub(super) fn reorder_paint(&self) -> Option<ReorderPaint> {
        let ReorderSession::Dragging { source, gap, .. } = self.reorder.as_deref()? else {
            return None;
        };
        let list = self.nodes.slot(source.list);
        Some(ReorderPaint {
            source: self.nodes.slot(source.row),
            line: list.zip(*gap),
        })
    }
}

/// Splits a dragging session into the preview this frame paints, leaving the rest of
/// the renderer free to borrow.
pub(super) fn preview_frame(session: Option<&mut ReorderSession>) -> Option<PreviewFrame<'_>> {
    let ReorderSession::Dragging {
        source,
        pointer,
        preview,
        ..
    } = session?
    else {
        return None;
    };
    Some(PreviewFrame {
        list: source.list,
        row: source.row,
        origin: *pointer - preview.grab,
        size: &mut preview.size,
        buffers: &mut preview.buffers,
    })
}

/// The logical rows before and after a reorder gap, for tests.
#[cfg(test)]
pub(crate) type GapRows = (Option<u32>, Option<u32>);

#[cfg(test)]
impl Renderer {
    /// Whether a reorder press is dragging, and the rows around its gap, while one runs.
    pub(crate) fn reorder_probe(&self) -> Option<(bool, Option<GapRows>)> {
        Some(match self.reorder.as_deref()? {
            ReorderSession::Armed { .. } => (false, None),
            ReorderSession::Dragging { gap, .. } => (true, gap.map(|gap| (gap.before, gap.after))),
        })
    }

    /// Frames that stepped the running drag's autoscroll; `None` without a drag.
    pub(crate) fn reorder_autoscroll_steps(&self) -> Option<usize> {
        match self.reorder.as_deref()? {
            ReorderSession::Dragging { scroll, .. } => Some(scroll.steps),
            ReorderSession::Armed { .. } => None,
        }
    }
}
