//! Native column mirror of tables (protocol v39): body cells take the header split's
//! laid-out pane geometry in the frame the header resolves it, with no JS involvement.
//!
//! A table is a View declaring `table` whose only split child is its row header and
//! whose only list child is its vertical fixed-extent body (core validates that shape).
//! A cell is *active* when it declares `table_cell`, its parent is a row (a direct core
//! child) of a list, and that list's parent is a registered table: three parent steps,
//! and the shape rule makes that list the body. Every other `table_cell` is inert.
//!
//! Registration. A table is registered while its derived state declares `table`, as
//! splits are. A cell is registered, under its table and column, while it has derived
//! state and its last style conversion found it active; conversion re-evaluates the
//! binding every time, so registration follows conversion and never decides geometry.
//! Commits queue a conversion for the cells whose activity they may change: a moved
//! cell, the cells of a moved row, and every cell of a table whose body changed.
//!
//! Frame. After split resolution and before list layout, `mirror_tables` reads each
//! shown header's in-flow panes, relative to the header's content-box start, with
//! both edges rounded to device pixels as paint snaps them. A column whose box
//! changed restyles exactly its registered cells; others are untouched. List layout
//! then converts those cells, and only rows whose cell boxes really changed recompute.
//! Rows realized later convert with the current boxes on their first frame.
use super::{Renderer, layout, live, nodes::Slot, props};
use crate::selection_colors::StripeColors;
use dekto_core::{NodeId, NodeMap, NodeRef, Tree};
use std::collections::{HashMap, HashSet};

/// One column's border box in device pixels from the header's content-box start.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ColumnBox {
    left: f32,
    width: f32,
}

/// The header's resolved columns: in-flow panes in child order, collapsed ones as
/// zero-width boxes at the content end, which is also where out-of-range columns sit.
#[derive(Clone, Debug, Default, PartialEq)]
struct Columns {
    boxes: Vec<ColumnBox>,
    /// The header's content width in device pixels, rounded.
    end: f32,
}

impl Columns {
    fn column(&self, column: u8) -> ColumnBox {
        self.boxes
            .get(usize::from(column))
            .copied()
            .unwrap_or(ColumnBox {
                left: self.end,
                width: 0.0,
            })
    }
}

/// Native state of one registered table.
#[derive(Default)]
struct TableLayout {
    /// Set by commits that may have replaced the header or body; the next commit
    /// pass or frame re-reads the table's direct children.
    dirty: bool,
    header: Option<NodeId>,
    body: Option<NodeId>,
    /// Columns the registered cells were last styled from; `None` before the first
    /// mirror, when every registered cell is restyled.
    columns: Option<Columns>,
    /// Registered cells by the column they name.
    cells: HashMap<u8, HashSet<Slot>>,
}

/// Where a registered cell is bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellBinding {
    table: Slot,
    column: u8,
}

/// Deterministic table work, kept apart from the shared counters; all zero on a
/// surface that never registered a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableCounters {
    /// Table headers whose columns a frame read.
    pub(crate) mirrors: u64,
    /// Body cells a frame's column mirror queued for restyle.
    pub(crate) cell_restyles: u64,
    /// Style conversions that applied an active cell's column geometry.
    pub(crate) cell_styles: u64,
    /// Children of moved nodes and realized body rows a commit read to find cells.
    pub(crate) commit_reads: u64,
}

/// Every registered table and cell. Empty on a surface without tables, which then
/// pays one `is_empty` test per commit, per retired node and per split frame.
#[derive(Default)]
pub(super) struct Tables {
    registered: HashMap<Slot, TableLayout>,
    cells: HashMap<Slot, CellBinding>,
    /// Reused for each frame's column read, so a steady frame allocates nothing.
    scratch: Columns,
    /// A cell was styled after this frame's mirror for a table not yet mirrored.
    unresolved: bool,
    counters: TableCounters,
    /// Alternating row backgrounds of the bodies of `alternating` tables (TB-4).
    stripes: Stripes,
    a11y_titles: std::cell::Cell<u64>,
    a11y_rows: std::cell::Cell<u64>,
}

impl Tables {
    /// Whether no table is registered.
    pub(super) fn is_empty(&self) -> bool {
        self.registered.is_empty()
    }

    /// Whether a cell was styled, since this frame's mirror, for a table that has no
    /// columns yet; that table's first mirror needs another frame. Clears the flag.
    pub(super) fn take_unresolved(&mut self) -> bool {
        std::mem::take(&mut self.unresolved)
    }

