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
which takes no press, focus or selection, so a press on it drags the window. The
package declares no overflow roles yet (tb-4), so items still shrink with flex to their
30 or 36 point minimum; the native pass that hides whole items is described under
[Overflow](#overflow).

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

## Overflow

A View declaring `toolbar.bar` ([protocol](../../protocol.md#toolbars)) hides whole
`item` and `space` children ("members"), as `NSToolbar` does, when its content box
cannot hold them, and shows its `overflow` child (the » button) while an item is
hidden. `retained/toolbar.rs` decides after the frame's base or split compute, with no
commit and no JS, and writes core's concealed set (`Tree::set_toolbar_concealed`);
concealed nodes are hidden like a collapsed split pane, so paint, hit regions, focus
traversal, popover anchors and accessibility skip them with no change of their own.
Activating the » posts `toolbar_overflow`, focus on a concealed item moves to the », and
an open menu on the » closes when the hidden set changes (below); the package turns
overflow on in tb-4.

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
space with `flexGrow: 1` and an 8 point minimum (tb-4's flexible spacer) counts 8
points in every need that keeps it, never in M. Concealed members and the » are
detached Taffy roots; one whose width is unknown is laid out alone at max-content
(`compute_intrinsic_island`), with its style and text kept current by the commit that
changed them.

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
`minWidth: 0` on the bar (tb-4) so its width never derives from its items.

**Cost.** A window without bars pays one `is_empty` check per frame and per commit; a
bar with no trigger O(1) per frame (a bit compare of its width). A decision is
O(children): one read of the row, the arithmetic over members and one child-list
re-read when the set changes. A live resize that changes no set costs no extra compute,
one that changes it one; a commit on a bar that hides something costs a probe and a
final compute, on a bar that fits nothing. Nothing is quadratic in a bar's children,
and nothing is added to `retained/paint.rs`.

**Activation.** Every press site posts `Renderer::activation` (`retained/toolbar.rs`):
a pointer release, Enter, a Space release, an assistive Press and an automatic focus
group's move. On a bar's `overflow` child while the bar conceals at least one `item` it
is `toolbar_overflow`, listing the concealed items in child order (AppKit's menu order,
not the order they left in) and never a space; on any other node, or on a » with nothing
to list, it is `press`, as before. It reads core at the moment of activation, so a
commit that ends the bar or unconceals everything makes the » press again. The cost is
one declaration read for every press, O(bar children) for the ». `toolbar.ts` mounts the
menu from the event (tb-4).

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
snapshot; the » publishes while shown with the role, label and `expanded` state JS
declares (tb-4: `button`, the overflow label, expanded while its menu is open) and
supports Click (AXPress). AppKit's » is an `AXPopUpButton` with `AXShowMenu` and
`AXPress` (desk-15). Tansy's `combobox` role already publishes as accesskit's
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
times the gallery's bar.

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

Stage IDs: TL-0, TL-5, TL-7, TL-9, CUA-1, DARK-1, tb-2
