//! The first click on a window behind (hue-13). `AppKit` makes the window key and then asks
//! the view under the click whether it wants the click too (`acceptsFirstMouse:`). Most
//! controls say yes, so a press does here what it does in a key window. The ones that say no
//! are named below; a click on one only brings the window forward, as does one on a place
//! that takes no press at all. GPUI's one view answers yes for everything and marks the
//! press ([`MouseDownEvent::first_mouse`]), so the surface refuses for its controls. The
//! probe behind the list is in docs/gpui/components/window.md.
//!
//! A primary press without the mark in a window that is not key, as far as the surface knows,
//! is one of two (prs-1):
//!
//! - A press with Command alone held. `AppKit` leaves the window behind and gives the view the
//!   press without asking it. With Shift or Option held too it asks, as for a plain press.
//! - A press in a window that is key already. GPUI passes the notice on in a task, and the
//!   press can come before it.
//!
//! Both do what they do in a key window, but for two Command-clicks (prs-2). One in a calendar
//! picks a day in a key window and only takes the focus in one behind, and one on no control
//! ends a text selection in a key window only. There `AppKit` itself is asked whether the
//! window is key, which tells the two apart. A Command-click on a column's title does nothing
//! in either.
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

/// What a primary press lies on, as far as `AppKit`'s controls differ in the clicks they take.
#[derive(Clone, Copy)]
enum Place {
    /// Nothing that takes a press, or an open sheet's backdrop.
    Nothing,
    /// A `DateCalendar`, with the node its days are grouped in.
    Calendar(NodeId),
    /// A title in a table's header.
    ColumnTitle,
    /// A divider in a table's header.
    ColumnEdge,
    DateField,
    /// Selectable Text that answers the keyboard.
    RespondingText,
    Input(NodeId),
    /// Anything else that takes a press.
    Control,
}

impl Renderer {
    /// Takes `press` and does nothing in the control under it, when `AppKit` would not give
    /// that control the click or the control would ignore it. Nothing is pressed or selected
    /// or starts a drag, and the release completes nothing. Nothing takes the focus either,
    /// except that a Command-click in a calendar gives it the focus. Returns whether it took it.
    ///
    /// `is_key` says whether the window is key at this moment, which `AppKit` knows before the
    /// surface does.
    ///
    /// The mark alone does not say that this is the first click: after a Control-click GPUI
    /// keeps it for the next primary press. The window is key by then, or behind again and
    /// the press has Command alone held, for which `AppKit` never asks.
    pub(super) fn refuse_click(
        &mut self,
        tree: &Tree,
        press: &MouseDownEvent,
        is_key: impl FnOnce() -> bool,
    ) -> bool {
        let command = command_alone(press.modifiers);
        let first = self.focus.inactive && press.first_mouse;
        if !command && !first {
            return false;
        }
        let place = self.place(tree, press.position);
        let (refuses, focuses) = match place {
            Place::ColumnTitle => (true, None),
            Place::Calendar(days) if command => (self.focus.inactive && !is_key(), Some(days)),
            Place::Nothing if command => (self.focus.inactive && !is_key(), None),
            _ => {
                let accepts = command || self.accepts_first_click(tree, place, press.position);
                (!accepts, None)
            }
        };
        if !refuses {
            return false;
        }
        self.cancel_press(tree);
        self.interaction.pointer = Some(press.position);
        self.pointer_consumed = true;
        if let Some(days) = focuses {
            self.focus_group(tree, days);
        }
        true
    }

    /// What `acceptsFirstMouse:` answers at `position`, which lies on `place`.
    fn accepts_first_click(&self, tree: &Tree, place: Place, position: Point<Pixels>) -> bool {
        match place {
            Place::Nothing
            | Place::Calendar(_)
            | Place::ColumnTitle
            | Place::ColumnEdge
            | Place::DateField => false,
            Place::RespondingText => self.on_text_selection(position),
            Place::Input(id) => self.input_accepts(tree, id, position),
            Place::Control => true,
        }
    }

    /// What lies at `position`. O(depth) and the children of three nodes, once a first click or
    /// a click with Command held.
    fn place(&mut self, tree: &Tree, position: Point<Pixels>) -> Place {
        if let Some((split, _)) = self.hits.divider_at(position) {
            return if tree.get(split).is_some_and(is_table_header) {
                Place::ColumnEdge
            } else {
                Place::Control
            };
        }
        if self.hits.disclosure_at(position).is_some() {
            return Place::Control;
        }
        // Also `None` at an open sheet's backdrop, which no press or list target lies behind.
        let hit = self.hits.hover_target(position);
        if let Some(hit) = hit {
            if let Some(days) = self.calendar_at(tree, hit, position) {
                return Place::Calendar(days);
            }
            if in_table_header(tree, hit) {
                return Place::ColumnTitle;
            }
            if self.in_responding_text(tree, hit) {
                return Place::RespondingText;
            }
        }
        let path = std::iter::successors(hit.and_then(|id| tree.get(id)), |node| node.parent());
        for node in path {
            match native_leaf(node) {
                Some(NativeLeaf::Input) => return Place::Input(node.id()),
                Some(NativeLeaf::Stepper(stepper)) if stepper.date.is_some() => {
                    return Place::DateField;
                }
                Some(NativeLeaf::Stepper(_) | NativeLeaf::Slider(_)) => return Place::Control,
                None if takes_focus_or_text(node) => return Place::Control,
                None => {}
            }
        }
        if self.hits.presses(position) || self.list_takes_press(tree, position) {
            Place::Control
        } else {
            Place::Nothing
        }
    }

    /// The node that groups the days of the `DateCalendar` the press lies in, on a day or in
    /// the header, as the one view that `NSDatePicker` is. The calendar is found by its focus
    /// ring's box, which surrounds all of it and is the header's sibling.
    fn calendar_at(&self, tree: &Tree, hit: NodeId, position: Point<Pixels>) -> Option<NodeId> {
        std::iter::successors(tree.get(hit), |node| node.parent())
            .take(CALENDAR_DEPTH)
            .find_map(|node| {
                if is_calendar_day(node) {
                    return node.parent().map(NodeRef::id);
                }
                node.children().find_map(|child| {
                    calendar_days(child).filter(|_| {
                        self.painted_bounds(child.id())
                            .is_some_and(|bounds| bounds.contains(&position))
                    })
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

/// Whether Command is held and no modifier of a click beside it. `AppKit` leaves a window
/// behind where it is for such a press.
pub(super) fn command_alone(modifiers: Modifiers) -> bool {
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

/// The group of days of the calendar that is ringed at `node`, which is that group or its
/// parent, whichever declares the ring. `None` when none is.
fn calendar_days(node: NodeRef<'_>) -> Option<NodeId> {
    let is_days = |node: &NodeRef<'_>| {
        props(*node).is_some_and(|declared| {
            declared.focus_group.is_some()
                && declared
                    .accessibility
                    .as_deref()
                    .is_some_and(|published| published.role == Some(AccessibilityRole::Grid))
        })
    };
    if !props(node).is_some_and(dekto_core::Props::focus_ring) {
        return None;
    }
    Some(node)
        .filter(is_days)
        .or_else(|| node.children().next().filter(is_days))
        .map(NodeRef::id)
}
