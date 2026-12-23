# List

The native List: windowing, row placement and its per-pass memo, programmatic
scrolling, commit-path hashing, content coordinates, the logical-row store and anchor
restore. It lives in `retained/list.rs` and its modules in `retained/list/`
(`pass.rs`: `Renderer::layout_list`; `admission.rs`: `PlacementMemo`, `RowWorkBudget`;
`scroll.rs`: `Renderer::place_list_scroll`), `retained/list_logical.rs` (`LogicalRows`) and
`retained/list_index.rs` (`RowIndex`). Why JS mounts only rows near the viewport:
[LIST-WINDOW](../../decisions/LIST-WINDOW.md). Related: [sticky](sticky.md), [list selection](list-selection.md),
[scroll indicator](scroll-indicator.md).

## Row work budgets

Estimated (measured) lists share 32 intrinsic row computations per surface frame
(`ROW_COMPUTATIONS_PER_FRAME`). Each visits at most 512 candidate rows and keeps at most
512 ready islands per frame (`MAX_ADMITTED_ROWS`); skipped spans paint as placeholders.
Fixed lists use declared extents and consume no computations; a fixed list with row
metadata admits its focus, header, anchor, viewport and overscan rows under the same
512 cap. Candidates are admitted in
phase order and deduplicated before the cap: focus destination (including a held scroll
target), sticky header (only on surfaces with row metadata), natural leading anchor,
viewport, overscan. Viewport and overscan gathering are each bounded to 512. A list that
keeps its end (`Renderer::keeps_end`) goes the other way: its anchor is its last row, and
the viewport's rows follow from there upwards ([how](scroll-view.md#lists)). The
candidate-order cache key includes the phase policy and the held destination.

The cursors that gather candidates seek by offset, and so step over a shown row that was
measured at 0 points. `RowIndex` files those rows apart (`EmptyRows`) and notes which are
owed a measurement: their content or style has changed, a command has resized a pane in
them, or the list has another width. Those in the layout window are candidates after all
rows with an extent, at most 32 per list (`owed_empty_rows`). A list without such rows pays
one test. A windowed list that measures its rows also asks JS to keep the empty rows mounted
that come right before or after a range: an unmounted one could not get an extent. Those come
from its logical rows, not from `EmptyRows` (`windowed_candidates`), by the same rule: from
the edge the list keeps. Where no row in view has an extent, that edge is the last row that
has one, or the end of the list that it keeps.

Any number of empty rows are in the viewport at once, so one such list could take all 32
computations of a frame. A windowed pass ranks its rows once; it passes over the empty ones
that are left as soon as those it measured fill the viewport, and they wait for a later
phase. A mounted list ranks its rows anew after each measurement and needs no such rule.

### Lists that show nothing

When every row of a long measured list gets empty, native looks through them all for one that
still takes room (`list/emptied.rs`): a request at a time in a windowed list, and a frame's 32
computations at a time in any other. The rows may get their content back at any moment of that
and after it. The list may be anywhere by then, and takes those it has been through for empty.
A windowed list no longer has them mounted, so nothing tells native that they are not. Any
other list would measure them again in time, but stay with the rows that it had got to.

`Showing` says what the list last showed, as of the end of each frame: `Windowed::showing`, or
`Lists::showing` for a list whose rows are all mounted. It becomes `Nothing` when the row that
it showed is measured as empty and no other measured row takes room
(`Showing::after_frame`); a list that has shown no row yet counts too. A list that was scrolled
to rows without content has not lost what it showed, so rows that load there do not move it.
A list that gets rows of one extent has a place to keep whatever those render, so it loses its
entry in `Lists::showing`, as does one that becomes a windowed list.
While a list shows `Nothing`:

- If more of its empty rows are owed a measurement than not, and one gets an extent, the list
  goes to the edge it keeps in the same pass. A list whose rows are all mounted takes those
  rows to be as long as estimated again (`Renderer::start_over`); `Windowed::forget_unheard`
  does so for them and for each unmounted row. The frame shows the rows there, or their
  placeholders until JS has mounted them, and never the rows that it had got to.
- A windowed list that has been through all its rows may have those mounted that are too far
  from its edge to be measured. If more of them are owed a measurement than not, it forgets what
  it knew at once: the next answer takes them away, and the rows it brings tell nothing of it.
