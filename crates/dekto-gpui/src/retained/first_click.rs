//! The first click on a window behind (hue-13). `AppKit` makes the window key and then asks
//! the view under the click whether it wants the click too (`acceptsFirstMouse:`). Most
//! controls say yes, so a press does here what it does in a key window. The ones that say no
//! are named below; a click on one only brings the window forward, as does one on a place
//! that takes no press at all. GPUI's one view answers yes for everything and marks the
//! press ([`MouseDownEvent::first_mouse`]), so the surface refuses for its controls. The
//! probe behind the list is in docs/gpui/components/window.md.
//!
//! A primary press without the mark in a window that is not key, as far as the surface knows,
//! is one of two (prs-1). Every control takes both as in a key window:
//!
//! - A press with Command alone held. `AppKit` leaves the window behind and gives the view the
//!   press without asking it. With Shift or Option held too it asks, as for a plain press.
//! - A press in a window that is key already. GPUI passes the notice on in a task, and the
//!   press can come before it.
//!
//! A click with Control held is asked about too, but GPUI makes a secondary press of it, which
//! carries no mark.
use super::{
    Renderer,
    nodes::{NativeLeaf, native_leaf},
    paint::is_calendar_day,
    props,
};
use dekto_core::{AccessibilityRole, Kind, NodeId, NodeKind, NodeRef, Tree};
use gpui::{Modifiers, MouseDownEvent, Pixels, Point};

/// From a `DateCalendar`'s header button to the calendar's box: the button, the header's
/// row, the box.
const CALENDAR_DEPTH: usize = 3;

impl Renderer {
    /// Takes `press` and does nothing with it, when it is a first click that `AppKit` would
    /// not give to the control under it. Nothing takes focus, is pressed or selected or
    /// starts a drag, and the release completes nothing. Returns whether it took it.
    ///
    /// The mark alone does not say that this is the first click: after a Control-click GPUI
    /// keeps it for the next primary press. The window is key by then, or behind again and
    /// the press has Command alone held, for which `AppKit` never asks.
    pub(super) fn refuse_first_click(&mut self, tree: &Tree, press: &MouseDownEvent) -> bool {
        if !self.focus.inactive
            || !press.first_mouse
            || leaves_the_window_behind(press.modifiers)
            || self.accepts_first_click(tree, press.position)
        {
            return false;
        }
        self.cancel_press(tree);
        self.interaction.pointer = Some(press.position);
        self.pointer_consumed = true;
        true
    }

    /// What `acceptsFirstMouse:` answers at `position`. O(depth) and the children of three
    /// nodes, once a first click.
    fn accepts_first_click(&mut self, tree: &Tree, position: Point<Pixels>) -> bool {
        if let Some((split, _)) = self.hits.divider_at(position) {
            return !tree.get(split).is_some_and(is_table_header);
        }
        if self.hits.disclosure_at(position).is_some() {
            return true;
        }
        // Also `None` at an open sheet's backdrop, which no press or list target lies behind.
        let hit = self.hits.hover_target(position);
        if let Some(hit) = hit {
            if self.in_calendar(tree, hit, position) || in_table_header(tree, hit) {
                return false;
            }
            if self.in_responding_text(tree, hit) {
                return self.on_text_selection(position);
            }
        }
        let path = std::iter::successors(hit.and_then(|id| tree.get(id)), |node| node.parent());
        for node in path {
            match native_leaf(node) {
                Some(NativeLeaf::Input) => return self.input_accepts(tree, node.id(), position),
                Some(NativeLeaf::Stepper(stepper)) => return stepper.date.is_none(),
                Some(NativeLeaf::Slider(_)) => return true,
                None if takes_focus_or_text(node) => return true,
                None => {}
            }
        }
        self.hits.presses(position) || self.list_takes_press(tree, position)
    }

    /// Whether the press lies in a `DateCalendar`, on a day or in the header, as the one view
    /// that `NSDatePicker` is. The calendar is found by its focus ring's box, which surrounds
    /// all of it and is the header's sibling.
    fn in_calendar(&self, tree: &Tree, hit: NodeId, position: Point<Pixels>) -> bool {
        std::iter::successors(tree.get(hit), |node| node.parent())
            .take(CALENDAR_DEPTH)
            .any(|node| {
                is_calendar_day(node)
                    || node.children().any(|child| {
                        is_calendar_frame(child)
                            && self
                                .painted_bounds(child.id())
                                .is_some_and(|bounds| bounds.contains(&position))
                    })
            })
    }

    /// A text field without the focus takes the click. With it, its text is in a text view
    /// (the field editor), as a multiline field's always is, and a text view takes one only
    /// on its own selection, to drag it.
    fn input_accepts(&self, tree: &Tree, id: NodeId, position: Point<Pixels>) -> bool {
        let Some(input) = self
            .nodes
            .slot(id)
            .and_then(|slot| self.nodes.get(slot).input())
        else {
            return true;
        };
        if !input.is_multiline() && self.focus.target != Some(id) {
            return true;
        }
        tree.edit_state(id)
            .is_some_and(|edit| input.on_selection(edit, self.frame, position))
    }
}

/// Whether `AppKit` leaves a window behind where it is for a primary press with `modifiers`
/// held, as it does for Command alone.
fn leaves_the_window_behind(modifiers: Modifiers) -> bool {
    modifiers.platform && !modifiers.shift && !modifiers.alt && !modifiers.control
}

/// Whether `node` is the header row of a table, whose dividers resize its columns.
fn is_table_header(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|declared| declared.split.is_some())
        && node
            .parent()
            .and_then(props)
            .is_some_and(|declared| declared.table.is_some())
}

/// Whether `hit` lies in a table's header, whose titles `NSTableHeaderView` draws itself.
fn in_table_header(tree: &Tree, hit: NodeId) -> bool {
    std::iter::successors(tree.get(hit), |node| node.parent()).any(is_table_header)
}

/// Whether a press on `node` focuses it or starts a text selection. A press that activates
/// something is the hit index's to tell (`HitIndex::presses`), and a disabled control or a
/// View with only a context menu does nothing with a primary one.
fn takes_focus_or_text(node: NodeRef<'_>) -> bool {
    props(node).is_some_and(|declared| {
        super::focus::can_focus(node)
            || (declared.selectable && matches!(node.kind(), NodeKind::Element(Kind::Text(_))))
    })
}

/// Whether `node` is the box a calendar is ringed at: its group of days, or that group's
/// parent, whichever declares the ring.
fn is_calendar_frame(node: NodeRef<'_>) -> bool {
    let is_days = |node: NodeRef<'_>| {
        props(node).is_some_and(|declared| {
            declared.focus_group.is_some()
                && declared
                    .accessibility
                    .as_deref()
                    .is_some_and(|published| published.role == Some(AccessibilityRole::Grid))
        })
    };
    props(node).is_some_and(dekto_core::Props::focus_ring)
        && (is_days(node) || node.children().next().is_some_and(is_days))
}
