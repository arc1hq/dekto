# Sticky section headers

A List with row metadata (`stickyHeaderIndices` in `packages/dekto/src/list.ts`, core
`ListMetadata`) pins the governing section header at the leading edge and pushes it up
when the next section arrives. The interval index is `retained/list_sticky.rs`
(`StickyIndex`, `StickyState`, `StickyPlacement`, `sticky_origin`); selection and reveal
are in `retained/list/sticky.rs` (`sticky_placement`, `Renderer::sticky_reveal`) and
`retained/list/scroll.rs` (`Renderer::sticky_aligned`), paint in `retained/paint/sticky.rs` (`queue_sticky`,
`record_sticky`), input in `retained/hit.rs` (`HitIndex::occlude_sticky`), accessibility
in `retained/a11y/lists.rs`. Budgets and the placement memo: [list](list.md).

## Interval index

`StickyIndex` is built in O(H) from validated metadata. Header boundaries (nonsticky
headers included) and sticky item markers form one sorted interval index; decorations
form none. `active` returns the predecessor only if it is sticky; the successor is the
strict next boundary, hidden ones included. Queries and `set_drawable` are O(log H).
Only the governing marker is checked for drawability: a collapsed or zero-extent boundary
ends the previous interval without drawing or searching backward. Unmounted markers count
as drawable, so they realize as placeholders. `non_item_rank` counts headers and
decorations before a row, hidden included; a Fenwick summary over marker positions
tracks collapsed markers, one O(log H) update per visibility change. `sticky_origin`
computes, in f64, `min(max(start - offset, 0), next_start - offset - extent)`, with no
successor as +∞. Metadata replacement rebuilds the index and replays known collapse and
zero-extent states.

## Placement

`StickyState` is boxed on `RowIndex`, outside the 200-byte `NodeState`. It holds the
metadata identity, the index and one optional `StickyPlacement`. Anchor geometry clones
omit it, and reservoir-only commits and quiet frames do not rebuild it. Each layout seeks
the governing marker and successor at the leading padding edge in two binary searches
(at most `2*ceil(log2(H+1))+2` comparisons, gated by `render_timing --sticky-only`) plus
the existing O(log N) prefix seek. Starts come from fixed prefixes, or from the measured
or estimated prefix; an unmounted windowed header keeps its remembered extent until the
caps evict it. An unmounted successor still pushes. A hidden or zero-extent governing
marker yields no placement and never falls back to an earlier header.

`StickyPlacement` holds the logical row, optional mounted node, f64 origin, clipped
occupied rectangle and readiness, in logical points relative to the leading padding edge
(horizontal lists pin at the left). Subtraction happens before narrowing to f32. No
successor means no push-up. The occupied rectangle clips to the padding box and is
limited by the row's cross margins. An unmounted active row has geometry but is unready,
and no other section's identity is substituted. A measured pin is ready only when its
measurement and layout are valid and it is in the published ready set.