- A scroll that is held or a focus that is yet to be revealed is resolved after that, and so
  decides.
- A row, an `offset` or the end that it is told waits (`ScrollHold::Refill`), at rest too: the
  rows it has been through count for nothing, so the place would be one among the rows that
  come after them, and those before it would not be measured again. An `index` hold would also
  end as soon as the search had mounted its row, or, in a list whose rows are all mounted, once
  the search was over. The list stays at its edge and looks on. A wheel that reaches the list
  ends the hold though it cannot move it (lst-13). The end that a list is told is
  the edge it keeps from then on. The pass that measures a row with an extent takes the list to
  the place, after the list has forgotten what it knew if most of its rows changed. If fewer
  did, it still takes those of them that are mounted to be as long as estimated, or the ones
  above the place would stay empty. From then on rows that are measured above the place do not
  move it, until JS has mounted the layout window there and that is measured.
- If fewer are owed one, as when one row of a filter comes back, the list stays with it.
- The phases of a windowed list run again in a frame whose measurements all came out empty
  (`Renderer::takes_another_turn`), until the 32 computations are spent.
- The place of a windowed list is worth nothing, so its moves do not count as travel: each
  request that follows an answer is for as many rows as it can name.

The majority is a guess: the wire has no word for a change of an unmounted row, and does not say
of any that it got its content back. If it is wrong, the list looks through its rows once more.

JS may have read a request before it filled the rows, and answer that afterwards. Its answer
takes away the rows that a windowed list shows since the fill, and the list is blank until JS
answers the request of that frame, which is its next.

The frame that goes back to the edge has used some of its computations at the old place, and its
admissions. The admissions are dropped with that place. The rows at the edge were the business
of phases that are over by then, so a list that shows no row measures those of them too that are
not measured as they are.

The lists of a window share the 32 computations and take turns at being first. One that has had
none since its rows got empty has not measured that. If they get their content back by then, it
stays where it was, as it would if both changes came in one commit.

In any windowed list the first row in view may turn out empty in the phase of the anchor, which
makes the one after it the anchor when that phase is over. A later phase of the same frame
measures it then (`is_beside_empty_row`), or the rows below it would be drawn without it.

## Placement memo

`PlacementMemo` lets a later phase of one `layout_list_set` pass skip re-placing a list
whose inputs are unchanged, so a quiet frame places each window once. An entry is reused
only while present, with equal index revision, window key (metadata identity, active
sticky marker and occupied extent, mounted-index revision, geometry, offset, focus, whether the list keeps its end) and
geometry bits, and with admission not full. The final phase also releases rows and
requests continuations, so it skips only after a placement that kept no stale row and
found every admitted row ready.

The sticky placement that is stored then counts as the one for that offset. So both measured
passes select it once more (`update_sticky`) at the offset where the list is placed: a request
that is resolved again after the rows are measured, or a clamp into shorter content, moves the
list after the selection that belongs to the last measurement.

Invalidation is per list, never surface-wide. A placement of list L reads only L's rows
(slots, Taffy dirtiness, forced bounds), children and admission, and its remembered
extents when windowed. The tree is immutable during a pass and `convert_styles` runs
first, so inside a pass:

- realizing, laying out or releasing a row of L, or placing L, drops L's entry and every
  enclosing list's entry (a realization stops at nested lists and every row is its own
  Taffy root; the nearest enclosing list is cached per pass, O(1) per level);
- releasing a row also drops every list nested in it;
- surface-cap eviction from L drops L's entry only.

Outside a pass (commit-time releases), row work drops every entry, since a row that a
commit moves is unlinked from its former list before it is released. All three skip paths
(mounted measured, windowed measured, fixed sticky) replay the placement under `cfg(test)`
and assert that nothing changed, restoring the memo and work counters afterwards; release
builds return on a hit.

## Programmatic scrolling

`Renderer::prepare_list_scrolls` keeps the latest `ChangeSet::list_scrolls` target per
list (`list::Lists::scrolls`), across commits while the list is hidden. A request
cancels its own list's pending or settling focus reveal and any Tab waiting on one of its
rows. It never moves focus and posts no event. A scroll-only change set names no live
node, so apply sets `a11y_dirty` itself. Destroying the list or removing its `list`
config drops the request.