    /// Removes cell `slot` from its table's column, if it is registered.
    fn forget_cell(&mut self, slot: Slot) -> Option<CellBinding> {
        let binding = self.cells.remove(&slot)?;
        if let Some(cells) = self
            .registered
            .get_mut(&binding.table)
            .and_then(|table| table.cells.get_mut(&binding.column))
        {
            cells.remove(&slot);
        }
        Some(binding)
    }
}

/// The direct header and body children of table `node`. Core's shape rule leaves
/// at most one of each after every accepted batch.
fn parts(node: NodeRef<'_>) -> (Option<NodeId>, Option<NodeId>) {
    let mut header = None;
    let mut body = None;
    for child in node.children() {
        match props(child) {
            Some(child_props) if child_props.split.is_some() => header = Some(child.id()),
            Some(child_props) if child_props.list.is_some() => body = Some(child.id()),
            _ => {}
        }
    }
    (header, body)
}

impl Renderer {
    /// Registers table `slot`, whose props declare `table`. O(1).
    pub(super) fn register_table(&mut self, slot: Slot) {
        self.tables
            .registered
            .entry(slot)
            .or_insert_with(|| TableLayout {
                dirty: true,
                ..TableLayout::default()
            });
    }

    /// Forgets retiring derived state `slot` as a table and as a cell. O(the table's
    /// registered cells) for a table, O(1) otherwise.
    #[inline(never)]
    pub(super) fn retire_table_state(&mut self, slot: Slot) {
        self.tables.forget_cell(slot);
        self.unregister_table(slot);
    }

    /// Unregisters `slot` as a table, for a node whose `table` declaration is gone or
    /// whose derived state retires. The table's registered cells that still own
    /// derived state are restyled without the override. O(the table's registered
    /// cells); O(1) for a node that is no table.
    #[inline(never)]
    pub(super) fn unregister_table(&mut self, slot: Slot) {
        let Some(table) = self.tables.registered.remove(&slot) else {
            return;
        };
        for cell in table.cells.into_values().flatten() {
            self.tables.cells.remove(&cell);
            // Cells retiring in the same commit may already be gone.
            if self.nodes.occupied(cell) {
                self.queue_restyle(cell);
            }
        }
    }

    /// Queues conversion of the cells this commit may have bound or unbound: a cell
    /// that moved, the cells of a row that moved, and every cell of a table whose
    /// body changed. O(changes) bit tests, plus the children of moved non-list nodes
    /// and the realized cells of re-bodied tables; nothing per untouched row.
    #[cold]
    #[inline(never)]
    pub(super) fn commit_tables(&mut self, tree: &Tree, changes: &dekto_core::ChangeSet) {
        for change in &changes.live {
            let node = live(tree, change.id);
            if change.children
                && let Some(slot) = self.nodes.slot(change.id)
                && let Some(table) = self.tables.registered.get_mut(&slot)
            {
                table.dirty = true;
            }
            if (change.split() || change.list || change.parent)
                && let Some(parent) = node
                    .parent()
                    .and_then(|parent| self.nodes.slot(parent.id()))
                && let Some(table) = self.tables.registered.get_mut(&parent)
            {
                table.dirty = true;
            }
            if !change.parent || change.created {
                continue;
            }
            let Some(slot) = self.nodes.slot(change.id) else {
                continue;
            };
            let moved = props(node);
            if moved.is_some_and(|moved| moved.table_cell.is_some()) {
                self.queue_restyle(slot);
            }
            // A list's children are rows, never active cells.
            if moved.is_some_and(|moved| moved.list.is_none()) {
                self.restyle_cells_of(node);
            }
        }
        // A table in a row realized since the last mirror is dirty as well, and the commit may
        // destroy it: it has no parts to read then, and is unregistered as it retires.
        let dirty: Vec<Slot> = self
            .tables
            .registered
            .iter()
            .filter(|(slot, table)| table.dirty && tree.get(self.nodes.get(**slot).id).is_some())
            .map(|(&slot, _)| slot)
            .collect();
        for slot in dirty {
            self.refresh_table_parts(tree, slot);
        }
    }

