//! Mounted outline declarations, nonblocking ordered structural key intents, and the
//! native outline chrome: each mounted row's leading gutter and an expandable row's
//! disclosure triangle and its pointer slot (O-N2, design §3.2).
//!
//! The gutter is `(level − 1) × INDENT + MARKER` points before the row's declared
//! leading padding, applied by the row's layout override (`layout::outline_gutter_style`),
//! so the content JS lays out and the slot native hits share one geometry. The marker
//! column is the slot, reserved by leaves too, so leaf text aligns with sibling branch
//! text. These dimensions are Tansy recommendations, not measured `AppKit` constants.
use super::{Renderer, hit::PaintedDisclosure, list_logical::LogicalRow, props};
use gpui::{Bounds, Hsla, Path, Pixels, Point, point, px};
use std::collections::HashMap;
use tansy_core::{
    ChangeSet, Disclosure, DisclosureAction, DisclosureInput, Event, EventKind, Modifiers, NodeId,
    OutlineRow, Tree,
};

/// Indentation per level below the first, in points.
pub(super) const INDENT: f32 = 16.0;

/// Width of the marker column every row reserves and the disclosure slot occupies.
pub(super) const MARKER: f32 = 20.0;

/// Height of the chevron's pointing-right form (its width pointing down), in points.
const CHEVRON: f32 = 8.0;

/// Stroke width of the chevron's arms, measured across an arm, in points.
const CHEVRON_STROKE: f32 = 1.5;

/// One opaque grey between `secondaryLabelColor` over a light and over a dark window
/// background. The renderer holds no appearance, and LS-5 has no native selected text
/// colour to switch to (its fills are `selectedTextBackgroundColor`, under which the
/// row keeps its own text colour), so selected rows use it too.
pub(super) const CHEVRON_COLOR: Hsla = Hsla {
    h: 0.0,
    s: 0.0,
    l: 0.55,
    a: 1.0,
};

/// The native leading gutter of a mounted outline row, in points. Finite: core caps
/// levels at 4096.
pub(super) fn gutter(row: OutlineRow) -> f32 {
    // Levels are at most 4096, exact in f32.
    #[allow(clippy::cast_precision_loss)]
    let indent = (row.level() - 1) as f32 * INDENT;
    indent + MARKER
}

/// Snaps a logical coordinate to the device-pixel grid, as layout's `device` does.
fn snap(logical: f32, scale: f32) -> f32 {
    super::layout::device(logical, scale) / scale
}

/// The disclosure slot of a row painted at `row` (its border box, logical points) with
/// a `border` point leading border at `level`: the marker column of its gutter, the
/// row's full height. Device-pixel aligned, and saturated inside the row so an extreme
/// level yields an empty slot at the row's trailing edge rather than one outside it.
pub(super) fn disclosure_slot(
    row: Bounds<Pixels>,
    border: f32,
    level: u32,
    scale: f32,
) -> Bounds<Pixels> {
    // Levels are at most 4096, exact in f32.
    #[allow(clippy::cast_precision_loss)]
    let indent = (level - 1) as f32 * INDENT;
    let left = f32::from(row.left());
    let right = f32::from(row.right());
    let start = snap(left + border + indent, scale).clamp(left, right);
    let end = snap(left + border + indent + MARKER, scale).clamp(start, right);
    Bounds {
        origin: point(px(start), row.origin.y),
        size: gpui::size(px(end - start), row.size.height),
    }
}

/// A chevron of two straight arms at 45 degrees, `CHEVRON` points along its open side,
/// centred on the device pixel nearest `slot`'s centre: pointing right when collapsed,
/// down when expanded. Built from four triangles, so recording one tessellates nothing.
pub(super) fn chevron(slot: Bounds<Pixels>, expanded: bool, scale: f32) -> Path<Pixels> {
    let centre = slot.center();
    let x = snap(f32::from(centre.x), scale);
    let y = snap(f32::from(centre.y), scale);
    let half = CHEVRON / 2.0;
    let depth = half / 2.0;
    // Offsetting a 45-degree arm along one axis by stroke × √2 thickens it by stroke.
    let offset = CHEVRON_STROKE * std::f32::consts::SQRT_2;
    let at = |along: f32, across: f32| -> Point<Pixels> {
        if expanded {
            point(px(x + across), px(y + along))
        } else {
            point(px(x + along), px(y + across))
        }
    };
    // Outer edge, then the inner edge `offset` back along the pointing axis; the pair
    // is centred on the pointing axis.
    let outer = [
        at(offset / 2.0 - depth, -half),
        at(offset / 2.0 + depth, 0.0),
        at(offset / 2.0 - depth, half),
    ];
    let inner = [
        at(-offset / 2.0 - depth, -half),
        at(-offset / 2.0 + depth, 0.0),
        at(-offset / 2.0 - depth, half),
    ];
    let solid = (point(0.0, 1.0), point(0.0, 1.0), point(0.0, 1.0));
    let mut path = Path::new(outer[0]);
    for (from, to) in [(0, 1), (1, 2)] {
        // `from` and `to` are 0..=2, inside both three-point arrays.
        #[allow(clippy::indexing_slicing)]
        let (outer_from, outer_to, inner_from, inner_to) =
            (outer[from], outer[to], inner[from], inner[to]);
        path.push_triangle((outer_from, outer_to, inner_to), solid);
        path.push_triangle((outer_from, inner_to, inner_from), solid);
    }
    path
}

