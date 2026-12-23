# Picker

`Picker` (`packages/dekto/src/picker.ts`) is a controlled single-choice pop-up button,
like NSPopUpButton. The closed control is a `Pressable` trigger declared
`accessibilityRole: "combobox"`. The open list is a [Menu](menu.md) (`AnchoredMenu`)
anchored to the trigger itself, so placement, initial focus, navigation, type-ahead and
dismissal are the native menu's. Picker adds closed type-select in JS. No native, wire
or protocol code is specific to Picker; the trigger's accessibility uses the general
value publication in `crates/dekto-gpui/src/retained/a11y.rs` `describe`.

## Items and selection

Children are `Picker.Item` elements with `label` (string), `value` (string or finite
number, unique within the Picker) and `enabled` (default true). `null`, `undefined` and
booleans are skipped, as React skips them. Any other child, at any array depth, throws a
`TypeError`, including functions and symbols, which React's visitor would drop silently.
`Picker.Item` rendered outside a Picker throws. `selectedValue` picks the item whose
label and checked state are shown; no match shows `placeholder`.
`onValueChange(value, index)` is called only for a different enabled choice, with the
zero-based item index, and the owner decides whether to apply it. `enabled: false` on
the Picker removes the trigger's press and focus.

`Picker` is generic over the selection's type, which TypeScript infers from
`selectedValue`: with `useState("small")`, `useState<"s" | "m">` or a number, the setter
is the handler, and `selectedValue` may be `undefined` for no selection. `null` is no
selection and throws. Item values are not checked against that type, as JSX cannot tie a
child's props to its parent's; with no `selectedValue` the handler takes `string | number`.
RadioGroup does the same with `value`, and SegmentedControl infers its labels' type from
`values`, so `values={["Day", "Week"]}` reports `"Day" | "Week"`
([picker.typecheck.ts](../../../packages/dekto/src/picker.typecheck.ts)).

Items are parsed once per `children` reference (`useMemo`). A render that throws caches
nothing, so bad children throw on every render. Arrays, elements and primitives are
walked directly; only other objects (portals, lazy, iterables) go through React's
`Children.forEach`, which costs several times the item checks in QuickJS. Values are
indexed in two maps. Number values are keyed by their string form, because QuickJS-NG
hashes a number key from its float64 bits so small integers share a few buckets, which
makes integer keys quadratic. The string form is unique per number and maps `-0` and `0`
to one key, as `Map`'s SameValueZero does. A closed Picker builds no menu rows.

## Opening

