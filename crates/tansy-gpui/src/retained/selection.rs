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
//! ancestor scrolls towards the pointer once per animation frame, by a speed
//! proportional to the overshoot times the executor time since the previous frame.
//! The owner's paint then moves the head to the content under the still pointer.
//! Nothing runs per frame unless a drag is autoscrolling.
use super::{
    Counters, Renderer,
    input::EditAvailability,
    nodes::{Content, Slot},
    paint::padding_box,
    props,
    scroll::LogicalAxes,
    text::{ParagraphState, TextHit, selection_color},
};
use gpui::{App, Bounds, Pixels, Point, SharedString, Window, WindowTextSystem};
use std::{
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};
use tansy_core::{
    ChangeSet, Kind, NodeId, NodeKind, NodeRef, Tree,
    editing::{self, ByteOffset},
};

/// Autoscroll speed in points per second for each point the pointer is beyond the
/// viewport edge, before the floor and cap below.
const AUTOSCROLL_GAIN: f64 = 10.0;

/// Slowest autoscroll, so a pointer just past the edge still visibly moves content.
const AUTOSCROLL_MIN_SPEED: f64 = 40.0;

/// Fastest autoscroll, reached 240 points beyond the edge.
const AUTOSCROLL_MAX_SPEED: f64 = 2_400.0;

/// Longest time one frame accounts for, so a stalled main thread does not jump.
const AUTOSCROLL_MAX_STEP: Duration = Duration::from_millis(100);

/// A held drag whose pointer is beyond a scroll ancestor's viewport.
#[derive(Clone, Copy)]
struct Autoscroll {
    /// Where the pointer rests; the head follows the content under it.
    pointer: Point<Pixels>,
    /// Executor time of the previous step; `None` before the first frame.
    last: Option<Instant>,
}

/// How far `position` lies beyond `start..end` along one axis: negative before it,
/// positive after it, zero inside.
fn overshoot(position: Pixels, start: Pixels, end: Pixels) -> f64 {
    let position = f64::from(f32::from(position));
    let start = f64::from(f32::from(start));
    let end = f64::from(f32::from(end));
    if position < start {
        position - start
    } else if position > end {
        position - end
    } else {
        0.0
    }
}

/// The wheel-convention delta (positive reveals content above or to the left) that
/// moves towards an overshoot of `over` points within `seconds`.
fn autoscroll_delta(over: f64, seconds: f64) -> f64 {
    let speed = (over.abs() * AUTOSCROLL_GAIN).clamp(AUTOSCROLL_MIN_SPEED, AUTOSCROLL_MAX_SPEED);
    -over.signum() * speed * seconds
}

#[derive(Clone, Copy)]
enum Unit {
    Grapheme,
    Word,
    Paragraph,
}

impl Unit {
    fn range(self, content: &str, boundary: usize) -> Range<usize> {
        let range = match self {
            Self::Grapheme => return boundary..boundary,
            Self::Word => editing::word_at(content, ByteOffset(boundary)),
            Self::Paragraph => editing::paragraph_at(content, ByteOffset(boundary)),
        };
        range.start.0..range.end.0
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
        #[cfg(test)]
        {
            self.computes += 1;
        }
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
    dragging: bool,
    geometry: Geometry,
    content: SharedString,
    rects: RectCache,
    /// Present only while `dragging` and the pointer is beyond a movable viewport.
    autoscroll: Option<Autoscroll>,
    /// What the latest paint of the owner drew, moved into `PaintedLines` after it.
    #[cfg(test)]
    drawn: Option<super::text::PaintedSelection>,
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

    /// Moves the head to `boundary`, by grapheme or keeping the origin word or
    /// paragraph whole. Returns whether the selected range changed.
    fn extend_to(&mut self, boundary: usize) -> bool {
        let previous = self.range();
        match self.unit {
            Unit::Grapheme => self.head = boundary,
            unit => {
                let current = unit.range(&self.content, boundary);
                if current.start < self.origin.start {
                    self.anchor = self.origin.end;
                    self.head = current.start;
                } else {
                    self.anchor = self.origin.start;
                    self.head = self.origin.end.max(current.end);
                }
            }
        }
        debug_assert!(self.on_cluster_edges());
        previous != self.range()
    }

    /// Draws the selection behind the owner's glyphs inside the current content mask,
    /// with the selection colour's alpha times `opacity`, and adopts `leaf` (the op's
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
        opacity: f32,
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
        let mut color = selection_color();
        color.a *= opacity;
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
            self.drawn = Some(super::text::PaintedSelection {
                rects: drawn,
                color,
            });
        }
    }
}