It is consumed in the list's next `layout_list`, after splice restore, keyed anchor
restore and the clamp, and before `reveal_list_row`: it replaces its own commit's anchor,
and only a reveal started later, by native input or by a `focus` request in the same
commit, can still move the list. The offset is
absolute and `place_logical` clamps it:

- `index`: `start - view_position * (viewport - extent) - view_offset`; starts include
  leading padding, a hidden row starts where the next shown row does, an index past the
  end aligns the last row, an empty list goes to 0;
- `offset`: as given; `end`: `length - viewport`;
- lists with `row_metadata` align through [`sticky_aligned`](sticky.md#programmatic-scrolling).

Fixed lists solve exactly: one `rank` in `LogicalRows` (windowed) or one `logical_node`
plus one prefix walk (mounted). A windowed request clears `last_posted`, so the frame's
`list_range` posts without travel hysteresis; unmounted rows show as placeholders until
JS answers.

While a window has a measured list, its lists hold their targets (`Focus::scroll_holds`,
one `ScrollHold` per list, at most 24 bytes). For `index` and `end` the two measured
correction sites then keep the target's screen position (or the end) instead of the
leading row's; the mounted target joins focus-destination admission under the same
budgets, while an unmounted one costs no tokens; and every pass that accepts
measurements re-solves the target, including its own `view_position * delta_extent`,
before placing rows. The hold ends (`Renderer::release_settled_list_scrolls`) when every
window is ready and the target is mounted, on keyboard navigation (`cancel_reveal`, and a
focus change by a key, Tab or a menu), on pointer input in the list (lst-13), a newer
request, a splice, a `list` change, a mounted-list child change or destruction. A `focus`
request ends only the holds of the lists around its target, also one that the same commit
would start, so the focused row stays in view. A commit that only mounts rows keeps the hold.
A hold whose target never mounts asks for no frames. With nothing waiting, layout checks two
empty maps per list; `NodeState` stays 200 bytes.

Pointer input ends the holds only of the lists it acts on, so a press on a button beside a
list leaves the list's hold alone:

- A primary press (`Renderer::press`, or a window-drag claim) ends the holds of the lists
  painted under it (`Renderer::end_holds_under`, the scroll chain a wheel there would be
  offered to, since a list of empty rows has no hit region). It also ends those of the lists
  around its hit and around the focus it takes (`Renderer::end_holds_along`). A press that
  takes the focus away, on selectable words, ends no other. A press by assistive technology
  that moves the focus still goes through `change_focus`, which ends every hold.
- A wheel that moves anything ends the holds of the lists it reached. One that moves
  nothing ends only a `Refill` hold of a list that shows nothing, which it reached but
  could not move. A list at an end that it cannot pass keeps its own hold, as before. A
  wheel of no delta reaches nothing. GPUI reports a trackpad's momentum like any other
  wheel event, so a fling that is still coasting ends the hold too.

An `offset` is held only while it is at the end, which rows estimated too short can put
before the place that was asked for: each pass that measures rows goes there again, until
it is not at the end or the last row is mounted and every window is ready. From there the
anchor of the leading row keeps what the list shows. One that a list is told while it
[shows nothing](#lists-that-show-nothing) is held longer, as are an `index` and an `end`. An
offset that the list could reach only if its rows were 16 times as long as they are taken to
be (`Renderer::outruns_list`) stands for the end, as `scrollTo` with a huge number does: the
rows there are measured first, so the list gets there in as many frames as with `scrollToEnd`.

Where a request lands also decides whether a list with `stick_to_end` follows its end, and
each of these passes decides again. One that stopped short of the end is judged once more
when its rows have settled (`Renderer::judge_landed`): they may have turned out so much
shorter that it shows the end after all. A request told to a list that shows nothing lands
once that has rows, and the list keeps its edge until then.

A fixed list holds its target for the same reason when it is in a measured row: the first
phase of a pass can lay it out at the size its row had before the commit. Its hold ends
once every window is ready, whether or not the target is mounted.

`render_timing --list-scroll-only` runs the scroll-design shapes (index jumps on fixed,
measured and sticky lists up to 1M rows, mounted scrolling, append-then-end) and fails on
any bound, never on timing: tree visits per solve `2*ceil(log2 capacity)+5` fixed and
`3*ceil(log2 capacity)+5` measured (sticky adds one marker query and up to three
placements of at most six logical queries each); at most 3 sticky placements
(`STICKY_PLACEMENTS`); exactly one range post per windowed intent, none for mounted
lists; a hold settles within 16 continuation frames after its target mounts
(`HOLD_SETTLE_FRAMES`); every frame within 32 measurements and 512 admissions. The
runner's real-bundle test jumps through a List ref to row 500,000 of 1M and checks the
exact 10,000,000-point offset.

## Node-keyed hashing

The list commit path keys its tables with `dekto_core::NodeMap` / `NodeSet`
(`NodeIdState`): `RowIndex` positions, the renderer's `list_indices`, `lists.windowed`,
`lists.restores` and `lists.estimated`, a windowed list's `identities`, and the arena maps
(`dekto_core::tree::Tree` and `retained::nodes::Nodes` field `ids`). Keys stay random per
table because bundles choose node ids. std's SipHash is fast only when LLVM inlines it
into each lookup, which unrelated code can flip; `NodeIdState` hashes the one word with
straight-line code, so an O(n) rebuild costs the same either way. `rebuild_list_index`
looks up windowed state once per rebuild. Convert other node-keyed tables when a profile
shows them per row.

## Content coordinates

List content lengths, scroll maxima, offsets, anchors and wheel remainders use f64 logical
points without a separate 2^24-point content cap. The row count and per-row extent bounds
keep content below 2^50 points, including gaps and padding. Fixed, measured and windowed
rows subtract their logical offset before narrowing to f32 device coordinates; paint, hit
testing and accessibility consume those relative placements. Indicator ratios also stay
f64 until their viewport-relative geometry is narrowed. Ordinary ScrollView geometry keeps
its Taffy f32 content limit.

## Row growth

A row's percentage growth bound ([protocol](../../protocol.md#style-values)) starts from
its list's. A fixed list's row passes that growth to its subtree unchanged, since its
extent and cross size are declared and none of its own factors sizes it. A measured
list's row counts its own factors as any node does (`style::bounded_percentages`, the same
call its own layout makes), so its ratio, which derives its extent, multiplies its
subtree's growth; its overridden percentages and insets count too, conservatively.
`Lists::fixed` reads the mode from `Lists::estimated`, the mode the rows are laid out in.
A change of the axis, of the mode or of `windowed` releases the list's rows
(`release_former_children`); each takes its growth again when it is realized.

Any other change of a list's declaration leaves its rows as they are laid out
(`relays_rows`). A measured list would otherwise compute each row in view again, and only 32
of them in the first frame: the rows after those would be blank in it.

## Logical-row store

A windowed list's logical rows (`retained::list_logical`) are run-length chunks on the
leaves of one summary tree, with empty leaves between chunks (a packed-memory array). The
first measurement in a never-measured run densifies its 64-row window (`DENSE_ROWS`) by a
local rewrite of that chunk and its two neighbours. Only one small aligned window of
leaves moves to make room, so a measurement pass that opens k windows costs
O(k (64 + log² C)) amortized for C chunks, whatever C is. Cap eviction finds the first and
last evictable chunks through the tree and forgets them the same way. Two cases still
rebuild the whole store in O(C): a batch that opens at least C / 16 windows
(`MERGE_PASS_RATIO`), which is O(64k) anyway, and every commit with splices. A JS that
prepends on every commit therefore pays one O(C) pass per commit, never one per
measurement pass.

The 4 MiB per-list and 16 MiB per-surface caps (`LIST_REMEMBERED_BYTES`,
`SURFACE_REMEMBERED_BYTES`) bound real allocation. The charge is the heap of every Dense
chunk's rows (5 bytes a row, `DENSE_ROW_BYTES`) plus 112 bytes a leaf (`LEAF_BYTES`): a
64-byte `Option<Chunk>` slot and two 24-byte tree nodes. Leaves are counted as the
allocated capacity, but at least 8/3 per chunk (`RESERVED_LEAVES / RESERVED_PER`). That
floor is the hysteresis. A growth doubles the leaves at 3/4 full, which leaves 3/8 of them
full, so after a growth the floor already covers them and the charge does not jump.
Without the floor, one pass would forget a third of the remembered rows. A shrink only
lowers the charge. A 1M-row scroll-through plateaus under the list cap
(`a_million_row_scroll_through_plateaus_under_the_list_cap`).

## Anchor restore across a commit

Every commit edits the index in place: every range answer, every hide or unhide of a
mounted row, every estimate change and every splice. Before the edit, the anchor restore
reads everything it needs from the old rows: the old offset, the anchor row's old extent
and the old start of the fallback row. While the index is still unedited, `PendingEdits`
decides whether the anchor survives the commit's splices and stays visible, and otherwise
which row is the fallback. It reads the commit's splice map, its sorted collapse edits (in
rows after the splices) and the new estimate, in O((S + M)(log S + log C + 64)) for S
splices and M edits.

