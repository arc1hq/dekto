# Combobox

A combobox is a single-line TextInput linked natively to a popup list, like NSComboBox.
The input declares `combobox: { list, button? }`; Rust resolves the link and owns the
popup's keys, pointer highlight, commit and dismissal. Native code:
`crates/dekto-gpui/src/retained/combobox.rs` (resolution, keys, button registry),
`retained/list_selection.rs` (pointer press, release and hover) and `retained/a11y.rs`
(`EditableComboBox`, `controls`). The JS component is `ComboBox`
(`packages/dekto/src/combo-box.ts`); its popup is a [passive
popover](popover.md#passive-popovers).

## Link resolution

A focused single-line input resolves `combobox.list` to a shown, single-selection List
inside a valid, undismissed passive popover in the same window
(`Renderer::resolve_popup`). An invalid, dangling, hidden or multiple-selection link
behaves as no popup. The resolution is cached across keys and frames and refreshed on
focus changes and on commits that touch the input, the list, the popover, its anchor or
their ancestor paths (`Renderer::refresh_combobox`), by set lookup, because one commit
can create tens of thousands of rows. A negative resolution is retried when a dangling
link is mounted. `combobox.button` subtrees live in a reverse registry maintained only
at commit.

## Keys

`Renderer::combobox_key` runs before the cancel key and menu handling, only in an active
window, with no marked text and no Control, Option, Command or Fn. Key events still
reach JS first, then selection and action events, then the close.

- Up and Down (Shift ignored, repeats accepted) move the native list cursor without
  wrapping; an empty cursor enters at the last item on Up and the first on Down. The
  reveal includes unmounted placeholder rows. PageUp, PageDown, Home, End and ordinary
  editing keep their input meaning.
- Native highlight never writes the field text. A native text edit clears the popup
  selection through core (`Renderer::clear_combobox_on_type`); caret-only edits and
  accepted `set_input_state` requests keep it.
- Enter (not a repeat) on a mounted cursor item posts `row_action`, dismisses natively
  and posts `request_close`, and does not submit. With no cursor, Enter requests close
  and falls through to normal submission. On an unmounted cursor row, Enter is consumed
  and the popup stays open with no event but the key event, because `row_action` needs a
  mounted row; the user presses Enter again once it mounts.
- Escape dismisses only the linked popup, even inside a modal. A popup that a Command-click
  opened in a window behind hears it from this app's other windows
  ([Popup in a window behind](#popup-in-a-window-behind)).
- Focus leaving the input dismisses after its blur (`Renderer::leave_combobox`),
  including on Tab and on focus validation after the input is hidden or removed. Tab
  traversal is unchanged. AppKit instead leaves its popup open on Tab.

The linked list uses active selection emphasis while its input owns focus, never in an
inactive window or a dismissed popup.

### Popup in a window behind

The window has no keys, and an `NSComboBox`'s list still closes on Escape there (desk-25). AppKit
takes that key-down from its own app's event queue, with no global monitor: in a probe without a
screen the window in front did not get it, and got Down, Return and letters. So does Dekto (prs-2):
`Surface` listens with GPUI's `App::intercept_keystrokes`, which sees every key-down for a window
of this app before that window does, and `Renderer::close_combobox_behind` takes a plain Escape
while such a popup is shown. While another app is in front, no key comes to this process and the
popup stays. An alert, a file panel or another window that GPUI did not open keeps its Escape.
AppKit also takes Escape with Command, Option or Control held; here those stay with the window in
front, as every chord does.

## Pointer

While the popup is shown, a primary press-down on a mounted item selects it (cursor and
anchor) and keeps input focus; release on the same item posts `row_action`, dismisses
natively, then posts `request_close`, so a double-click needs no separate action. A
release on another item commits nothing and keeps the popup open with the pressed item
highlighted. A primary release outside the placed box, the field included, dismisses and
posts `request_close`, as AppKit ends its tracking there. Unmounted placeholders never
commit. Outside presses keep passive-popover pass-through dismissal.
None of this asks whether the window is key, so the rows of a popup that a Command-click
opened in a window behind track the pointer and commit too (prs-1). A window that goes
behind while the popup is shown dismisses it.

Only real pointer moves track the mounted item under the pointer, without reveal
(`Renderer::hover_combobox_row`); layout re-hover and leaving the popup keep the
highlight. That is a design default, because synthetic NSComboBox pointer input could
not be measured. Rows over another input or a button behave like any row, because the
passive popover occludes them
(`a_row_over_another_input_tracks_and_commits_like_any_row`; see
[popover](popover.md#hit-occlusion)). A primary press in the `combobox.button` subtree
focuses the input without focus-visible (`Renderer::combobox_button_input`) and the
button still gets its press. Unlinked passive lists keep ordinary list selection and
double-click activation.

## Accessibility

A single-line TextInput with a `combobox` link publishes `EditableComboBox` (macOS
AXComboBox, still a text input) unless it declares a role, and keeps a plain input's
value, placeholder, read-only state and actions. Dekto publishes no text runs for any
input, so neither kind serves AccessKit text ranges.

The link, not the role, adds `has_popup = Listbox` and a native `expanded` that
overrides a declared one. `expanded` is true exactly while `combobox_shown()` names the
input, which is only ever the focused one; an unfocused input reads collapsed even while
JS still mounts its popup. While shown, `controls = [list]` (macOS AXLinkedUIElements),
resolved through the host's id map at publish time, on fresh and cached frames, only
when the walk published the list; `accesskit_consumer` unwraps every `controls` id, so a
hidden or unplaced list publishes none.

AX focus stays on the input while Up and Down move the popup cursor, as in NSComboBox;
there is no active-descendant redirect. The list publishes `ListBox` and its rows
`selected` (see [list selection](list-selection.md)). The popover has no layer role and
blocks nothing ([popover](popover.md#accessibility)), so the page stays published and
the chevron publishes as an ordinary button beside the input. A dismissed popup
publishes nothing. Native cursor moves, clear-on-type, Escape, outside presses,
deactivation and removal invalidate the snapshot through `replace_selection`, reveal,
restyle, `dismiss_passive`, the edit revision and the commit path. VoiceOver speech is
not verified.

## ComboBox component

`ComboBox` composes a controlled single-line TextInput, an optional chevron `Pressable`
and, while open, a passive popover (`navigation: "none"`) holding a selectable,
non-focusable, single-mode List. `combobox.list` and `combobox.button` are anchor tokens
the emitter resolves at flush, so opening is one batch: the layer's creates, its root
append, `list_rows`, and the input's `combobox` patch naming the new list. A token with
no element yet (the list while closed) is omitted. Props are documented on
`ComboBoxProps`; the app filters `items` itself. `value` and `defaultValue` fix the mode
at mount and cannot be combined. `visibleItems` defaults to 5 and `itemHeight` to 18,
AppKit's regular size. A changed mode or a non-positive size throws a `TypeError`.

### Opening and closing

JS opens the popup on plain Down, on a chevron press (a second press closes it), and on
a text edit only with `openOnType`. It shows only while the input has focus. While it is
shown, JS ignores key events, because native moves the highlight, commits and closes. It
closes on blur, `request_close`, a commit, and when an uncontrolled popup's items become
empty. Every close increments a serial that keys the layer, so a close and an open in
one commit mount a new popover; native never shows a dismissed one again.

Every show (Down, the chevron, `openOnType`, a controlled `open`) while the text equals
an item's `itemText` highlights the first such item and reveals it at the top in the
same batch, as NSComboBox does with "Apricot", without touching the field's text or
selection. Matching is case-sensitive, as NSComboBox completion is by default (Apple
documents no rule). The reveal is kept by identity, so a later items change or caret
move does not reveal again; a text edit or a native highlight move drops it.

### Commit and Return

A commit is a native `row_action` from Enter on the highlight or a click (the two are
identical). It calls `onSelect(item, index)` and closes. Return follows NSComboBox as
measured, with `completes` on or off:

1. **Popup closed.** Native submits `onSubmit(text)` and selects the text whole,
   (0, length), whatever the caret was. If it is already selected whole, nothing is sent.
2. **Popup open, a highlighted row whose text differs.** An uncontrolled field shows
   `itemText(item)`. The prior selection maps onto the new length N: the whole old text
   (empty included) becomes (0, N); else a caret at the old end becomes (N, 0); else
   both endpoints keep their offsets clamped to N, and one that would split a surrogate
   pair moves to the pair's start. Text, selection (`set_input_state`) and the layer's
   removal are one batch. AppKit: "Ba" with the caret at (2, 0), click Cherry, gives
   (6, 0).
3. **Popup open with no highlight, or a highlight equal to the text.** Return only
   closes and sends no `set_input_state`, so text and selection stay exactly as they
   were, a backward selection included. `onSelect` still fires for a highlighted item;
   with no highlight `onSubmit(text)` follows native's close. With the exact-match
   highlight, "Apricot" with the caret at 2 keeps (2, 0). A click on the row equal to
   the text only closes too (AppKit's click there was not measured).

A `row_action` takes rules 2 and 3 whichever sent it, so only `submit` needs to know the
popup was open. Native posts the Enter `key_down` before every `submit` (`route_key`
pushes it before the input acts); each `key_down` sets a marker to whether it was Enter
while shown, and `submit` reads it. A stale marker from an Enter native consumed without
a commit is overwritten by the next key. A repeated Enter, which native leaves to the
input, submits with the popup open and changes no selection. Shift+Enter acts as Enter;
Control, Option, Command or Fn+Enter neither commits nor submits. The input always declares
`submit`, so Enter in it never reaches a [default button](focus.md#the-default-button). The prior selection is
the field's as JS last saw it in a `change_text` snapshot or last requested it.

### Completion

`completes: true` completes typing at the end of the field to the first item whose
`itemText` starts with it (case-sensitive: "Apr" completes to "Apricot", "apr" does
not), with the suffix selected; a function returns the completed text instead. It never
completes a deletion or marked text, and reruns on the next native snapshot when a
request was stale. While shown, the completed item is highlighted through the List's
controlled selection, which outlives native's clear-on-type, and revealed to the top
with a `scroll_list` in the same batch. The selection travels as the internal
`inputSelection` host prop: a controlled input owes a request while native's selection
differs from it, and ComboBox drops it at the next user edit.

A completed or committed item's text enters the field as the field holds it: each line
break (CRLF included) one space and a lone surrogate U+FFFD, as typing would. The
selection and the text `onChangeText` reports are of that text, so an item
"abc\r\ndef" completed from "a" selects (1, 7) of "abc def". Matching compares that
form too, since native's text reaches JS repaired: typing "abc " completes the same item,
showing on "abc def" highlights it as its exact text, and a `completes` function's
returned text names the item whose field form it equals, raw or repaired.

### Geometry

Three Views nest: an outer box (the layout frame), the anchor and the field (the bezel,
drawn 1 pt outside the frame on every side, as NSComboBox draws a 202 × 26 pt bezel for
its 200 × 24 pt frame; the [date picker](date-picker.md) applies the same rule
natively).

- `style` is split by key. Placement keys (`width`, `minWidth`, `maxWidth`, `flex`,
  `flexGrow`, `flexShrink`, `flexBasis`, `alignSelf`, margins, `position` and the
  offsets) and `hidden` go on the outer box; every other key goes on the field. The
  anchor is a sizeless column child of the outer box, so a stretching parent cannot
  widen the popup.
- The anchor's box is the popup frame: margin-left −10 with padding-left 9, margin-right
  2, margin-top and margin-bottom 1. The field overflows it with margin-right −3 and
  margin-top and margin-bottom −2, so it reaches 1 pt past the frame on every side. The
  field's default height, 26, is the bezel's, so the frame is 24. A `height` in `style`
  is the bezel's too; the frame is that minus 2.
- With `side: bottom`, `align: start`, `offset: 0` and `match_width`, the popup sits at
  frame x − 10 (drawn x − 9), is frame width + 8 (drawn + 6) wide, and overlaps the
  drawn bezel's bottom (or, flipped, its top) by 2 pt. These are AppKit's numbers: a
  drawn bezel at x 1249, 202 × 26, opens a popup window at x 1240, 208 wide, its top
  2 pt above the drawn bottom and, flipped, its bottom 2 pt below the drawn top. Tests:
  `the_popup_is_the_frame_width_plus_8_and_overlaps_the_drawn_bezel_by_2` (in a
  stretching 390 pt column) and
  `the_combobox_bezel_overflows_its_24_pt_frame_by_1_and_the_ring_lands_on_it`.
- Bezel radius 6.375 (AppKit's text-field corner), padding-left 6, 13 pt text. The input
  is 20 pt tall, centred and moved 0.5 pt down by a `top` inset, because captures put
  AppKit's cap-height centre 0.25 pt below the bezel's centre and Dekto's 0.25 pt above;
  the headless layout test checks it lands 3.5 pt below the drawn top.
- The chevron button is 23.5 × 17.5 pt, radius 5, its right edge 5 pt inside the drawn
  bezel (1 pt line + 4 pt margin), 4 pt below its top and 4.5 pt above its bottom (a
  0.5 pt bottom margin). It declares the native `chevron` mark (AppKit's 7.5 × 4.5 pt,
  centred) in the field's ink, is not focusable and is labelled "Show suggestions".
- Popup height is `min(item count, visibleItems) × itemHeight + 10` (1 pt border, 4 pt
  padding), radius 13, with NSPopover's drop shadow, the one every non-menu popover
  layer gets (POPUP-SHADOW, [Menu](menu.md#appearance)). At 50 items or more the list
  is windowed. The highlight is native
  list selection paint (system accent) with white `selectedStyle` text, radius 6, inset
  by the popup's 5 pt.
- The native text-field ring goes on the field View, not the borderless input, and shows
  after a click, a chevron press or Tab, as NSComboBox's does (see [text
  input](text-input.md)).

### Appearance

Every colour is a pair (the field's fill is the name `"textBackground"`), which native turns,
the chevron's ink included.

| Part                 | Light               | Dark  |
| -------------------- | ------------------- | ----- |
| Field bezel line     | RGB 243 (`#f3f3f3`) | 40    |
| Field fill           | 255                 | 30    |
| Text, chevron        | 34 (`#222222`)      | 230   |
| Chevron button fill  | 236                 | 47    |
| Popup border         | 168                 | 107   |
| Popup fill           | RGB 230,231,230     | 85    |
| Highlighted row text | white               | white |

The bezel pair is the date field's. The Dark button fill 47 is AppKit's lift of 17 over
the field. The Dark popup border is the ≈1 pt rim (101–113) of a captured native popup;
Dekto omits the ≈0.5 pt near-black line AppKit draws outside it.

The table's Dark values come from CUA-3 and hue-8a (December 2026), whose records do not
name the macOS version, and they have not been measured again on macOS 27.2. POPUP-DARK, which moved
Menu's and Popover's Dark panels to macOS 27.2, could not open an NSComboBox list on 27.2
without real input: neither the cell's `popUp:` nor a Down key or a click posted to the
probe's own queue opened it. So the Dark popup keeps fill 85 and border 107, which
already stand out from the 30 window and are lighter than the 55 menu panel. Its 230 ink
reads 6:1 on that fill.

### Bundle size

ComboBox adds at most the `comboBox` entry of `packages/dekto/src/bundle-budgets.json`
(gzip bytes) over the components it is built from, and nothing to a bundle that does not
use it (test `ComboBox stays within its gzip budget and leaves nothing when unused` in
`combo-box.test.ts`).

## Invariants

- No popup key, highlight, commit or dismissal waits on JS or moves focus from the
  input. A native dismissal is final for that layer; JS reopens by mounting a new one.
- Without combobox inputs or buttons, the native cost is one empty-map or one `Option`
  check per press, move or published node, plus one field check per non-combobox input
  in a snapshot.
- Visual parity with NSComboBox is an on-screen check; the numbers above are its spec.

Stage IDs: POPUP-DARK, POPUP-SHADOW, POP-HIT, CB-0, CB-5, CB-6, CB-7, CB-FIX-1, CB-FIX-2, CB-FIX-3, CB-FIX-4, CB-FIX-5, NP-1, N10, N11, N12, CUA-2, CUA-3, CUA-4, CUA-5, C5-1, C3-2, C3-11, C3-12, C3-13, C4-7, C4-8, CHEV-1, TI-1, LS-6, DP-FIX-3, prs-2
