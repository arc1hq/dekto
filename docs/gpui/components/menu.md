# Menu

A menu is a [popover layer](popover.md) with `navigation: "menu"`. Rust owns its initial
focus, arrow and Home/End navigation, type-ahead, pointer highlight and dismissal; JS
mounts it and reacts to `press` and `request_close`. The native side is in
`crates/dekto-gpui/src/retained/focus.rs` (`settle_modal_focus`), `retained/focus/menu.rs`
(`menu_destination`, `menu_type_ahead`, `checked_item`, `menu_pointer_focus`),
`retained/focus/keys.rs` (`route_key`) and
`retained/popover.rs` (`TypeAhead`). Context-menu input is in `retained/context_menu.rs`
and `HitIndex::context_target`. The JS components are `Menu`, `Menu.Item` and
`Menu.Separator` in `packages/dekto/src/menu.ts`; [Picker](picker.md) opens its list
through the same `AnchoredMenu`.

## Menu component

`Menu` takes `anchor` (an element inside one plain anchor View, or a window point such
as a context-menu request's page point), `visible` (default false), `placement`
(`"<side>"` or `"<side>-<align>"`, default `"bottom-start"`; anything else throws before
any batch), `offset` (0 to 2^24, default 0), `matchAnchorWidth`, `onRequestClose`,
`style`, `highlightColor` and `accessibilityLabel`. Only an open menu mounts its layer
and builds rows; opening and closing are one commit each. The layer View is focusable,
so a pointer open focuses the menu itself with no item highlighted.

`Menu.Item` is a focusable `Pressable` row: a 20 pt mark column (`✓` when checked,
hidden from accessibility) and either `title` or custom `children`. A press calls
`onPress`, then the menu's `onRequestClose`. `disabled` removes press and focus, so
navigation skips it, and draws it at the shared disabled opacity, 0.2917
([appearance](appearance.md#disabled-controls)). Its role is `menuitem`,
`menuitemcheckbox` when `checked` is given, or `menuitemradio` with
`role: "menuitemradio"`, whose `checked` is its state. `Menu.Separator` is a
non-focusable 1 pt line with 4 pt vertical margins, role `none`.

## Initial focus

When a `"menu"` popover becomes the topmost blocking layer and no restored return target
is eligible, `settle_modal_focus` picks the item. With `initial_focus: "checked"`,
`checked_item` walks the layer's descendants in pre-order with the arrow keys' `next`
link walk (so hidden and closed-layer subtrees are skipped) and returns the first node
that can take focus and declares `accessibility.state.checked == true` (any role;
`mixed` does not count; the layer itself is not an item). It stops at the first match,
allocates nothing, and applies after keyboard and pointer opens alike. Otherwise, or
with no checked item, or with `"first"` (the wire default), a keyboard open focuses the
first focusable descendant and a pointer open focuses the layer.

The surface records the last input modality: Pointer on primary or secondary press-down
(including presses a popover consumed), Keyboard on every key-down. Focus is visible
after a keyboard open, not after a pointer open. The step sets `focus.reveal`, so the
next layout scrolls the item into view in every scroll ancestor. The queued focus event
is a notification. A checked item in a virtualised List row that JS has not mounted is
not found, and the menu opens by the `"first"` rules.

An assistive press on a trigger makes that trigger the return target, so closing returns
focus to it, not to the node focused before
(`click_opening_a_menu_makes_its_trigger_the_return_focus_target`; mechanism in
[focus](focus.md)).

## Keyboard navigation

Only the topmost menu (`Renderer::menu_scope`) moves the native highlight. Up and Down
traverse native tree links in pre-order, skip hidden subtrees and unfocusable items, and
wrap without selecting the layer; from the layer, Down selects the first item and Up the
last. Repeats navigate. Home and End select the first and last item. Each move requests
the same scroll-ancestor reveal as Tab. Up, Down, Home and End are consumed even when
nothing is focusable, and focus is kept. Tab and Shift+Tab are still routed as key
events but move nothing inside a menu. Left and Right have no menu default; there is no
horizontal menu-bar traversal. Focus changes emit at most one blur/focus pair.

## Type-ahead

The native key path searches only the topmost menu, after the cancel key and before
navigation and activation (`Renderer::menu_type_ahead`). It takes a printable single
character (any Unicode scalar that is not a control character) or GPUI's named `space`.
Production dispatch passes `Keystroke::key_char` when present, else `key`
(`Renderer::key_with_character`); JS key events and the activation and control defaults
keep `key`. Pinned GPUI documents `key` as the ASCII-equivalent key and `key_char` as
the typed character (`crates/gpui/src/platform/keystroke.rs:22-32`) and builds
`key_char` with Shift and Option applied (`crates/gpui_macos/src/events.rs:464-473`), so
Shift+1 searches "!" and non-ASCII layouts search their typed character. Control,
Option, Command and Fn bypass type-ahead; Shift and repeats participate.

Each popover keeps a lowercase prefix and the time of its previous key across commits
(`popover::TypeAhead`); removing the popover drops both. The renderer captures
`BackgroundExecutor` at commit and reads `now()` per key. A gap strictly greater than
one second restarts the prefix; at exactly one second it still extends. There is no task
or timer; tests advance the fake executor clock. Space activates when the prefix is
empty or expired; otherwise it extends the prefix, and a consumed Space starts no
pressed state and no release press.

The search runs in this order:

1. A key equal to the whole one-character prefix restarts it, so repeating a character
   cycles through the items that start with it.
2. A longer prefix first tests the focused item: typing "save" over Save / Save as keeps
   Save.
3. Otherwise a forward scan starts after the focused item, wraps once, skips hidden
   subtrees and unfocusable items, and keeps focus when nothing matches.

A match takes focus with focus-visible and is revealed. Names reuse the list-row policy:
the declared accessibility label, otherwise the 512-node, 4096-byte subtree summary
(`a11y::navigation_name_matches`). Matching streams Unicode lowercase scalars without
allocating a folded name, stops at the first mismatch or a completed prefix, and reuses
one `PrefixSearch` traversal store across candidates. The prefix is capped at three
times the name byte budget (the maximum Unicode lowercase expansion); overflow stays
unmatched until expiry.

The scan is linear in the menu subtree. Nested focusable items can share summary
subtrees: with N menu nodes and F candidates, summaries visit at most 512F nodes and
emit at most 4096F name bytes, a bound of O(N + 512²F + 4096F), linear under the fixed
caps. Pending summary storage is bounded by 512² entries and reused for the whole key.

## Controls keep their keys

When the focused node is a TextInput, Slider or Stepper (`is_editing_control`),
type-ahead and Home/End navigation are skipped: inputs keep their editing commands,
Space and printable text, and sliders keep Left/Right, Home/End and page keys. Up and
Down still navigate the menu. `Renderer::key` reports when menu navigation or type-ahead
consumed a key; the production dispatcher then skips the slider and input defaults and
stops propagation, so Up/Down cannot edit the input that lost focus or adjust a slider
that just gained it. Key events keep their targets and order.

## Activation keys

Menu items activate like every focused pressable (Enter once per press, Space on
release): see [button](button.md#activation-keys).

## Pointer

Pointer movement means a change from the surface's last stored pointer position
(`Renderer::pointer_moved`). A replay at the same position returns before hit testing,
hover recomputation or menu highlighting, which covers macOS GPUI's held-button
synthetic MouseMove replay without a timer or JS work; the [tooltip](tooltip.md) relies
on the same rule.

Only real MouseMove dispatch calls `menu_pointer_focus`. The menu's placed box gates it,
and the topmost hit must lie in the menu subtree. The innermost eligible hit ancestor
takes focus with focus-visible; padding falls back to the focusable layer; leaving the
menu keeps focus. A closing modal above a restored menu still occludes it, so moving
across the menu keeps the restored item until the modal's exit deadline passes; then
pointer-follow resumes, including the layer fallback. Layout re-hover only changes
hover, so scrolling or keyboard navigation under a resting pointer never reselects its
item.

## Context-menu input

A secondary press-down, or a primary press-down with Control, goes to
`Renderer::context_press` after the popover consumption step and before window-drag
claims, composition, focus, caret, slider and pressed-state handling. Control-click
never presses, as on macOS. The target is `HitIndex::context_target`: it walks the
regions under the pointer topmost first, stops at the first occluder (and at a sheet
backdrop), and asks the renderer whether each candidate is live and declares
`context_menu` now, because regions are a frame old. In a paragraph the innermost
interested span comes before the paragraph (ranges built like press ranges in
`paragraph::styled`). It posts `context_menu {x, y}` in window points and marks nothing,
so the release completes no press. JS decides what opens, usually a `Menu` anchored at
that point.

A toolbar's overflow menu is the same kind of client: activating a bar's » posts
`toolbar_overflow` instead of `press`, and `Toolbar` mounts an `AnchoredMenu` anchored
to the » through its anchor token, in one batch with the »'s declared `expanded: true`
(which macOS accessibility does not show; [toolbar](toolbar.md#overflow)). Its rows
are ordinary `Menu.Item`s, one per hidden item in child order: the item's label as the
title (its icon before it in a custom row), its accessibility label, its disabled
state, and no `checked`, since `NSToolbar` shows no checkmark for an item's own state.
A row's press runs the item's `onPress`, then the menu's `onRequestClose`, in one batch.
It keeps `Menu`'s default `bottom-start` placement, where AppKit pops the menu up over
the » (a divergence `toolbar.md` records). Native posts one `request_close` to it
whenever an overflow decision changes the bar's hidden set, so the open menu never
lists a stale set ([toolbar](toolbar.md#js-side)).

`context_menu` gives a node hover interest (`Interest::new`), so a context-menu-only
View gets a region and occludes hover and the cursor below it, as press interest does;
regions carry no context-menu flag. A paragraph's context-menu ranges sit behind an
`Option<Box<..>>` in `text::Targets`, `None` unless the paragraph or a span declares
`context_menu`, so ordinary paragraphs pay nothing (`targets_stay_120_bytes`).

## Accessibility

The layer publishes `Menu` ([popover](popover.md#accessibility) holds bounds, background
omission and invalidation). `menuitem`, `menuitemcheckbox` and `menuitemradio` publish
their roles, `checked` as `Toggled` and `disabled` as disabled. In pinned
`accesskit_macos` 0.26.3 all three map to `NSAccessibilityMenuItemRole`
(`src/node.rs:52`, `:139`, `:140`), and the checked state reaches macOS only as
`accessibilityValue`: `NodeWrapper::value` returns `Value::Bool(toggled != False)`
(`src/node.rs:323-326`), boxed as an `NSNumber` (`src/node.rs:536-552`). The adapter has
no `AXMenuItemMarkChar`, so VoiceOver may not announce "checked".

`ShowContextMenu` is advertised and handled only where `context_menu` is set. The
request runs the shared `actionable` revalidation and posts at the bottom-left corner of
the node's box from the latest painted frame (`Renderer::context_menu_at_box`); a culled
or never-painted node has no box, so it does nothing. The macOS adapter does not route
this action, so on macOS it is reachable only through AccessKit directly. A node in a
List row outside the realized window does not advertise it, because it never has a
painted box (`Actions::unpainted`, applied where `unrealized_actions` builds the set, so
`Actions::of` stays walk-free). A realized node culled by an ancestor clip still
advertises it and gets a no-op.

## Appearance

Every default colour is a pair, so a menu sends both appearances' colours when it opens, and
native turns an open one, also while JS is blocked. A change of appearance runs no JS and
sends nothing. `AnchoredMenu` makes the highlight style once and hands it to its items
through `MenuContext`, so a 250-row list normalises it once.

| Part                | Light                             | Dark                            | Dark is from         |
| ------------------- | --------------------------------- | ------------------------------- | -------------------- |
| Panel fill          | `#ffffff`                         | `#373737` (55)                  | macOS 27.2           |
| Border (1 pt)       | `#c6c6c8`                         | `#575757` (87)                  | macOS 26.5, a choice |
| Separators          | `#c6c6c8`                         | `#535353` (83)                  | macOS 27.2           |
| Titles, check marks | `#000000`                         | white at 216/255 (`labelColor`) | macOS 26.5 and 27.2  |
| Highlight (focus)   | `#d5e3fb` under black             | `#0062cc` (0,98,204)            | macOS 27.2, darkened |
| Disabled item       | opacity 0.2917                    | opacity 0.2917                  | macOS 26.5 and 27.2  |
| Drop shadow         | black at 0.2, blur 16, 10 pt down | the same                        | macOS 27.2           |

The panel is 1 pt bordered, radius 6, padding 4, at least 160 pt wide; items have 3 pt
vertical and 12 pt right padding and radius 4. The Light highlight `#d5e3fb` is MENU-S8's
design value, not a reading of any capture.

The Dark column follows macOS 27.2 (POPUP-DARK). A probe app opened a real NSMenu
(enabled, disabled and checked items, separators, a row highlighted by Down keys posted
to its own queue) over a flat 30 window in Dark and captured it by its window id at 2x.
The panel reads 54 to 55, separators 83 over 1 pt, title ink 224 and disabled ink 104:
the label colour (white at 216/255) and its 0.2917 opacity over 55, exactly. The
highlighted row is #007AFF in sRGB (read through the capture's display profile) under
pure white text and check marks. Dekto's text cannot change colour with native focus, so
the highlight must be a fill the resting 216 ink reads on, and on #007AFF it reads only
3.3:1. The Dark highlight is therefore a choice: #007AFF darkened in its own hue to
(0,98,204), where the ink reads 4.6:1 (`menu.test.ts` holds it, and the ink on the panel,
to at least 4.5:1). It stands out from the 55 panel by 2.05:1, where macOS 26.5's
(20,85,185) would have by 1.72:1.

The rim is a choice too. On macOS 26.5 desk-1 read a 1 px outer line of 4 and a 1 pt
inner rim of 91 and 83, which Dekto draws as one opaque 87. On macOS 27.2 the menu's sides
have only a 1 px outer line of 8, while the top and bottom edges carry a 1.5 pt highlight
(116, 90, 67) that fades into the panel. One border colour cannot draw that, so the 87
rim stays, a little lighter than the panel on every side. The NSMenu window's outer line
is not drawn.

macOS 26.5 drew the Dark panel 25, darker than the 30 window, with separators 57 (desk-1).
desk-2 read the highlight there as (20,85,185). On macOS 27.2 an open menu is lighter
than the window, a 40 card and the Picker face, and the shadow below sets it apart in
both appearances. Titles and marks are explicit colours, since Light's is black and not
the label ink.

Every popover layer has a drop shadow from one shared definition,
`packages/dekto/src/popup-shadow.ts`, which `usePopoverLayer` puts under the layer box's
style: NSMenu's on a Menu (and so on a Picker's list and the Toolbar's overflow menu),
NSPopover's on every other layer (Popover, ComboBox's list, and the box of DatePicker's
calendar overlay, which mounts its layer itself). POPUP-SHADOW measured both on screen
(macOS 27.2, 2x): a probe app opened a real NSMenu and NSPopover over a flat window,
captured each by its window id, and fitted one Gaussian box shadow to the darkening along
a side, the top and the bottom edge. NSMenu fits black at 0.19 to 0.21, σ 16 to 16.5 pt,
10 pt down (RMS 0.14 % and 0.45 % of white in two captures); NSPopover black at 0.22,
σ 7.25 pt, 3.5 pt down (RMS 0.54 %). The Dark NSMenu capture over the 30 window fits the
same shadow (black at 0.215, σ 16, 10 pt down); the Dark NSPopover capture is too coarse
there to fit, and nothing in it contradicts Light's. So the shadow is one plain black,
which needs no colour pair and turns with the appearance as it is. Dekto's own shadows,
captured the same way, fit black at 0.20, σ 15.5, 10 pt down (Menu) and black at 0.215,
σ 6.75, 3.5 pt down (Popover). GPUI's
blur is the fitted σ (`style::shadow`). A shadow paints outside the box and changes no
layout, placement or hit test; the box's own overflow does not clip it
(`paint/shadow.rs`), and a layer's paint walk starts with no clip, so only the window's
edge cuts it. Each open layer has one shadow, so its cost does not grow with the rows. The
NSMenu window's 1 px outer line is not drawn.

App styles win: Menu `style`, `Menu.Item` `style` and `titleStyle`, and `Menu.Separator`
`style` merge after the defaults. `highlightColor` (hex or `rgb()`) replaces the
highlight fill; a menu with its own surface and ink must set one its ink reads on, since
no item style can follow native focus. The gallery test
`examples/gallery/src/text-ink.test.tsx` checks the panels (255 Light, 55 Dark) and that
each menu row's ink reads at least 3:1 on its highlight. The (0,98,204) highlight has
been seen on screen only as a static row style in a Dekto menu beside the NSMenu, not
moved by keys or the pointer. Not yet checked on screen: a live System Settings flip with
a menu open.

## Invariants

- No menu key, highlight, reveal or type-ahead step waits on JS or uses a GPUI focus
  API.
- Type-ahead per key is linear in the menu subtree under fixed caps, with reused
  storage; no per-key collection scales with the item count.
- Same-position pointer replays do no hit testing.
- The default colours of both appearances are in the reconciler goldens.
- One drop shadow per open layer, on its box, never on a row (`menu.test.ts`).

Stage IDs: POPUP-DARK, POPUP-SHADOW, MENU-S4, MENU-S4b, MENU-S5, MENU-S5R, MENU-S6, MENU-S6R, MENU-S7, MENU-S9, MENU-S10, MENU-FIX, MENU-FIX2, PICK-P3b, ENTER-REPEAT, PICKER-DARK, DARK-TEXT-1, DARK-POLISH
