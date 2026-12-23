# Selectable Text

A Text with `selectable` set lets the user select and copy its flattened content, as an
`NSTextField` label with `selectable` does. Word and paragraph units are
`dekto_core::editing` (`word_at`, `paragraph_at`). Hit geometry and fragments are
`retained::text` (`TextHit`, `selection_rects_into`). The window's one selection, its
gestures and paint are `retained::selection` (`TextSelection`); drag autoscroll is
`retained::autoscroll`. The gesture unit, `retained::selection::Unit` (`of_clicks`, `range`,
`extend`), is shared with TextInput's double and triple clicks
([text input](text-input.md#words-and-paragraphs), txt-2); its `All` variant is TextInput's only. Keys and the Edit menu run in `dekto_gpui::application`
(`dispatch_key`, `menu_edit`, `Surface::run_selection_action`). Colours come from the
shared palette ([appearance](appearance.md#system-selection-colours)).

## Units

- `editing::word_at` uses TextInput's UAX #29 word segmentation and AppKit's colon split,
  and keeps whitespace and punctuation segments. It scans at most 4 KiB either side of the
  scalar-clamped offset, narrowed at LF; a longer word is cut at a scalar-safe window
  edge. At a boundary the following segment wins; at EOF the preceding one does.
- `editing::paragraph_at` reuses TextInput's LF searches, includes the trailing LF and is
  linear in the paragraph.
- Endpoints are grapheme boundaries of the owner's whole flattened content. An end inside
  a cluster (a CR LF split at the LF, the colon split before a combining mark, a window
  cut) widens to the cluster edge within another 4 KiB, else narrows towards the offset; a
  unit inside one longer cluster collapses to the offset. Each boundary test is constant
  time except regional-indicator parity. `TextSelection` debug-asserts the invariant
  whenever a press or move sets endpoints.

## Geometry

`TextHit::closest_boundary` (through `pointer_boundaries`) builds hard-line tops and byte
starts lazily on the first selection query; a lookup is then logarithmic, plus GPUI's
linear glyph lookup on one line (`WrappedLineLayout::closest_index_for_position`,
`LineLayout::x_for_index`, Zed `crates/gpui/src/text_system/line_layout.rs`). It shares
`row_shift` with press hits and TextInput's cluster-edge distance rule. Points above or
below clamp to the paragraph ends, horizontal overshoot to the row end, and a non-finite
point returns no hit. The end of a hard line ending in CR maps to before the CR, because
CR LF is one cluster and hard lines exclude the LF.

One expression places every row in fragments, hits and the paragraph's paint loop:
`row_top(line_top, line_height, row) = line_top + line_height * row`. At the row count it
is bit-identical to adding `WrappedLineLayout::size`'s height, so each hard line starts
exactly where the previous one ends. A hit picks the row by division, corrected by one
against `row_top`, and asks GPUI for the glyph at that row's centre.

`selection_rects_into` returns y-sorted, leaf-local rectangles at the snapped paint line
height, one per row; a row continuing across a soft wrap or LF fills to the leaf's right edge,
a row selected only up to its end (the last row, a row up to its wrap) is covered over its
text, as `NSTextView` with TextKit 2 draws it (txt-3), and an empty range yields none. A
fragment spans `row_top(row)..row_top(row + 1)`, one unit in the last place shorter when `top +
height` would round past the next top, so fragments never overlap at any scale. The walk makes
two full glyph-position lookups per hard line, skips lines before the range with one addition
each and stops at the range end, so wrapped rows never cause quadratic scans. Right-to-left
runs map logical ranges through `x_for_index`: a partial range inside a Hebrew run draws one
fragment between the two logical x positions, which may not match the visual extent.

## Gestures

A selectable paragraph records a hover region and defaults to the I-beam; explicit
cursors keep their precedence.

- A primary drag crosses spans. Double-click selects words and triple-click hard
  paragraphs including the LF; a unit drag keeps the origin unit in either direction.
- Double-click picks the word whose glyph contains the pointer, so the right half of a
  word's last letter selects that word; past a row's end it uses the row end. Single
  clicks and character drags use the nearest boundary.
- Shift-click in the same paragraph keeps the anchor and the unit, makes the anchor the
  gesture's origin and applies the unit at the press: after a double-click it extends by
  words. In another paragraph it starts fresh.
- Unlike `NSTextView` with TextKit 2, and unlike a TextInput since txt-3
  ([words and paragraphs](text-input.md#words-and-paragraphs)): a double-click past the end of
  a line that has text selects the line break rather than the line's last word, and a word drag
  or Shift-click takes in the whole word at the nearest boundary, so the near half of a
  one-character word (`:`, `,`, a space) joins where AppKit stops before it.
- Native press targets win, including inline spans and Pressable ancestors. A press on a
  pinned sticky header selects the header's text. Modal and popover occlusion applies
  first. How a selection press affects retained focus is in [focus](focus.md).
- A primary press elsewhere clears the selection; secondary and Control presses keep it.
  Release, a move without the button and `Surface::cancel_press` end a drag and keep its
  range. A clearing press inside a popover redraws: `retained::element` notifies before
  its popover branch.
- A first click on a window behind ([the first click](window.md#the-first-click), hue-13) in the
  Text that owns the selection, while no control has the focus, does nothing unless it is on
  the selection, and one on a place that takes no press keeps the selection. On another
  selectable Text it starts a selection. A press with Command alone held is no
  first click, and does there what it does in a key window (prs-1), but for one on a place that
  takes no press: it keeps the selection in a window behind (prs-2).
- A content change keeps it when everything up to its end is as it was, as when a reply
  grows at its end ([Changed content](#changed-content)); any other content change clears
  it at that commit. So does owner loss (hidden, detached, destroyed, turned into a span,
  no longer selectable, a windowed row JS unmounts). Font and colour restyles keep it.
- Gestures post no events and change neither the accessibility tree nor Tab order. The
  accessibility tree publishes a paragraph's whole text and never a selection in it, so
  kept and cleared selections publish the same.

A press reads the owner's exact leaf bounds and wrap width from the latest recorded text
op (one linear scan of that frame's ops per press), and each painted frame stores the op's
bounds and hit for drags, so paint and hits share one geometry. Rebuilding the origin from
the snapped border box is a device pixel off when an origin crosses zero at a half pixel.

## Changed content

After a rebuild of the owner, `TextSelection::follow` compares the old and new flattened
content up to the selection's end, whichever nested Text changed (txt-1).

- Equal bytes keep the range, the anchor, the gesture's unit and origin, a held drag and
  its autoscroll. A collapsed range is compared up to its offset. Text after the end may
  grow, shrink or be replaced, also when the end was the end of the text.
- Anything else clears, an insert before the selection too. A commit says what the text is
  now, not what moved, so a shifted range would be a guess, and a wrong one highlights
  and copies text nobody selected.
- Added text can join the last selected cluster: a combining mark, the rest of an emoji
  sequence, the LF of a CR LF. The end then moves past the joined cluster. Its glyph is
  highlighted whole and Copy writes it whole.
- A held drag's still pointer selects nothing more when text grows under it; its next move
  does. A move between the commit and its frame is read against the frame on screen, so
  `extend_to` brings the boundary it finds to a cluster edge of the new content, at most
  its end.
- The rule costs one comparison up to the end per rebuild of the owner that can change
  layout. Fragments are computed again once, with the new shaping, and stop at the end.

## Paint

The owner's `PaintOp::Text` draws the selection quads first, inside the op's content mask,
so the glyphs land on top. Other text ops pay one slot compare while a selection exists.
`TextSelection::paint` is `#[cold]` and `#[inline(never)]` so the replay loop does not
grow. The fill is the active colour while the selection is the key responder of the active
window (window active, surface holds GPUI focus, no retained focus target, the Text not behind an
open sheet: `Renderer::text_selection_color`), else the inactive colour, its alpha times the op's
opacity.

Fragments are cached in the box, keyed on the hit geometry (an `Rc`: new shaping,
alignment, line height or scale replaces it), the range, the leaf width and the scale. An
unchanged frame does a few compares and two binary searches against the clip and draws only
the rows that meet it, so a select-all of a 20,000-row paragraph in a ScrollView draws the
visible rows. Scrolling, sticky pinning and modal motion move the leaf, not the fragments.

## Keys and Edit menu

With no focused TextInput, `dispatch_key` maps a key-down through TextInput's `key_action`:

- Cmd+C (no Shift, Option, Control or Fn) writes `content[range]` across spans and LFs
  with `cx.write_to_clipboard(ClipboardItem::new_string(..))` and stops propagation. A
  collapsed or absent selection writes nothing and leaves the key unconsumed.
- Cmd+A (no Shift) selects the whole owner, ends any drag and stops propagation; a plain
  click's collapsed selection is enough, as in AppKit.
- The branch runs after the focused node's `key_down`, so a focused Pressable or a menu
  item still gets its keys. A menu consumes no platform-modified key, so Cmd+C under an
  open Menu copies. A focused input keeps both keys.

`edit_availability` stays the single Edit-menu rule. A focused input wins; without one it
returns `TextSelection { selected }`: Select All whenever there is an owner, Copy when the
range is not collapsed, Cut, Paste, Undo and Redo never. `menu_edit` resolves the target
when the item runs and shares `run_selection_action` with the keys; the alert-sheet gate
applies.

## Autoscroll

While a drag holds the primary button beyond the viewport (the padding box as last
painted, cut to the window) of a scroll ancestor that can still move that way, that
ancestor scrolls (`autoscroll::Trigger::Beyond`). The walk goes innermost first, up to
and including the nearest layer, and each axis goes to the first ancestor that can take
it.

- Speed is `GAIN` 10 pt/s per point of overshoot, clamped to `MIN_SPEED` 40 and
  `MAX_SPEED` 2,400 pt/s, times the executor time since the previous frame (at most
  `MAX_STEP` 100 ms, none on the first frame), applied in prepaint before layout.
- Paint requests the next frame while active, and `TextSelection::paint` moves the head to
  the boundary under the still pointer against the geometry it just painted.
- Offsets change through `ScrollState::consume`, as a wheel does, so windowed lists post
  range requests through `windowed_scrolled`. Nothing goes to JS.
- It stops on release, a move without the button, `cancel_press`, Select All, the pointer
  returning inside, no ancestor able to move further, or the selection clearing.

## Costs

- A selectable Text costs the core tree what a plain one does; core's `Props`,
  `PropsPatch`, `Op` and `NodeChange` stay 64, 120, 128 and 32 bytes
  (`dekto-core/tests/integration/selectable.rs` `storage_caps_remain_unchanged`).
- `NodeState` stays 200 bytes (test assertions); `ParagraphState` is 184 and
  `TextSelection` 176 in production (compile-time assertions).
- A frame without an autoscrolling drag pays two branches and reads no clock.
- A shown, unchanged selection allocates nothing in Dekto. Each draw adds GPUI's costs
  only: the Copy and Select All items each register an action listener per frame in
  `Surface::edit_items`, which GPUI boxes (Zed `crates/gpui/src/elements/div.rs:485`) and
  wraps in an `Rc` (`crates/gpui/src/window.rs:7192`), 4 allocations; and more than 20
  quads cost one driftsort scratch allocation in `Scene::finish`
  (`crates/gpui/src/scene.rs:153`), selection or not. `tests/memory.rs` `selection_frames`
  asserts these exact counts over the unselected baseline. Zero needs a different Edit-menu
  registration.

## Invariants

- At most one selection per window; nothing about it is stored per node.
- Unit lookups are bounded by the 4 KiB windows; geometry is never quadratic in rows.
- Paint and hits use one recorded geometry.
- Selection and autoscroll never call into JS or wait on it.
- A selection's endpoints are grapheme boundaries of the owner's current content, after
  every commit.

Stage IDs: SEL-S1, SEL-S2, SEL-S3, SEL-S4, SEL-S5, SEL-S6, SEL-FIX, SEL-ALLOC, hue-13, prs-2, txt-3
