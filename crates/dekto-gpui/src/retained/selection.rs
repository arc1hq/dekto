//! Window-local paragraph selection; gestures never mutate core or post events.
//!
//! Painting: the owner's text op draws the selection quads before its glyphs, inside
//! the same content mask. Fragments are cached in leaf-local coordinates sorted by y
//! and recomputed only when the range, the hit geometry (shaping, alignment, line
//! height, scale) or the leaf width changes; each frame binary-searches the fragments
//! that meet the clip. That frame also adopts the op's exact leaf bounds for drags, so
//! paint and selection hits share one geometry.
//!
//! Autoscroll: while a drag's pointer is beyond the viewport of one of the owner's
//! scroll ancestors along an axis that ancestor can still move, the nearest such
//! ancestor scrolls towards the pointer once per animation frame (`autoscroll.rs`,
//! `Trigger::Beyond`). The owner's paint then moves the head to the content under the
//! still pointer. Nothing runs per frame unless a drag is autoscrolling.
use super::{
    Counters, Renderer,
    autoscroll::{Clock, Trigger},
    focus::PointerFocus,
    input::EditAvailability,
    nodes::Content,
    props,
    text::{ParagraphState, TextHit},
};
use dekto_core::{
    ChangeSet, Kind, NodeId, NodeKind, NodeRef, Tree,
    editing::{self, ByteOffset},
};
use gpui::{App, Bounds, Pixels, Point, SharedString, Window, WindowTextSystem};
use std::{ops::Range, rc::Rc};

/// The pointer claim of a press on selectable Text, while it extends the window's
/// text selection. The selection outlives it and keeps the drag's autoscroll, which
/// the owner's paint reads.
pub(super) struct TextDrag;

/// A held drag whose pointer is beyond a scroll ancestor's viewport.
#[derive(Clone, Copy)]
struct Autoscroll {
    /// Where the pointer rests; the head follows the content under it.
    pointer: Point<Pixels>,
    clock: Clock,
}

/// What a pointer gesture selects by, in selectable Text and in a `TextInput` alike (txt-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Grapheme,
    Word,
    Paragraph,
    /// The whole text, which a password field's double and triple click select. Selectable
    /// Text never selects by it.
    All,
}

impl Unit {
    /// The unit a press of `clicks` selects by: a double click words, more paragraphs.
    pub(super) fn of_clicks(clicks: usize) -> Self {
        match clicks {
            0 | 1 => Self::Grapheme,
            2 => Self::Word,
            _ => Self::Paragraph,
        }
    }

    /// The unit of `content` at grapheme boundary `boundary`; empty, at `boundary`, for a
    /// grapheme. Both ends are grapheme boundaries (`editing::word_at`, `paragraph_at`).
    pub(super) fn range(self, content: &str, boundary: usize) -> Range<usize> {
        let range = match self {
            Self::Grapheme => return boundary..boundary,
            Self::All => return 0..content.len(),
            Self::Word => editing::word_at(content, ByteOffset(boundary)),
            Self::Paragraph => editing::paragraph_at(content, ByteOffset(boundary)),
        };
        range.start.0..range.end.0
    }

    /// The anchor and head of a gesture that began on `origin` and is now at `boundary`:
    /// `origin` stays whole, and the unit at `boundary` joins it on its side, before it or
    /// after it. The whole text's unit selects all of it, whatever `origin` is.
    pub(super) fn extend(
        self,
        content: &str,
        origin: Range<usize>,
        boundary: usize,
    ) -> (usize, usize) {
        if self == Self::All {
            return (0, content.len());
        }
        let current = self.range(content, boundary);
        if current.start < origin.start {
            (origin.end, current.start)
        } else {
            (origin.start, origin.end.max(current.end))
        }
    }
}

struct Geometry {
    hit: Rc<TextHit>,
    /// The text leaf's bounds exactly as its text op painted them.
    bounds: Bounds<Pixels>,
}

/// What the cached fragments were computed from. The hit is held strongly, so a freed
/// geometry's address can never be mistaken for a later one's.
struct RectKey {
    hit: Rc<TextHit>,
    range: Range<usize>,
    width: Pixels,
    scale: f32,
}