The fallback is the nearest old row after the anchor (else before it) that survives the
splices and will be positive. With no survivor, the list keeps its current offset, clamped
to `0 ..= max(0, total - viewport)` in the new content; an emptied list therefore lands at
0. Inserted rows never qualify. Splices and edits keep every survivor's remembered extent
and state, so the fallback is the nearer of two candidates:

- the nearest survivor that is positive under its old visibility and the new estimate and
  that no edit collapses. The search jumps over removed ranges and steps past rows the
  edits collapse;
- the nearest edit that unhides a survivor with a positive extent.

Each value comes from the same call on the same index that a restore over a copy would
make, so the offset is bit-identical to that restore. A seeded property test checks this
over 200 to 1M rows, with commits that mix inserts, removals and moves (including of the
anchor row) with collapse edits and estimate changes. Deriving the old start from the new
one minus the edits' summed deltas would not be bit-identical: f64 sums depend on the
summary tree's shape, which the edits change.

No commit copies the index; a renderer test counts copies across mounts, hides, an
estimate patch and splices.

The place that a commit restores is the one that the last frame showed. A list in a measured
row gets its new size only when that row is measured, and the first phase of the pass may
still lay it out at the old size, with rows that the commit has already edited. The old size
can cut the offset short, and no frame drew that. So until every measured row around the
list has its size (`Renderer::list_size_settled`), each layout starts again from the same
anchor (`Restore::placed`, `Windowed::held`). A movement in between, by the person or a
request, ends that. The place is spent in the layout that knows the size.

