//! Platform text input queries: the content box, character bounds and point-to-index
//! answers the OS asks of the focused input between frames, after bringing a
//! multiline input up to date.
use super::{InputState, live_offset, multiline::RevealViewport};
use crate::retained::Renderer;
use dekto_core::{NodeId, Tree, editing::Utf16Offset};
use gpui::{Bounds, Pixels, Point, Window, WindowTextSystem};
use std::ops::Range;

/// What the platform's text handler is told about the focused input when it registers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlatformText {
    /// The input's content box.
    pub(crate) content: Bounds<Pixels>,
    /// Whether a held letter may open the system's accent popup, which shows the letter.
    pub(crate) press_and_hold: bool,
}

impl Renderer {
    /// The focused input as the platform's text handler takes it for this frame; `None`
    /// without one. An input culled this frame keeps its last content box, or has
    /// `surface`, the whole surface's, before it was ever recorded.
    pub(crate) fn platform_text(
        &self,
        tree: &Tree,
        surface: Bounds<Pixels>,
    ) -> Option<PlatformText> {
        let id = self.focused_input(tree)?;
        Some(PlatformText {
            content: self.input_content_bounds(id).unwrap_or(surface),
            press_and_hold: !crate::retained::is_secure(tree, id),
        })
    }

    /// The content box input `id` was last recorded with, possibly from an older
    /// frame; `None` before its first recording.
    pub(crate) fn input_content_bounds(&self, id: NodeId) -> Option<Bounds<Pixels>> {
        let state = self.nodes.get(self.nodes.slot(id)?).input_ref()?;
        if let Some(multiline) = &state.multiline {
            return Some(multiline.frame.as_ref()?.content);
        }
        Some(state.placement.as_ref()?.content)
    }

    /// Brings only the queried input up to date before an immediate OS query, so the
    /// answer is the geometry the next paint draws: its wrap index takes core's damage,
    /// then, for the focused input, its scroll offset takes the clamp and caret reveal
    /// that the next layout would apply. No layout runs: the viewport is the last
    /// layout's content box, or for a content-sized field the content height its new
    /// rows give. Layout then finds the reveal done, unless it lays out another
    /// viewport height (see `MultilineState::reveal_caret`).
    pub(crate) fn sync_input_ime(&mut self, tree: &mut Tree, id: NodeId, window: &Window) {
        let Some(slot) = self.nodes.slot(id) else {
            return;
        };
        let text = window.text_system();
        let scale = window.scale_factor();
        let focused = self.focus.target == Some(id);
        let laid_out = self.input_viewport(slot, self.is_row_root(slot), scale);
        let state = self.nodes.get_mut(slot);
        let (crate::retained::nodes::Content::Input(input), scroll) =
            (&mut state.content, state.scroll.as_deref_mut())
        else {
            return;
        };
        let InputState {
            multiline: Some(multiline),
            look,
            still,
            ..
        } = &mut **input
        else {
            return;
        };
        let damage = tree.take_input_damage(id);
        let edit = tree
            .edit_state(id)
            .unwrap_or_else(|| unreachable!("live input"));
        multiline.sync(edit, damage, look, text);
        // Before its first paint the input has no geometry for a query to answer from.
        let (true, Some(scroll), Some(_)) = (focused, scroll, &multiline.frame) else {
            return;
        };
        let height = multiline.predicted_viewport(laid_out.height, look, text, scale);
        scroll.clamp(crate::retained::Axes {
            x: 0.0,
            y: multiline.scroll_extent(height, look, text, scale),
        });
        let reveal = multiline.reveal_caret(
            edit,
            look,
            text,
            scroll,
            RevealViewport {
                height,
                scale,
                query: true,
                still: *still == Some(edit.revision()),
            },
        );
        if let Some(reveal) = reveal {
            if reveal.revealed {
                self.counters.input_reveals += 1;
            }
            self.a11y_dirty |= reveal.moved;
            if reveal.moved {
                self.animation.indicator_scrolled(id);
            }
        }
    }

    /// Exact multiline IME geometry; single-line inputs retain their fallback policy.
    pub(crate) fn input_ime_bounds(
        &mut self,
        tree: &Tree,
        id: NodeId,
        range: Range<Utf16Offset>,
        text: &WindowTextSystem,
        selection: bool,
    ) -> Vec<Bounds<Pixels>> {
        let Some(slot) = self.nodes.slot(id) else {
            return Vec::new();
        };
        let Some(edit) = tree.edit_state(id) else {
            return Vec::new();
        };
        let node = self.nodes.get_mut(slot);
        let offset = live_offset(node.scroll.as_deref());
        let Some(state) = node.input_mut() else {
            return Vec::new();
        };
        if let Some(multiline) = &mut state.multiline {
            return multiline.ime_bounds(edit, range, &state.look, text, selection, offset);
        }
        if selection && range.is_empty() {
            return Vec::new();
        }
        state
            .range_bounds(edit, self.frame, range)
            .into_iter()
            .filter(|bounds| !selection || bounds.size.width > Pixels::ZERO)
            .collect()
    }

    /// Resolves a point against current multiline rows without waiting for paint.
    pub(crate) fn input_ime_index(
        &mut self,
        tree: &Tree,
        id: NodeId,
        point: Point<Pixels>,
        text: &WindowTextSystem,
    ) -> Option<Utf16Offset> {
        let node = self.nodes.get_mut(self.nodes.slot(id)?);
        let offset = live_offset(node.scroll.as_deref());
        let state = node.input_mut()?;
        let edit = tree.edit_state(id)?;
        if let Some(multiline) = &mut state.multiline {
            return multiline.ime_index(edit, point, &state.look, text, offset);
        }
        state.index_for_point(edit, self.frame, point)
    }
}
