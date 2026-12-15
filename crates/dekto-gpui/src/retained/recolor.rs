//! What an appearance change does to a window's nodes: resolves their declared colours
//! again, in one pass that no JS takes part in and no layout follows (HUE-1).
//!
//! A colour pair is resolved when a style is applied, so paint, scrolling and hover read
//! finished colours. No list of the nodes that declare a pair is kept, as every commit
//! would pay for it; the pass visits all live nodes instead, and only a change of the
//! window's appearance or text inks runs it.
use super::{
    Content, NodeId, NodeRef, Renderer, Slot, Style, Tree, live, nodes::Decoration, props,
};
use crate::{overlay, selection_colors::SelectionColors};
use dekto_core::{ActivityIndicatorProps, ColorScheme, ColorValue};

impl Renderer {
    /// Replaces the system colours and the scheme that declared colour pairs draw in.
    /// True when either changed, so a frame must redraw. A new scheme re-reads every
    /// node's colours from `tree` and new text inks every paragraph and input, so both
    /// repaint without a commit; glyph geometry and layout do not change.
    pub(crate) fn set_selection_colors(
        &mut self,
        tree: &Tree,
        colors: &SelectionColors,
        scheme: ColorScheme,
    ) -> bool {
        let look = &mut self.selection_look;
        let colors_changed = look.colors != *colors;
        let inks_changed = look.colors.ink != colors.ink;
        let scheme_changed = look.scheme != scheme;
        look.colors = *colors;
        look.scheme = scheme;
        if scheme_changed {
            self.recolor(tree);
        } else if inks_changed {
            self.refresh_text(tree);
        }
        colors_changed || scheme_changed
    }

    /// Writes `slot`'s decoration, and its spinner's colour when it has one, from node
    /// `id`'s effective `style` as the window's scheme draws it. Returns the decoration
    /// before and after.
    pub(super) fn decorate(
        &mut self,
        slot: Slot,
        id: NodeId,
        style: &Style,
    ) -> (Decoration, Decoration) {
        let scheme = self.selection_look.scheme;
        let spinner = style
            .color
            .unwrap_or(ColorValue::Rgba(ActivityIndicatorProps::DEFAULT_COLOR));
        self.animation.set_color(id, spinner, scheme);
        self.nodes.decorate(slot, style, scheme)
    }

    /// Resolves every live node's colours again in the window's scheme, and re-reads its
    /// text, in one pass linear in the live nodes. Nothing is queued for layout.
    fn recolor(&mut self, tree: &Tree) {
        let slots: Vec<Slot> = self.nodes.slots().collect();
        for slot in slots {
            self.counters.recolored += 1;
            let node = live(tree, self.nodes.get(slot).id);
            self.recolor_node(slot, node);
            self.refresh_node_text(tree, slot);
        }
    }

    /// Snaps `slot`'s own colours to the window's scheme. Unlike `refresh_style` it
    /// starts no transition, and it drops only the colours in flight that changed.
    fn recolor_node(&mut self, slot: Slot, node: NodeRef<'_>) {
        // The window root has no style.
        let Some(props) = props(node) else {
            return;
        };
        let id = node.id();
        let style = overlay::effective(props, self.activity(id, props));
        let (previous, next) = self.decorate(slot, id, &style);
        self.animation.snap_colors(id, &previous, &next);
        // A date leaf copies its colour at style conversion, which belongs to layout.
        self.date_fields
            .recolor(id, &style, self.selection_look.scheme);
    }

    /// Re-reads every paragraph and input with the current text inks, scheme and fonts.
    /// Only new inks or new session fonts call it, so one pass over the live nodes is the
    /// whole cost.
    pub(super) fn refresh_text(&mut self, tree: &Tree) {
        let slots: Vec<Slot> = self.nodes.slots().collect();
        for slot in slots {
            self.refresh_node_text(tree, slot);
        }
    }

    /// Re-reads `slot`'s text when it is a paragraph or an input.
    fn refresh_node_text(&mut self, tree: &Tree, slot: Slot) {
        let state = self.nodes.get(slot);
        match state.content {
            Content::Paragraph(_) => {
                self.rebuild_paragraph(tree, slot);
            }
            Content::Input(_) => {
                let node = live(tree, state.id);
                self.refresh_input(slot, node);
            }
            Content::Root | Content::View | Content::Image(_) => {}
        }
    }
}