    /// Re-reads table `slot`'s header and body. When the body changed, restyles the
    /// cells registered under the old one and the realized cells of the new one.
    fn refresh_table_parts(&mut self, tree: &Tree, slot: Slot) {
        let id = self.nodes.get(slot).id;
        let (header, body) = parts(live(tree, id));
        let Some(table) = self.tables.registered.get_mut(&slot) else {
            unreachable!("refreshing a registered table");
        };
        table.dirty = false;
        table.header = header;
        if table.body == body {
            return;
        }
        table.body = body;
        let registered: Vec<Slot> = table.cells.values().flatten().copied().collect();
        for cell in registered {
            self.queue_restyle(cell);
        }
        let Some(body) = body.and_then(|body| self.nodes.slot(body)) else {
            return;
        };
        // A list's stored children are exactly its realized rows.
        let rows: Vec<NodeId> = self
            .nodes
            .get(body)
            .children
            .iter()
            .map(|&row| self.nodes.get(row).id)
            .collect();
        for row in rows {
            self.restyle_cells_of(live(tree, row));
        }
    }

    /// Queues conversion of `row`'s realized children that declare `table_cell`.
    fn restyle_cells_of(&mut self, row: NodeRef<'_>) {
        for child in row.children() {
            self.tables.counters.commit_reads += 1;
            if props(child).is_some_and(|child_props| child_props.table_cell.is_some())
                && let Some(cell) = self.nodes.slot(child.id())
            {
                self.queue_restyle(cell);
            }
        }
    }

    /// The table and column active cell `node` is bound to, or `None` when it is
    /// inert. O(1): three parent steps and one registry lookup.
    fn cell_binding(&self, node: NodeRef<'_>) -> Option<CellBinding> {
        let column = props(node)?.table_cell?.column();
        let list = node.parent()?.parent()?;
        props(list)?.list.as_ref()?;
        let table = self.nodes.slot(list.parent()?.id())?;
        self.tables
            .registered
            .contains_key(&table)
            .then_some(CellBinding { table, column })
    }

    /// Applies an active cell's column geometry to its converted `style` and keeps
    /// its registration current; an inert cell keeps the app's style and is
    /// unregistered. Called for every converted node while a table is registered.
    #[inline(never)]
    pub(super) fn override_table_cell(
        &mut self,
        node: NodeRef<'_>,
        slot: Slot,
        style: &mut taffy::Style,
    ) {
        let binding = self.cell_binding(node);
        if self.tables.cells.get(&slot).copied() != binding {
            self.tables.forget_cell(slot);
            if let Some(binding) = binding {
                self.tables.cells.insert(slot, binding);
                let Some(table) = self.tables.registered.get_mut(&binding.table) else {
                    unreachable!("bindings name registered tables");
                };
                table.cells.entry(binding.column).or_default().insert(slot);
            }
        }
        let Some(binding) = binding else {
            return;
        };
        let Some(table) = self.tables.registered.get(&binding.table) else {
            unreachable!("bindings name registered tables");
        };
        let column = if let Some(columns) = &table.columns {
            columns.column(binding.column)
        } else {
            // Restyled by the table's first mirror: later in this frame, or in the
            // next one, which `take_unresolved` asks for, for a table realized late.
            self.tables.unresolved = true;
            ColumnBox {
                left: 0.0,
                width: 0.0,
            }
        };
        self.tables.counters.cell_styles += 1;
        layout::table_cell_style(style, column.left, column.width);
    }

    /// Reads every shown table header's columns from this frame's layout and restyles
    /// the registered cells of each column whose box changed. O(tables × header
    /// children + restyled cells); allocates only when a header gains columns.
    #[inline(never)]
    pub(super) fn mirror_tables(&mut self, tree: &Tree) {
        self.tables.unresolved = false;
        // Tables realized outside a commit, inside list rows laid out last frame.
        let dirty: Vec<Slot> = self
            .tables
            .registered
            .iter()
            .filter(|(_, table)| table.dirty)
            .map(|(&slot, _)| slot)
            .collect();
        for slot in dirty {
            self.refresh_table_parts(tree, slot);
        }
        let mut tables = std::mem::take(&mut self.tables.registered);
        let mut columns = std::mem::take(&mut self.tables.scratch);
        for table in tables.values_mut() {
            let Some(header) = table.header else {
                continue;
            };
            if !self.read_columns(tree, header, &mut columns) {
                continue;
            }
            self.tables.counters.mirrors += 1;
            if table.columns.as_ref() == Some(&columns) {
                continue;
            }
            for (&column, cells) in &table.cells {
                let moved = table
                    .columns
                    .as_ref()
                    .is_none_or(|old| old.column(column) != columns.column(column));
                if !moved {
                    continue;
                }
                for &cell in cells {
                    self.tables.counters.cell_restyles += 1;
                    self.queue_restyle(cell);
                }
            }
            match &mut table.columns {
                Some(stored) => std::mem::swap(stored, &mut columns),
                None => table.columns = Some(std::mem::take(&mut columns)),
            }
        }
        self.tables.scratch = columns;
        self.tables.registered = tables;
    }

