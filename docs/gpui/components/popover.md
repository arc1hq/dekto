# Popover layer

A popover is a root child that declares `layer.popover`: an anchor (a node or a window
point), a side, an alignment, an offset, `match_width`, a `navigation` mode (`"menu"`,
`"tab"` or `"none"`) and an optional `initial_focus`. Rust places it, blocks or passes
input around it, scopes focus and Escape to it, and publishes it to accessibility.
Native code lives in `crates/dekto-gpui/src/retained/popover.rs` (validity, placement,
passive dismissal), `retained/paint/layers.rs` `place_popover`, `retained/hit.rs` (dismiss, box
and passive regions), `retained/focus.rs` (scope and initial focus) and
`retained/a11y/popovers.rs`. The JS components are `Popover`
(`packages/dekto/src/popover.ts`), [Menu](menu.md), [Picker](picker.md) and
[ComboBox](combobox.md). All of them share `usePopoverLayer` and `withAnchor` in
`packages/dekto/src/menu.ts`.

## Layout

A popover stays a direct root child and paints among the root's layers in mount order.
It uses content-sized absolute Taffy layout: auto insets, zero margins and neutral
flex-item fields. Its declared size and min/max apply, with maximum dimensions capped to
the window. With side `top` or `bottom` and `match_width`, the minimum width is the
anchor's latest painted width (`popover::anchor_width`); a point anchor has no width. A
change of the anchor's painted width or of the window cap restyles the popover
(`Renderer::prepare_popover_layout`) and schedules one native continuation frame,
including for widths painted after layout in the current frame.

## Anchor validity

Validity is decided natively after every applied batch (`Renderer::validate_popovers`,
`popover::valid_anchor`), after a divider drag collapses or restores a split pane, and
after a toolbar bar's overflow decision conceals or reveals members
(`Renderer::after_native_concealment`), with no commit. A point anchor is always valid. A node anchor is invalid when
it is:

- missing or detached;
- under another root, or the root itself;
- the popover itself or inside its subtree;
- hidden, or inside a hidden subtree;
- inside a closed modal or a closed sheet (`layer_closed`), at once at apply, even while
  the modal's exit fade still paints;
- inside a collapsed split pane or an overflowed toolbar member, or a bar's concealed » (`NodeRef::natively_concealed`);
- inside the same or a later popover layer, or inside an earlier popover that is itself
  invalid (`Renderer::anchor_layer_valid`).

Each anchor takes at most 256 parent steps, with a constant-time lookup into a
layer-order map built once per commit, and no sibling scans. Popovers are validated in
layer order, so invalidity propagates forward without recursive anchor walks. Two
popovers anchored inside each other are both invalid; a later submenu anchored inside an
earlier valid menu stays valid and still matches its width.