/// Selection fragments in leaf-local coordinates, sorted by y and disjoint in y.
#[derive(Default)]
struct RectCache {
    key: Option<RectKey>,
    rects: Vec<Bounds<Pixels>>,
    #[cfg(test)]
    computes: usize,
}

impl RectCache {
    /// Recomputes only when an input differs; an unchanged selection costs a few compares.
    fn update(&mut self, hit: &Rc<TextHit>, range: Range<usize>, width: Pixels, scale: f32) {
        let current = self.key.as_ref().is_some_and(|key| {
            Rc::ptr_eq(&key.hit, hit)
                && key.range == range
                && key.width == width
                && key.scale.to_bits() == scale.to_bits()
        });
        if current {
            return;
        }
        hit.selection_rects_into(&mut self.rects, width, range.clone());
        debug_assert!(
            self.rects
                .windows(2)
                .all(|pair| matches!(pair, [above, below] if above.bottom() <= below.top()))
        );
        test_count!(self.computes);
        self.key = Some(RectKey {
            hit: Rc::clone(hit),
            range,
            width,
            scale,
        });
    }

    /// The fragments whose rows meet `top..bottom`, by two binary searches.
    fn visible(&self, top: Pixels, bottom: Pixels) -> &[Bounds<Pixels>] {
        let first = self.rects.partition_point(|rect| rect.bottom() <= top);
        let last = self
            .rects
            .partition_point(|rect| rect.top() < bottom)
            .max(first);
        // Both partition points are at most the length, and `last` is at least `first`.
        self.rects
            .get(first..last)
            .unwrap_or_else(|| unreachable!("partition points bound a subslice"))
    }
}

/// One owner and grapheme-boundary endpoints, allocated only while selected.
pub(super) struct TextSelection {
    pub(super) owner: NodeId,
    anchor: usize,
    head: usize,
    unit: Unit,
    origin: Range<usize>,
    geometry: Geometry,
    content: SharedString,
    rects: RectCache,
    /// Present only while a [`TextDrag`] is claimed and the pointer is beyond a movable
    /// viewport.
    autoscroll: Option<Autoscroll>,
    /// What the latest paint of the owner drew, moved into `PaintedLines` after it.
    #[cfg(test)]
    drawn: Option<super::text::debug_tests::PaintedSelection>,
    /// Frames that did autoscroll work for this selection.
    #[cfg(test)]
    autoscroll_steps: usize,
}

// The window's single selection; keep painting state inside this box, not per node.
#[cfg(not(test))]
const _: () = assert!(size_of::<TextSelection>() == 176);

impl TextSelection {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Whether both endpoints are grapheme boundaries of the owner's whole flattened
    /// content: hits and units guarantee it, and Copy relies on it. Constant time per
    /// endpoint that holds, so cheap enough for a debug check on every update.
    fn on_cluster_edges(&self) -> bool {
        [self.anchor, self.head].into_iter().all(|endpoint| {
            editing::grapheme_range(&self.content, ByteOffset(endpoint)).is_empty()
                && self.content.is_char_boundary(endpoint)
        })
    }

    /// `offset` when it is a grapheme boundary of the content, else the end of the
    /// cluster around it, or of the content.
    fn cluster_edge(&self, offset: usize) -> usize {
        editing::grapheme_range(&self.content, ByteOffset(offset))
            .end
            .0
    }

    /// Takes the owner's changed `content`. When everything up to the selection's end is
    /// as it was, the range, its anchor and the gesture's origin hold, and this returns
    /// true. Otherwise the selection must be dropped: the change does not say where the
    /// selected text went, so keeping a range would highlight text nobody selected.
    ///
    /// Added text can join the last selected cluster (a combining mark, the rest of an
    /// emoji sequence). Then the end moves past the joined cluster, which is drawn as one
    /// glyph and so highlighted and copied as one.
    fn follow(&mut self, content: SharedString) -> bool {
        let end = self.range().end;
        let (Some(kept), Some(current)) = (
            content.as_bytes().get(..end),
            self.content.as_bytes().get(..end),
        ) else {
            return false;
        };
        if kept != current {
            return false;
        }
        self.content = content;
        let edge = self.cluster_edge(end);
        if edge != end {
            // The origin lies within the range, so no endpoint is past `end`. One before
            // it keeps its boundary: that depends on no text after the next cluster.
            for endpoint in [
                &mut self.anchor,
                &mut self.head,
                &mut self.origin.start,
                &mut self.origin.end,
            ] {
                if *endpoint == end {
                    *endpoint = edge;
                }
            }
        }
        debug_assert!(self.on_cluster_edges());
        true
    }