The mounted active header is admitted outside its ordinary window and stays realized
while it governs, within the 512 admissions and with no extra measurement token.
Unmounted headers request no measurement continuation.
Measurement correction anchors on the natural leading row, never on the pinned origin.
The header's first measurement can correct its estimate and the offset once. A
governing pin adds no range requests
([workarounds](../workarounds.md#reservoir-trimming-ignores-singleton-pins)).

## Paint and input

`queue_sticky` queues one `Visit::Sticky` after the ordinary rows and before scroll
indicators and the list border, and the ordinary walk skips the pinned node. The visit
bypasses row culling and enters the subtree once at an absolute origin taken from the f64
viewport-relative position, so it does not cancel against a distant natural coordinate.
Descendants inherit neither the origin nor the visit kind. The occupied rectangle is
intersected with list and ancestor clips; a missing or unready header draws only the
list background there. The traversal records paragraph, image, focus-ring and input
geometry through the normal paths, so a header TextInput reads one translated frame for
paint, pointer, caret and IME. Measured lists use the same path.

`HitIndex::occlude_sticky` blocks rows under the header like modal occlusion, without
raising the modal wheel floor. The list's scroll region is repeated over the occupied
rectangle with its outer link, and the header's own regions follow. A transparent header
still blocks row presses and hover, the wheel still reaches the list, and a row pressed
before it scrolled under the header cannot complete there.

The pinned visit adds no work to the per-node visit. Its lookup and the removal of the
header's ordinary enter are cold, out-of-line functions; `push_children` has no
per-child check. `record_node` has exactly one call site so it and its single-caller
helpers inline into the loop. Do not give it a second caller (for example a
const-generic pinned copy): every node then pays for calls, +30 to 70% on 5,000-sibling
frames. See [paint loop](paint-loop.md).

## Focus reveal

`reveal_list_row`, `reveal_traversal`, `reveal_placeholder` and `reveal_rect` (through
`list_reveal`, per list ancestor) call `Renderer::sticky_reveal`; a list without metadata
keeps the natural rule bit for bit. For a target span `[a, b)` of row `r`, in row-prefix
coordinates, at offset `s` with viewport `V` and leading padding `p`:

- `placement(s)` is `sticky_placement` at offset `s`, the function layout publishes.
- `usable(s) = s + p + lead + len` when `placement(s)` names a row other than `r` with
  clipped main-axis occupancy `len > 0` starting at `lead`; otherwise `usable(s) = s`.
- If `r` itself is pinned with positive length, the result is `Pinned` and the offset
  stays; `reveal_rect` uses the translated position `s + p + origin` for outer scrollers.
- If `a >= usable(s)` and `b <= s + V`, the offset stays.
- Leading alignment, with `h = active(r)`: if `h == r`, `start(h) - p`; otherwise
  `a - p - extent(h)`, accepted only when `p + extent(h) < V` and `placement` there names
  `h` (which then pins at origin 0, so the formula is exact). A hidden, zero-extent or
  viewport-filling header, or no marker, falls back to the natural `a`.
- If `a < usable(s)`, use the leading alignment. Otherwise try `t = b - V`, re-evaluating
  the header at `t`, and accept it when `a >= usable(t)`, else use the leading alignment.

At most three placement evaluations run per decision, each O(log H + log N), only while
a reveal or traversal is pending. `sticky_reveal` first synchronizes the metadata
identity, so it never reads a replaced table. Under a viewport-filling header the target
aligns naturally and nothing claims it is visible. Anchor restore runs before
`reveal_list_row`, so an explicit reveal wins. A pinned header's main-axis start,
relative to the list's inner border edge, is `p + origin`; its cross axis is natural.
`record_sticky` and accessibility use the same transform.

## Programmatic scrolling

`Renderer::sticky_aligned` aligns a [programmatic scroll](list.md#programmatic-scrolling)
on a list with metadata. At `view_position` 0 it is the leading alignment above. A
positive `view_position` keeps the natural offset unless the header pinned there covers
the row, then aligns the same way: at most two placement evaluations. `view_offset`
applies afterwards.

## Tab order across gaps

A distant header or focus pin leaves a logical gap between mounted siblings. While focus
is inside the list, a step from mounted row `i` to mounted row `j` waits when
`|j - i| > 1` (`traversal_gap`), targeting `i + 1` (Tab) or `i - 1` (Shift+Tab) through
`PendingTraversal`, as the mounted-edge rule (`Renderer::traversal_at_edge`) does. The
check is one ancestor walk and two binding lookups, only when a step crosses rows. If
the destination mounts with no focusable node, the continuation can wait again.
Entering a windowed list from outside does not wait. A step that leaves a nested list at
its real edge defers to the enclosing lists; the innermost list with a row to wait on
wins. Headers are unfocusable, their descendants focus normally, each header is
visited once in logical order, and no overlay node enters focus order.

## Accessibility

Only item rows carry `position_in_set`; `size_of_set` counts visible items (visible
layout count minus metadata non-items plus collapsed non-items). Accessibility-hidden
items keep membership; display-hidden mounted items do not; unmounted rows count as
visible. The current pin is published with viewport rows, neighbours and focus,
deduplicated, in logical order, as one identity whose geometry is translated (main
origin = list border-box origin + leading border and padding + `StickyPlacement.origin`)
and clipped to the occupied rectangle and ancestor viewports.

Unmounted headers publish childless, busy, unnamed Heading nodes with only
ScrollIntoView. A mounted header without a label is named by its content summary
(`lists::Scope::Content`), because the AccessKit consumer names only buttons, checkboxes,
links, menu items and radio buttons from descendants and macOS `AXTitle` reads that name.
Names come from `derived_name`, cached per `Tree::revision`; a summary visits at most 512
nodes (`MAX_SUMMARY_NODES`) and 4096 bytes. Item placeholders stay busy ListItems with item
ranks. Unmounted decorations are omitted; mounted ones need meaningful semantics and
never get an item position. ScrollIntoView reveals a pinned header's
displayed box through outer scrollers, not its own list. macOS VoiceOver counts
published children, not logical set sizes.

## Invariants

- Selection and every reveal decision are logarithmic; no metadata or row scan.
- A header is drawn, hit and published once, from one `StickyPlacement`.
- Natural Taffy geometry and anchors never use the pinned origin.

Stage IDs: SEC-4, SEC-5, SEC-5b, SEC-6, SEC-7, SEC-7M, SEC-7R2, SEC-8, SEC-8N, SEC-12, SEC-13b, SEC-13d, SEC-13e, SEC-13f
