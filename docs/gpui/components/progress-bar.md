# ProgressBar

`ProgressBar` (`packages/dekto/src/controls.ts`) is JS composition over Views with no
native state: a track declaring one read-only `progressbar` semantic with the numeric
value `{now, min: 0, max: 1}`, its edge, and an accessibility-hidden part that shows the fill.

| View  | What it is                                                                                                              |
| ----- | ----------------------------------------------------------------------------------------------------------------------- |
| Track | 160 × 8 pt, radius 4: black at 15/255 in Light, white at 20/255 in Dark                                                 |
| Edge  | Over the whole track, half a point: black at 18/255, white at 10/255. Only a track with no look of the app's own has it |
| Shown | The value's share of the track's content box, 4 pt at least, with `overflow: "hidden"`                                  |
| Fill  | In it: as wide, 8 pt at least, radius 4, `"accent"`                                                                     |

The track's 160 pt is a default only. A width is definite, so it wins over a stretch: until
controls-1 a bar styled `alignSelf: "stretch"` stayed 160 pt wide in a wider column. When the app's
`style` has no `width` and says `alignSelf: "stretch"`, the track takes a registered style without
the width, with a `minWidth` of 160, and the bar spans its parent. In a row a stretch is vertical,
so the minimum keeps such a bar at 160 pt instead of its fill's 8; an app's `minWidth` replaces it.
A grow keeps the default: the width is only the basis it
starts from, and controls-1's on-screen probe showed a `flexGrow: 1` bar filling a wide row and
shrinking to fit a row of 120 pt, before the change as after. Slider has no default width (only
its 16 pt height), so a stretch already reaches it. A Stepper and a DatePicker's field get their
native width in dekto-gpui (`layout::native_intrinsic`) whenever their style sets none, so a
stretch leaves them at that width, as the same probe showed.

## Value and fill

`value` clamps a finite number to 0..1, so rounding just past an end never throws; NaN,
infinities and non-numbers throw during render. The fill's width is the fraction of the
track's content box as a percent length. Tiny fractions print in exponent form
(`"5e-7%"`), which `"N%"` lengths accept (STYLE-EXP). `trackColor` wins over a `style`
background. 8 pt with round ends is NSProgressIndicator's bar, off screen and
on (hue-11's probe); it was 4 pt before hue-11a. Fill changes snap (no native width transition),
a static bar requests no frames, and an update is one batch: a style patch for the shown part and
an accessibility patch for the track.

**A short fill (hue-12).** NSProgressIndicator draws the same 4 pt of fill from 0 to 5 %, cut by
the bar's round end, and above that a capsule of its own. Dekto's fill is at least 8 pt wide, the
bar's two round ends, so it begins as the bar does, and a clip cuts it off at the value, at 4 pt
at the least. Nothing sticks out of the bar's end, as a fill of 3 pt did before. The clip is the
View's own rectangle, because `overflow: "hidden"` does not round
([protocol](../../protocol.md#style-values)), and so three things differ from AppKit:

- The right side of a fill under 8 pt is straight. AppKit's 4 pt are rounded there by up to 1 pt.
- Between 2.5 and 5 % Dekto's fill grows from 4 to 8 pt. AppKit's stays at 4 and then jumps to 7.4.
- The fill keeps radius 4 whatever the track's, so an app's own track radius is not traced.

A clip with round corners would draw the first and the last as AppKit does, but native has none.

## Numeric accessibility values

`progressbar` maps to AccessKit `ProgressIndicator`, which the pinned macOS adapter maps
to AXProgressIndicator. `retained::a11y::describe` publishes the validated numeric value,
minimum and maximum for realized and unrealized nodes alike. For a ProgressIndicator with
a numeric value it omits the string value, because the adapter reads the string first
(accesskit_macos-0.26.3/src/node.rs:322–338) and would hide the NSNumber. Other
declared-value roles publish both; Label-role nodes, TextInput, Slider and Stepper keep
their native values. Numeric-only commits take the accessibility-only fast path (no
layout, style or paint derivation), and whole-object replacement removes stale numbers.
Live AX attributes, VoiceOver speech and update announcements have not been checked.

## Appearance

ProgressBar declares its track as a pair and its fill as `"accent"`, so native turns both and
no batch is sent (HUE-1). The Dark track is NSProgressIndicator's bar (determinate)
drawn offscreen under darkAqua, solved over black and white as for the
[toggles](button.md#checkbox-switch-and-radiogroup-colours) (DARK-3). Its interior is white
at 20/255 (`AppKitColor.CONTROL_FILL_DARK`, the Dark value of the `"fill"` that SegmentedControl and
Picker draw), and its fill is the accent. Its Light interior is black at 15/255, #f0f0f0 on white;
until hue-12 Dekto drew #d9dce1, which a screen showed as clearly darker (desk-23).

**The edge (hue-12).** AppKit strokes the empty part with half a point that comes to black at
32/255 in Light, #dfdfdf on white, and white at 29/255 in Dark, #383838 on the 30 window. Its fill
covers the edge. A border of the track's would be drawn over the fill and make it smaller, so the
edge is a View of its own between the two, and costs one node. At 1x it is a whole pixel. A track
with a background, a border or a corner radius of the app's own, or a `trackColor`, has no edge:
the rule a TextInput's frame has (`framed` in `style.ts`).

In a window that is not key the fill turns opaque grey 170, as AppKit's does
in both appearances and under every accent, through the fill's `inactiveStyle`, so a key
change sends no batch; the track does not change (hue-5d). An app's `color` turns grey too:
NSProgressIndicator has no colour of its own to compare, NSSlider greys its
`trackFillColor`, and NSLevelIndicator keeps its `fillColor`. NSProgressIndicator has no
disabled look.

Stage IDs: PB-1, PB-2, STYLE-EXP, DARK-3