A popover posts one `request_close` when it is mounted invalid and on each
valid-to-invalid transition. A popover anchored to a toolbar bar's » also gets one when
a native overflow decision changes that bar's concealed set while the » stays shown
([toolbar](toolbar.md#overflow)); `Toolbar`'s » menu, an `AnchoredMenu` on the », closes
on it. Making the anchor valid again (for example reopening the
modal, or dragging its collapsed pane back out) re-arms the transition. An invalid popover and its descendants paint nothing,
record no hits, block nothing and stop scheduling width continuations.

## Placement

`popover::placement` is the one placement that paint (`place_popover`) and accessibility
(`Snapshot::queue_layer` through `Renderer::popover_placement`) both use, so the two
cannot drift. It returns `None` exactly where paint draws nothing (`popover::drawn`): an
invalid, hidden or natively dismissed popover, or a node anchor that has never painted.
Such a popover skips the frame.

The arithmetic is `popover::place`, which mirrors pinned GPUI
`crates/gpui/src/elements/anchored.rs:186-285`:

1. Put the box on the preferred side with the declared alignment and offset.
2. Compare overflow along the side's axis. Flip to the opposite side only for a strict
   improvement.
3. Snap: shift left by any right overflow, then clamp to the left edge; shift up by any
   bottom overflow, then clamp to the top edge. A box larger than the window therefore
   aligns to the window's top and left.

The translation is rounded to whole device pixels and applied once, to the layer's walk
input. Every descendant places itself relative to its parent, so painted bounds, input
geometry, descendant hits and published bounds all share it. A node anchor reads its
latest `Painted` border box, including content painted earlier in the current frame, so
an anchor in a later layer can lag one frame. The [tooltip](tooltip.md) uses the same
`popover::place`.

## Blocking and light dismissal

The topmost blocking layer is the last root child, in paint order, that is not hidden
and is an open modal, an open sheet, or a valid, undismissed popover whose navigation is
not `"none"` (`Renderer::validate_popovers`). Invalid and passive popovers never block.
The same identity scopes native focus eligibility, the cancel key and accessibility
background omission.

Only the topmost blocking popover records, before its descendants, a full-window dismiss
region (`HitIndex::dismiss_popover`) and a placed-box region (`HitIndex::popover_box`).
The dismiss region also raises the wheel floor, so ScrollViews and Lists below do not
scroll; the box region keeps the popover's padding from resolving to the dismiss region.
A valid anchor that has never painted still records the full-window region, even though
its box cannot be placed yet. Hover outside clears the background hover chain and shows
the arrow cursor.

Pointer-down runs `Renderer::consume_layer_press` before composition, focus, caret,
slider or pressed-state handling. Any mouse button down on the dismiss region queues one
`request_close` and consumes the press, so its release activates neither the trigger nor
the background. A primary press that light-dismisses may still go on to claim a window
drag, as a transient NSPopover allows (see [window](window.md)). A press on the
popover's padding is consumed without closing. Non-left presses elsewhere keep their
ordinary behaviour.

The cancel key (Escape, or Command+period; no Control, Option or Fn; not a repeat) posts
`request_close` to the topmost blocking layer only (`layer_cancel`). Window deactivation
requests close only when that layer is a popover; repeated inactive notifications post
nothing more.

### Committed scope

The element records the blocking layer each completed paint represented
(`popover::Layers::painted_blocking`). When a commit, or a divider drag that collapses or
restores a pane, has changed the topmost blocking layer since the last paint, pointer-down
and its release are consumed whole before any other handling; no light dismissal is
guessed from stale geometry. A divider drag's own release still ends the drag. Surface
release also checks the current scope, so a background press begun before a popover or
modal opened cannot activate through it. Keys need no such guard; see
[MENU-FIX2](../../decisions/MENU-FIX2.md).

## Focus

`navigation` selects the focus model. `"tab"` is modal initialization: initial focus
goes to the first Tab stop inside the layer (the layer itself if it is focusable) and
Tab wraps inside it. `"menu"` gives menu initial focus and arrow navigation (see
[menu](menu.md)). `"none"` is passive (below). Both blocking modes reuse the blocking
scope's return chain, including for a menu opened above a dialog, and focus returns to
the restored target when the layer goes.

## Passive popovers

A popover with `navigation: "none"` leaves the page, or the earlier blocking layer, in
charge of focus, the cancel key and accessibility scope. Its content receives pointer
hits, but it records no full-window region and no wheel floor. Primary presses inside it
preserve focus and focus-visible and still commit composition; pointer focus does not
enter it (`Renderer::passive_at`). Tab and focus-group entry skip its subtree, and menu
navigation never enters it.

Any button press outside the placed box and outside the anchor's subtree requests close
once and continues to the target below (`Renderer::passive_outside_press`). Window
deactivation dismisses every drawn passive popover (`Renderer::dismiss_drawn_passives`).
Native dismissal is sticky (`popover::State::dismissed`): a dismissed popover paints
nothing, records no hits and publishes nothing until the layer leaves the root, even
across commits. JS owns removal; to reopen, mount a new node. ComboBox keys its layer by
a close counter for this reason.

### Hit occlusion

`place_popover` records a shown passive popover's snapped placed box with
`HitIndex::passive_popover_box`, right before the popover's own visit. It is an ordinary
occluding region (`Role::Plain`, no press) whose node is the popover, above everything
painted before it and below the popover's content and later layers. The reasons for this
shape are in [POP-HIT](../../decisions/POP-HIT.md). The region adds at most
`LARGE_CELLS` (64) hit-grid entries, or one entry in the hit index's large list
(`retained::hit`).

- Hover, cursor, tooltip owner, file-drop target, and the press, slider, stepper and
  divider steps resolve to the popover or to a region inside it, never to a node
  beneath. Press-down marks nothing beneath, context-menu presses stop at the box, and a
  window-drag claim walks from the popover, meets its layer and claims nothing.
- A row with no region of its own resolves through `scroll_chain` to its list. The
  popover encloses the list, so `Renderer::list_press_target` accepts it, and hover
  highlight, press and release work over a row that lies above an input or a button.
- It is not `Role::PopoverBox`: `consume_layer_press` consumes no press on it, light
  dismissal still uses painted geometry, and it creates no focus scope.
- The box records a `WheelBarrier` (its bounds and the number of scroll containers
  recorded before it). Wheel input inside the box whose topmost container was painted
  before the box gets an empty chain; the popover's own list is painted after the box
  and still scrolls.
- A passive popover painted above a blocking popover lies above that popover's dismiss
  region, so a press on it does not light-dismiss the blocking one. A newer modal or
  blocking popover painted later lies above the passive box.

Cost is one region and one barrier per shown passive popover per frame, both on the cold
`place_popover` path. Without one the barrier vector stays empty and `scroll_chain`'s
extra check is one empty-slice test per wheel event. Known gap: overlay scroll-indicator
hover strips (`Indicators::hover`) test raw geometry, so a page indicator under the
popover stays held visible while the pointer is over the popover. This is visual only.

## Accessibility

A `"menu"` layer publishes `Menu` and a `"tab"` layer `Dialog` (`semantic_role`). A
passive layer has no role of its own: it publishes as the ordinary View it is,
transparent, or a `Group` when labelled. Neither popover role carries the modal flag,
which stays modal-only; a menu is not a dialog, and a `"tab"` popover does not make the
window modal. A declared role wins, and the declared label is the name.

The published box is `popover::placement`'s, the same as paint's. Where `placement` is
`None`, the popover publishes no node and no subtree, because publishing items without
bounds would put controls in front of VoiceOver that are not on screen. An invalid
popover is not the topmost blocking layer, so the page publishes as usual. A valid
popover whose anchor never painted is still topmost and still blocks paint and hits, so
the page stays unpublished too, which matches what a sighted pointer user gets: nothing
drawn and a page that does not respond.

While any layer blocks, `queue_children` queues only the topmost blocking layer and the
layers after it. The trigger is not published while its menu is open, and a dialog under
a menu comes back when the menu closes.

A change of topmost layer sets `a11y_dirty`. A placed box depends on the anchor's latest
painted box, which can move with no commit (an anchor inside a sliding modal), so the
cache keeps one `PlacedPopover` (ID, parent origin, placed box) per popover the last
build visited. A quiet frame recomputes each in O(1) and rebuilds only when one differs;
with no popovers this costs nothing. Prepaint builds the snapshot against the previous
paint's anchor box, and each build leaves a `Validated` marker (viewport and scale). The
paint that follows takes it and re-places each recorded popover against the boxes it has
just drawn (`Renderer::a11y_popover_moved`). If any differs, it marks the cache dirty
and requests one animation frame, whose build publishes the painted box. A quiet frame
asks for nothing. A paint with no build since the last paint (assistive technology off)
has no marker, so stale records never request frames.

## Popover component

`Popover` (`packages/dekto/src/popover.ts`) is a JS-only wrapper over the layer. It
takes Menu's layer props (`anchor`, `visible`, `placement`, `offset`,
`matchAnchorWidth`, `onRequestClose`, `style`, `accessibilityLabel`; see
[menu](menu.md#menu-component)) and arbitrary children. It declares `navigation: "tab"`,
so native gives it the Dialog role, modal initial focus and Tab wrapping; the layer View
is not focusable, so initial focus lands on its first control. Only an open popover
mounts its layer. JS owns closing: `request_close` (cancel key, outside press,
deactivation, lost anchor) only calls `onRequestClose`, and the popover stays open until
`visible` is false. Errors name the component (`Popover placement must be …`), because
each component emits its own host type. A Popover inside an open Popover anchors inside
the outer layer and is appended after it when it opens in a later commit, so it is
valid.

The default box has a 1 pt border, radius 8 and padding 12. Fill and border are pairs, so
native turns an open popover without JS. The fill is white (255) in
Light and `#373737` (55) in Dark, from macOS 27.2 (POPUP-DARK). A probe app captured a real
NSPopover in Dark over the 30 window at 2x: panel 55 (54 at the sides), an NSTextField's
fill 27 with a 1 px edge of 68, label ink 235, secondary 179, disabled 120, a push
button's face 80 and a slider's track 90. On Dekto's 55 panel a text field's opaque 30
fill sits darker than the panel, as AppKit's 27 does (checked by
`examples/gallery/src/text-ink.test.tsx`). Buttons and slider tracks are translucent
white, so they lift off the panel on their own. macOS 26.5 drew the panel 25, darker than
the window (desk-1).

The border is `#c6c6c8` in Light, as Menu's and Picker's, and `#575757` (87) in Dark, the
same as Dark Menu's. That rim is desk-1's macOS 26.5 reading: a 1 px outer line of 4
inside which 1 pt reads 91 and 83 on every side, drawn as one opaque 1 pt. On macOS 27.2
the NSPopover has no side rim, and a 1.5 pt highlight (116, 90, 67) at the top and
bottom fades into the panel. One border colour cannot draw that, so keeping 87, a little
lighter than the panel, is a choice. Unset text takes the native label ink, about 9:1
on the Dark panel. A `backgroundColor` or `borderColor` in `style` applies in both
appearances.

The box also has NSPopover's drop shadow, black at 0.22 with a 7 pt blur, 3.5 pt down, in
both appearances (POPUP-SHADOW; see [Menu](menu.md#appearance) for the measurement and
the shared definition). It paints outside the box, changes no layout, placement or hit
test, and is cut only by the window's edge. A nested popover's box casts its own. `style`
merges over it key by key: `shadowOpacity: 0` removes it, and `shadowRadius`,
`shadowOffset` or `shadowColor` alone change only that part.

## Invariants

- No popover behaviour waits on JS: placement, validity, blocking, dismissal requests,
  focus and publication are native. JS only mounts, patches and removes the layer.
- Placement and validation add no per-node paint work. Layer queue partitioning and
  placement are cold helpers that run only when popovers exist.
- At most one `request_close` per popover per valid-to-invalid transition, and one per
  native dismissal.

Stage IDs: POPUP-DARK, POPUP-SHADOW, MENU-S2, MENU-S3, MENU-S4, MENU-S7, MENU-S7b, MENU-FIX, MENU-FIX2, POP-1, POP-HIT, CB-5, CB-FIX-5, CUA-5, C5-1, CUA-6, C7-3, DARK-POLISH, TL-0, DARK-1
