# SplitView

`SplitView` lays out panes along a row or column with draggable dividers. Native owns
every live pane size; JS declares ranges and initial state, sends commands and
observes snapshots. JS is `packages/dekto/src/split-view.ts`. Pane state is in
`dekto_core` (`PaneState`, `SplitPane`, `SplitChange`); layout, dividers, drags and
snapshots are `dekto_gpui::retained::split` (`layout_splits`, `SplitLayout`,
`dividers`, `press_divider`); divider accessibility is `retained::a11y::dividers`. The
wire is in [protocol](../../protocol.md#split-views). A [table](table.md) header is a split.

## Declarations

`SplitView` renders a View carrying `split`, each `SplitView.Pane` one carrying
`split_pane`, both defaulting to `overflow: "hidden"`. Declarations are canonical
(wire defaults omitted, so the default split is `{}` and an equal render sends
nothing). `defaultSize` and `defaultCollapsed` (or an initial `collapsed`) are read on
mount only. A changed range, priority or flag patches the whole `split_pane` with the
mount-time initial state. The default divider is native's
own pair, 15% black in Light and 15% white in Dark, so JS sends no colour for it and a
change of appearance sends nothing. `dividerColor` takes one colour, a `ColorPair` or a
`SystemColor`.

Render-time validation throws before a batch exists: direction, thickness `0..=64`
(default 1), colour, sizes `0..=2^24`, `maxSize >= minSize`, integer priority
`1..=999`, booleans, a nonempty `id`, not both `collapsed` and `defaultCollapsed`.
Development builds warn on duplicate ids and on main-axis sizing styles native
overrides (`width`/`height` along the split, their min and max, flex keys). The
component imports only React and the reconciler host.

## Commands

`collapsed` is a command on change, not a controlled prop: when it changes to a value
other than the last observed state, the pane sends one `set_split_pane {collapsed}` and
records it as observed. Observed state is the later of the last native report and the
last JS command; a report-only state would go stale on an unsubscribed split and drop a
later command, and the rule keeps a command's echo from calling `onCollapsedChange`.

Ref methods (`setPaneSize`, `setPaneCollapsed`, `togglePane`) use the List scroll
mailbox: calls merge into a per-pane pending command sent at commit. All commands for
one pane in a batch, a same-commit prop change included, merge into one
`set_split_pane` after the creates and patches, because core rejects a second
(`split_requests`). Ref commands are sent even when equal to the observed state, which
can be stale. An unknown id warns; a pane destroyed before commit drops its command.

## Layout

The split container owns its main direction, its one line of panes and both gaps: the
divider thickness is the main-axis gap and the cross-axis gap is zero. Its declared
`direction`, `gap`, `row_gap`, `column_gap` (v57), `flex_wrap` and `align_content` (v57)
are stored without effect (`layout::split_container_style`).

A pane has two sizes (`PaneState`): `own`, which a person, the app or the first layout
with any room gave it, and `size`, which the last layout drew it at. A layout is a
function of the own sizes and the split's extent, never of `size`, so a split comes back
to the same sizes by every way to a width (spl-4; `split_drag::random` holds it to
that).

Visible in-flow panes use their own size within their limits as flex basis, their
declared min and max, and zero main-axis margins, and drop their `aspect_ratio`, through
which Taffy would carry the native main-axis min and max to the cross size; other
cross-axis styles stay. Hidden and collapsed panes are detached but keep layout nodes
and own sizes. Absolute children are overlays.

Panes without an own size share remaining space equally. Otherwise the lowest holding
priority takes the difference between the own sizes and the room, in proportion to own
sizes, then the next (`retained/split/tiers.rs`). The tier that can take the whole
rest is `Flexible`; those under it are `Spent`, with a flex weight that brings them to
their limits in the same compute; those over it are `Rigid`, at their own sizes. The
tiers are chosen from the room of the split's last layout, so a resize computes again only
when another tier gives way, once however many tiers that skips, and a commit elsewhere
computes nothing again for a split that is squeezed. Panes that a command sized, or whose
divider moves, are over all others for one resolution (1000 plus their priority).

Own sizes change only when someone changes them:

- A divider drag or accessibility adjustment that moves its panes makes the size every
  in-flow pane has on the screen its own. A press that moves nothing keeps no squeeze.
- A command that sizes or collapses a pane does the same for every other in-flow pane. The
  pane itself keeps the size it was given or had, within its limits, also where there is no
  room for it yet, so resetting columns in a narrow window shows once it is wide.
- Expanding a pane, and hiding a child or showing it again, change none. The pane takes part
  with the own size it had; while a child is hidden the others go back towards theirs.

No own size is stored while a nested split still goes on in the next frame, as the room of
any split may change then; pins wait for that too.

`NSSplitView` does the same (probed at 902, 500 and 420 points): 300/200/400 with minimums
100/80/150 goes to 161/107/150 at 420 and back to 300/200/400, in one step or many; a
divider moved, or an item collapsed, at 500 makes the sizes there the panes' own; hiding an
arranged view there does not, and neither does expanding an item. Expanded or shown again, a
pane gives way with the others of its priority, so a sidebar that must come back at its full
width needs a higher one. Two things differ. A hidden view's siblings stay as they are in
`NSSplitView` but for the lowest, which takes its room. And there a sibling that grew into a
collapsed item's room in a window that was then widened keeps that size for its own, so
240/760 collapsed at 1001 points and expanded at 1500 gives 207/1292; here, 360/1139.

AppKit's sidebar item has priority 260 against its neighbour's 250, so a pane that must
keep its width as the window changes sets `holdingPriority={260}`. All splits outside
list rows, nested ones included, share `MAX_SPLIT_PASSES` (3) extra root computes per
frame; nested splits that need more continue next frame. A reset requests all panes but
the one that takes what is left.

Readback never changes the tree revision or rewrites Taffy bases in a steady frame, so
equal inputs keep the cached result; input changes rebase before layout, so nested
splits resize together.

**A split in a list row**, or one that is the row, is resolved by its row's own layout
(`retained/split/rows.rs`), because lists lay their rows out after the rest of the window.
Its panes have their sizes in the frame that draws the row, and a measured row is as long
as its split came out. The limits are the row's: laying a row out computes it at most three
times more for its splits, and in a measured list each of those computes takes one of the
frame's 32 row computations. A split that needs more shows the sizes it has reached and goes
on in the next frame, which is asked for. A pane command for a row that the list has not
mounted holds when the row is. Sizes are stored once every list is laid out, so a table in a
row moves its cells one frame after its header.

Dragged sizes live as long as the row is mounted. A windowed row that left the window and
comes back starts at its `defaultSize` again (desk-21), so an app that wants to keep them
stores the sizes from `onPanesChange` and passes them back.

## Dividers

Each frame paints one divider per gap between consecutive in-flow panes, after the
panes, in `divider_color` at the split's accumulated opacity under its children's
clip. The colour is resolved for the window where the divider is recorded (HUE-1). Zero
thickness or a transparent colour paints nothing. `divider_inset` points are
removed from both cross-axis ends of the fill (nothing paints once twice the inset
reaches the extent).

Each divider records an occluding pointer band at least `DIVIDER_BAND` (7 points)
wide, centred on the gap, spanning the full cross extent, above the panes and below
later layers. A collapsed first or last pane leaves a band at the content edge, a grip
that drags it back out; a collapsed middle pane has none. Row bands show
`ResizeLeftRight`, or `ResizeRight`/`ResizeLeft` at the minimum or maximum position;
column bands `ResizeUpDown`, `ResizeDown`, `ResizeUp`. A pane that can still collapse
is never at that limit. A held drag requests its cursor window-wide.

## Drags

A primary press on a band starts a native drag before the press would focus, press,
select a row, start a text selection or arm a reorder, so it does none of these
(`press_divider` runs before `press_disclosure` and `press`). The press changes no
size, and no JS runs during the drag.

`SplitLayout::trade` maps a band to the two panes a move resizes; drags, cursors,
Splitter values and ranges and accessibility actions all read it. The pair keeps its
combined span, so other panes keep their exact size; each pane clamps to its limits
and nothing cascades.

- `drag: "adjacent"` (default): the band's own panes. A collapsible pane collapses once
  it would fall under half its minimum, keeping its return size; the other takes the
  span up to its maximum. Coming back past that point in the same drag restores it at
  its minimum.
- `drag: "last"`: the pane before the divider and `SplitLayout::last`, the last in-flow
  pane when the bands were built. Nothing collapses. Edge grips keep their adjacent
  pair and only restore, at the minimum on the first move. The panes between the pair
  keep the sizes they had when the drag first moved something.

`drag` and `divider_inset` have no public prop; the internal `RuledSplitView` sets them
for the Table header.

Moves write native pane state and pin the pair, so container resizes go to other
panes. Any button release ends the drag and owes a final `active: false` snapshot, as
do a move without the primary button, a press during the drag and cancel-held-press
(deactivation, alert sheets). A commit that destroys, detaches or hides the split or a
pane, removes the declaration or resets a pane ends it silently, and so does a list that
releases the row the split is in.

A move that collapses or restores a pane brings popovers and focus in step as a commit
would (`Renderer::after_native_concealment`): a popover anchored inside a pane the drag
collapses posts one `request_close` and stops drawing, focus returns from it if it was
a blocking layer, and the restore re-arms it ([popover](popover.md#anchor-validity)).
A collapse or expand command and a removed declaration revalidate at commit.

## Snapshots

`split_change` is posted at the end of layout's split resolution, never from pointer or
action handlers. Each split keeps its last observed snapshot: panes in child order as
`{node, size, collapsed}`, where `size` is the pane's own size within its limits (hidden
and absolute children are not panes). A shown split posts when the pane list, a
collapsed state or an own size (by more than 0.01 pt) differs, which covers drags,
effective requests, collapse, hide and unhide. A resize posts nothing, so an app that
stores sizes never stores a squeeze; one that needs the size drawn has `onLayout` on the
pane's content. Moves within one frame post one snapshot, and the transport's latest
channel keeps only the newest per split.

`active` is true while a pointer drag is held; the frame after a release posts
`active: false` even if nothing changed; a move and release within one frame post only
that final snapshot. Nothing posts for a first resolution, a no-op request, a hidden or
detached split (an owed release snapshot is dropped) or an unsubscribed split, which
still updates its observation, so subscribing later posts nothing until something
changes. Destroying a split retires its channel (`ChangeSet::retired_channels`),
dropping values the transport holds.

JS subscribes when `onPanesChange` is set or any Pane (registered through context, so
wrapped or conditional Panes count) has `onCollapsedChange`; an interest change patches
`split` in the next commit. Snapshots route to the split View even while it is hidden.
For each listed pane of the split it records the state under the pane's `id` and its
observed collapsed state, then calls `onCollapsedChange` per change, then
`onPanesChange(panes, {active})`. `panes` has a null prototype.

## Accessibility

Each divider between two in-flow panes publishes a synthetic `Splitter`, keyed by
(split, ordinal) in its own hash domain, between its panes (pane 0, divider 0, pane 1,
…). Grips publish nothing. Bounds are the pointer band; orientation is vertical in a
row split; the value is the position in points from the content-box start; min and max
are the positions reachable without collapsing.

Increment and Decrement move `DIVIDER_STEP` (10 pt); `SetValue` moves to a position.
Each runs the drag arithmetic once with both panes pinned, clamps, never collapses, and
the next resolution posts one `active: false` snapshot. A request is a no-op when the
split is not shown, actionable or painted in the latest frame, the ordinal is out of
range, a neighbour is no longer an in-flow pane with native state, or the target is not
finite. Click and Focus are consumed so GPUI cannot synthesize a press. Size changes
mark values stale and a quiet frame rewrites them in place, as for sliders.

## Invariants

- Steady frames allocate nothing; snapshots cost O(children) per split per layout.
  Without splits each hook (layout entry, move, press, cursor, release) is one check.
- The split flag shares an existing mask test in the per-node paint loop; a separate
  per-node test is not allowed ([paint loop](paint-loop.md)).
- Tests: `tests::split`, `tests::split_drag` (own sizes in `own_sizes` and `random`),
  `tests::split_a11y`.

Stage IDs: SV-3, SV-4, SV-5, SV-6, SV-7a, TB-9, spl-4