A press on the trigger (pointer, Enter, Space), or Up or Down while it is focused, opens
the menu at `"bottom-start"`, offset 2, at least as wide as the trigger, with
`initial_focus: "checked"`, so the selected item is focused and revealed as in a native
pop-up button (see [menu](menu.md#initial-focus)). Choosing an item calls
`onValueChange` if the value differs, then closes; the menu also closes on
`request_close` like any menu. A click leaves the focus where it was, so closing the menu
returns it there and not to the trigger. After Enter, Space, an arrow or VoiceOver's press it
returns to the trigger.

## Closed type-select

A focused, enabled, closed Picker handles printable JS `key_down` events itself, using
the host's monotonic `performance.now()`. The next enabled item whose lowercase label
starts with the prefix is selected without opening; the scan starts after the current
selection and wraps, or at item zero with no selection. The prefix rules match the
[menu's](menu.md#type-ahead): Shift and repeats participate, Control, Option, Command
and Fn bypass matching, a key equal to the whole one-character prefix restarts it, and a
longer prefix keeps a matching current item. Keys at most 1,000 ms apart extend the
prefix; a larger gap restarts it. No match sends no callback. Blur and opening reset the
prefix.

Space extends a live non-empty prefix; otherwise it opens the menu. Native Space still
draws its pressed overlay and posts key-up followed by a separate `press`; JS cannot
suppress the overlay or that default dispatch, so Picker records the consumed Space and
ignores that one release press; later pointer activation still works.

Lowercase labels and the longest label length are computed on the first key and kept
with the parsed items. Each key scans at most one cycle of items without allocating an
item collection or folded labels. The prefix is capped at the longest folded label plus
one unit, which records an unmatched overflow until expiry. Closed matching receives the
protocol's `key` string, so unlike open-menu matching it cannot use GPUI's `key_char`
for layout-specific typed text.

## Accessibility

The trigger publishes `Role::ComboBox` with the Picker's label (`accessibilityLabel` or
`aria-label`), `accessibilityHint`, the shown text as its value, `expanded` while open,
`disabled`, and Click when pressable. Its visible content is hidden
(`accessibilityElementsHidden`), so the published node is childless. The value is app
data, so it is cut on a code-point boundary to the wire's 4096-byte accessibility text
limit instead of failing the batch; the visible text is never cut.

`accessibility.value.text` publishes as AccessKit's string value independently of the
label. Label-role nodes keep their text or label as value; TextInput and Slider keep
their live values even when a declaration changes their role. Realized nodes and list
nodes without layout share this policy in `describe`. A combobox's children follow the
ordinary hidden-subtree rules; Dekto hides nothing on the app's behalf. Nested
comboboxes count as controls for content-only summaries, so their labels and text do not
enter an outer heading's name. A value-only patch rebuilds only the cached snapshot,
with no derived work, dirty layout or generation change
(`a_value_only_patch_rebuilds_only_the_cached_snapshot`); the commit still requests a
GPUI frame, as a label change does.

In pinned `accesskit_macos` 0.26.3, `src/node.rs:102` maps ComboBox to
`NSAccessibilityPopUpButtonRole`; `src/node.rs:332-333` returns the string value after
the toggled and Tab states and before the numeric value; `src/node.rs:536-553` serves
`accessibilityValue`. A trigger showing "Medium" exposes `AXValue = "Medium"`; a toggled
state, if an app also declares one, takes precedence. The [ComboBox](combobox.md) input,
an editable text field, publishes `EditableComboBox` instead.

## Appearance

Face, value, placeholder and chevrons are names and pairs, which native turns: a
live flip sends nothing, also while the list is open. An `itemStyle` colour, a pair or a name
included, inks the value and the chevrons alike.
The open list follows the [menu](menu.md#appearance) inks. Trigger geometry in both
appearances: height 24, horizontal padding 9, radius 6, no border, at least 100 pt wide. The
focus ring is [the system's](focus.md#the-focus-ring). The content View fills the trigger (`flexGrow: 1`, `justifyContent:
"space-between"`), so the value starts at the left and the chevrons end at the right, at
least 8 pt apart; the chevron View's 1 pt right margin ends its ink box 10 pt from the
face's right edge.

| Part                   | Light                                     | Dark                                               |
| ---------------------- | ----------------------------------------- | -------------------------------------------------- |
| Face (`"fill"`)        | black at 20/255 (`#00000014`): 235 on 255 | white at 20/255 (`#ffffff14`): 47 on the 30 window |
| Value text (`"label"`) | black at 216/255 (`labelColor`)           | white at 216/255 (`labelColor`)                    |
| Placeholder            | `#808080`                                 | white at 140/255 (`secondaryLabelColor`)           |
| Chevron (`"label"`)    | black at 216/255                          | white at 216/255                                   |
| Disabled               | see below                                 | see below                                          |

The open list is a Menu and draws Menu's colours ([Menu](menu.md#appearance)): in Dark its
panel, separators and highlight are from macOS 27.2 (POPUP-DARK).

The chevron is the native `chevron` mark, direction `up_down` (NSPopUpButton's pair), on
a child View. The face is measured from an offscreen NSPopUpButton (aqua and darkAqua, raw
RGBA; PICKER-DARK, and look-5 for Light): black or white at 20/255 with no stroke, 235 on
white and 47.6 on the 30 window, where desk-5 read 236 and 47 on screen
([appearance](appearance.md#enabled-controls)). A translucent face keeps AppKit's relation to whatever is
under it; an opaque 47 would nearly vanish on a 40 card (it reads 57 there). For text
and chevron ink the coverage peak reads 219, but the on-screen inks (36 on 236, 223
on 47) are exactly `labelColor` at 216/255, so Dekto uses that.

AppKit draws no stroke, so the 1 pt border is clear (look-5; it was `#c6c6c8` in Light
and white at 25/255 in Dark) and the face fills it; it keeps its width for the focus
border, so focusing moves nothing. The trigger is 24 pt tall, as NSPopUpButton is at
`sizeToFit` (look-5's probe; its accessibility frame adds 1 pt on each side, the 26 pt
desk-5 read). Light's `#808080` placeholder is `secondaryLabelColor` composited on white.
The value and chevrons take `labelColor` in both appearances (look-6): look-6's headless
probe resolves it under aqua to black at exactly 216/255, 36 on the 235 face, where
desk-6 read NSPopUpButton's ink at 36 and Dekto's opaque black at 0. App colours win while enabled: `style` merges over the face, and `itemStyle`
styles both the trigger's value and the item titles, its colour also drawing the chevron,
so a Picker on an app's own surface reads in either appearance. With a
[colour pair](appearance.md#colour-pairs-and-names) or a
[colour name](../../protocol.md#colour-names) there, native swaps the colour of both at a change of
appearance.

**Chevron position (look-6).** NSPopUpButton right-aligns its chevrons: look-6's headless
probe, at `sizeToFit` for "A", "Medium" and "A much longer title" (57, 97 and 163 pt
wide), ends their ink 10 pt from the face's right edge every time. Dekto's ended 23.5 pt
from the edge of a 100 pt "Medium" trigger (desk-6): the trigger's one child, the content
View, was content sized, so the trigger's `space-between` had nothing to spread and the
minimum width left its slack after the chevrons. The content View now grows and spreads
the value and chevrons apart, and the chevron View's 1 pt margin (on the chevron, so an
app `style` padding still replaces the trigger's) ends them 10 pt from the edge at any
width. The dekto-gpui test `picker_layout` lays out both trees.

**Width.** NSPopUpButton has no minimum width: every probed width is the title's plus
48.3 to 48.7 pt. Dekto keeps its 100 pt minimum, because its content alone is narrower
than AppKit's: its value starts 9 pt in and sits at least 8 pt from the chevrons, where
AppKit's ink starts 12 to 13 pt in and sits 19 to 20 pt from them, so a "Medium" trigger
without the minimum is 86.5 pt against AppKit's 97 (desk-6's on-screen value box is 52 pt:
2 + 16 + 52 + 8 + 7.5 + 1) (its 13 pt title is also narrower than
Dekto's 14 pt one). Dropping the minimum alone would move it further from AppKit.

**Disabled (look-4).** The trigger keeps full opacity and draws a disabled NSPopUpButton's
face. look-4's headless probe (`cacheDisplay` over black and over white, solved for
alpha, macOS 26.5) draws it as black at 10/255 under aqua and white at 10/255 under
darkAqua with no stroke, the same face as a disabled push button, so the trigger takes
Button's `AppKitColor.DISABLED_FACE` (grey 135 at 21/255: 245.1 on white, 38.65 on the
30 window; desk-2 read 245 and 38 on screen, where the faded trigger read 255 with a 238
border, and 35 with a 41 border) and a transparent border, so the line of an app that declares one goes
with it. The face
replaces an app `style`'s colours while disabled, as Button ignores its `color`. Only the
content View (value or placeholder, and the chevron) fades, by the shared 0.2917 in both
appearances, since native turns colours and no opacity (hue-8a). Light's value and chevrons
are black at 230/255 there, which lands on 181 over the face, the 181 desk-2 read on AppKit's
disabled title. In Dark `labelColor` at that opacity is `disabledControlTextColor`, 92 over the
face (AppKit 92; the faded trigger read 89). The face is the same in both appearances, so a flip
of a disabled Picker patches only its chevrons. No node or prop is added. `highlightColor` sets the open list's
highlight. `examples/gallery/src/text-ink.test.tsx` checks that every gallery chevron
reads at least 3:1 on its face and that the Dark Picker face is 57 on the card. Not yet
checked on screen: the Light `labelColor` value and chevrons and their new position
(look-6 has no desktop), and the disabled rows and placeholder in Dark.

## Invariants

- Closed re-renders do no per-item work beyond the one parse per `children` reference.
- Type-select per key is bounded by one item cycle and allocates no collection.

Stage IDs: POPUP-DARK, PICK-P3a, PICK-P3b, PICK-P5, PICK-P5b, PICK-P6, PICK-P7, PICKER-DARK, CUA-5, DARK-TEXT-1, DARK-POLISH, CHEV-1