    /// Fills `columns` from shown header `header`'s laid-out in-flow panes; false,
    /// leaving the stored columns as they are, when the header is not laid out.
    fn read_columns(&self, tree: &Tree, header: NodeId, columns: &mut Columns) -> bool {
        let Some(header_slot) = self.nodes.slot(header) else {
            return false;
        };
        if !self.shown(tree, header) {
            return false;
        }
        let node = self.nodes.get(header_slot).layout;
        let placement = self.layout.placement(node);
        let border = self.layout.border(node);
        let padding = self.layout.padding(node);
        let start = border.left + padding.left;
        let end =
            layout::round_half_toward_zero(placement.width - border.right - padding.right - start)
                .max(0.0);
        columns.boxes.clear();
        columns.end = end;
        for pane in live(tree, header).children() {
            let Some(pane_props) = props(pane) else {
                continue;
            };
            // Hidden children and overlays are not panes, as in split resolution.
            if pane_props.hidden
                || super::layer_closed(pane_props)
                || super::split::absolute(self, pane)
            {
                continue;
            }
            if pane.natively_concealed() {
                columns.boxes.push(ColumnBox {
                    left: end,
                    width: 0.0,
                });
                continue;
            }
            let Some(pane_slot) = self.nodes.slot(pane.id()) else {
                unreachable!("shown header panes own derived state");
            };
            let pane = self.layout.placement(self.nodes.get(pane_slot).layout);
            let left = layout::round_half_toward_zero(pane.x - start);
            let right = layout::round_half_toward_zero(pane.x + pane.width - start);
            columns.boxes.push(ColumnBox {
                left,
                width: (right - left).max(0.0),
            });
        }
        true
    }

    /// Table work done so far.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn table_counters(&self) -> TableCounters {
        self.tables.counters
    }

    /// Registered tables and cells, for tests.
    #[cfg(test)]
    pub(crate) fn table_registry(&self) -> super::debug_tests::TableRegistry {
        super::debug_tests::TableRegistry {
            tables: self.tables.registered.len(),
            cells: self.tables.cells.len(),
        }
    }
}

// Accessibility reads core children, never the realized-cell registry.
impl Renderer {
    /// The table of a body row, including an unrealized published neighbour.
    pub(super) fn accessibility_row_table(&self, row: NodeRef<'_>) -> Option<NodeId> {
        let body = row.parent()?;
        props(body)?.list.as_ref()?;
        let table = body.parent()?;
        let slot = self.nodes.slot(table.id())?;
        self.tables
            .registered
            .contains_key(&slot)
            .then_some(table.id())
    }

    /// Active cell binding independent of whether the cell has layout.
    pub(super) fn accessibility_cell_column(&self, cell: NodeRef<'_>) -> Option<(NodeId, u8)> {
        let binding = self.cell_binding(cell)?;
        Some((self.nodes.get(binding.table).id, binding.column))
    }