/// Identity-keyed mounted view; the list's existing binding owns logical coordinates.
#[derive(Default)]
pub(super) struct OutlineRows {
    rows: HashMap<NodeId, OutlineRow>,
}

impl Renderer {
    /// Re-reads only changed declarations. Splices change the existing list binding,
    /// so surviving declarations never need renumbering or a sibling scan here.
    pub(super) fn refresh_outline_rows(&mut self, tree: &Tree, changes: &ChangeSet) {
        for id in &changes.destroyed {
            if let Some(state) = self.outline_rows.as_mut() {
                state.rows.remove(id);
            }
        }
        for change in &changes.live {
            if !change.outline_row() {
                continue;
            }
            let declaration = tree
                .get(change.id)
                .and_then(props)
                .and_then(|props| props.outline_row);
            #[cfg(test)]
            VIEW_READS.with(|reads| reads.set(reads.get() + 1));
            if let Some(declaration) = declaration {
                self.outline_rows
                    .get_or_insert_default()
                    .rows
                    .insert(change.id, declaration);
            } else if let Some(state) = self.outline_rows.as_mut() {
                state.rows.remove(&change.id);
            }
        }
        if self
            .outline_rows
            .as_ref()
            .is_some_and(|state| state.rows.is_empty())
        {
            self.outline_rows = None;
        }
    }

    /// Routes only a focused live outline list; embedded controls keep their keys.
    pub(super) fn key_outline(&mut self, tree: &Tree, name: &str, modifiers: Modifiers) -> bool {
        if self.focus.inactive
            || self.menu_scope().is_some()
            || self.reorder.is_some()
            || modifiers.platform
            || modifiers.shift
            || modifiers.control
            || modifiers.function
        {
            return false;
        }
        let action = match name {
            "right" => DisclosureAction::Right,
            "left" => DisclosureAction::Left,
            _ => return false,
        };
        let Some(list) = self.focus.target.filter(|&list| self.eligible(tree, list)) else {
            return false;
        };
        if !tree
            .get(list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline && config.selection.is_some())
        {
            return false;
        }
        let (Some(rows), Some(index)) = (
            tree.list_rows(list),
            tree.list_selection(list)
                .and_then(tansy_core::ListSelection::cursor),
        ) else {
            return false;
        };
        if index >= rows.count() {
            return false;
        }
        // Core caps mounted runs at sixteen; translate without walking children
        // or maintaining a second logical-coordinate index after every splice.
        let mut mounted_offset = 0;
        let mut mounted_slot = None;
        for run in rows.mounted() {
            if index >= run.start && index - run.start < run.count {
                mounted_slot = Some(mounted_offset + index - run.start);
                break;
            }
            mounted_offset += run.count;
        }
        let row = mounted_slot
            .and_then(|slot| self.list_indices.get(&list)?.logical_node(LogicalRow(slot)));
        let declaration = row.and_then(|row| self.outline_rows.as_ref()?.rows.get(&row));
        if declaration.is_some_and(|row| match action {
            DisclosureAction::Right => !row.expandable(),
            // Recursive collapse must clear retained descendant expansion even
            // when the root branch itself is already collapsed.
            DisclosureAction::Left => {
                row.level() == 1 && !row.expanded() && (!modifiers.alt || !row.expandable())
            }
            DisclosureAction::Expand | DisclosureAction::Collapse => false,
        }) {
            return false;
        }
        self.post_disclosure(
            list,
            rows,
            index,
            action,
            modifiers.alt,
            DisclosureInput::Keyboard,
        );
        true
    }

    /// The mounted row's current outline declaration, from the identity-keyed cache
    /// that key routing also reads. Constant time; `None` for every row of a surface
    /// without declarations.
    pub(super) fn outline_row(&self, row: NodeId) -> Option<OutlineRow> {
        self.outline_rows.as_ref()?.rows.get(&row).copied()
    }