impl Renderer {
    fn selection_paragraph(&self, owner: NodeId) -> Option<&ParagraphState> {
        match &self.nodes.get(self.nodes.slot(owner)?).content {
            Content::Paragraph(paragraph) => Some(paragraph),
            _ => None,
        }
    }

    /// Drops the owner and any active gesture together.
    pub(crate) fn clear_text_selection(&mut self) {
        self.text_selection = None;
    }

    /// Ends capture while retaining the owner and selected range.
    pub(crate) fn end_text_drag(&mut self) {
        if let Some(selection) = &mut self.text_selection {
            selection.dragging = false;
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
        if self.focus.pointer_press.is_some() {
            self.clear_text_selection();
            return;
        }
        // Hover already resolves the topmost region, including modal occlusion.
        // Only Text spans can lead back to a paragraph; an overlapping View cannot.
        let mut candidate = self.hits.hover_target(position).and_then(|id| tree.get(id));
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
        if shift
            && let Some(selection) = &mut self.text_selection
            && selection.owner == owner
        {
            // The kept anchor becomes the gesture's origin, so the drag this press
            // starts extends from it and a move that stays put changes nothing.
            selection.origin = selection.anchor..selection.anchor;
            selection.extend_to(boundaries.nearest);
            selection.dragging = true;
            selection.geometry = geometry;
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
        let (unit, boundary) = match clicks {
            0 | 1 => (Unit::Grapheme, boundaries.nearest),
            2 => (Unit::Word, boundaries.under),
            _ => (Unit::Paragraph, boundaries.nearest),
        };
        let origin = unit.range(&content, boundary);
        let selection = Box::new(TextSelection {
            owner,
            anchor: origin.start,
            head: origin.end,
            unit,
            origin,
            dragging: true,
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
        let Some(selection) = self
            .text_selection
            .as_mut()
            .filter(|selection| selection.dragging)
        else {
            return false;
        };
        let owner = selection.owner;
        let changed = selection
            .geometry
            .hit
            .closest_boundary(selection.geometry.bounds, position)
            .is_some_and(|boundary| selection.extend_to(boundary));
        let wanted = self.autoscroll_pass(tree, owner, position, None);
        let Some(selection) = self.text_selection.as_mut() else {
            unreachable!("a dry autoscroll pass keeps the selection");
        };
        let started = wanted && selection.autoscroll.is_none();
        selection.autoscroll = wanted.then(|| Autoscroll {
            pointer: position,
            last: selection.autoscroll.and_then(|autoscroll| autoscroll.last),
        });
        changed || started
    }

    /// Advances a held drag's autoscroll by the executor time since its previous frame
    /// (none on its first frame, at most `AUTOSCROLL_MAX_STEP`), before layout so the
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
        let now = cx.background_executor().now();
        let elapsed = autoscroll.last.map_or(Duration::ZERO, |last| {
            now.saturating_duration_since(last).min(AUTOSCROLL_MAX_STEP)
        });
        autoscroll.last = Some(now);
        let (owner, pointer) = (selection.owner, autoscroll.pointer);
        #[cfg(test)]
        {
            selection.autoscroll_steps += 1;
        }
        if !self.autoscroll_pass(tree, owner, pointer, Some(elapsed)) {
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

    /// The visible padding box `slot` scrolls its children in, as the latest frame
    /// painted it; `None` when it does not scroll or was not painted.
    fn scroll_viewport(&self, slot: Slot) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(slot);
        state.scroll.as_ref()?;
        let bounds = self.painted_bounds(state.id)?;
        let viewport = padding_box(bounds, self.layout.border(state.layout), self.scale?);
        Some(viewport.intersect(&self.hits.viewport()))
    }

    /// Walks `owner`'s scroll ancestors, innermost first, up to and including the
    /// nearest layer. Along each axis the first ancestor whose viewport the pointer
    /// is beyond and that can still move towards it takes that axis. With `elapsed` it
    /// moves those ancestors, as a wheel would; without, it only looks. Returns whether
    /// any ancestor took an axis, which keeps autoscroll going. O(ancestors).
    fn autoscroll_pass(
        &mut self,
        tree: &Tree,
        owner: NodeId,
        pointer: Point<Pixels>,
        elapsed: Option<Duration>,
    ) -> bool {
        let mut free = (true, true);
        let mut active = false;
        let mut moved = false;
        let mut cursor = tree.get(owner).and_then(NodeRef::parent);
        while let Some(node) = cursor {
            if !free.0 && !free.1 {
                break;
            }
            if let Some(slot) = self.nodes.slot(node.id())
                && let Some(viewport) = self.scroll_viewport(slot)
                && let Some(&state) = self.nodes.get(slot).scroll.as_deref()
            {
                let over_x = overshoot(pointer.x, viewport.left(), viewport.right());
                let over_y = overshoot(pointer.y, viewport.top(), viewport.bottom());
                // A copy probes whether the container can move one point that way.
                // `signum` of zero is one, so only nonzero overshoots get a direction.
                let towards = |over: f64| if over == 0.0 { 0.0 } else { -over.signum() };
                let reaches = |x: f64, y: f64| {
                    let mut probe = state;
                    probe.consume(&mut LogicalAxes {
                        x: towards(x),
                        y: towards(y),
                    })
                };
                let take_x = free.0 && over_x != 0.0 && reaches(over_x, 0.0);
                let take_y = free.1 && over_y != 0.0 && reaches(0.0, over_y);
                free.0 &= !take_x;
                free.1 &= !take_y;
                active |= take_x || take_y;
                if let Some(elapsed) = elapsed
                    && (take_x || take_y)
                {
                    let seconds = elapsed.as_secs_f64();
                    let input = LogicalAxes {
                        x: if take_x {
                            autoscroll_delta(over_x, seconds)
                        } else {
                            0.0
                        },
                        y: if take_y {
                            autoscroll_delta(over_y, seconds)
                        } else {
                            0.0
                        },
                    };
                    let mut remaining = input;
                    let state = self
                        .nodes
                        .get_mut(slot)
                        .scroll
                        .as_deref_mut()
                        .unwrap_or_else(|| unreachable!("the viewport came from its scroll"));
                    if state.consume(&mut remaining) {
                        moved = true;
                        self.windowed_scrolled(node.id(), input);
                    }
                }
            }
            if props(node).is_some_and(|props| props.layer.is_some()) {
                break;
            }
            cursor = node.parent();
        }
        if moved {
            self.a11y_dirty = true;
            // As a wheel does: the user's newest position wins over a pending reveal.
            self.focus.cancel_reveal();
        }
        active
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
        // Endpoints are boundaries of this content: content changes clear the
        // selection. A broken invariant copies nothing rather than panicking.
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
        selection.dragging = false;
        selection.autoscroll = None;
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

#[cfg(test)]
impl Renderer {
    /// Moves what the owner's text op drew this frame into its `PaintedLines`, which
    /// the paragraph's own paint replaced after the selection quads were drawn.
    pub(super) fn record_painted_selection(&mut self) {
        let Some(selection) = &mut self.text_selection else {
            return;
        };
        let drawn = selection.drawn.take();
        if let Some(painted) = self
            .nodes
            .slot(selection.owner)
            .and_then(|slot| self.nodes.get_mut(slot).paragraph_mut())
            .and_then(|paragraph| paragraph.painted.as_mut())
        {
            painted.selection = drawn;
        }
    }

    /// How many times the selection's fragments were computed since it was created.
    pub(crate) fn selection_rect_computes(&self) -> Option<usize> {
        Some(self.text_selection.as_ref()?.rects.computes)
    }

    /// Frames that did autoscroll work since the selection was created.
    pub(crate) fn autoscroll_steps(&self) -> Option<usize> {
        Some(self.text_selection.as_ref()?.autoscroll_steps)
    }
}

fn finite(position: Point<Pixels>) -> bool {
    f32::from(position.x).is_finite() && f32::from(position.y).is_finite()
}

#[cfg(test)]
mod tests {
    /// Test builds carry the painted-lines and drawn-selection hooks; production sizes
    /// (`ParagraphState` 192 B, `TextSelection` 176 B) are compile-time assertions.
    #[test]
    fn selection_record_sizes() {
        assert_eq!(size_of::<super::super::nodes::NodeState>(), 200);
        assert_eq!(size_of::<super::super::text::ParagraphState>(), 280);
        assert_eq!(size_of::<super::TextSelection>(), 232);
    }
}