## Invariants

- Nothing waits on JS; range requests are coarse and leave the frame through `App::defer`
  ([workarounds §14](../workarounds.md#14-windowed-list-range-requests-leave-the-frame-through-appdefer)).
- Per surface frame at most 32 intrinsic computations; per list at most 512 admissions.
- Range requests are coarse: a viewport of travel makes one, as long as that only fills the
  reservoir. A list may come to rest anywhere, so this never holds back a request for a row of
  the layout window that the last one does not name (`Windowed::demand`). Such a request waits
  for half a viewport of travel or for the answer to the last one, and every request names
  half a viewport more than the layout window, so that neither a reversal nor rows that turn
  out shorter than estimated make a stream of them
  ([the rule](../../protocol.md#when-native-posts-list_range)). A list that stands still and
  lacks rows after an answer asks for twice as many as before (`widened`), so a long list whose
  rows all come out empty takes a request for each 450 rows or so, and not one for every few.
  That holds wherever the list was: while it shows nothing, its moves are no travel
  ([how](#lists-that-show-nothing)). A `dekto-js` test
  (`windowed_heap`) bounds the JS heap while a 100,000-row list scrolls; see
  [LIST-WINDOW](../../decisions/LIST-WINDOW.md).
- The list math (`retained::list_anchor`, `list_binding`, `list_index`, `list_logical`,
  `list_sticky`, with their test directories) names no GPUI item, so it is tested
  without a window; `pnpm check:repo` enforces it. Moving it into its own crate was
  priced and declined (R-GPUI-10): its `cfg(test)` counters would need a feature, and
  cross-crate inlining would change the list hot paths.

Stage IDs: SC2, SC5, SCROLL-DESIGN, LBP-4, GPUI-NODEHASH, LC-6, LC-12
