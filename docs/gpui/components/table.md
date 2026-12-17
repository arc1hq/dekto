# Table

A table is a View declaring `table` whose only split child is its column header and
whose only list child is its vertical, fixed-extent body. Column widths are the
header's pane sizes, so drags, priorities, `split_change` and `set_split_pane` are the
[SplitView](split.md)'s. JS is `packages/dekto/src/table.ts` (`Table`, `TableText`). Native, the body follows the header in the same frame with no JS:
`dekto_gpui::retained::table` (`mirror_tables`, `prepare_table_stripes`), the cell
override `retained::layout::table_cell_style`, stripe colours
`selection_colors::StripeColors`, and row naming
`retained::a11y::lists::table_row_semantics`.

## Cells and registry

A `table_cell` View is active when its parent is a row (direct core child) of a list
whose parent is a registered table; the shape rule makes that list the body. Every
other cell (under a plain View, in a non-body list, nested in a cell, in a header pane,
detached) is inert and keeps the app's style. Activity is re-evaluated at every style
conversion, so registration never decides geometry.

A table is registered while it declares `table` (`refresh_props`, beside splits); when
it goes, its cells are restyled without the override. Cells are registered per table
and column while active. Storage is O(realized cells), never O(rows). A commit, only
while a table exists, marks a table dirty when its children or a child's `split` or
`list` change, and restyles cells whose activity may have changed.

## Column mirror

After `layout_splits` and before `layout_lists`, `mirror_tables` reads each shown
header's in-flow panes in child order (a collapsed pane is a zero-width column at the
content end) from the header's content-box start, both edges rounded to device pixels
as paint snaps them. A changed column restyles exactly its registered cells.