    /// Moves the head to `boundary`, by grapheme or keeping the origin word or
    /// paragraph whole. Returns whether the selected range changed.
    fn extend_to(&mut self, boundary: usize) -> bool {
        // A pointer that moves between a commit and the next frame is read against the
        // text still on screen, whose boundaries need not be ones of changed content.
        let boundary = self.cluster_edge(boundary);
        let previous = self.range();
        match self.unit {
            Unit::Grapheme => self.head = boundary,
            unit => {
                (self.anchor, self.head) =
                    unit.extend(&self.content, self.origin.clone(), boundary);
            }
        }
        debug_assert!(self.on_cluster_edges());
        previous != self.range()
    }

    /// Draws the selection behind the owner's glyphs inside the current content mask,
    /// in `color`, whose alpha already carries ancestor opacity, and adopts `leaf` (the op's
    /// exact leaf bounds) and the painted hit geometry for later drags. Allocates only
    /// when the fragments are recomputed and need more capacity. Out of line and cold:
    /// it runs for one text op per frame, and the replay loop must not grow.
    #[cold]
    #[inline(never)]
    pub(super) fn paint(
        &mut self,
        paragraph: &mut ParagraphState,
        leaf: Bounds<Pixels>,
        wrap_width: Pixels,
        color: gpui::Hsla,
        window: &mut Window,
        counters: &mut Counters,
    ) {
        let scale = window.scale_factor();
        let text = window.text_system().clone();
        let hit = paragraph.selection_hit(wrap_width, scale, &text, counters);
        // Autoscroll moved the content under a still pointer since the last frame.
        if let Some(autoscroll) = self.autoscroll
            && let Some(boundary) = hit.closest_boundary(leaf, autoscroll.pointer)
        {
            self.extend_to(boundary);
        }
        self.rects
            .update(&hit, self.range(), leaf.size.width, scale);
        self.geometry = Geometry { hit, bounds: leaf };
        let clip = window.content_mask().bounds;
        #[cfg(test)]
        let mut drawn = Vec::new();
        for rect in self
            .rects
            .visible(clip.top() - leaf.top(), clip.bottom() - leaf.top())
        {
            let bounds = Bounds::new(rect.origin + leaf.origin, rect.size);
            window.paint_quad(gpui::fill(bounds, color));
            #[cfg(test)]
            drawn.push(bounds);
        }
        #[cfg(test)]
        {
            self.drawn = Some(super::text::debug_tests::PaintedSelection {
                rects: drawn,
                color,
            });
        }
    }
}

