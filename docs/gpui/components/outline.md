# Outline

An outline is a `List` with `outline: true` whose rows declare level, expandability
and expansion (`dekto_core::OutlineRow`). JS owns rows and expansion. Native draws the
indent and disclosure triangles, turns keys, presses and accessibility actions into
ordered `disclosure` intents, and never changes rows or expansion itself. Declarations
are cached in `dekto_gpui::retained::outline` (`OutlineRows`, `press_disclosure`);
chrome is `retained::paint::native::record_disclosure` and
`retained::layout::outline_gutter_style`; accessibility is in `retained::a11y::lists`
and `retained::a11y::actions`. Selection is the List's
([list selection](list-selection.md)).

## Intents

Each intent is one ordered `disclosure` event: `expand` or `collapse`, `recursive`,
`input` (`keyboard`, `pointer`, `accessibility`), the current `rows_revision` and the
row's logical index, posted by `Renderer::post_disclosure` through the focus event
buffer in order with selection snapshots. JS may lag, so receivers discard intents for
an obsolete `rows_revision`. Native never flips a triangle before JS commits.

## Keyboard

While the outline List View itself has focus, Right and Left post intents for the
cursor row; Option sets `recursive`, and Command, Shift, Control or Function suppress
it. Up/Down, Shift navigation, Cmd+A, Enter and double-click keep their list meaning.
A focused embedded input, slider, selectable Text or button keeps its keys, and
inactive windows, blocking scopes, menus and a held reorder win. Each key-down repeat
posts one intent; key-up posts none. Keys still reach the application route.

No cursor posts nothing. A declared leaf suppresses Right; a collapsed level-one row
suppresses plain Left, but Option-Left still requests a recursive collapse, since
hidden descendants can stay expanded. A placeholder or undeclared wrapper has unknown
structure and posts either direction.

## Gutter

Every mounted row gets a native leading gutter of `(level − 1) × INDENT + MARKER`
(`(level − 1) × 16 + 20` points) before its declared padding, added by `layout_row`
to the row island's style from props it already reads, so drawn indent and hits never
disagree. Leaves reserve the 20-point marker column so their content aligns with
branches. The gutter is device-rounded and saturates at the row width. A level patch
restyles only that row. Placeholders get none. These are Dekto's dimensions, not
measured AppKit ones; RTL is unsupported.

## Disclosure triangle

An expandable row (`Interest::outline`, inside the `native` mask) queues
`Visit::Disclosure`, which pops after its subtree. `record_disclosure` reads the row's
stamped bounds, committed declaration and rows revision and records:

- a `CHEVRON` (8-point) chevron with `CHEVRON_STROKE` (1.5-point) arms, centred on the
  device pixel nearest the centre of the 20-point by row-height slot, right when
  collapsed and down when expanded: four triangles via `Path::push_triangle`
  (`crates/gpui/src/scene.rs:803`, `:876`), so nothing tessellates. Under the row's clip
  in `secondaryLabelColor`, or `alternateSelectedControlTextColor` on an emphasized
  selected row, times the row's opacity. No rotation animation.
- a `Role::Disclosure` hit region over the slot plus a
  `PaintedDisclosure {row, rows_revision, expanded}`. It neither occludes nor takes
  ordinary presses; hover and context menus pass through to the row, and later modal
  and sheet barriers still block it.

The triangle publishes no accessibility node.

## Pointer

`press_disclosure` runs after `press_divider` and before `press`. When the topmost
region is a slot, the slot takes the press: no press marks, input, text, slider,
selection, reorder or drag arm, and no double-click `row_action`. It revalidates: the
row is live, a direct row of a shown outline list in the focus scope, still expandable
with the painted expansion, and the list still has the painted revision. Then it
focuses the list (`pointer_focus`) and posts the opposite of the painted state with
`recursive` = Option and `input: pointer`, keeping selection, anchor and cursor. Each
press of a double-click posts. A stale slot takes the press and does nothing. Over a
slot the cursor is the arrow (`Interaction::over_disclosure`, kept by `pointer_moved`
and `rehover`).

## Accessibility

An outline list publishes `Tree` instead of `ListBox` unless it declares a role, and
its rows `TreeItem` instead of `ListItem`; core rejects row metadata on outlines. The
consumer treats Tree as a selectable container and TreeItem as an item
(`accesskit_consumer-0.38.0/src/node.rs:935`, `:913`), so list selection semantics carry
over. macOS maps them to AXOutline and AXRow/AXOutlineRow
(`accesskit_macos-0.26.3/src/node.rs:174`, `:50`, `:281`).

A mounted declared row publishes `level` (one-based, `Node::set_level`,
`accesskit-0.24.1/src/lib.rs:1999`); an expandable one also `expanded`
(`Node::set_expanded`, `lib.rs:2122`). A leaf's `expanded` is absent, since `false`
means a collapsed branch. These replace a declared `accessibilityState.expanded`.
Placeholders and undeclared wrappers publish neither; placeholders stay busy.
Structure never goes into the label.

Expandable rows take `Action::Expand` and `Action::Collapse` (`lib.rs:296-297`). A
request revalidates like every action (live, shown, in scope, not hidden, a direct
outline row, still expandable, inside the row space) and posts `recursive: false`,
`input: accessibility` whatever the declared state, because the declaration can lag a
disclosure JS already applied. Leaves, undeclared wrappers, placeholders, the list and
stale targets do nothing, and a row that changes from branch to leaf stops taking
disclosure at once. Neither action moves focus or selection. The consumer's
`supports_expand_collapse` is true even for leaves
(`accesskit_consumer-0.38.0/src/node.rs:644`); the actions refuse them.

Outlines cost one hash lookup per published row per snapshot. Gap: the pinned macOS
adapter maps no expanded state, level, disclosure relations or Expand/Collapse
selectors, so VoiceOver sees none of this until accesskit_macos is patched.

## Scroll anchor after a collapse

When a commit removes an outline list's anchor row, the fallback is the nearest
positive surviving row before it (the collapsed branch, or the row before a deleted
subtree), kept at its old screen start if that was in view and otherwise pinned to the
leading edge, so the user still sees the branch. The generic fallback
([list](list.md)) would land a 100,000-row collapse 100,000 rows away; it still applies
when nothing before the anchor survives, to plain lists and to surviving or hidden
anchors. A windowed move is a removal plus an insertion, so a moved anchor counts as
removed. `list_anchor::Shape::Outline` carries this into both restores
(`restore_edited` and the identity restore); the walk only reverses side order.

## Invariants

- Declarations are keyed by mounted wrapper identity and updated only for affected
  entries: creation, destruction and core's `NodeChange::outline_row()` bit, which
  triggers a re-read. Plain creates cause zero outline reads. Keys map the cursor
  through core's mounted runs (at most `MAX_LIST_RUNS`, 16). Storage is O(mounted
  declarations).
- The per-node loop gains no branch or call. Without declarations `outline_rows` is
  `None`, the press and hover hooks return at once, and nothing is recorded.
- `render_timing -- --outline-only` fails unless a level-2 label starts after the
  gutter. Tests: `tests::outline`, `tests::outline_chrome`, `tests::outline_a11y`.

Stage IDs: O-N1, O-N2, O-A1, O-Q1b
