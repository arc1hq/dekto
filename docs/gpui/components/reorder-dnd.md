# Reorder

A `List` that declares `onReorder` lets the user move a row by pointer or keyboard.
Native runs the whole gesture; JS sees one ordered `reorder` event and updates its
data. JS is `packages/dekto/src/list.ts`. Native: `dekto_gpui::retained::drag`
(`ReorderSession`, `reorder_frame`, `reorder_to`), the gap in `retained::list`
(`ReorderGap`, `REORDER_LINE`), keys in `retained::focus::keyboard_reorder`, and
`retained::autoscroll`. File drags from other apps share the drag module: see
[file drop](file-drop.md).

## JS contract

`onReorder({item, from, to, input})` asks the app to update its data; `to` is the
destination index after removal. An outcome whose row no longer has the committed
`from` index is ignored. Native never moves the row: it returns undimmed to its place
until JS commits. A windowed list keeps the drag source mounted beside its range,
focus and sticky pins (`listWindowRuns`, at most four runs). Rows get the hint
"Option-Up or Option-Down to move" (Left/Right when horizontal) unless the app sets
one. `SectionList` has no reorder.

## Pointer gesture

**Arm.** A primary press-down without Control arms after doing everything a press
does, when no input, slider or text selection took the drag and the press landed in a
row: of the nearest list around the topmost hit region, or, for rows without a region,
found from list geometry when the innermost scroll container under the pointer is a
list that the topmost region (if any) encloses (`list_press_target`).
Occluders apply. TextInput, Slider and selectable Text on the path, placeholders,
header and decoration rows (`row_metadata`), hidden rows and lists without `reorder`
arm nothing.

**Drag.** A held move `REORDER_THRESHOLD` (4 points, Euclidean) from the press-down
starts the drag through `cancel_press`, so the release completes no press; a release
inside it is an ordinary press. Moves skip input, slider and text drags; hover keeps
following. Any travel requests a frame, so the preview follows within one gap.

**Gap.** Each move and frame finds the insertion gap in O(log n): the content
coordinate under the pointer, clamped to the viewport on the main axis (so past an
edge the first or last visible gap applies), the positive visible row there (rank
arithmetic, prefix-sum seek or `LogicalRows`, so unmounted placeholders count), then
before or after its midpoint. Hidden and zero-extent rows never bound a gap; outside
the cross extent there is none. A frame refreshes the gap against its own recorded
placements, after rehover relayout and before emitting, so line and release agree
after a commit moves the list.

**Drop.** A primary release over a gap posts `reorder` when the order changes, with
`from` recomputed from identity (inserts above the source during the drag do not
confuse it). Of the logical boundaries a gap over hidden rows stands for, the one
nearest the source is used: moving down lands right after the upper row, moving up
right before the lower one. A gap next to the source changes nothing. Any other
release ends silently.

**Cancel**, with no event: plain Escape (also for an armed press; consumed before
modal close, key events still delivered); window deactivation; an alert sheet; a key
that moves focus; any mouse-down; a file drag entering; a held move with the button
up. Checked at each move, frame and release: a destroyed, detached or hidden source or
list, a list no longer declaring `reorder`, a source that became a header or
decoration, a topmost blocking layer other than the one at press-down.

During a drag a windowed list's `list_range` names an out-of-range source as `drag`.
A singleton run at the pin needs no trim, and a changed `drag` skips the travel rule,
as a new `focus` pin does.

## Keyboard

With focus in a row of a reorderable list, Option+Up/Down (Left/Right when horizontal)
moves one shown eligible position and posts `reorder` with `input: keyboard`, waiting
for nothing; repeats post against the latest committed order. `reorder_to` skips
hidden and zero-extent rows, headers and decorations, so a step can span several
indices. Ends never wrap. TextInput and Slider keep these keys, menus win, and an armed
or active pointer reorder blocks it. KeyDown and KeyUp still reach JS.

Focus keeps one `ReorderReveal` (list, row, focused descendant, original index). After
the next accepted commit touching that list it reveals focus only if the same focused
row moved. Unrelated commits keep it; a rejected move, removed row, changed focus,
newer navigation and deactivation drop it.

## Announcements