impl Renderer {
    /// The colour behind selectable Text's selection: active only while it is the
    /// surface's key responder, which a retained focus target takes from it, and is not
    /// behind an open sheet. The sheet needs its own test: one with nothing to focus
    /// leaves no target.
    #[expect(
        clippy::inline_always,
        reason = "once per frame; a second, cold caller must not put it out of line in `paint`"
    )]
    #[inline(always)]
    pub(super) fn text_selection_color(&self, tree: &Tree) -> gpui::Hsla {
        let look = self.selection_look;
        let behind_sheet = || {
            let front = self.layers.front_sheet.as_ref();
            let owner = self
                .text_selection
                .as_ref()
                .map(|selection| selection.owner);
            front
                .zip(owner.and_then(|owner| tree.get(owner)))
                .is_some_and(|(front, owner)| front.covers(owner))
        };
        if !self.focus.inactive
            && look.surface_focused
            && self.focus.target.is_none()
            && !behind_sheet()
        {
            look.colors.active
        } else {
            look.colors.inactive
        }
    }

    fn selection_paragraph(&self, owner: NodeId) -> Option<&ParagraphState> {
        match &self.nodes.get(self.nodes.slot(owner)?).content {
            Content::Paragraph(paragraph) => Some(paragraph),
            _ => None,
        }
    }

    /// Gives the selection its owner's `content` after a rebuild of that paragraph. A
    /// change up to the selection's end drops the selection with any drag; a later one
    /// keeps both ([`TextSelection::follow`]).
    pub(super) fn text_selection_content(&mut self, content: SharedString) {
        let Some(selection) = &mut self.text_selection else {
            unreachable!("only the selection's owner hands its content over");
        };
        if !selection.follow(content) {
            self.clear_text_selection();
        }
    }

    /// Whether `hit` lies in the selectable Text that answers the keyboard: the one last
    /// clicked, until a control takes the focus.
    pub(super) fn in_responding_text(&self, tree: &Tree, hit: NodeId) -> bool {
        self.focus.target.is_none()
            && self.text_selection.as_ref().is_some_and(|selection| {
                std::iter::successors(tree.get(hit), |node| node.parent())
                    .take_while(|node| matches!(node.kind(), NodeKind::Element(Kind::Text(_))))
                    .any(|node| node.id() == selection.owner)
            })
    }

    /// Whether `position` is on the text selection as it was last drawn.
    pub(super) fn on_text_selection(&self, position: Point<Pixels>) -> bool {
        self.text_selection.as_ref().is_some_and(|selection| {
            let leaf = selection.geometry.bounds;
            leaf.contains(&position)
                && selection
                    .rects
                    .rects
                    .iter()
                    .any(|rect| rect.contains(&(position - leaf.origin)))
        })
    }

    /// Drops the owner and any active gesture together.
    pub(crate) fn clear_text_selection(&mut self) {
        self.text_selection = None;
        self.end_text_drag();
    }

    /// Ends capture while retaining the owner and selected range.
    pub(crate) fn end_text_drag(&mut self) {
        self.pointer.take::<TextDrag>();
        self.end_text_autoscroll();
    }

    /// Stops the selection's autoscroll, for a [`TextDrag`] that just ended.
    pub(super) fn end_text_autoscroll(&mut self) {
        if let Some(selection) = &mut self.text_selection {
            selection.autoscroll = None;
        }
    }

    /// The geometry `owner`'s text op painted in the latest frame: its exact leaf bounds
    /// (not rebuilt from the snapped border box, which can differ by a device pixel at
    /// fractional origins) and the hit at its wrap width. `None` when it was not painted.
    fn text_geometry(&mut self, owner: NodeId, text: &WindowTextSystem) -> Option<Geometry> {
        self.painted_bounds(owner)?;
        let slot = self.nodes.slot(owner)?;
        let (bounds, wrap_width) = self.paint.text_leaf(slot)?;
        let scale = self.scale?;
        let paragraph = self.nodes.get_mut(slot).paragraph_mut()?;
        let hit = paragraph.selection_hit(wrap_width, scale, text, &mut self.counters);
        Some(Geometry { hit, bounds })
    }

    /// Begins a primary gesture after press and focus resolution, without events.
    pub(crate) fn press_text(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        clicks: usize,
        shift: bool,
        text: &WindowTextSystem,
    ) {
        if !finite(position) {
            return;
        }
        if self.pointer.press.is_some() {
            self.clear_text_selection();
            return;
        }
        // Hover already resolves the topmost region, including modal occlusion.
        // Only Text spans can lead back to a paragraph; an overlapping View cannot.
        let hit = self.hits.hover_target(position);
        let mut candidate = hit.and_then(|id| tree.get(id));
        let mut owner = None;
        while let Some(node) = candidate {
            if !matches!(node.kind(), NodeKind::Element(Kind::Text(_))) {
                break;
            }
            if self.nodes.slot(node.id()).is_some() {
                owner = Some(node.id());
                break;
            }
            candidate = node.parent();
        }
        let Some(owner) = owner.filter(|&id| {
            self.shown(tree, id)
                && tree
                    .get(id)
                    .and_then(props)
                    .is_some_and(|props| props.selectable)
        }) else {
            self.clear_text_selection();
            return;
        };
        let Some(geometry) = self.text_geometry(owner, text) else {
            self.clear_text_selection();
            return;
        };
        let Some(boundaries) = geometry.hit.pointer_boundaries(geometry.bounds, position) else {
            return;
        };
        // A valid Text gesture takes the responder only when no hit ancestor accepts it. One
        // for the keyboard only does not: a field that kept the focus would keep Cmd+C too.
        if !matches!(self.pointer_focus_target(tree, hit), PointerFocus::Take(_)) {
            self.change_focus(tree, None, false);
        }
        if shift
            && let Some(selection) = &mut self.text_selection
            && selection.owner == owner
        {
            // The kept anchor becomes the gesture's origin, so the drag this press
            // starts extends from it and a move that stays put changes nothing.
            selection.origin = selection.anchor..selection.anchor;
            selection.extend_to(boundaries.nearest);
            selection.geometry = geometry;
            self.start_claim(tree, TextDrag);
            return;
        }
        let Some(content) = self
            .selection_paragraph(owner)
            .map(super::text::ParagraphState::content_shared)
        else {
            unreachable!("selection owner was resolved to a paragraph slot");
        };
        // A double click picks the word whose glyph is under the pointer; characters
        // and paragraphs start at the nearest boundary.
        let unit = Unit::of_clicks(clicks);
        let boundary = if unit == Unit::Word {
            boundaries.under
        } else {
            boundaries.nearest
        };
        let origin = unit.range(&content, boundary);
        let selection = Box::new(TextSelection {
            owner,
            anchor: origin.start,
            head: origin.end,
            unit,
            origin,
            geometry,
            content,
            rects: RectCache::default(),
            autoscroll: None,
            #[cfg(test)]
            drawn: None,
            #[cfg(test)]
            autoscroll_steps: 0,
        });
        debug_assert!(selection.on_cluster_edges());
        self.text_selection = Some(selection);
        self.start_claim(tree, TextDrag);
    }

    /// Extends a captured gesture against the owner's latest painted geometry, which
    /// its text op refreshes every frame it is drawn and keeps while it is culled.
    /// Starts autoscroll when `position` is beyond a scroll ancestor's viewport that
    /// can move towards it, and stops it when the pointer comes back inside. Returns
    /// whether a frame must be drawn.
    pub(crate) fn drag_text(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        primary: bool,
    ) -> bool {
        if !primary {
            self.end_text_drag();
            return false;
        }
        if !finite(position) {
            return false;
        }
        if !self.pointer.holds::<TextDrag>() {
            return false;
        }
        // Dropping the selection ends its drag.
        let Some(selection) = self.text_selection.as_mut() else {
            unreachable!("a text drag extends a selection");
        };
        let owner = selection.owner;
        let changed = selection
            .geometry
            .hit
            .closest_boundary(selection.geometry.bounds, position)
            .is_some_and(|boundary| selection.extend_to(boundary));
        let wanted = self.autoscroll_pass(
            tree.get(owner).and_then(NodeRef::parent),
            position,
            Trigger::Beyond,
            None,
        );
        let Some(selection) = self.text_selection.as_mut() else {
            unreachable!("a dry autoscroll pass keeps the selection");
        };
        let started = wanted && selection.autoscroll.is_none();
        selection.autoscroll = wanted.then(|| Autoscroll {
            pointer: position,
            clock: selection
                .autoscroll
                .map_or_else(Clock::default, |autoscroll| autoscroll.clock),
        });
        changed || started
    }

    /// Advances a held drag's autoscroll by the executor time since its previous frame
    /// (none on its first frame, at most 100 ms), before layout so the
    /// frame draws the new offsets. Ends it when no ancestor can move towards the
    /// pointer any more. Two branches inline when no drag autoscrolls; the step, which
    /// alone reads the clock, stays out of line so every frame's prepaint keeps its
    /// shape.
    pub(crate) fn autoscroll_text(&mut self, tree: &Tree, cx: &App) {
        if self.text_autoscrolling() {
            self.autoscroll_step(tree, cx);
        }
    }

    // Called only while a held drag autoscrolls, and a no-op otherwise.
    #[cold]
    #[inline(never)]
    fn autoscroll_step(&mut self, tree: &Tree, cx: &App) {
        let Some(selection) = self.text_selection.as_deref_mut() else {
            return;
        };
        let Some(autoscroll) = selection.autoscroll.as_mut() else {
            return;
        };
        let elapsed = autoscroll.clock.tick(cx.background_executor().now());
        let (owner, pointer) = (selection.owner, autoscroll.pointer);
        test_count!(selection.autoscroll_steps);
        let first = tree.get(owner).and_then(NodeRef::parent);
        if !self.autoscroll_pass(first, pointer, Trigger::Beyond, Some(elapsed)) {
            let Some(selection) = &mut self.text_selection else {
                unreachable!("an autoscroll pass keeps the selection");
            };
            selection.autoscroll = None;
        }
    }

    /// Whether a drag is autoscrolling, so its frame must request the next one.
    pub(crate) fn text_autoscrolling(&self) -> bool {
        self.text_selection
            .as_ref()
            .is_some_and(|selection| selection.autoscroll.is_some())
    }

    /// No work when absent; validates attachment and visibility after atomic commits.
    pub(super) fn commit_text_selection(&mut self, tree: &Tree, changes: &ChangeSet) {
        let Some(selection) = &self.text_selection else {
            return;
        };
        if changes.destroyed.is_empty()
            && !changes
                .live
                .iter()
                .any(|change| change.parent || change.hidden || change.press || change.layer())
        {
            return;
        }
        let valid = self.shown(tree, selection.owner)
            && self
                .selection_paragraph(selection.owner)
                .is_some_and(ParagraphState::selectable);
        if !valid {
            self.clear_text_selection();
        }
    }

    /// What the Edit menu can do with the selection when no input is focused: Select
    /// All whenever there is an owner (a plain click makes one), Copy only when the
    /// range is not collapsed, which is exactly when Cmd+C copies.
    pub(crate) fn text_edit_availability(&self) -> EditAvailability {
        self.text_selection
            .as_ref()
            .map_or(EditAvailability::None, |selection| {
                EditAvailability::TextSelection {
                    selected: !selection.range().is_empty(),
                }
            })
    }

    /// The selected text for Copy: the owner's flattened content in the range, across
    /// spans and LFs. `None` when there is no selection or it is collapsed, so a copy
    /// writes nothing and leaves the key unconsumed.
    pub(crate) fn text_to_copy(&self) -> Option<&str> {
        let selection = self.text_selection.as_ref()?;
        let range = selection.range();
        if range.is_empty() {
            return None;
        }
        // Endpoints are boundaries of this content: a change of it that moves them
        // clears the selection. A broken invariant copies nothing rather than panicking.
        debug_assert!(selection.content.get(range.clone()).is_some());
        selection.content.get(range)
    }

    /// Selects the whole owner and ends any drag, as Select All does in `AppKit`.
    /// Returns whether there was an owner to select.
    pub(crate) fn select_all_text(&mut self) -> bool {
        let Some(selection) = &mut self.text_selection else {
            return false;
        };
        let end = selection.content.len();
        selection.anchor = 0;
        selection.head = end;
        selection.unit = Unit::Grapheme;
        selection.origin = 0..end;
        self.end_text_drag();
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Returns an owned snapshot without exposing selection to core or JavaScript.
    pub(crate) fn selected_text(&self) -> Option<(NodeId, Range<usize>, String)> {
        let selection = self.text_selection.as_ref()?;
        let range = selection.range();
        debug_assert!(selection.content.get(range.clone()).is_some());
        let content = selection.content.get(range.clone())?;
        Some((selection.owner, range, content.to_owned()))
    }
}

fn finite(position: Point<Pixels>) -> bool {
    f32::from(position.x).is_finite() && f32::from(position.y).is_finite()
}

#[cfg(test)]
mod debug_tests;

#[cfg(test)]
mod tests {
    /// Test builds carry the painted-lines and drawn-selection hooks; production sizes
    /// (`ParagraphState` 184 B, `TextSelection` 176 B) are compile-time assertions.
    #[test]
    fn selection_record_sizes() {
        assert_eq!(size_of::<super::super::nodes::NodeState>(), 232);
        assert_eq!(size_of::<super::super::text::ParagraphState>(), 272);
        assert_eq!(size_of::<super::TextSelection>(), 232);
    }
}