    /// Computes each in-flow column title once for one snapshot's table cache.
    pub(super) fn accessibility_table_titles(
        &self,
        tree: &Tree,
        table: NodeId,
        mut title: impl FnMut(NodeRef<'_>) -> String,
    ) -> Vec<String> {
        self.tables
            .a11y_titles
            .set(self.tables.a11y_titles.get() + 1);
        let slot = self
            .nodes
            .slot(table)
            .unwrap_or_else(|| unreachable!("registered table"));
        let layout = self
            .tables
            .registered
            .get(&slot)
            .unwrap_or_else(|| unreachable!("registered table"));
        let Some(header) = layout.header.and_then(|header| tree.get(header)) else {
            return Vec::new();
        };
        header
            .children()
            .filter(|pane| {
                props(*pane).is_some_and(|props| {
                    !props.hidden
                        && !super::layer_closed(props)
                        && !super::split::absolute(self, *pane)
                })
            })
            .map(&mut title)
            .collect()
    }

    /// Counts joined labels separately from native mirror work.
    pub(super) fn count_table_row_name(&self) {
        self.tables.a11y_rows.set(self.tables.a11y_rows.get() + 1);
    }

    /// Table title passes and joined row labels, for deterministic snapshot tests.
    #[cfg(test)]
    pub(crate) fn table_accessibility_counts(&self) -> super::debug_tests::TableAccessibility {
        super::debug_tests::TableAccessibility {
            titles: self.tables.a11y_titles.get(),
            rows: self.tables.a11y_rows.get(),
        }
    }
}

// Stripes (TB-4). An `alternating` table's body paints one rounded background per
// row, by the parity of the row's visible rank (the header is not in the list, so the
// first body row is even): every viewport row, unmounted placeholders included, and
// then rows at the row pitch below the last one down to the viewport end, as `AppKit`
// fills its clip view. The out-of-line per-list paint hook records them beneath the
// selection fills and the row subtrees. Each body's boxes are prepared once per
// recording that changes them and reused, unchanged, by quiet frames.

/// One row's stripe: its border box relative to the body list's border box, in device
/// pixels, as the selection fill places the same row.
pub(super) struct Stripe {
    pub(super) placement: layout::Placement,
    /// Whether the row's visible rank is odd.
    pub(super) odd: bool,
}

/// What a quiet frame compares before reusing a body's stripes: the LS-5b selection
/// stamp without the selection, plus the palette.
#[derive(PartialEq)]
struct StripeStamp {
    tree_revision: u64,
    layout_generation: u64,
    layout_writes: u64,
    rows_revision: u64,
    offset_y: u64,
    colors: StripeColors,
}

#[derive(Default)]
struct PreparedStripes {
    stamp: Option<StripeStamp>,
    /// The preparation pass that last found this list a striped, shown body.
    seen: u64,
    boxes: Vec<Stripe>,
}

/// Deterministic stripe work; all zero on a surface that never registered a table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StripeCounters {
    /// Recordings that ran stripe preparation.
    pub(crate) passes: u64,
    /// Bodies whose stripes a pass recomputed instead of reusing.
    pub(crate) preparations: u64,
    /// Stripe boxes those recomputations produced.
    pub(crate) boxes: u64,
}

/// Prepared stripes by body list. Every buffer survives recordings, so a steady
/// recording allocates nothing.
#[derive(Default)]
pub(super) struct Stripes {
    lists: NodeMap<PreparedStripes>,
    viewport: super::list::AccessibleRowBuffers,
    pass: u64,
    counters: StripeCounters,
}

impl Stripes {
    /// The palette and stripes prepared for body list `list`, if it paints any.
    pub(super) fn get(&self, list: NodeId) -> Option<(StripeColors, &[Stripe])> {
        let prepared = self.lists.get(&list)?;
        Some((prepared.stamp.as_ref()?.colors, &prepared.boxes))
    }
}

impl Tables {
    /// Stripes for the paint traversal; `None` when no body paints any, so the list
    /// hook costs one test per list.
    pub(super) fn stripes(&self) -> Option<&Stripes> {
        (!self.stripes.lists.is_empty()).then_some(&self.stripes)
    }
}

