//! Window-local paragraph selection; gestures never mutate core or post events.
//!
//! Painting: the owner's text op draws the selection quads before its glyphs, inside
//! the same content mask. Fragments are cached in leaf-local coordinates sorted by y
//! and recomputed only when the range, the hit geometry (shaping, alignment, line
//! height, scale) or the leaf width changes; each frame binary-searches the fragments
//! that meet the clip. That frame also adopts the op's exact leaf bounds for drags, so
//! paint and selection hits share one geometry.
use super::{
    Counters, Renderer,
    input::EditAvailability,
    nodes::Content,
    props,
    text::{ParagraphState, TextHit, selection_color},
};
use gpui::{Bounds, Pixels, Point, SharedString, Window, WindowTextSystem};
use std::{ops::Range, rc::Rc};
use tansy_core::{
    ChangeSet, Kind, NodeId, NodeKind, Tree,
    editing::{self, ByteOffset},
};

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
    /// What the latest paint of the owner drew, moved into `PaintedLines` after it.
    #[cfg(test)]
    drawn: Option<super::text::PaintedSelection>,
}

// The window's single selection; keep painting state inside this box, not per node.
#[cfg(not(test))]
const _: () = assert!(size_of::<TextSelection>() == 152);

impl TextSelection {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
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
        let Some(boundary) = geometry.hit.closest_boundary(geometry.bounds, position) else {
            return;
        };
        if shift
            && let Some(selection) = &mut self.text_selection
            && selection.owner == owner
        {
            selection.head = boundary;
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
        let unit = match clicks {
            0 | 1 => Unit::Grapheme,
            2 => Unit::Word,
            _ => Unit::Paragraph,
        };
        let origin = unit.range(&content, boundary);
        self.text_selection = Some(Box::new(TextSelection {
            owner,
            anchor: origin.start,
            head: origin.end,
            unit,
            origin,
            dragging: true,
            geometry,
            content,
            rects: RectCache::default(),
            #[cfg(test)]
            drawn: None,
        }));
    }

    /// Extends a captured gesture against the owner's latest painted geometry, which
    /// its text op refreshes every frame it is drawn and keeps while it is culled.
    pub(crate) fn drag_text(&mut self, position: Point<Pixels>, primary: bool) -> bool {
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
        let Some(boundary) = selection
            .geometry
            .hit
            .closest_boundary(selection.geometry.bounds, position)
        else {
            return false;
        };
        let previous = selection.range();
        match selection.unit {
            Unit::Grapheme => selection.head = boundary,
            unit => {
                let current = unit.range(&selection.content, boundary);
                if current.start < selection.origin.start {
                    selection.anchor = selection.origin.end;
                    selection.head = current.start;
                } else {
                    selection.anchor = selection.origin.start;
                    selection.head = selection.origin.end.max(current.end);
                }
            }
        }
        previous != selection.range()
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
}

fn finite(position: Point<Pixels>) -> bool {
    f32::from(position.x).is_finite() && f32::from(position.y).is_finite()
}

#[cfg(test)]
mod tests {
    /// Test builds carry the painted-lines and drawn-selection hooks; production sizes
    /// (`ParagraphState` 192 B, `TextSelection` 152 B) are compile-time assertions.
    #[test]
    fn selection_record_sizes() {
        assert_eq!(size_of::<super::super::nodes::NodeState>(), 200);
        assert_eq!(size_of::<super::super::text::ParagraphState>(), 280);
        assert_eq!(size_of::<super::TextSelection>(), 200);
    }
}
