# Chevron mark

A View declaring `chevron` (protocol v50) draws AppKit's combo-box chevron (`down`) or
pop-up button pair (`up_down`) natively; ComboBox's button and Picker declare it. Since
v58 it also draws `double_right`, two right chevrons for a toolbar's overflow button,
which `Toolbar`'s » declares ([toolbar](toolbar.md#js-side)), and since v59 it may
declare an `inactive_color` drawn while the window is not key. `search` (v69) is not a
chevron but [SearchField](search-field.md)'s magnifier, the same kind of mark.
`dekto_gpui::retained::chevron` builds the marks, the numeric Stepper's mitre-joined
arrows ([stepper](stepper.md)) and the round-capped date arrows ([date picker](date-picker.md)),
all chevrons from one stroke builder (`chevron::Stroke`), and the magnifier (`chevron::magnifier`);
`retained::paint::native::record_chevron` records them.

## Measured targets

An offscreen probe rendered NSComboBox and NSPopUpButton at regular size into 2x bitmaps
(never key, so the inactive look; macOS 26.5.1):

- NSComboBox: a 7.5 × 4.5 pt chevron (15 × 9 px) whose box is centred exactly in its
  button, with whole-pixel edges (as CUA-3 measured on screen), the same enabled,
  disabled, Light and Dark.
- NSPopUpButton: an up over a down chevron, each 7.5 × 4.5 pt, centres 6 pt apart; a
  pull-down draws one down chevron.
- Stroke: 45 degree arms, a 1.45–1.55 pt stroke, round caps and join, about 14 pt² of
  ink per chevron. Offscreen inks differ from on-screen ones, so the ink is what JS
  declares.

## Template

The marks are built once, in the same `LazyLock` (`chevron::TEMPLATES`) as the Stepper
and date arrows; paint only translates them. `MARK` has reach
3.0 pt and half stroke 0.75 pt, so the box is exactly 7.5 × 4.5 pt; `PAIR_PITCH` is
6 pt. Each chevron is 18 triangles tiled without overlap, because GPUI blends each path
triangle over the last and an overlap would double a translucent ink. Cap and join
vertices lie on the box's extreme points, so the path bounds are the true ink box, which
is also the View's intrinsic size on auto axes (`chevron::intrinsic` through
`layout::native_intrinsic`).

`double_right` is `NSToolbar`'s overflow mark: two right chevrons of about 15.5 × 14 pt
of ink on a 38 pt round button (26 pt label-only), grey 111 in Light and 141 in Dark
(desk-15, on screen at 2x). It keeps the stroke rule of the other marks (1.5 pt across,
45 degree arms, round caps and join) and fits the box with a longer reach:
`OVERFLOW_MARK` reaches 6.25 pt, so one chevron turned to point right is 7.75 × 14 pt,
and the second follows `OVERFLOW_PITCH` (one chevron's width, 7.75 pt) later, so the
pair spans exactly 15.5 × 14 pt, the View's intrinsic size. desk-15's capture reads a
pitch of about 7 pt and about 31 pt² of ink a chevron with its antialiasing fringe, where
this mark has about 28 pt² of exact area: AppKit's stroke looks about a tenth heavier,
which the shared stroke rule does not follow. The mark is the same size in the compact
bar's smaller » (AppKit's label-only glyph is smaller; not fitted).

`search` is `NSSearchField`'s magnifier, fitted to the field drawn off screen at 8x on
macOS 27.2 (hue-11c). In the field's 24 pt frame AppKit inks 12.5 × 12.5 pt from (7.5, 6.0):
a lens of outer radius 5.0 with a 1.1 pt stroke, and a 45 degree handle with a round end and a
1.4 pt stroke. AppKit's glyph is a bitmap there, so the strokes are good to about 0.1 pt. Our
lens is a ring of 32 corners, 0.02 pt inside the circle at most. The handle starts on the
lens's outer edge, so no triangle of it lies over the ring and a translucent ink stays even.
Our handle reaches 0.2 pt further right than AppKit's, so that the box is square.

## Placement on device pixels

`chevron::path` centres the box in the content box and rounds its origin to whole device
pixels, so at 2x the 15 × 9 px box lies on pixel edges as AppKit's does; drift from the
centre is at most half a device pixel. `f32::round` breaks ties away from zero, so a mark
at negative window coordinates (off screen) rounds the other way.

AppKit places chevron boxes by no single rule, so each mark follows the control it
imitates. NSDatePicker lays each arrow box 0.25 pt up and left of its half's centre at
both sizes and scales, and the date arrows follow it (`stepper::DATE_BOX_SHIFT`,
[date picker](date-picker.md#arrows-and-chevrons)); centring had put the Up box half a
pixel low and the pair 19 px apart against AppKit's 20 (CUA-6). The NSPopUpButton pair
and pull-down sit 0.5 px below the centre of their frame and a 1x ComboBox reads neither
centred nor floored, so the mark keeps rounding: floor would lift a Picker whose centre
lands on a whole pixel by one device pixel. At 2x the ComboBox and gallery Picker centre
on half pixels, where both rules agree. The numeric Stepper's mitred ST-7 shape stays
unchanged: no translation fits both its chevrons, so its Up/Down spacing, not its
alignment, is the mismatch ([stepper](stepper.md#chevrons)). The evidence is Dekto's
triangles through DP-FIX-7's 4x MSAA emulator against AppKit's coverage maps.

## Paint and accessibility

`Interest::CHEVRON` is a bit of the `NATIVE` mask, so Views without a chevron take no new
branch ([paint loop](paint-loop.md#native-content)). The out-of-line `record_chevron`
pushes one `PaintOp::Path` in the declared colour, resolved for the window there (HUE-1),
times the inherited opacity, after the
background and before children and border, under the clip in effect, and nothing at zero
opacity. While the window is not key, a declared `inactive_color` (v59) replaces the
colour (`chevron::ink`): paint reads the traversal's `inactive` flag, which the Stepper
and date arrows already read, and the surface's activation change notifies, so the next
frame repaints the mark with no commit and no JS. A mark without one keeps its colour
in both states. Both take one colour, a pair or a system colour's name. `Toolbar`'s » declares one ([toolbar](toolbar.md#inactive-dimming));
ComboBox and Picker do not, since no inactive ink of theirs has been measured, nor does SearchField, whose magnifier AppKit draws alike in both. The mark adds nothing to accessibility. Still to check on screen: antialiasing
of the 1.5 pt stroke against AppKit at 1x and 2x (GPUI uses 4x MSAA for paths), the Dark
inks, and whether the active pop-up's accent box and white chevrons should be built.

Stage IDs: CHEV-1, CHEV-ALIGN, CUA-3, CUA-6, DP-FIX-7, HUE-1, ST-7, tb-4, tb-6, hue-11c