The override places a cell absolutely at `left = x`, `width = w` from its row's
padding-box start, filling the row's height. Native owns position, inset, width and
its limits, height, margins, flex sizing, the cell's own `align_self` (on an absolute
box with both vertical insets, Taffy would otherwise shrink a cell aligned other than by
stretch to its content height) and its `aspect_ratio` (which would derive its height from
its width instead of its row's); padding, border, the alignment of its children, overflow
and paint stay the app's, across its own patches. Out-of-range columns are zero wide at the
content end; a missing cell leaves a gap; child order does not matter. Only rows whose
cell boxes changed recompute their island, and rows realized by scrolling convert with
the current columns.

Contract: header and body share one horizontal inset and rows have no horizontal
padding or margin; breaking it misaligns pixels, never panics. A table inside a list
row gets its columns one frame late: its header is a split, which the row's own layout
resolves after the columns are read. A frame is requested whenever a pane there changes its
size, so the cells follow a resize and a divider drag one frame behind.

Restyle bounds, enforced by `render_timing -- --table-only` (100,000 rows, 8 columns;
timings observational): a drag tick does one O(header panes) read; an adjacent pair
restyles 2 cells per realized row, and the header's `drag: "last"` makes divider k of C
restyle C − k per row. A window resize restyles 1 cell per row under
`columnResizing: "lastColumn"` (the last column holds 249 against 250) and every cell
under `"uniform"`. While the last column is at its minimum a resize restyles the others
instead, which that bound does not cover. Quiet frames restyle nothing.

## Columns in a narrow window

A column has its own width and the width it has room for, as any pane does
([Layout](split.md#layout)): once the last column is at its minimum the others give way in
proportion, and all have their own widths back before the last one grows again. Apps read and
save own widths; cells use the laid-out ones.

This departs from `NSTableView` on purpose. Probed with columns 130/65/85/87 in 460, 220
and 460 points: its default style (`lastColumnOnlyAutoresizingStyle`) squeezes only the last
column and scrolls the rest sideways (130/65/85/70), which a Table does not do; its uniform style
squeezes all of them (60/40/50/70) and never gives them back (99.5/79.5/89.5/108.5).

## AppKit inset style

The JS Table draws only the macOS inset style, measured on `NSTableView` (macOS 26.5):

- 10-point side gutters and 5 points above row 0 (`INSET_GUTTER`, `INSET_TOP`) are
  padding on the header split and the body list, not on the table View, so the header
  rule and the body's viewport and scroller reach the table's edges (container padding
  put the scroller 9 points inward). The top space scrolls and is unstriped.
- `headerHeight` (default 28) includes a 1-point rule, so the body starts 28 points
  below the header top; 0 drops both. Header separators stop 6 points short of each end
  (`RuledSplitView` with `divider_inset: 6`).
- The table paints `"controlBackground"` (Light white, Dark RGB 30) unless the app
  sets `backgroundColor`. `TableText` is one line, truncated, in `"label"` (85%
  black or white: RGB 39 over white, RGB 221 over RGB 30) under the app's `color`.
  The header's colours are pairs
  in the styles of `table.ts` (its dividers `HEADER_DIVIDER`), so native turns them all.
- A header title is one line with no minimum width, cut with a tail ellipsis to its
  cell's content box (the pane less 8 points of padding on each side) as
  `NSTableHeaderCell` cuts its title; the sort indicator never shrinks and keeps its
  4-point gap, so the title takes the shortfall. Before pk-1 a title kept its whole
  width, ran into the cell's padding and, in a narrow column, past its pane, which
  clipped it. A column narrower
  than its 16 points of padding plus the indicator (the default minimum is 10) still
  clips the indicator at the pane. `squeezed_labels` in dekto-gpui pins the layout.

Bundle budget: the test "Table stays within its gzip budget, leaves nothing when unused
and reaches only React" in `packages/dekto/src/table.test.ts` holds the Table to the
`table` entry of `packages/dekto/src/bundle-budgets.json`. Apps that do not import Table pay nothing, and its
runtime graph is React plus package files.

## Stripes

`alternatingRowBackgrounds` (wire `alternating: true`) paints one background per
logical row at the row's border box, the selection fill's span, with the same
`ROW_FILL_RADIUS` (6-point) ends: stripe and selection corners measured identical
within 0.15 device pixels at 2x. Parity follows visible rank, so the first body row is
even and hidden rows break nothing. Placeholders are striped, and below the last row
stripes continue at `item_extent` plus the body's row gap (`row_gap`, else `gap`; v57)
to the viewport end, as AppKit fills its clip
view. Row boxes and the body's padding box keep stripes 10 points in from each edge.

The palette ([appearance](appearance.md)) reads `alternatingContentBackgroundColors`
in the window's appearance when it has exactly two convertible members, compositing
odd over even so both are opaque (Dark's odd is white at 4.7%). Otherwise the measured
pairs apply: Light #FFFFFF / RGB(244,245,245), Dark RGB(30,30,30) / RGB(41,41,41).

`prepare_table_stripes` recomputes only when a body's stamp (list selection stamp
minus selection revision, plus palette) changes: O(viewport rows) boxes, then rows
past the end at most one per device pixel, so a hostile sub-pixel `item_extent` cannot
loop long. `queue_sticky` records them under the selection fills and rows.

## Accessibility

Bodies keep the List's ListBox semantics ([list selection](list-selection.md)). An
unlabeled row joins its active cells in column order as `Name: report.pdf, Size: 3 KB`,
each title being the header pane's declared label or bounded summary. Empty cells add
nothing; an empty title adds only the cell text; a row's own label wins. A row shares
the `MAX_SUMMARY_NODES` (512) and `MAX_ACCESSIBILITY_TEXT_BYTES` (4,096) budgets,
titles and punctuation included, cut at a character boundary. Titles are cached per
table per snapshot; a title edit rebuilds one snapshot. Cell groups use their column
title unless labelled. Placeholders stay unnamed and busy.

## First click

A first click on a window behind neither sorts by a column nor drags its divider, as
`NSTableHeaderView` accepts none ([the first click](window.md#the-first-click), hue-13). Native
finds the header as the split child of the table; everything in it is refused. A click with Command
alone held is no first click, and resizes a column as in a key window (prs-1). On a title it does
nothing, in a key window either, as in AppKit (desk-25, prs-2).

## Invariants

- Without tables: one `is_empty` test per commit, retired node, recording and frame
  with splits, and one `Option` test per list in the paint hook; `TableCounters` and
  `StripeCounters` stay zero. The per-node loop gains nothing.
- Tests: `tests::table_layout`, `tests::table_paint`, `tests::table_a11y`.

Stage IDs: TB-0, TB-2, TB-4, TB-5, TB-7, TB-7b, TB-8, TB-9, TB-10, spl-4, hue-13, prs-2
