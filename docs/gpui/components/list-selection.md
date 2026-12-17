# List selection

A List that declares `selection` (single or multiple) is selected natively: pointer,
keys and assistive Click change it on the GPUI thread with no JS round trip, and native
paints the highlight. Core owns the live selection (`dekto_core::Tree::select_rows`,
`Tree::list_selection`). The renderer side is `retained/list_selection.rs`
(`Renderer::replace_selection`, `Renderer::list_emphasized`,
`Renderer::sync_selection_styles`), with pointer targeting in `retained/hit.rs`
(`Renderer::list_press_target`) and accessibility in `retained/a11y/actions.rs`
(`plain_select`).

## One entry point

Pointer, keyboard and assistive Click all go through `Renderer::replace_selection`: one
`Tree::select_rows` (which enforces revision, canonical-range and aggregate bounds; a
refusal posts nothing), then `a11y_selection_changed`, then a `SelectionChange` snapshot
(`sync: false`) through the focus-event buffer. Batch `ChangeSet::selection_events`
queue after input and slider replies, before renderer-derived focus events. Every caller
of `Tree::select_rows` must call `a11y_selection_changed`, because a native change
touches neither tree revision nor layout. All operations work on bounded canonical
ranges, never on expanded row indices.

## Pointer

A plain click replaces. Command toggles in multiple mode; Shift extends from the anchor
in multiple mode; both replace in single mode. Consecutive Shift presses keep a bounded
baseline, so shrinking drops the previous extension but keeps unrelated ranges. A press
on empty padding clears only when `allow_empty`, as does deselecting the last row. A
press on an already selected row of a multiple selection collapses on release, unless a
reorder drag starts. Double-clicks (`MouseDownEvent::click_count`,
crates/gpui/src/interactive.rs:159) queue an ordered `row_action` after the snapshot.
Control-primary and secondary presses keep the context-menu route; editing controls and
declared control roles keep their presses. Headers, decorations, hidden rows and
placeholders never become endpoints.

