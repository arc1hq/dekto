# Toolbar

`Toolbar`, `ToolbarItem` and `ToolbarSpacer` (`packages/tansy/src/toolbar.ts`) build a
window toolbar from ordinary View, Pressable, Text and Image nodes, in the style of a
macOS 26 unified `NSToolbar`. There is no native toolbar object. Native code adds window
dragging from the bar ([window](window.md#window-drag)), a disabled item that takes its
press ([window](window.md#disabled-controls)), and the inactive-window dimming that
`inactive_style` declares ([TL-5 decision](../../decisions/TL-5.md)).

## Component

`Toolbar` is a View with role `toolbar`, a horizontal manual focus group without wrap
([focus](focus.md)), and `window_drag` unless `windowDrag={false}`. Place it as the
first child of the root column. It is a row with an 8 point gap and right padding. With
a transparent titlebar its minimum height is the titlebar height and its left padding
is `useTitlebar().leading`, at least 8 points, so it starts after the traffic lights;
with the standard titlebar it is a 40 point bar under the system title.

`ToolbarItem` is a Pressable with role `button`. A toggle item (one that passes
`selected`) publishes `checked`; a plain item publishes no checked state, which would
make it a checkbox. A `selected` that is neither a boolean nor null (only untyped code
passes one) throws `TypeError: selected must be a boolean` at render. Icon-only items are 36×36 points in a unified bar (strip height at
least 52) and 30×24 in a compact one, with radius 6 and a reserved 2 point transparent
border that becomes the `#99caff` focus ring. Hover, pressed and selected backgrounds
follow the colour scheme. A disabled item has the shared disabled opacity, 0.2917
([appearance](appearance.md#disabled-controls)), no `onPress`, no focus and no
interaction overlays. Its `#1d1d1f` label then reads 189 on white, where desk-1 measured
AppKit's disabled toolbar label at 191 (it was 142 at 0.5).

`ToolbarSpacer` is non-interactive space, 8 points or flexible (`flexGrow: 1`); empty
space stays part of the bar's drag region. App title text is the app's own Text child,
which takes no press, focus or selection, so a press on it drags the window. There is
no overflow menu: items shrink with flex to their 30 or 36 point minimum, and an app
hides items by width itself.

An item's label is one line, cut with a tail ellipsis inside the item instead of
painting past its sides when a crowded bar squeezes it (pk-1: at a 300 point gallery
window "Count" ran 3.5 points past each side of its 30 point item). A text item's 8
points beside its label are the label's margins, not item padding, and the label's
maximum is the item's content box (`maxWidth: "100%"`), which bounds only a laid-out
item. So the item keeps its natural width, and a squeezed label keeps the item's inner
width (26 points of a 30 point item, centred): "Pin" stays whole and "Count" cuts to
"C…" (system font, inferred from its measured widths), where item padding would leave a
10 point content box that cuts every label to nothing. Beside an icon the label has no
minimum and no room at the minimum (icon and gap take 24 of the 26 points), so it shows
nothing there. `squeezed_labels` in tansy-gpui pins the layout and `toolbar.test.ts` the
declared values.

Bundle cost is a test bound: `toolbar.test.ts` fails if forcing the toolbar into a
bundle adds more gzip bytes than the `toolbar` entry of
`packages/tansy/src/bundle-budgets.json`, or if an unused toolbar leaves any bytes.

## Inactive dimming

AppKit dims toolbar content and the title when the window is not key. Tansy's items
declare the measured dimming once, through `inactiveStyle`, and native applies it on
every key change with no commit and no JS, so it follows activation while JS is
blocked.

Measured on an `NSWindow` with a unified `NSToolbar`, captured at 2x; darkest ink per
region in Light, brightest in Dark, as 8-bit grey (bar background 255 Light, 30 Dark):

| Region              | Light key | Light not key | Dark key | Dark not key |
| ------------------- | --------- | ------------- | -------- | ------------ |
| Title               | 76        | 183           | 233      | 86           |
| Bordered item text  | 75        | 178           | 232      | 110          |
| Label view item     | 76        | 183           | 232      | 96           |
| Disabled item text  | 174       | 218           | 96       | 66           |
| Bordered symbol     | 74        | 177           | 232      | 111          |
| Unbordered symbol   | 125       | 127           | 155      | 155          |
| Bordered bezel face | 249       | 242           | 26       | 45           |

Another key window of the same app and an inactive app gave byte-identical inks, so the
signal is "window not key". Contrast against the bar falls to 0.40–0.43 of the key
value in Light and 0.28–0.40 in Dark; it is not one alpha, so text declares a colour per
scheme, not an opacity. The bar background and the unbordered symbol do not change; the
bordered symbol dims like text.

`ToolbarItem` declares `inactiveStyle.color` `#b2b2b2` (178) in Light and `#6e6e6e`
(110) in Dark on its label Text, AppKit's bordered item ink, and
`inactiveStyle.opacity` 0.4 on its icon Image, the bordered symbol's contrast ratio
(0.43 Light, 0.40 Dark): a bitmap cannot be recoloured, and an item is a button, so it
follows the bordered symbol. A disabled item keeps its 0.2917 opacity, which composes to
about 232 Light and 53 Dark against AppKit's 218 and 66: the shared disabled opacity
matches AppKit's active disabled label and is lighter than its inactive one. The item box and the bar declare
nothing; the bezel change belongs to AppKit's glass bezel, which Tansy's items do not
draw. Title text is app-owned and dims only when the app declares it, for example
`inactiveStyle: { color: dark ? "#565656" : "#b7b7b7" }` (AppKit's 86 and 183).

The wire rule is protocol [Style overlays](../../protocol.md#style-overlays).
Its index is `inactive_styled` (`retained::Renderer`), fed at commit by
`NodeChange::inactive_style` and by destruction. `Renderer::window_active` restyles the
focus target and the indexed nodes, then settles once. Test
`inactive_style::a_window_that_declares_nothing_restyles_nothing_on_activation` counts
zero restyles for a window that declares none.

## Gallery toolbar

The gallery's toolbar (`Gallery` title, a press counter, a flexible spacer, then
`Count`, `Pin` and a disabled `Share`, labelled "Gallery toolbar") is tested by
`examples/gallery/src/toolbar.test.tsx` in both titlebar environments and full screen,
each case in at most one batch; card 28's "Zoom" focus group has the toolbar role but
no `window_drag`. Its title and counter declare AppKit's inactive title ink,
`inactiveStyle: { color: dark ? "#565656" : "#b7b7b7" }`, so they dim with the items
while the window is not key. The
on-screen acceptance check (TL-7) compares the bar with the native reference to within
1 point in both titlebar modes and exercises the [window drag](window.md#window-drag)
rules from the bar.

## Accessibility

The published tree has the toolbar role, its items in order with their labels, the
disabled item, and the horizontal focus group; the accessibility unit tests cover the
native role and orientation mapping. VoiceOver output and the selected background's
inactive face have not been checked.

## Invariants

- Inactive dimming is O(declaring nodes) per key change and zero work for a window
  that declares none; no per-frame work, no commit, no JS.
- A disabled item never moves the window.

Stage IDs: TL-0, TL-5, TL-7, TL-9, CUA-1, DARK-1
