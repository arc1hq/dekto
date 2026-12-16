# Toolbar

`Toolbar`, `ToolbarItem` and `ToolbarSpacer` (`packages/dekto/src/toolbar.ts`) build a
window toolbar from ordinary View, Pressable, Text and Image nodes, in the style of a
macOS 26 unified `NSToolbar`. There is no native toolbar object. Native code adds window
dragging from the bar ([window](window.md#window-drag)), a disabled item that takes its
press ([window](window.md#disabled-controls)), and the inactive-window dimming that
`inactive_style` and the »'s chevron `inactive_color` declare ([TL-5
decision](../../decisions/TL-5.md)).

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
are colour pairs, as its label's inks are, so native turns them with the appearance. A disabled item has the shared disabled opacity, 0.2917
([appearance](appearance.md#disabled-controls)), no `onPress`, no focus and no
interaction overlays. Its `#1d1d1f` label then reads 189 on white, where desk-1 measured
AppKit's disabled toolbar label at 191 (it was 142 at 0.5).

`ToolbarSpacer` is non-interactive space, 8 points or flexible (`flexGrow: 1`); empty
space stays part of the bar's drag region. App title text is the app's own Text child,
which takes no press, focus or selection, so a press on it drags the window.

Items and the » are `focusable: "keyboard"`: a click presses one and leaves the focus where it
is ([focus](focus.md#primary-presses-without-a-focus-destination)).

By default the bar overflows as `NSToolbar` does: items that do not fit leave the bar
whole and a trailing » button lists them in a menu ([JS side](#js-side), and the
native pass under [Overflow](#overflow)). `<Toolbar overflow={false}>` opts out and
emits exactly the batches of the bar before overflow existed
(`fixtures/reconciler/toolbar-squeeze.json`, but for the items' `focusable`, which HUE-1
changed): items then shrink with flex to their 30
or 36 point minimum, which is where the label rule below matters.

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
nothing there. `squeezed_labels` in dekto-gpui pins the layout and `toolbar.test.ts` the
declared values.

Bundle cost is a test bound: `toolbar.test.ts` fails if forcing the toolbar into a
bundle adds more gzip bytes than the `toolbar` entry of
`packages/dekto/src/bundle-budgets.json` (the barrel, which already carries Menu), if an
app of `View`, `render`, `Toolbar`, `ToolbarItem` and `ToolbarSpacer` costs more over
the minimal app than the `toolbarApp` entry (that one prices the Menu and popover code
the » menu pulls in), or if an unused toolbar leaves any bytes.

## JS side

With `overflow` on (the default), `toolbar.ts` emits:

- **The bar:** `toolbar: {"bar": {}}` and `minWidth: 0`, so the bar's width never
  derives from its items, which do not shrink.
- **Each `ToolbarItem`:** `toolbar: {"item": {}}`, or `{"item": {"priority": …}}` for
  `visibilityPriority` `"low"` or `"high"` (`"standard"` is the default and is
  omitted), and `flexShrink: 0`: an item keeps its natural width and leaves the bar
  whole instead of being squeezed. Any other `visibilityPriority` throws
  `TypeError: visibilityPriority must be "low", "standard" or "high": …` at render, so
  nothing reaches native. pk-1's label rules stay; they decide the look only with
  `overflow={false}`.
- **A flexible `ToolbarSpacer`:** `toolbar: {"space": {}}` with `flexGrow: 1` and
  `minWidth: 8`. desk-15 measured `NSToolbar`'s flexible space shrinking to 8 points
  and then leaving in its own trailing-first turn with no menu row; the native pass
  counts it at those 8 points. A fixed (8 point) spacer stays an ordinary child that
  never leaves; desk-15 measured no fixed space, so that choice is not checked
  against AppKit.
- **The » button,** the bar's last child: a round, unlabelled Pressable (role
  `button`, label `overflowLabel`, default `"more toolbar items"`, AppKit's
  `AXDescription` exactly; it declares `expanded` true while its menu is open and false
  otherwise, which macOS accessibility never shows, see [Accessibility](#overflow)
  below) declaring `toolbar: {"overflow": {}}`, `flexShrink: 0`, `marginLeft: "auto"`
  (it takes the slack while it shows, see [Where the slack goes](#overflow)), the items' hover,
  pressed and focus-ring looks, and the native `double_right` [chevron](chevron.md),
  two stroked chevrons in a 15.5 x 14 pt ink box as desk-15 measured. Its ink is grey
  111 in Light and 141 in Dark, desk-15's on-screen values as opaque greys: no colour
  in `appkit-palette.ts` is near either. They are one pair, which native resolves. While the window is not key it draws the chevron's
  `inactive_color`, 181 (`#b5b5b5`) in Light and 98 (`#626262`) in Dark, the inks
  desk-16 measured on AppKit's » ([Inactive dimming](#inactive-dimming)). In a
  unified bar (strip at least 52 points) it is AppKit's
  icon-and-label size, 38 x 38 points with radius 19, which the 52 point strip holds
  with 7 points above and below; in the compact 40 point bar, whose items are 24
  points tall, it takes the icon-only item size, 30 x 24 with radius 12, because 38
  would nearly fill the bar and dwarf the items (AppKit's label-only » is 26 x 26).
  Press interest comes from its private `onToolbarOverflow` host prop, as from
  `onPress`; the » has no `onPress`.
- **Private host props, never wire:** `toolbarItemHandle` on each item (a stable
  object holding the item's committed props, written in a layout effect, so a
  discarded render never reaches the menu) and `onToolbarOverflow` on the ». Both are
  View-only, rejected on any other host type with `<Type> cannot take part in a
  toolbar`, like `toolbar` itself.

With `overflow={false}` none of these declarations, styles or nodes exist, and no menu
is mounted. Switching overflow at run time is one batch: the » is removed and the bar,
items and spacer patch their roles and styles back.

**The menu.** The renderer's `toolbar_overflow` case resolves each listed id through
the live map and keeps only Views that are still siblings of the » and carry a
`toolbarItemHandle`; a destroyed, moved or foreign id is skipped (as `split_change`
skips foreign panes), and with none left nothing opens. Like `press`, the event is
dropped while the » is hidden by JS. `Toolbar` then mounts the existing `Menu`
(`AnchoredMenu`, anchored to the » through its anchor token) in one batch, with the »'s
`expanded: true`:

- one row per item in child order, titled with the item's `label`, labelled for
  assistive technology with its `accessibilityLabel ?? label`, disabled when the item
  is, and with the item's 16 point icon before the title when it has one;
- no checkmark for an item's own `selected` state: a toggle's row is a plain
  `menuitem`, as `NSToolbar`'s overflow menu draws no checkmark for a menu form's
  state (desk-15). Toolbar has no group item, so there are no submenus.

Choosing a row calls the item's `onPress` as it was last committed, once, and closes
the menu, in one batch with whatever the handler changed. Native's `request_close`
(Escape, an outside press, or the native close rule below) closes it in one batch.
While the menu is open each item tells its bar, at commit, when its row's label,
accessibility label, icon or disabled state changes or when it unmounts; the bar then
re-renders the menu, so such a change reaches the menu one commit later in the same JS
turn (two batches: the item's, then the row's). A row whose item unmounted is
removed, and the menu closes when no row is left. A change no row shows (a toggle's
`selected`) costs the open menu nothing.

**Divergences from AppKit** (desk-15 measured each):

- _Placement._ The menu opens with `Menu`'s default placement, below the » and
  aligned to its start, where AppKit opens a pop-up over and beside the » with its first
  row pre-selected. Matching it needs a pop-up placement Menu lacks (tb-5).
- _Trailing inset._ The » ends 8 points (the bar's trailing padding) inside the edge,
  one point more than the 7 desk-16 measured on AppKit's unified bar; the gallery's
  compact bar has no AppKit counterpart, so the padding stays. Where the slack goes now
  matches AppKit ([Overflow](#overflow), "Where the slack goes").
- _Role._ The » is a `button`; AppKit's is an `AXPopUpButton` with `AXShowMenu`
  ([Accessibility](#overflow) below). Neither exposes an expanded state on screen.
- _Item-anchored menus._ An item that opens its own popover anchored to itself cannot
  open it from the » menu: its anchor is concealed, so the popover closes at once.

## Overflow

A View declaring `toolbar.bar` ([protocol](../../protocol.md#toolbars)) hides whole
`item` and `space` children ("members"), as `NSToolbar` does, when its content box
cannot hold them, and shows its `overflow` child (the » button) while an item is
hidden. `retained/toolbar.rs` decides after the frame's base or split compute, with no
commit and no JS, and writes core's concealed set (`Tree::set_toolbar_concealed`);
concealed nodes are hidden like a collapsed split pane, so paint, hit regions, focus
traversal, popover anchors and accessibility skip them with no change of their own.
Activating the » posts `toolbar_overflow`, focus on a concealed item moves to the », and
an open menu on the » closes when the hidden set changes (below); `toolbar.ts` declares
the roles by default ([JS side](#js-side)).

**Order.** Members leave priority first (`low`, then `standard`, then `high`; a `space`
is standard) and trailing first within a priority, the order desk-15 measured on a real
`NSToolbar`. So the hidden set is always a prefix of that order. Concealing only spaces
keeps the » hidden.

**The decision.** In unrounded device pixels, with W the bar's content width, g its
column gap, `w` a member's margin-box width when space is short, b the »'s and M what
the other in-flow children need at their minimum plus one g each, hiding k members
needs

```
M + Σ shown members (w + g) + (an item among the k ? b + g : 0) − g
```

and the bar hides the smallest k whose need is at most W + 0.01 pt. The » term makes
one hidden item cost more than none when the » is wider than that item; the bar then
skips straight to two. For fixed widths each need is a fixed threshold, so k is a
non-increasing step function of W alone: a resize back and forth across a threshold
toggles once per crossing and never oscillates, and there is no hysteresis band
(desk-15 found none in AppKit either).

**What is read.** After a compute the row's length T (in-flow margin boxes plus gaps)
overflows when it exceeds W + 0.01 pt. Taffy 0.15's single-line flexbox
(`resolve_flexible_lengths`) freezes every shrinking child at its minimum before a row
can stay overflowing, so an overflowing row gives each attached member's width and M
(T + g minus the attached members and the » with their gaps) exactly. The exception is
children whose shrink factors sum below 1: Taffy then distributes only that fraction of
the deficit, a child stays above its minimum, and M is learned too large, which hides
more than needed until the next trigger. A row that fits refreshes only members that
neither grow nor shrink, so a grown flexible space never counts at its grown width: a
space with `flexGrow: 1` and an 8 point minimum (a flexible `ToolbarSpacer`) counts 8
points in every need that keeps it, never in M. Concealed members and the » are
detached Taffy roots; one whose width is unknown is laid out alone at max-content
(`compute_intrinsic_island`), with its style and text kept current by the commit that
changed them.

**Where the slack goes.** While a bar conceals an item, which is exactly while its »
shows, every style conversion takes the grow from its `space` children
(`Toolbars::hold_space`): Taffy `flex_grow` 0, keeping their basis and minimum, so a
flexible `ToolbarSpacer` stays at its 8 points. The width the hidden items freed then
lies before the », whose `marginLeft: "auto"` takes it: every shown item keeps the
place it had when everything fit at the space's minimum, and the » ends at the bar's
trailing padding, as desk-16 measured on `NSToolbar` (at 427 points its items stay put
and 17.5 points of slack lie before the »). With nothing concealed the spaces grow as
declared and the » is concealed. In a bar without a flexible space, or once the space
has left, the auto margin alone puts the slack before the ». The hold flips only where
core's set changes: when the pass applies a decision, or when a commit prunes the set
(a concealed item destroyed, moved out or re-roled, or the bar ending), and then queues
a restyle of every child declaring `space`, hidden or not (one with no derived state
yet, outside a list's row window, converts under the hold when realized), which rides the compute that
applies the decision or the commit frame's own compute, so it adds no compute; a commit,
hover or other overlay that restyles a held space re-converts it held, so no frame draws
a grown space beside the ». A space moved out of a bar is restyled where it lands.
Holding never changes a decision: grow acts only on a line with free space, so an
overflowing row, which gives M and every width, lays out the same, and a held space
that also cannot shrink has the width an overflowing row gives it, which is the width a
fitting row refreshes. The auto margin counts zero in a width (`outer_width`). A
content-sized bar has no free space for a space to grow into, so the hold moves nothing
there and its freezing is unchanged
(`toolbar_overflow_slack::a_content_sized_bar_with_a_flexible_space_still_freezes_until_a_resize`).

**Triggers.** A bar decides only when a commit (any live change, anywhere) or a scale
change made it stale, when its content width changed, or when an Image inside it
changed natural size. Hover, focus, pressed and inactive overlays and animation frames
never trigger a decision, so an overlay that widens an item at a threshold cannot loop;
a resize while it is active decides with the widened item.

**Known limitation.** A sampled margin animation or a style transition that resizes a
member changes neither a commit nor the bar's width, so the bar decides only at the
next trigger: a commit frame decides with the size the animation starts from, and the
row overflows until then (`toolbar_overflow_passes::a_margin_transition_that_widens_an_item_is_seen_at_the_next_trigger`).
A width change of the bar caused by an overlay elsewhere (a sibling's hover style, for
example) is a trigger like any other width change.

**One frame.** Every triggered bar decides in the same passes, within
`MAX_TOOLBAR_PASSES` (3) extra computes per frame shared by all bars and separate from
splits' own budget:

1. Read W and T, refresh widths, learn M from an overflowing row.
2. A stale bar that conceals something and whose row fits probes: Taffy alone attaches
   every member and detaches the », one shared compute measures them, and if the row
   then fits nothing is hidden. A probe is admitted only while two passes remain, and
   the final state is applied and computed before anything reads layout, so paint and
   hit regions never see it.
3. Decide, measuring concealed members and the » alone where their widths are unknown.
4. Apply: write core's set, re-derive the changed members' and the »'s hidden bits
   through `refresh_props`, and re-read the bar's children once.
5. Compute once for all applied bars (`Counters::toolbar_computes`).
6. A bar whose row still overflows learns M again and decides again: a fixed child
   with a percentage minimum, learned at another width, is corrected here. A bar whose
   width another bar's decision changed (a nested bar) decides again.
7. A bar the budget leaves unsettled keeps its last applied, fully computed state and
   asks for an animation frame, which finishes it. Then, when a set changed, focus is
   handed on (below), one `Renderer::after_native_concealment` closes popovers anchored
   to what concealed, re-arms those whose anchor came back and clears a focus target
   nothing took over, and the menus on the » of each bar whose set differs from the
   frame's start get their `request_close`.

**Inert bars.** These hide nothing and keep their » concealed, from the bar's base
style and declarations: a column bar, a wrapping bar (`flexWrap: "wrap"` adds lines
instead), a bar whose » is missing, hidden or absolutely positioned (a hidden item must
stay reachable), and a bar inside a list (its rows are laid out as islands, outside the
pass). A hidden or absolutely positioned member is no member. When every member is
hidden and the » and the other children still do not fit, the row overflows its edge as
it does today.

**Freezing.** A bar whose own content width changes as a result of its decision (a
content-sized bar in a row that shrinks it) freezes: it decides nothing more until the
next commit or window resize, so it cannot alternate across frames. Toolbar's documented
placement, first in the root column, stretches and never freezes. JS declares
`minWidth: 0` on the bar so its width never derives from its items.

**Cost.** A window without bars pays one `is_empty` check per frame and per commit; a
bar with no trigger O(1) per frame (a bit compare of its width). A decision is
O(children): one read of the row, the arithmetic over members and one child-list
re-read when the set changes. A live resize that changes no set costs no extra compute,
one that changes it one, holding or releasing the bar's spaces included; a commit on a
bar that hides something costs a probe and a final compute, on a bar that fits nothing. Nothing is quadratic in a bar's children,
and nothing is added to `retained/paint.rs`.

**Activation.** Every press site posts `Renderer::activation` (`retained/toolbar.rs`):
a pointer release, Enter (which goes to a
[default button](focus.md#the-default-button) first), a Space release, an assistive Press
and an automatic focus group's move. On a bar's `overflow` child while the bar conceals at least one `item` it
is `toolbar_overflow`, listing the concealed items in child order (AppKit's menu order,
not the order they left in) and never a space; on any other node, or on a » with nothing
to list, it is `press`, as before. It reads core at the moment of activation, so a
commit that ends the bar or unconceals everything makes the » press again. The cost is
one declaration read for every press, O(bar children) for the ». `toolbar.ts` mounts the
menu from the event ([JS side](#js-side)).

**Focus.** Concealed members leave the toolbar's focus group with no code of their own
(`can_focus`, `descends` and `is_group` honour `natively_concealed`), so Left and Right
pass over them, and the », the group's last cell, is reached from the last shown item.
When a decision conceals the focus target or a member holding it, focus moves to the
bar's » with the same focus-visible state, one blur/focus pair, before
`after_native_concealment` runs, so it is never cleared; when a decision conceals the »
while it is focused (everything fits again), focus moves to the bar's last item that can
take focus. The innermost concealed member or » on the target's ancestor path whose
destination can take focus decides; with none (a » JS made unfocusable), the split rule
clears focus. The same destination serves a blocking popover that closes: when the »
conceals under its open menu, revalidation closes the menu once and focus returns past
the concealed » (its return target) to the bar's last item instead of being dropped
(`Renderer::overflow_focus_destination`, used by `settle_modal_focus`). The handoff runs from layout, after the frame's last compute: like every
focus change it records the target and queues the events, with no layout and no wait on
JS; a focus style that reaches layout is laid out by an animation frame it requests,
while its paint applies in the same frame. A commit that conceals the » (JS removed the
last hidden item) goes through the commit's focus validation and clears, as any commit
that hides the focus target does. A held press on a node that conceals fires nothing:
Space completes only on the focus target, which moved, and a pointer release on a
concealed press target is not delivered.

**The » menu's close rule.** An open menu lists the set it was opened with. When a
frame's decisions leave a bar's concealed set (items and spaces) different from the
frame's start, every popover still drawn whose anchor is that bar's » gets one
`request_close`, in layer order; reopening shows the new set. When the » itself
conceals, revalidation's valid-to-invalid close is the one close. A commit that
removes a hidden item changes nothing native closes; JS's menu drops the row itself.
The rule is post-only, like revalidation: a menu JS has not closed gets one more close
on the next change. It costs O(popovers) on a frame whose set changed and nothing on
other frames.

**Accessibility.** Concealed members carry the hidden bit and are absent from the
snapshot; the » publishes while shown with the role and label JS declares (`button`,
the overflow label, as `AXTitle`) and supports Click (AXPress). JS also declares
`expanded` (false, or true while its menu is open) and the accesskit node carries it,
but VoiceOver can never read it: the pinned macOS adapter (accesskit_macos 0.26.3)
publishes no `AXExpanded` for any role, so the closed » has no such attribute, and
while the menu is open the » is not published at all, because the menu is a blocking
layer and the snapshot then holds only the topmost blocking layer and the layers after
it, not the page or the bar (desk-16 read both on screen). AppKit's » publishes no
`AXExpanded` either; its open menu is the »'s `AXMenu` child. It is an
`AXPopUpButton` with `AXShowMenu` and
`AXPress` (desk-15). Dekto's `combobox` role already publishes as accesskit's
`ComboBox`, which the pinned macOS adapter (accesskit_macos 0.26.3) maps to
`AXPopUpButton`; but that adapter implements no `accessibilityPerformShowMenu`, so no
role can expose `AXShowMenu`, and `combobox` also implies a value (the chosen row) that
the » does not have until AppKit's first open. Mirroring AppKit exactly needs an adapter
change for `AXShowMenu` and a decision on which role JS declares; neither changes the
wire.

Tests: `tests::toolbar_overflow` (thresholds in both directions and at device pixels,
jitter, order, fixed children, spaces, the » wider than an item, concealed items
unpainted and unpressable, arrows passing over them, popovers and focus) and
`tests::toolbar_overflow_passes` (extra computes, the probe and alone-measured widths,
the verify pass, the budget and its continuation frame, inert bars, freezing, 50-item
cost, no loop under hover and the margin-animation limitation),
`tests::toolbar_overflow_activation` (each press site, child order, spaces, the plain
press after the bar ends, accessibility) and `tests::toolbar_overflow_focus` (handoff
both ways with and without focus-visible, from inside an item, a focus style that
resizes, held presses, arrows and the menu close rule); `render_timing --toolbar-only`
times the gallery's bar as `toolbar.ts` emits it, alone, beside a gallery-sized tree
and above a scrolling windowed list. JS: `toolbar.test.ts` (declarations, priorities,
the opt-out's pre-overflow batches, bundle budgets) and `toolbar-overflow.test.ts` (the
menu from the event, row presses, rows that follow or lose their items, stale ids,
golden `toolbar-overflow-menu`).

## Inactive dimming

AppKit dims toolbar content and the title when the window is not key. Dekto's items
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
value in Light and 0.28–0.40 in Dark; it is not one alpha, so text declares a colour pair, not an opacity. The bar background and the unbordered symbol do not change; the
bordered symbol dims like text.

`ToolbarItem` declares `inactiveStyle.color` `#b2b2b2` (178) in Light and `#6e6e6e`
(110) in Dark on its label Text, AppKit's bordered item ink, and
`inactiveStyle.opacity` 0.4 on its icon Image, the bordered symbol's contrast ratio
(0.43 Light, 0.40 Dark): a bitmap cannot be recoloured, and an item is a button, so it
follows the bordered symbol. A disabled item keeps its 0.2917 opacity, which composes to
about 232 Light and 53 Dark against AppKit's 218 and 66: the shared disabled opacity
matches AppKit's active disabled label and is lighter than its inactive one. The item box and the bar declare
nothing; the bezel change belongs to AppKit's glass bezel, which Dekto's items do not
draw. Title text is app-owned and dims only when the app declares it, for example
`inactiveStyle: { color: { light: "#b7b7b7", dark: "#565656" } }` (AppKit's 183 and 86).

The » dims too. desk-16 measured AppKit's overflow button, a bordered button that dims
like the bordered symbol: its chevrons go from 111 to 181 in Light (on a 242 face) and
from 141 to 98 in Dark (on a 45 face) when the window is not key. A chevron's colour is
a declaration that `inactiveStyle` cannot change, so the » declares the chevron's
`inactive_color` (protocol v59), `#b5b5b5` (181) in Light and `#626262` (98) in Dark,
AppKit's values rather than the item text's 178 and 110. Paint reads the window's key
state, as the Stepper's arrows do ([chevron](chevron.md#paint-and-accessibility)), so
the activation change repaints it in the same frame as the overlays, with no commit,
no JS and no index of its own.

The wire rule is protocol [Style overlays](../../protocol.md#style-overlays).
Its index is `inactive_styled` (`retained::Renderer`), fed at commit by
`NodeChange::inactive_style` and by destruction. `Renderer::window_active` restyles the
focus target and the indexed nodes, then settles once. Test
`inactive_style::a_window_that_declares_nothing_restyles_nothing_on_activation` counts
zero restyles for a window that declares none.

## Gallery toolbar

The gallery's toolbar (`Gallery` title, a press counter, a flexible spacer, then
`Count`, `Pin` and a disabled `Share`, labelled "Gallery toolbar") uses Toolbar's
defaults, so it overflows. A headless probe of the gallery with CoreText text in the
standard titlebar (tb-4) hides nothing at 1,280, 700 and 400 points (the » stays
concealed) and all three items at 300 points, where Count alone would need one more
point once Share and Pin have left; the » then sits 8 points inside the trailing edge
and the flexible spacer takes the rest. No node escapes its card at any of those
widths. It is tested by `examples/gallery/src/toolbar.test.tsx` in both titlebar
environments and full screen, including the » menu, each case in at most one batch; card 28's "Zoom" focus group has the toolbar role but
no `window_drag`. Its title and counter declare AppKit's inactive title ink,
`inactiveStyle: { color: dark ? "#565656" : "#b7b7b7" }`, so they dim with the items
while the window is not key. The
on-screen acceptance check (TL-7) compares the bar with the native reference to within
1 point in both titlebar modes and exercises the [window drag](window.md#window-drag)
rules from the bar.

## Accessibility

The published tree has the toolbar role, its shown items in order with their labels,
the disabled item, the » while an item is hidden, and the horizontal focus group; the
accessibility unit tests cover the native role and orientation mapping. VoiceOver output and the selected background's
inactive face have not been checked.

## Invariants

- Inactive dimming is O(declaring nodes) per key change and zero work for a window
  that declares none; no per-frame work, no commit, no JS.
- A disabled item never moves the window.

Stage IDs: TL-0, TL-5, TL-7, TL-9, CUA-1, DARK-1, tb-2, tb-3, tb-4, tb-6