    /// An assistive Expand or Collapse on mounted `row`, which the caller found
    /// actionable: one non-recursive ordered intent for the row's current logical
    /// index and row revision, only while `row` is a direct row of a live outline
    /// list and declares itself expandable. Anything else (a leaf, a wrapper without
    /// a declaration, a row whose list stopped being an outline) posts nothing.
    /// The intent is posted whatever the declared state: it names a desired state,
    /// and the declaration can lag a disclosure JS has already applied.
    pub(super) fn accessibility_disclose(
        &mut self,
        tree: &Tree,
        row: NodeId,
        action: DisclosureAction,
    ) -> bool {
        debug_assert!(matches!(
            action,
            DisclosureAction::Expand | DisclosureAction::Collapse
        ));
        let Some(list) = tree
            .get(row)
            .and_then(tansy_core::NodeRef::parent)
            .map(tansy_core::NodeRef::id)
        else {
            return false;
        };
        let outline = tree
            .get(list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline);
        if !outline || !self.outline_row(row).is_some_and(OutlineRow::expandable) {
            return false;
        }
        let (Some(rows), Some(index)) = (tree.list_rows(list), self.list_row_index(list, row))
        else {
            return false;
        };
        if index >= rows.count() {
            return false;
        }
        self.post_disclosure(
            list,
            rows,
            index,
            action,
            false,
            DisclosureInput::Accessibility,
        );
        true
    }

    /// A primary press at `position`, before it would focus, press, select or arm a
    /// reorder: on a disclosure slot of the latest frame, takes the press and returns
    /// true, so the caller skips all of those. Revalidates the painted slot first: the
    /// row must still be live, a direct row of a shown outline list in the focus scope,
    /// declare itself expandable with the expansion the triangle showed, and its list
    /// must still have the row revision it was painted with. Then it focuses the list
    /// as an ordinary press would (innermost eligible from the list), leaves selection,
    /// anchor and cursor alone, and posts one ordered pointer `disclosure`: `collapse`
    /// for an expanded row, else `expand`, `recursive` when Option is held. A stale
    /// slot still takes the press but posts nothing and moves no focus. Free without
    /// outline declarations.
    pub(crate) fn press_disclosure(
        &mut self,
        tree: &Tree,
        position: Point<Pixels>,
        recursive: bool,
    ) -> bool {
        if self.outline_rows.is_none() {
            return false;
        }
        let Some(painted) = self.hits.disclosure_at(position) else {
            return false;
        };
        self.pointer_at(position);
        if let Some((list, index, action)) = self.live_disclosure(tree, painted) {
            self.pointer_focus(tree, Some(list));
            let Some(rows) = tree.list_rows(list) else {
                unreachable!("live_disclosure checked the row space");
            };
            self.post_disclosure(
                list,
                rows,
                index,
                action,
                recursive,
                DisclosureInput::Pointer,
            );
        }
        true
    }

    /// The list, current logical index and explicit target expansion of the slot
    /// `painted`, or `None` when the frame it was painted in is stale.
    fn live_disclosure(
        &self,
        tree: &Tree,
        painted: PaintedDisclosure,
    ) -> Option<(NodeId, u32, DisclosureAction)> {
        let list = tree.get(painted.row)?.parent()?.id();
        let outline = tree
            .get(list)
            .and_then(props)
            .and_then(|props| props.list.as_deref())
            .is_some_and(|config| config.outline && config.selection.is_some());
        let declaration = self.outline_row(painted.row)?;
        let rows = tree.list_rows(list)?;
        if !outline
            || !declaration.expandable()
            || declaration.expanded() != painted.expanded
            || rows.revision() != painted.rows_revision
            || !self.shown(tree, list)
            || !self.in_focus_scope(tree, list)
        {
            return None;
        }
        let index = self
            .list_row_index(list, painted.row)
            .filter(|&index| index < rows.count())?;
        let action = if declaration.expanded() {
            DisclosureAction::Collapse
        } else {
            DisclosureAction::Expand
        };
        Some((list, index, action))
    }

    /// Records whether the pointer at `position` rests on a disclosure slot of the
    /// latest frame, which shows the arrow whatever the row declares. `scan` resolves
    /// by one reverse region scan, for the frame's own hover pass. Returns whether
    /// that changed; free while no outline row is declared and none was under it.
    pub(super) fn hover_disclosure(&mut self, position: Option<Point<Pixels>>, scan: bool) -> bool {
        if self.outline_rows.is_none() && !self.interaction.over_disclosure {
            return false;
        }
        let over = position.is_some_and(|position| {
            if scan {
                self.hits.disclosure_at_scan(position).is_some()
            } else {
                self.hits.disclosure_at(position).is_some()
            }
        });
        let changed = over != self.interaction.over_disclosure;
        self.interaction.over_disclosure = over;
        changed
    }

    /// Posts one ordered `disclosure` intent on `list` for logical `index` of the
    /// current row space `rows`, behind every event already queued.
    fn post_disclosure(
        &mut self,
        list: NodeId,
        rows: &tansy_core::ListRowsState,
        index: u32,
        action: DisclosureAction,
        recursive: bool,
        input: DisclosureInput,
    ) {
        debug_assert!(index < rows.count());
        let intent = Disclosure::new(rows.revision(), index, action, recursive, input)
            .unwrap_or_else(|_| {
                unreachable!("core row revisions and in-range indices satisfy disclosure limits")
            });
        self.focus.post(Event {
            node: list,
            kind: EventKind::Disclosure(intent),
        });
    }
}

#[cfg(test)]
thread_local! {
    static VIEW_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "../tests/outline.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/outline_chrome.rs"]
mod chrome_tests;