The first click on a window behind makes it key, and selects, focuses and arms a reorder
as in a key window: `AppKit` gives a table that click too
([the first click](window.md#the-first-click) lists the other controls). GPUI marks it
(`MouseDownEvent::first_mouse`) and delivers it before the notice that the window is
key, so the press goes by that mark (`Renderer::press_in_key_window`) and not by
`focus.inactive` alone. The notice does not end what the press began; one that the
window is behind again does. With Command held macOS leaves the window behind. There
`NSTableView` selects the row alone, whatever was selected, and does nothing to a
selected row or on no row (`select_behind`); no reorder is armed. Unlike there, the
press gives the list the focus for when the window is key, as any press does.
Control-primary and secondary presses select nothing there either. Behind an open sheet
the press stops at the sheet's layer.

`Renderer::list_press_target` is shared with [reorder](reorder-dnd.md): topmost hit and
ancestor walk, then the scroll-container fallback, under the same modal and popover
occluders. Selection adds control-role exclusion; reorder arms after selection on the
same press. With no selectable list, a press costs one `Option` gate.

## Keyboard

When the List View itself holds focus, Up/Down (Left/Right when horizontal) move to the
next shown item and select only it, repeats included. With no cursor, forward enters at
the first item and backward at the last; ends do not wrap. Shift in multiple mode extends
or shrinks from the anchor, sharing the pointer's baseline; an unavailable anchor starts
a new selection. Cmd+A in multiple mode selects one covering range. Headers, decorations
and hidden rows are never selected. Home/End and PageUp/PageDown only scroll. Focus inside row
content keeps these keys, and menu routing and Option-arrow reorder take precedence.
KeyDown and KeyUp are still delivered, and the snapshot queues after KeyDown. Enter
(numpad Enter too, which GPUI names the same) does nothing natively; the JS `List` handles that
`key_down` when it has an `onRowAction` and calls it for the cursor's row (api-1). A focused list with a cursor keeps Enter from a
[default button](focus.md#the-default-button), also without an `onRowAction`. Cursor
reveal uses the
[sticky reveal rule](sticky.md#focus-reveal), including for an unmounted cursor; focus
stays on the list and the next range request covers the placeholder.

Keys use a sparse item index in `LogicalRows` that excludes metadata non-items and
mounted hidden rows (bounded rank/select, O(log n)). Core records only selectable-list
child edge edits, O(E) per commit, and refresh applies them with list splices once per
commit, rewriting only intersected chunks. Full rebuilds happen only on creation or
configuration change, windowed row-space rebinding, splices with stationary metadata and
identity rebindings that contradict the splices, and sort only metadata and mounted
children. Unrelated nodes do no selection work.

## Highlight paint

With `highlight: "native"` (the default, `SelectionHighlight::Native`;
`selectionHighlight` in `packages/dekto/src/list.ts`), each selected item row gets a
radius-6 rounded fill at its border box (`ROW_FILL_RADIUS`, shared with table stripes,
whose corners TB-0 measured identical to the selection's), under the row subtrees and
inside the content mask.
Hidden rows, headers and decorations get none. Unmounted rows use placeholder geometry,
so Cmd+A needs no JS mount. One binary search starts a range cursor that advances in row
order: O(viewport rows + intersecting ranges). `highlight: "none"` suppresses the fills.

Colours are the content-selection pair from the cached system palette
(`selectedContentBackgroundColor` / `unemphasizedSelectedContentBackgroundColor`; see
[appearance](appearance.md)). A list is emphasized while its View or a descendant holds
retained focus (or its ComboBox popup is shown), the window is active and the surface has
GPUI focus.

Preparation runs once per list, out of line (`#[inline(never)]`, not `#[cold]`), from
the `queue_sticky` hook; the per-node loop gains no call or branch. Buffers keep their
capacity across recordings. Quiet frames reuse prepared boxes until core revision,
layout generation, row layout, selection or row-space revision, scroll offset or palette
colour changes.

## Selected style

`selected_style` applies after focus, hover and pressed overlays and before
`drop_style`, only on a selected row of an emphasized owner. A row is a list row or a
focus group's direct child; its owner (`retained::nodes::RowOwner`) is that list or
group (`selected_row`, `owned_row`: the nearer wins, and the walk stops at nested lists
and groups). A group cell is selected when it declares accessibility `selected: true`;
the group is emphasized when the focus target is the group or inside it, the window is
active and the surface has GPUI focus. That uses the focus target, not the ring rule, so a
clicked calendar day still goes accent ([date picker](date-picker.md)).

Commits rebuild ownership only for affected rows; stored ancestor paths find the old row
of a moved or destroyed subtree. A group's selection changes only through commits (an
`accessibility` change on a child, or a `focus_group` change). A rebuilt row invalidates
only its owner's stamp, and restyling touches only rows whose state changed. Colour-only
changes refresh runs with no layout write; layout fields queue style conversion and
invalidate that row's measurement, and inline Text uses its paragraph's rebuild path.
Cursor declarations gain hover interest. Trees that never declare the overlay pay nothing:
`SelectionStyles::declared` stays false until a commit sets a `selected_style`, and
`layout` calls `sync_selection_styles` only while the table has rows. A `Button` that is not
filled declares one for its title (hue-5c), so most apps do set the flag. What they then pay
is the ownership lookup of each touched row and focus-group cell; nothing is stored for a Text
in neither.

## Accessibility

A list with `selection` publishes `ListBox` unless it declares a role. macOS maps it to
AXList (accesskit_macos-0.26.3/src/node.rs:132) and answers AXRows, AXSelectedRows and
AXSelectedChildren from item-like children (accesskit_consumer-0.38.0/src/node.rs:921;
accesskit_macos-0.26.3/src/node.rs:434, :1079, :1095). `multiple` sets
`multiselectable`, which only AT-SPI and UIA read. Every published item row, placeholders
included, carries `selected: Some(bool)` from `Tree::list_selection`, replacing any
declared `accessibilityState.selected`; headers and decorations get neither `selected`
nor the selecting Click. The adapter reports selected only for a non-disabled item-like
node with `selected` set (accesskit_macos-0.26.3/src/node.rs:1030;
accesskit_consumer-0.38.0/src/node.rs:603). Rows stay `ListItem` (AXGroup), and set
sizes do not change.

`setAccessibilitySelected:` and `accessibilityPerformPick` both send a data-less Click
(accesskit_macos-0.26.3/src/node.rs:1041, :1112, gated at :1251), so native cannot tell
add from replace: a Click on a shown item row or its placeholder is a plain click
(`plain_select`). Focus moves as a pointer press would only if the row or an ancestor up
to the list can take focus, so an assistive Click never clears focus. A row with `press`
gets its press after the snapshot. Re-selecting the row that is already the whole
selection posts nothing. A placeholder Click names the row space of the frame
that published it.

While the List View has focus and its cursor is a published item row, the host's
`active_descendant` names that row. The consumer resolves focus one level deep from
GPUI's host (accesskit_consumer-0.38.0/src/tree.rs:544), so it must sit on the host, and
moving it raises focus-moved. A mounted cursor row outside the window is published with
the list clip waived; an unmounted one is published only inside the window. Focus
anywhere else ends this. On macOS 26
this works once the view is focused, with the caveats of
[workarounds §13](../workarounds.md#13-macos-adapter-focus-state-platform-filter-and-axfocusedfalse).
VoiceOver speech was not checked. Cost: one `Tree::list_selection` lookup per snapshot
build, plus one O(log ranges) test per published item row of a selectable list; a
selection change costs one fresh snapshot build.

## Invariants

- Selection work is bounded by ranges, published rows or the viewport, never row count.
- No JS responder or per-frame JS is involved.

Stage IDs: LS-3, LS-4, LS-5, LS-5b, LS-6, TB-0, SEL-COLOR, DP-FIX-2a