An accepted keyboard move is announced through a polite live View beside the list, with no
size and `position: "absolute"`, so that it takes no gap of the list's container either
(prs-1), after the data commit: `getReorderAnnouncement(item, to, count)`, or "Moved to position `to + 1`
of `count`". Pointer moves announce nothing. JS accepts a request only at the next
changed data snapshot with the same count, the moved key at `to` and the displaced
neighbour beside it; otherwise it is dropped. A newer event replaces a pending one.
Each accepted move changes the status View's React key once: accesskit_macos 0.26.3
announces a live node when it is added or its value or priority changes
(`src/event.rs`), so a fresh node speaks even when the text repeats.

Live regions: `accessibility.live` (`polite`, `assertive`) maps to AccessKit's
priorities. A live View publishes as a Group even when empty, so it can receive later
`value.text`, which is what is spoken; the label only names it. Accessibility-only
commits do no layout or paint. Hidden subtrees and `role: none` keep their semantics.
Custom reorder actions are unavailable at this adapter pin. Speech is unverified on
screen (DND-G10).

## Dim and gap line

The source subtree paints at `REORDER_SOURCE_OPACITY` (0.4) times its opacity, applied
around its recording. With an opacity transition in flight,
`Animations::dim_transitioning` scales only the displayed value for that recording,
so the tween's value stays undimmed. A `REORDER_LINE` (2-point) opaque line in the
selection hue crosses the content box at the gap, centred between rows and inside the
content at the ends, queued from the list's clip visit above rows and sticky header.

## Preview

During a drag the frame paints the source subtree again, last: after every layer and
the tooltip. Its origin is the pointer minus the grab offset, at
`REORDER_PREVIEW_OPACITY` (0.75) times the source's accumulated opacity (own factor,
ancestors, layer motion), clipped to the window only.

It records through `retained::paint::drain` into a `Scratch` and a never-queried
`HitIndex` the session owns, so it takes no press, hover, scroll, tooltip or occlusion
region and accessibility, focus ring and caret never see it. Painted-bounds stamps are
saved before and restored after.

A text input records nothing into its own state there (`record_input` reads the
traversal's `preview` flag); `InputState::preview_rows` draws the text or placeholder
rows it last placed, without caret, selection or composition underline. GPUI bakes
opacity into run colours, so rows are reshaped in the preview colour (a line-layout
cache hit). An input never recorded shows only its box.

A list keeps a source outside its layout window realized and laid out as one extra
row; sticky lists admit it like a pin, and a full admission keeps it out. In a measured
list `keep_measured_reorder_source` keeps it only while realized, visible, measured
(and remembered, if windowed), laid out and admitted, and never remeasures it outside
the window. The first placement after the drag releases it. A source with no layout to
paint previews as a placeholder: the selection fill at its last painted size. Nothing
waits on JS.

## Auto-scroll

`retained::autoscroll` serves the text-selection drag
([selectable text](selectable-text.md)) and reorder with one speed (`GAIN` 10 points
per second per point of overshoot, clamped to `MIN_SPEED` 40 and `MAX_SPEED` 2,400),
one `MAX_STEP` of 100 ms, one walk (innermost container first, each axis to the first
container that can still move, stopping after the nearest layer) and one wheel path
(`ScrollState::consume`, `windowed_scrolled`). Selection triggers beyond the viewport
(`Trigger::Beyond`) and walks from its owner's parent. A drop must land over the list,
so reorder uses `Trigger::Band`, `min(BAND, extent / 4)` inside each edge with `BAND`
32 points, overshoot measured from the band's inner edge, and walks from the list.

A held move and each `reorder_frame` start or stop it. Prepaint advances it before
layout by executor time since the last frame, the frame finds the gap against the new
offsets, and paint requests the next frame while it runs. It stops outside the band,
at the extent and when the session ends. A windowed list gets rows only through its
coarse range requests; placeholders keep their space, so nothing waits on JS.

## Invariants

- No session: every hook is one `Option` check, plus one empty-list check per primary
  press-down. A drag adds only the gap quad to the frame's ops. No per-frame JS.
- The per-node loop keeps one shape; its callees carry explicit inline attributes,
  never `#[cold]` ([paint loop](paint-loop.md)).
- Tests: `tests::reorder`, `tests::reorder_keys`, `tests::reorder_autoscroll`, and
  `render_timing -- --drag-only`.

Stage IDs: DND-A8, DND-G10, DND-R4, DND-R5, DND-R5b, DND-R6, DND-K7, DND-FIX-J, DND-FIX-K, DND-FIX-N
