# Tooltip

A node declares a tooltip with `accessibility.tooltip` (at most 4096 bytes). Rust owns
everything else: ownership under the pointer, the show delay and warmth, the box's
shaping, placement and paint, and its accessibility. The code is
`crates/dekto-gpui/src/retained/interaction.rs` (`Tooltip`, `move_tooltip`,
`hide_tooltip`, `tooltip_due`, `retarget_tooltip`), `retained/tooltip.rs` (shaping,
`layout_box`, `paint_tooltip`) and the accessibility rules in `retained/a11y.rs`
`describe`.

## Ownership

A tooltip declaration gives a node hover-only interest (`Interest::tooltip`) on any
kind: plain Views, Images, Text and TextInput. It never adds press interest. Inline
spans are excluded. The owner is the nearest ancestor of the hover target, itself
included, with tooltip interest (`Renderer::resolve_tooltip_owner`), resolved when the
hover target changes or a declaration in the current chain changes. A tooltip
declaration change leaves the renderer's accessibility-only fast path
(`accessibility_only`) so the interest is refreshed. Losing a hidden, detached or
closed-layer owner invalidates hover resolution, so restoring it in another batch before
a frame still lets the next real move start a cold wait.

Hover goes through the hit index. An open modal or the topmost blocking popover hides a
shown background tooltip on the next frame and suppresses later background moves, while
an item inside the layer can show its own after the cold delay. A fading modal blocks
the background until its exit deadline. A pinned list header owns the hover above the
row it occludes. A passive popover occludes what is under it (see
[popover](popover.md#hit-occlusion)).

## Timing

The surface keeps tooltip state behind `Option<Box<Tooltip>>`; nothing is allocated and
no timer exists before the first owner. The delay is 500 ms (`TOOLTIP_DELAY`).

- A real pointer move over an owner starts a 500 ms wait. A replay at the same position
  does nothing (the surface's move filter, see [menu](menu.md#pointer)).
- When the wait ends (`Renderer::tooltip_due`) with the same owner, no button held and
  an active window, the tooltip shows at the pointer's position, which is then frozen.
- While a tooltip is shown, moving to another owner switches immediately. Leaving a
  shown owner keeps the tooltip warm for strictly less than 500 ms, so a new owner
  within that time shows at once.
- Rehover (layout or scroll moving content under a resting pointer) can hide a tooltip
  but never starts a wait or shows one. Losing the owner on a commit or rehover hides it
  cold. Changing the shown owner's text keeps the shown point.
- A press of any button, a wheel scroll, a key-down, window deactivation, the pointer
  leaving the window, the start of a file drag over the window and a presented alert
  sheet clear warmth and cancel the wait. A press also suppresses that owner until
  ownership changes; window exit counts as leaving it. Held buttons and inactive windows
  prevent showing.

One surface task, separate from the modal exit task so tooltip dismissal stays
independent of layer exit lifetimes, uses `BackgroundExecutor::now` and `timer`.
Replacing or clearing the deadline drops the old task. Headless `advance_clock(ms)` and
`tooltip()` expose deterministic timing and the shown owner and text to tests.

## Box

| Property   | Light                                      | Dark                  |
| ---------- | ------------------------------------------ | --------------------- |
| Text ink   | grey 70, opaque                            | grey 233, opaque      |
| Background | grey 233                                   | grey 39               |
| Border     | 1 pt, HSL lightness 0.75 (191)             | 1 pt, white at 25/255 |
| Font       | 11 pt, default family                      | same                  |
| Padding    | 3 pt vertical, 8 pt horizontal             | same                  |
| Radius     | 4 pt, no shadow                            | same                  |
| Wrap width | 300 pt                                     | same                  |
| Rows       | at most 20, hard and wrapped lines counted | same                  |

The palette follows the window's appearance: Dark and Vibrant Dark take the Dark
column, Light and Vibrant Light the Light one (`tooltip::Palette`). The surface records
it with the selection colours, on the appearance observer and at install, never in
render, layout or paint (`Renderer::set_tooltip_appearance`), and redraws when it
changed, so a shown tooltip changes colour in the next frame. The palette is one byte in
`SelectionLook`'s tail padding, so neither it nor the renderer grows and no field the
paint loop reads moves.

The Dark values come from an offscreen probe (DARK-1): an `NSVisualEffectView` of the
`.toolTip` material under `darkAqua`, blended within a window over the Dark window colour
30, draws 39 (the same probe reads the `.popover` material as Popover's 36, and 27 over
black). The probe draws no border, so the border is `NSColor.separatorColor` in Dark,
white at 25/255, the package's Dark separator.

The Dark ink is what a real Dark NSToolTip draws on screen (desk-4, macOS 26.5, 2x): its
glyph stems are flat at exactly 233, on 1,067 pixels. Dekto draws an opaque grey 233
(contrast 12.3:1 on the 39 fill). `toolTipTextColor` under `darkAqua` is white at
216/255, the Dark `labelColor`, which gave Dekto 222 on the fill and an ink mass 0.94
times AppKit's. As in Light, the opaque value is exact where a white at alpha would
carry rounding.

The Light ink is what a real NSToolTip draws on screen (desk-3, macOS 26.5, 2x): its
glyph stems are flat at exactly 70 on the 233 fill, on 682 pixels, so that is the ink
itself, not the anti-aliased edge of a thin glyph. Dekto draws an opaque grey 70, which
lands on the same 70 (contrast 7.8:1). `toolTipTextColor` under `aqua` is black at
216/255 (look-2's headless NSColor probe), but NSToolTip does not draw with it: that
colour gave Dekto 36 on the fill and visibly heavier text. Black at about 178/255 would
composite to the same 70 over the opaque fill; the opaque grey is exact without alpha
rounding.

The Light fill, the font and the size come from a real NSToolTip captured on screen
beside Dekto's (desk-1, macOS 26.5, 2x). Its Light fill is an opaque 233, also in a
capture of the tooltip window alone (the offscreen probe drew the same 233), and its rim
is 191, as Dekto's. Its font is `NSFont.toolTipsFont(ofSize: 0)`, 11 pt (a headless
probe), and its box for "Tooltip text Hamburgefonstiv" is 165×19 pt, rim included, where
Dekto's 12 pt box was 180×23. At 11 pt with 3 pt vertical padding a one-line box is
19 pt tall (a 13 pt line on whole device pixels at 1x and 2x). Not changed, and
recorded: the Light rim's outer 217 pixel, and the Dark rim (AppKit: a 15 outer line and a 71 inner
highlight, against Dekto's 60 over 39), since one 1 pt line cannot draw two tones. The
Dark fill matches within one level (AppKit 38 over the 30 window). Size is the shaped
text plus padding, rounded up
to device pixels and clamped to the window; text that still overflows is clipped to the
box.

Shaping uses `WindowTextSystem::shape_text` with wrap width 300 and `line_clamp` 20.
Pinned GPUI accumulates wrap boundaries across hard lines when it applies `line_clamp`,
but still shapes and returns every `\n`-separated line
(`crates/gpui/src/text_system.rs:728-791`), so a 4,000-newline tooltip would shape
4,001 lines. The drawn copy therefore ends before the 20th `\n` (`drawn_copy`), and
`Shaped::new` keeps only lines that start within the first 20 rows, counting each hard
line's own row. Accessibility still publishes the full text.

## Shaping memo

The shown phase owns the memo, so every way out of `Shown` drops it. The key is the
owner, the text allocation's address and length, the display scale and the palette,
whose ink the shaped lines carry; unchanged frames
compare only the key and allocate nothing. A commit that changes the shown owner's text
only marks the memo stale (`retarget_tooltip`; see [TIP-T3](../../decisions/TIP-T3.md)
for why it does not drop it). A freed allocation can come back at the same address, so
the next paint compares a stale or re-keyed memo's stored content (the full bounded
text) once. Equal content refreshes the key and reuses the shaping, so a label-only
patch reshapes nothing. A shown tooltip is shaped once per showing, text change,
scale change and palette change. A shaping failure stores an empty memo: nothing is drawn, and it is not
retried while the same tooltip stays shown.

## Placement and paint

Placement is `popover::place` (see [popover](popover.md#placement)) with a zero-size
anchor at the frozen show point, side bottom, align start and offset 18 pt (clearing the
arrow cursor). The origin rounds to device pixels; a zero-area box draws nothing.

`Renderer::paint` calls `paint_tooltip` right after `emit` returns, once `rehover` has
settled ownership. It draws the box quad and then the memo's lines after every root
child and layer, under the window's content mask only (the text also under the box),
never under a node clip. The tooltip is not a `PaintOp`, so `emit` and the op list are
the same code whether or not one is shown (see [TIP-T3](../../decisions/TIP-T3.md)). It
records no hit region (a point inside the box hits what is below), takes no focus and is
not a node.

## Accessibility

A declared tooltip reaches assistive technology on the node that declares it.
AccessKit's `tooltip` property is never set, and no Tooltip-role node is published.

- `describe` applies the accname `title` fallback. A node is named by its tooltip when
  it has no declared label, is not Label-role and has no content. Content is a
  paragraph's text, an unrealized row's subtree summary, the derived name of a Switch or
  Heading, or, for any other realized node, a non-empty content-only summary
  (`lists::Scope::Content`, with the unlabelled-header rules: at most 512 nodes and
  4096 bytes, nested controls skipped). A TextInput's live value is not content.
- Every other node gets the tooltip as its description unless a declared hint wins. A
  node named by its tooltip keeps a declared hint as its description and never repeats
  the tooltip. A Text keeps its visible text as its value. A button with text content
  still publishes no name of its own (the consumer names it from its children).
- Without a declared role, a View with a tooltip publishes as a Group and an Image as an
  Image, as with a label. Accessibility-hidden nodes publish nothing, tooltip included.
- At the pins, macOS reads the consumer's name as `AXTitle` (accesskit_macos 0.26.3
  `node.rs:306-313` and `509-516`; the adapter implements no `accessibilityLabel`, so
  the name is never `AXDescription`) and the description as `AXHelp` (`node.rs:315-317`
  and `518-524`). The consumer's `label()` is the node's own label, or for Button,
  CheckBox, DefaultButton, Link, the menu-item roles and RadioButton the labels of its
  Label and Image children (accesskit_consumer 0.38.0 `node.rs:693-725` and `731-777`).
- The content test runs only for published, unlabelled, non-Label nodes with a tooltip
  and no text of their own. Its result is cached per tree revision in `ContentNames`,
  the map heading names use, so scroll, focus and hover frames do not walk the subtree
  again. `Renderer::apply` marks the snapshot dirty for every live change
  (`a_tooltip_only_patch_rebuilds_the_cached_snapshot`).

## Invariants

- No tooltip transition posts an event, enters JS or adds per-frame JS.
- A frame with no tooltip state costs one `Option` test in paint. Frames that keep a
  tooltip shown allocate exactly what the same frames allocated before it showed
  (`tests/memory.rs` `tooltip_frames`).
- A tooltip declaration costs the same core memory as a hint of the same length, at most
  100 bytes per row including its text (`tooltip_declaration_memory`). A windowed list
  retains only the declarations of its mounted rows, at 10,000 and 1,000,000 logical
  rows (`windowed_tooltip_memory`).
- Replacing a windowed list's mounted rows destroys an owner and hides its tooltip
  without pointer input.

Stage IDs: TIP-T2, TIP-T3, TIP-T3R2, TIP-T4, TIP-T5, TIP-FIX, MENU-FIX, DARK-1
