//! Test-only accessors for text input state, and the named-field values they return.

use super::{InputState, MultilineState, PreviewRow};
use crate::retained::{Renderer, debug_tests::PreviewText};
use dekto_core::{
    NodeId, Tree,
    editing::{self, EditState, Utf16Offset},
};
use gpui::{Bounds, Hsla, Pixels, Point, SharedString};
use std::ops::Range;

/// What the last paint drew, for tests.
#[derive(Clone, Debug)]
pub(crate) struct PaintedInput {
    pub(crate) text: SharedString,
    pub(crate) placeholder: bool,
    pub(crate) color: Hsla,
    pub(crate) clip: Bounds<Pixels>,
    pub(crate) origin: Point<Pixels>,
    pub(crate) selection: Option<Bounds<Pixels>>,
    /// The colour the selection quad was filled with, opacity applied.
    pub(crate) selection_color: Hsla,
    pub(crate) caret: Option<Bounds<Pixels>>,
    pub(crate) underline: Option<Bounds<Pixels>>,
    pub(crate) scroll: Pixels,
    pub(crate) line: std::sync::Arc<gpui::LineLayout>,
}

/// A multiline input's selection quads, their fill and its caret, for tests.
#[derive(Clone, Debug)]
pub(crate) struct PaintedMultiline {
    pub(crate) selection: Vec<Bounds<Pixels>>,
    pub(crate) fill: Hsla,
    pub(crate) caret: Option<Bounds<Pixels>>,
}

impl InputState {
    /// Window x of the caret before UTF-16 offset `offset`. Test-only: tests probe the
    /// painted line geometry through it; no production path asks for a bare caret x.
    fn x_for_utf16(&self, edit: &EditState, frame: u64, offset: Utf16Offset) -> Option<Pixels> {
        let (placement, shaped) = self.current(edit, frame)?;
        let bytes = editing::utf16_to_utf8(edit.text(), offset);
        Some(Self::x_for(placement, shaped, shaped.line_offset(bytes)))
    }

    /// The caret bar at the selection head in window coordinates. `None` when the
    /// latest frame did not paint the current text. Test-only: tests observe the
    /// painted caret through it; IME placement goes through the range bounds instead.
    fn caret_bounds(&self, edit: &EditState, frame: u64) -> Option<Bounds<Pixels>> {
        let (placement, shaped) = self.current(edit, frame)?;
        Some(Self::caret_rect(
            placement,
            shaped,
            shaped.line_offset(edit.selection().head),
        ))
    }
}

impl PreviewRow {
    /// The row's text, window origin and run colour, for tests.
    pub(in crate::retained) fn painted(&self) -> PreviewText {
        PreviewText {
            text: self.line.text.clone(),
            origin: self.origin,
            color: self.color,
        }
    }
}

impl MultilineState {
    /// What the latest recording paints for the selection and caret.
    fn painted_selection(&self) -> Option<PaintedMultiline> {
        let frame = self.frame.as_ref()?;
        Some(PaintedMultiline {
            selection: self.rows.iter().filter_map(|row| row.selection).collect(),
            fill: Self::selection_fill(frame),
            caret: self.caret,
        })
    }
}

impl Renderer {
    /// `InputState::range_bounds` of input `id` against the latest frame.
    pub(crate) fn input_range_bounds(
        &self,
        tree: &Tree,
        id: NodeId,
        range: Range<Utf16Offset>,
    ) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.range_bounds(tree.edit_state(id)?, self.frame, range)
    }

    /// Number of post-paint coordinate refreshes requested for this input.
    pub(crate) fn input_coordinate_invalidations(&self, id: NodeId) -> Option<u64> {
        Some(
            self.nodes
                .get(self.nodes.slot(id)?)
                .input_ref()?
                .coordinate_invalidations,
        )
    }

    /// The line single-line input `id` keeps shaped, painted or not.
    pub(crate) fn kept_line(&self, id: NodeId) -> Option<SharedString> {
        let shaped = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        Some(shaped.shaped.as_ref()?.line.text.clone())
    }

    /// What input `id` drew in the latest frame it painted.
    pub(crate) fn painted_input(&self, id: NodeId) -> Option<PaintedInput> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .input_ref()?
            .painted
            .clone()
    }

    /// What multiline input `id` paints for its selection and caret, from its latest
    /// recording.
    pub(crate) fn painted_multiline_selection(&self, id: NodeId) -> Option<PaintedMultiline> {
        self.nodes
            .get(self.nodes.slot(id)?)
            .input_ref()?
            .multiline
            .as_ref()?
            .painted_selection()
    }

    /// `InputState::x_for_utf16` against the latest frame.
    pub(crate) fn input_x_for_utf16(
        &self,
        tree: &Tree,
        id: NodeId,
        offset: usize,
    ) -> Option<Pixels> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.x_for_utf16(tree.edit_state(id)?, self.frame, Utf16Offset(offset))
    }

    /// `InputState::utf16_for_x` against the latest frame.
    pub(crate) fn input_utf16_for_x(&self, tree: &Tree, id: NodeId, x: Pixels) -> Option<usize> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        Some(state.utf16_for_x(tree.edit_state(id)?, self.frame, x)?.0)
    }

    /// `InputState::caret_bounds` against the latest frame.
    pub(crate) fn input_caret_bounds(&self, tree: &Tree, id: NodeId) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        state.caret_bounds(tree.edit_state(id)?, self.frame)
    }
}
