# ProgressBar

`ProgressBar` (`packages/dekto/src/controls.ts`) is JS composition over two Views with no
native state: a track declaring one read-only `progressbar` semantic with the numeric
value `{now, min: 0, max: 1}`, and an accessibility-hidden fill.

## Value and fill

`value` clamps a finite number to 0..1, so rounding just past an end never throws; NaN,
infinities and non-numbers throw during render. The fill's width is the fraction of the
track's content box as a percent length. Tiny fractions print in exponent form
(`"5e-7%"`), which `"N%"` lengths accept (STYLE-EXP). Defaults: track 160 × 4 pt, radius
2, #d9dce1 in Light and white at 20/255 in Dark (`trackColor` wins over a `style`
background); fill #007AFF in both. The fill keeps
radius 2 whatever the track's, and the overflow clip is rectangular, so a custom track
radius is not traced. Fill changes snap (no native width transition), a static bar
requests no frames, and an update is one batch: a style patch for the fill and an
accessibility patch for the track.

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

ProgressBar reads `useColorScheme()`, so a live appearance change repaints the default
track in one patch-only batch. The Dark track is NSProgressIndicator's bar (determinate)
drawn offscreen under darkAqua, solved over black and white as for the
[toggles](button.md#checkbox-switch-and-radiogroup-colours) (DARK-3). Its interior is white
at 20/255 (`AppKitColor.CONTROL_FILL_DARK`, the Dark face SegmentedControl also draws, and
Picker's `"fill"`), and its fill is the nominal accent (0,122,255) in both appearances. AppKit also
strokes the track with a 0.5 pt edge (white at 29/255 in Dark, black at 32/255 in Light),
which Dekto does not draw. Its Light interior is black at 15/255, 240 on white, where Dekto
keeps #d9dce1. In a non-key window the fill turns grey 170, and Dekto keeps the accent.
NSProgressIndicator has no disabled look. None of this has been checked on screen.

Stage IDs: PB-1, PB-2, STYLE-EXP, DARK-3
