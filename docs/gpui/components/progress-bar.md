# ProgressBar

`ProgressBar` (`packages/tansy/src/controls.ts`) is JS composition over two Views with no
native state: a track declaring one read-only `progressbar` semantic with the numeric
value `{now, min: 0, max: 1}`, and an accessibility-hidden fill.

## Value and fill

`value` clamps a finite number to 0..1, so rounding just past an end never throws; NaN,
infinities and non-numbers throw during render. The fill's width is the fraction of the
track's content box as a percent length. Tiny fractions print in exponent form
(`"5e-7%"`), which `"N%"` lengths accept (STYLE-EXP). Defaults: track 160 × 4 pt, radius
2, #d9dce1 (`trackColor` wins over a `style` background); fill #007AFF. The fill keeps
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

Stage IDs: PB-1, PB-2, STYLE-EXP