impl Renderer {
    /// Prepares the stripes of every shown body of an `alternating` table for this
    /// recording. A body whose stamp is unchanged costs one comparison; otherwise
    /// O(viewport rows). Called only while a table is registered.
    #[inline(never)]
    pub(super) fn prepare_table_stripes(&mut self, tree: &Tree) {
        let mut stripes = std::mem::take(&mut self.tables.stripes);
        stripes.pass += 1;
        stripes.counters.passes += 1;
        let Stripes {
            lists,
            viewport,
            pass,
            counters,
        } = &mut stripes;
        let colors = self.selection_look.colors.stripes;
        for (&table, layout) in &self.tables.registered {
            let Some(body) = layout.body else {
                continue;
            };
            let alternating = props(live(tree, self.nodes.get(table).id))
                .and_then(|table_props| table_props.table)
                .is_some_and(|declaration| declaration.alternating);
            // A body that is hidden or has no derived state paints nothing.
            if !alternating || !self.shown(tree, body) {
                continue;
            }
            let Some(slot) = self.nodes.slot(body) else {
                continue;
            };
            let offset = self
                .nodes
                .get(slot)
                .scroll
                .as_deref()
                .map_or(0.0, |scroll| scroll.logical_offset().y);
            let stamp = StripeStamp {
                tree_revision: tree.revision(),
                layout_generation: self.layout.generation(),
                layout_writes: self.counters.layout_writes,
                rows_revision: tree
                    .list_rows(body)
                    .map_or(0, dekto_core::ListRowsState::revision),
                offset_y: offset.to_bits(),
                colors,
            };
            let prepared = lists.entry(body).or_default();
            prepared.seen = *pass;
            if prepared.stamp.as_ref() == Some(&stamp) {
                continue;
            }
            prepared.stamp = Some(stamp);
            prepared.boxes.clear();
            counters.preparations += 1;
            let visible = self.accessible_rows_into(tree, slot, None, viewport);
            for row in &viewport.rows {
                prepared.boxes.push(Stripe {
                    placement: self.row_border_box(row),
                    // `position` is one-based.
                    odd: row.position % 2 == 0,
                });
            }
            self.stripes_past_end(tree, slot, visible, offset, &mut prepared.boxes);
            counters.boxes += u64::try_from(prepared.boxes.len()).unwrap_or(u64::MAX);
        }
        let pass = *pass;
        lists.retain(|_, prepared| prepared.seen == pass);
        self.tables.stripes = stripes;
    }

    /// Where a published row's border box is, exactly as the selection fill reads it.
    fn row_border_box(&self, row: &super::list::AccessibleRow) -> layout::Placement {
        match row.layout {
            super::list::RowGeometry::Realized(slot) => {
                self.layout.placed(self.nodes.get(slot).layout, true)
            }
            super::list::RowGeometry::Estimated(placement)
            | super::list::RowGeometry::Placeholder { placement, .. } => placement,
        }
    }

    /// Appends body `slot`'s stripes below its `visible` rows, at the row pitch from
    /// the first one at or below the viewport top, down to the viewport end, with
    /// the box a placeholder there would have. At most one stripe per device pixel
    /// of list height, so a hostile sub-pixel `item_extent` cannot loop for long.
    fn stripes_past_end(
        &self,
        tree: &Tree,
        slot: Slot,
        visible: usize,
        offset: f64,
        boxes: &mut Vec<Stripe>,
    ) {
        let state = self.nodes.get(slot);
        let list_props =
            props(live(tree, state.id)).unwrap_or_else(|| unreachable!("a body is a live View"));
        let config = list_props
            .list
            .as_deref()
            .unwrap_or_else(|| unreachable!("a table body declares a list"));
        let dekto_core::ListExtent::Fixed(extent) = config.extent else {
            unreachable!("core's table shape rule keeps the body fixed-extent");
        };
        let extent = extent.get();
        let style = crate::overlay::effective(list_props, self.activity(state.id, list_props));
        let pitch = extent
            + style
                .list_gap(config.axis)
                .map_or(0.0, dekto_core::NonNegative::get);
        let scale = self.scale.unwrap_or(1.0);
        let placement = self.placement(slot);
        let padding = self.layout.padding(state.layout);
        let border = self.layout.border(state.layout);
        let width =
            (placement.width - padding.left - padding.right - border.left - border.right).max(0.0);
        let end = placement.height - border.bottom;
        if width <= 0.0 || end <= border.top {
            return;
        }
        let start = f64::from(padding.top / scale);
        let visible = f64::from(
            u32::try_from(visible)
                .unwrap_or_else(|_| unreachable!("core bounds list rows to 2^24")),
        );
        let mut rank = visible.max(((offset - start) / pitch).floor());
        let mut odd = rank % 2.0 >= 1.0;
        let height = crate::style::number(extent) * scale;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "device-pixel heights are finite and nonnegative here"
        )]
        let most = end.ceil() as usize + 1;
        for _ in 0..most {
            // The arithmetic placeholders use, so stripes continue them seamlessly.
            let y = border.top
                + crate::style::number((start + rank * pitch - offset) * f64::from(scale));
            if y >= end {
                break;
            }
            boxes.push(Stripe {
                placement: layout::Placement {
                    x: border.left + padding.left,
                    y,
                    width,
                    height,
                },
                odd,
            });
            rank += 1.0;
            odd = !odd;
        }
    }

    /// Stripe work done so far.
    #[cfg(test)]
    pub(crate) fn stripe_counters(&self) -> StripeCounters {
        self.tables.stripes.counters
    }
}
