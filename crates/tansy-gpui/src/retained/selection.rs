//! Window-local paragraph selection; gestures never mutate core or post events.
use super::{
    Renderer, layout,
    nodes::Content,
    props,
    text::{ParagraphState, TextHit},
};
use gpui::{Bounds, Pixels, Point, SharedString, WindowTextSystem, px};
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
    bounds: Bounds<Pixels>,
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
}

impl TextSelection {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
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

    fn text_geometry(&mut self, owner: NodeId, text: &WindowTextSystem) -> Option<Geometry> {
        let bounds = self.painted_bounds(owner)?;
        let slot = self.nodes.slot(owner)?;
        let paragraph = self.nodes.get_mut(slot).paragraph_mut()?;
        let scale = self.scale?;
        let leaf = self.layout.placement(paragraph.leaf);
        let leaf_bounds = layout::snapped(
            f32::from(bounds.origin.x) * scale + leaf.x,
            f32::from(bounds.origin.y) * scale + leaf.y,
            leaf,
            scale,
        );
        let hit = paragraph.selection_hit(px(leaf.width / scale), scale, text, &mut self.counters);
        Some(Geometry {
            hit,
            bounds: leaf_bounds,
        })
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
        }));
    }

    /// Extends a captured gesture against the latest available paragraph geometry.
    pub(crate) fn drag_text(
        &mut self,
        position: Point<Pixels>,
        primary: bool,
        text: &WindowTextSystem,
    ) -> bool {
        if !primary {
            self.end_text_drag();
            return false;
        }
        if !finite(position) {
            return false;
        }
        let Some(owner) = self
            .text_selection
            .as_ref()
            .filter(|selection| selection.dragging)
            .map(|selection| selection.owner)
        else {
            return false;
        };
        let geometry = self.text_geometry(owner, text);
        let Some(selection) = &mut self.text_selection else {
            unreachable!("geometry lookup cannot clear selection");
        };
        if let Some(geometry) = geometry {
            selection.geometry = geometry;
        }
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
                .any(|change| change.parent || change.hidden || change.press || change.layer)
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
mod tests {
    #[test]
    fn selection_record_sizes() {
        assert_eq!(size_of::<super::super::nodes::NodeState>(), 200);
        assert_eq!(size_of::<super::super::text::ParagraphState>(), 240);
        assert_eq!(size_of::<super::TextSelection>(), 96);
    }
}
