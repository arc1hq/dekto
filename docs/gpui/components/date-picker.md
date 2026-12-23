# Date picker

`DatePicker` is a date-mode Stepper (a Stepper with `date` set) drawn and driven
natively, plus an optional calendar overlay. `DateCalendar` is the inline month
calendar. The field lives in `retained/date_field.rs` (`DateFields`, `DateRow`, the
date keys and commit rules) and in the date branch of `paint::record_stepper`; it
shares the hold, chrome and colours of the [stepper](stepper.md). Core owns the value
and the edit buffer's digit rules (`dekto_core::civil`: `PendingDigits`, `date_step`;
`Tree::step_stepper_date`, `Tree::set_stepper_date`); the renderer holds each leaf's
pending buffer and segment cursor (`DateFields`), and the surface the buffer's commit
timer (`Surface::date_timer`). The calendar and the overlay are JS compositions in
`packages/dekto/src/date-calendar.ts` and `packages/dekto/src/date-picker.ts`. Grid
navigation and declared entry are the shared [focus](focus.md) mechanism.

Nothing changes for a numeric Stepper or any other node. Style conversion reaches the
date code only from the Stepper kind match, paint only from `nodes::Interest::STEPPER`
and one `date.is_some()` branch in `record_stepper`, and key routing only after one
emptiness test while the tree has no date leaf. Date leaves have no `NodeState` field:
their state is a `NodeMap` in `DateFields`, filled at restyle and emptied in
`retire_resources`.

## Locale and text

`Surface::flush_environment` hands each published snapshot to `Renderer::set_locale`,
which does nothing when the `Locale` value is equal, as it is on bounds, appearance and
time-zone republishes. A different locale moves a renderer-local revision, parses
`date_pattern` once, drops the widest-text cache and restyles only the date leaves. A
surface without an environment controller uses `Locale::en_us()`. Segments: `M`
unpadded, `MM` and `dd` zero-padded, `y` the full year (at least one digit). Each digit
maps through the locale's `digits`; literals, bidi marks included, are kept as written.

## Size

The widest text puts the widest of the ten locale digits, each shaped alone, in every
digit position: four for the year, two each for month and day. It is measured once per
(locale revision, font) with 11 shapes and never depends on the value. GPUI's text
system is bound at the first `layout`, because `convert_styles` has no window. The
default font is the 13 pt system font (`DEFAULT_FONT_SIZE`, `NSDatePicker`'s regular
control font), not the protocol's 14.

The field is the text plus 2.5 pt left and 2.75 pt right (`TEXT_INSET`), and without
arrows that is the intrinsic width. The height is `ceil(1.2 × size) + 5`
(`FIELD_PADDING`): 21 at 13 pt, 19 at 11 pt. With arrows an arrow column follows the
field: a gap and the face, whose last half point (1 pt at the small size) stands out of
the leaf, as AppKit's does. The height is then the larger of the field's and the
column's. There is no control-size prop, so the font size picks one of two measured
columns (`ArrowMetrics::of`), stepping at 12 pt as AppKit's control sizes do, and scales
it by font size over the column's own size:

| Column (`ArrowMetrics`) | Font  | Gap    | Face    | Overhang | Hit reach | Height | Bezel inset |
| ----------------------- | ----- | ------ | ------- | -------- | --------- | ------ | ----------- |
| `SMALL_ARROWS`, < 12 pt | 11 pt | 7 pt   | 11 × 16 | 1 pt     | 3 pt      | 22 pt  | 0           |
| `REGULAR_ARROWS`, ≥ 12  | 13 pt | 7.5 pt | 13 × 20 | 0.5 pt   | 3.5 pt    | 26 pt  | 1 pt        |

Both columns draw 7.5 pt wide chevrons. The small reach is derived from the small
`NSStepper`'s 17 pt frame, not clicked. A patch of `date.arrows` restyles the leaf.
`layout::native_intrinsic` applies the result as it applies the Stepper frame
([stepper](stepper.md#size)): rounded once to device pixels, a declared side wins, and
on an auto axis the frame is also the minimum.

The line is shaped with tabular digits (`tnum`), as the font `NSDatePicker` has unless
an app sets one: 8.112 pt each at 13 pt and 6.993 pt at 11 pt, with `/` 3.885 and
3.416 pt (CoreText, macOS 27.2). The regular size then has AppKit's own widths at 2x in
every field order, and the bezel and the arrow face AppKit's places (hue-12's offscreen
probe of `sizeToFit` and its pixels; points from the frame's left):

| Order                | With arrows | Bezel ends | Face starts | Without arrows |
| -------------------- | ----------- | ---------- | ----------- | -------------- |
| d/M/y (en-AU), M/d/y | 98          | 78         | 85.5        | 78             |
| dd.MM.y (de-DE)      | 97.5        | 77.5       | 85          | 77.5           |
| y-MM-dd (sv-SE)      | 102.5       | 82.5       | 90          | 82.5           |
| y. M. d. (ko-KR)     | 108.5       | 88.5       | 96          | 88.5           |

The small size is 85 pt wide with arrows and 68 without where AppKit has 84 and 67: AppKit
sets the small digits about a point closer together than their advances. Two heights are
AppKit's before macOS 27: the picker with a stepper is now 24 pt tall and the small one 20,
ours stay 26 and 22. GPUI's test shaper has fixed advances, so the `date_field` unit tests
(`the_regular_field_has_nsdatepickers_places_in_every_order` and its neighbours) check these
numbers and the slot geometry from the measured advances, and the windowed tests check the
formulas under the test shaper.

## Segment slots and shaping

Each segment sits in a fixed slot of its digit count times the widest digit's advance
(two for month and day, four for the year, whatever the padding), its digits
right-aligned in it; each literal takes its shaped advance between the slots. The slots
tile the widest text, so nothing moves with the value. With tabular digits a two-digit
month or day and the year fill their slots, so "17/11/2026" has no space of its own in
any field order. An unpadded one-digit field keeps one digit's width free on its left
("1/ 5/2026"), as `NSDatePicker`'s does. Digits of a font without `tnum`, as some
locale's own digits may be, right-align in slots of their widest. With the measured
advances every slot lies within 0.3 pt of where `NSDatePicker` draws its selected fill,
for M/d/y, d/M/y, dd.MM.y, dd-MM-y, y-MM-dd, y/M/d and "y. M. d." (macOS 27.2, off
screen).

`Slots::new` lays the pieces out from the shaped line's own positions at each reshape,
sorted by shaped x so bidi marks keep their visual order, and keeps one shift per piece,
shared with each recording by `Arc`. `DateRow::paint` paints the glyphs itself, as
GPUI's line painter does (same baseline, `paint_glyph` and layer), adding its piece's
shift and its run's colour to each glyph and skipping transparent ones.

Each leaf holds one `Arc<LineLayout>` from `layout_line`, keyed by the value, the
pending digits shown, the locale revision and the font (size and weight bits). Colour
is not in the key: decoration runs are applied at paint. Selection, focus, window
activation, appearance and opacity never reshape, and a quiet frame or a recolour
shapes and computes nothing. GPUI's frame cache does not own the layout.

## Paint

The order is the bezel, the arrow face, the selected-segment fill, then the text. One
`PaintOp::Date` names a `Scratch::date_rows` entry: the shaped line, its origin and at
most three colour runs. Text and fill are clipped to the leaf inside the clip in
effect. A leaf with nothing visible records nothing.

### Bezel

A rounded rectangle with a 1 pt border (`BEZEL_BORDER`) behind the text area, its edges
snapped to device pixels, painted over the leaf's own declared background and border.
With arrows it covers the leaf less the arrow column, inset by the column's (scaled)
bezel inset at top and bottom: 1 pt at the regular size, 24 pt of the 26 pt frame; none
at the small size, the whole 22 pt frame, 3 pt above and below the 11 × 16 face (CUA-4
C4-3: AppKit's small border rows span its 22 pt frame). The outer radius is 6.5 pt at
both sizes (`BEZEL_RADIUS`; C4-2: one fit of the 2x corner read AppKit's 6.25 regular
and 6.5 small, and Dekto's known corners 0.25 low).

Without arrows it is drawn 1 pt outside the leaf on every side (`FIELD_OUTSET`), as
AppKit draws an 81 × 23 bezel for its 79 × 21 frame (C3-2; [text input](text-input.md)
found the same for text fields, TI-1), with a 6 pt outer radius (`FIELD_RADIUS`) fitted
to an offscreen `NSDatePicker` probe. Layout, hit testing and the intrinsic size keep
the frame, so a parent that clips tightly cuts the outer point off.

Colours are `StepperColors::bezel` and `bezel_border`, picked by
`SelectionColors::with_appearance` with the rest of the Stepper chrome: Light fill 255
and border 243, Dark fill 30 and border 40 (CUA-2 captures), so the Dark label ink
(223) never sits on a white card. A disabled field keeps its bezel and dims its ink and
arrows, as a disabled Stepper dims its face; TextInput has no native disabled look to
match.

### Arrows and chevrons

The arrow face is the Stepper chrome (`record_chrome`) on the column's face (13 × 20 at
13 pt, 11 × 16 at 11 pt), centred vertically, its overhang out of the leaf's right edge: a
parent that clips tightly cuts that half point off. There is never a ring: a date field has no whole-field focus ring. Inactive-window
chevrons grey as a numeric Stepper's do ([stepper](stepper.md#inactive-window)).

The chevrons are 7.5 pt wide at both sizes (about 4.5 tall), drawn with
`NSDatePicker`'s own stroke (`Chevrons::Date`), not the numeric shape
(`Chevrons::Numeric`). A width cannot tell the two apart (a date field near 20 pt would
have scale 1), so `stepper::Look` carries the variant. The shape is
[chevron](chevron.md)'s round-capped, round-joined builder (`chevron::Stroke`, shared
with the CHEV-1 ComboBox mark) with `chevron::DATE_STROKE`: reach 3.09 and half stroke
0.66, a 1.32 pt stroke at 45 degrees in a 7.5 × 4.41 pt box. It is anchored by
`DATE_BOX`, 7.5 × 4.5 pt, laid `DATE_BOX_SHIFT` (0.25 pt) up and left of its half's
centre, as AppKit lays it at both sizes and at 1x and 2x; at 2x, with the centres
snapped to device pixels, the 15 × 9 px box lies on whole pixels, and the apex touches
the box edge it points at ([chevron](chevron.md) holds the CHEV-ALIGN evidence).

Ink coverage is the spec. `NSDatePicker` inks 13.05 pt² per chevron at 2x (13.03–13.06
offscreen at both sizes and appearances; CUA-5 C5-3 on screen) and 13.03 at 1x. The
`retained::stepper` MSAA tests rasterise the real paths through an emulation of GPUI's
4x MSAA with Metal's standard sample positions and require each date chevron within 5%
of 13.05 at 2x (it reads 12.81) and of 13.03 at 1x (13.25–13.5), and the boxes on
AppKit's pixels. A least-squares fit to AppKit's 2x coverage gives a 1.35–1.39 pt
stroke. The numeric shape scaled to 7.5 pt read 10.1875 pt², and CHEV-1's 1.5 pt
stroke would read 13.69 (+4.9%), at the edge of the bar. Near the date arrows'
pixel phase the reading jumps up to 15% for a 0.05 pt change of stroke or anchor, so
the constants come from the middle of a plateau, not the exact-area optimum.

`stepper_geometry` returns the arrows' hit area, `NSStepper`'s frame: from the reach
left of the face (3.5 pt at 13 pt, 3 pt at 11 pt) to the leaf's right edge, the full
height, split at the face's middle; `None` without arrows. A date field never dims an
arrow at min or max, as `NSDatePicker` does not (`stepper::Unavailable::of`, CUA-2); a
step at the bound changes nothing and posts nothing.

### Text

The origin is the left inset (2.5 pt, with arrows and without), centred vertically,
and without arrows a quarter point lower (`FIELD_DROP`, scaled), which puts the digits on
AppKit's baseline at 2x: 15.5 pt down the 21 pt frame at 13 pt and 13.5 pt down the 19 pt
one at 11 pt. It is snapped to device pixels. The ink is the declared `color`, otherwise the appearance's label ink
(`StepperColors::ink`, or `disabled_ink` when disabled).

### Selected segment

The selected segment is the renderer's cursor, by default the pattern's first segment.
Its fill (`content_active`, the system accent from the list selection lane) and white
ink (`alternate_selected_text`) show only while the leaf is the emphasised focus
target: focused, in the active window, with the surface holding GPUI focus. In an
inactive window there is no fill and no grey. The fill covers the segment's whole slot
plus 1 pt a side (`SEGMENT_PAD`): 18.2 × 16 pt for a two-digit slot at 13 pt (AppKit:
18 to 18.5 × 16). Its height is 16 pt (`FILL_HEIGHT`) scaled with the font and centred on the
line box, radius 4 pt (`SEGMENT_RADIUS`), edges snapped to device pixels.

Pending digits paint unpadded, right-aligned in the full slot under the full fill, and
typed leading zeroes collapse into the value, so a zero buffer paints one `0` (NP-1 R2).
An empty buffer keeps the committed text's glyphs and space but paints them transparent,
still selected (NP-1 R1). A rejected digit changes nothing on screen. `set_date_cursor`
and `date_segments` (the latest recorded segment rectangles in pattern order) are test
probes.

## Keys

Typing, stepping, the timer commit and held arrows store the value in core, post
`value_change` and repaint natively. Key events still reach JS for every key, consumed
or not. `route_date_key` is the `DateField` handler in the key router's `NAVIGATION` order
(`retained/focus/keys.rs`): after the combobox, layer
cancel, the menus and type-ahead, before reorder, list and group navigation, Tab traversal and
Enter/Space activation. It is reached only when the renderer has a date leaf and acts
only when the focus target is one (one hash lookup); `date_key` is `#[cold]`.

Up and Down with Alt, Cmd or both (no Shift, Control or Fn) step exactly as Up and Down
do, as `NSDatePicker` does (`is_step_chord`; C3-4), and never open a `calendarOverlay`,
whose JS opens only on an unmodified Return. Every other chord with Control, Alt, Cmd or
Fn has no field meaning. A focused date field keeps Enter from a
[default button](focus.md#the-default-button), also without a calendar to open.

| Key                                                                    | Behaviour                                                                                                                                                                   | Consumed            |
| ---------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------- |
| Right / Left                                                           | Commit or discard, then the next or previous segment, wrapping.                                                                                                             | yes                 |
| Tab / Shift-Tab                                                        | Commit or discard. Inside: the next or previous segment. At the last (first) segment, ordinary traversal leaves the field.                                                  | inside yes, edge no |
| Up / Down, OS repeats included; also with Alt, Cmd or both             | `adjust_stepper`: commit or discard, then `Tree::step_stepper_date` on the same segment. An unchanged value posts nothing.                                                  | yes                 |
| Digit (`key_char` `0`–`9` or one of the locale's digits)               | `PendingDigits::push`. `Pending` and `Rejected` (the digit dropped, the buffer kept open) re-arm the timer from this key. `Complete` commits at once and keeps the segment. | yes                 |
| A pattern literal's character (no whitespace, no bidi or format marks) | Commit or discard, then the next segment. At the last segment it only commits.                                                                                              | yes                 |
| Backspace / Delete                                                     | Drop the buffer's last digit, or start a buffer of the displayed digits minus the last. Cancels the timer and never arms it.                                                | yes                 |
| Escape, Home, End, PageUp, PageDown, Enter, Space, letters             | No field meaning. Routing is unchanged and a buffer stays pending.                                                                                                          | no                  |

### Digits

For digit d on buffer b (no buffer counts as b = 0), c = b × 10 + d is checked against
the segment's real range given the other segments: day 1 to the month's length, month
1–12, year 1–9999 (NP-1 R2). If c is in range the buffer becomes c, complete when
c × 10 exceeds the maximum, so completeness is by value, not digit count: day `4` and
day `0`,`5` commit at once; day `3` in November, day `0`,`2`, month `1` and month
`0`,`1` wait. A year completes at four value digits, so typed leading zeroes do not
count (`0`,`0`,`2`,`0` waits as year 20). If c = 0 the buffer is a zero buffer, shown as
one `0` with the timer armed; it never stores, and a commit discards it. If c is out of
range the digit is dropped and nothing of it paints, while the buffer stays open and
unchanged and the timer restarts from this key: November `3`,`1`,`0` is the 30th, and
`3`,`1`,`2` commits the 3rd 500 ms after the `2`. A digit outside ASCII and the
locale's own ten is not accepted. The leaf registers no platform text handler
(`focused_input` is `None`), so digits arrive as plain key events and IME plays no
part.

### Backspace and Delete

With no buffer, Backspace starts one from the stored field's displayed digits minus the
last (`PendingDigits::backspaced`, given whether the pattern pads the segment): `17`
leaves 1, a padded `05` leaves a zero buffer, an unpadded `5` leaves an empty buffer,
year `2026` leaves 202. With a buffer it drops the last digit, and one digit becomes
empty (NP-1 R1). Since Backspace never arms the timer, its remainder waits for the next key or a blur (NP-1 measured a remainder that survived
1.7 s and committed only at blur): typed `1`, Backspace never commits; `1`,`2`,
Backspace leaves 1 until blur. A digit after Backspace appends under the digit rule:
`17`, Backspace, `2` is the 12th at once; padded `05`, Backspace, `2` waits as `2`.
Forward Delete does what Backspace does (not measured).

### Commit or discard

A commit is `PendingDigits::commit` against the live value, min and max, stored through
`Tree::set_stepper_date` when the value changes. A buffer of at least 1 stores
literally (Backspace on year 2026 and a blur store year 202), then the whole date clamps
to `[min, max]`. An empty or zero buffer is discarded and the stored value shows again.
Commit points: `Complete`, the timer, a segment move, Tab, a separator, Up/Down, blur,
window deactivation and any primary press (`press_date`, at the press's start, beside
the composition commit). A day step moves one epoch day (`civil::date_step`), carrying
across months as `NSDatePicker`'s does: `17`, Backspace, Down commits the 1st, then
steps to October 31.

A JS value request while digits are pending drops the buffer, because the digits were
typed against a value the user no longer sees; core's reply is the only event. A buffer
whose value revision moved (JS replaced a controlled value) or whose leaf became
disabled is dropped, never committed. Destroying the leaf drops the buffer with no
event. A separator at the last segment commits and stays, as Tab does not wrap there.

### Segment cursor and focus

`DateFields` keeps the cursor for the one focused date leaf: the leaf (`focused`), its
selected segment and edit buffer, and a generation that moves on every buffer edit and
clear. The buffer is one private `Buffer` (the `PendingDigits`, the value revision it
started against, and whether the timer runs for it, `armed`), so clearing it clears all
three. `Renderer::settle_date` keeps the cursor in line with Dekto focus: a blurred leaf
commits its buffer and loses its cursor, so its next focus starts fresh; a newly focused
leaf enters at the pattern's first segment, or at its last after Shift-Tab; on window
deactivation the focused leaf commits. `Surface::arm_date_timer` runs the settle and `arm_stepper_timer` calls it first,
so every site that re-arms the Stepper hold (key dispatch, presses, commits,
`cancel_press`) settles the cursor too, and the activation observer calls it after
`window_active`.

Shift-Tab sets an entry flag (`DateFields::set_entry_reverse`). The settle after the
key consumes it when it focuses a date leaf and otherwise clears it, unless a list
traversal is still pending (`focus.traversal`), which lands later (`finish_traversal`)
and should still enter at the last segment; no test covers that list case. Every
primary press clears the flag, so a field a press focuses enters at its first segment.
A blur by Tab or by a press commits before focus moves. Any other blur (focus
validation after a commit, a modal restore) commits at the next settle, so its
`value_change` follows the `blur` event.

### Timer

`Surface::date_timer` owns at most one task. `arm_date_timer` compares the renderer's
`date_deadline()` (the buffer generation while an armed buffer exists, else `None`)
with the generation it armed; a different one drops the task, which cancels it, and
spawns one `background_executor().timer` of 500 ms (`DATE_COMMIT_DELAY_MS`). The wake
checks its generation again, commits through `expire_date` (a zero buffer is
discarded), re-arms (to nothing) and notifies for a frame. A fatal apply, window close and app quit cancel it with the Stepper timer. Tests drive it
with `advance_clock`.

## Pointer

Any primary press first commits pending digits.

- On the text (outside the arrows' hit area): the press takes pointer focus (not
  keyboard-visible) and selects the segment under the pointer, else the horizontally
  nearest one, from the slot rectangles of the latest recording. It is not consumed
  (`StepperPress::DateText`): it marks and presses the pressable ancestors under it, and
  its release delivers their `press`, so a `calendarOverlay` anchor View opens on a
  click on the text, as `NSDatePicker` does. It starts no input caret, text selection,
  slider, list-selection or reorder gesture, and claims no window drag.
- In the gap between the bezel's right edge and the arrows' hit area (4 pt at both sizes,
  `DateFields::in_arrow_gap`): pointer focus, consumed, with no segment change, no step
  and no ancestor press, so no overlay opens (C3-5: AppKit did nothing there on a
  focused picker).
- On the arrows: the press steps the selected segment (the first segment on a field the
  press just focused) and is consumed. The hold stores the
  segment at press-down, and its repeats step that segment even if a key moves the
  cursor. Core's `repeatable` is exact in date mode for every segment, so a held arrow
  stops at max or min.
- On a disabled, hidden or out-of-scope field: consumed whole.
- A first click on the field, or on a calendar's day or header, only brings a window behind
  forward, with no overlay: `NSDatePicker` accepts none
  ([the first click](window.md#the-first-click), hue-13). A click with Command alone held, which
  leaves the window behind, acts on the field as in a key window (prs-1). In a calendar it only
  moves the focus there, to the day that Tab enters it on, and picks nothing (prs-2).

## Core setters

Two O(1) native setters sit beside `Tree::adjust_stepper`: `Tree::step_stepper_date`
(`civil::date_step`, returning `StepperAdjust`) and `Tree::set_stepper_date` (clamped to
`[min, max]`). Neither changes the tree revision. Both refuse a missing node, another
kind, a numeric Stepper (`StepperAdjustError::NotDate`), a disabled Stepper and an
exhausted value revision, and leave the tree unchanged.

## Field accessibility

A date Stepper publishes one AccessKit `DateInput` (macOS `AXDateField`) with no
per-segment children. Its value is the long date in the environment locale, formatted
natively from `long_date_pattern`, `months`, `weekdays` and `digits` ("Sunday, November
15, 2026" for en-US); without TextRun children AccessKit publishes it as a plain value.
The private `Format` parses the long pattern once per adopted locale. `E` and `EEEE`
both give the full name, because the snapshot carries no short names. The weekday is
`(day + 4) mod 7` on the epoch day (1970-01-01 was a Thursday), so no `Date` is
involved. No numeric value, min, max or step is published, since epoch days mean
nothing to a listener. A declared `accessibilityValue` is ignored, as on every native
control; the label is `accessibilityLabel`, and `disabled` maps as on a numeric
Stepper. The published box is the whole field (a numeric Stepper still publishes its
clipped arrow box; `stepper_geometry` is only a date field's arrow hit area).

`DateFields::spoken` caches one formatted string per leaf, keyed by (value, locale
revision), so a rebuild with an unchanged value formats nothing and a quiet frame does
no work. A leaf the renderer has not styled yet (a focused field in a List row outside
the realised window) is formatted without the cache: `shared_semantics` serves that
estimated path and has no renderer, so it only queues the date entry with the numeric
controls, and `Snapshot::publish_dates`, at the end of each walk, writes the string and
moves the entry to `dates` with its epoch day, at O(published Sliders and Steppers).

Every native date edit (keys, a digit commit, the timer commit, the arrows, assistive
actions) calls `stepper_value_changed` and with it `a11y_values_changed`; the next
quiet frame's `refresh_native_values` rewrites a date entry's value only when its day
moved, with no rebuild. A locale change rebuilds the snapshot
instead: it restyles every realised date leaf, so `a11y_dirty` is already set, and the
width can change, so a value-only refresh would publish stale bounds. The snapshot key
includes the date fields' locale revision, so a focused field in an unrealised List row
follows the change too. A JS value request rebuilds the snapshot as every committed
batch does.

The field advertises Increment and Decrement (unless disabled) and Focus, and neither
SetValue nor Click. Both actions take the `accessibility_adjust` → `adjust_stepper`
path of Up and Down: commit pending digits, step the selected segment (the cursor, or
the first segment without one) with `Tree::step_stepper_date`, and post one
`value_change` with `sync: false`, never moving focus; an unchanged value posts
nothing. Inferred, not heard: VoiceOver says "<label>, Sunday, November 15, 2026, date
field" on focus and reads the new long date after VO-Up or VO-Down, without naming the
selected segment, since the published value is the same whichever segment is selected.

## Calendar

`DateCalendar` is a JS composition; the overlay calendar and the inline one share
`Calendar`. The overlay's layer has no box of its own, so its calendar box carries
NSPopover's drop shadow (POPUP-SHADOW, [Menu](menu.md#appearance)); the inline calendar
has none. The only native addition is the `grid` role (`AccessibilityRole::Grid` →
AccessKit `Role::Grid`, protocol v48), which adds no navigation of its own. The header
row holds the abbreviated standalone month name
(`months_standalone_abbreviated`, v49) and the year in locale digits, "Nov 2026" as
AppKit shows it (its spoken label, and the grid's default label, keep the full
`months_standalone` name), then Previous month, Today and Next month, pressable,
unfocusable Text with role `button`. The weekday row comes from
`weekdays_standalone_short` (v49: "Su Mo Tu We Th Fr Sa", AppKit's two-letter row),
rotated by `first_weekday` and hidden from accessibility; if any short name is longer
than three UTF-16 units, or has more than one unit and starts at or above U+1100 (CJK
"周日"), it uses `weekdays_very_short` ("日") so the seven columns stay distinct. Names
take one row and clip. A 1 pt hairline follows, then the grid: a View with role `grid`
and `focus_group: {orientation: "both", columns: 7, wrap: false, activation:
"automatic"}` ([grid groups](focus.md#grid-groups)).

The grid always holds 42 cells (six rows), starting on the first weekday on or before
the 1st, adjacent months' grey days included, keyed by ISO date. Each cell is a
pressable, focusable View, absolutely placed, holding one pressable Text with its
digits, so a cell is three nodes (View, Text and Raw). The View is the selected fill
and carries the press native keys send and the accessibility; the Text is
hidden from accessibility, so the cell's label is all a reader hears, and is the cell's
pointer tile (C3-9). The label is the long date formatted in JS (`longDate`) from
`long_date_pattern`, `months`, `weekdays` and `digits` with the v45 grammar, because
native's formatter is not reachable from JS. The value's cell declares `selected`.
Cells outside [min, max], and every cell of a disabled calendar, declare `disabled` and
have neither focus nor press; a disabled calendar also draws at opacity 0.5.

### Box and geometry

All positions are `NSDatePicker`'s (CUA-2 to CUA-4 captures), in points from the
frame's edge. The frame is 138.5 × 148.

CAL-WIDTH checked the default again on macOS 27.2 against a graphical NSDatePicker
(`clockAndCalendar`, `yearMonthDay`, en_US, Gregorian, 18 March 2027) drawn off screen
with `cacheDisplay` at 2x: `sizeToFit` still gives 138.5 × 148, and beside a Dekto capture
of the same month the right ink edges of every weekday name and of a row of digits are
within one device pixel (0.5 pt) of AppKit's in Light and Dark. AppKit's two-letter names are packed and right-aligned over the digits
too ("Su Mo", "Tu We" nearly touch), so the default is unchanged.

macOS 27.2 draws the weekday names heavier than a regular 11 pt (WEEKDAY-WEIGHT). Their
summed ink in the 2x capture of a graphical NSDatePicker on a Dark NSPopover is 1391
units. CoreText draws the seven en names at 11 pt as 1201 (regular), 1372 (medium), 1494
(semibold) and 1658 (bold). Dekto's own regular row, captured the same way, sums to 1226,
so the method agrees with CoreText within 2 %. AppKit's weight is near medium, but a
medium row drawn by Dekto sums to 1226, the same as regular: GPUI draws the system font
at weight 500 as regular. Semibold draws (1468), so the names are semibold, inline and in
the overlay: 6 % heavier than AppKit's, where regular is 12 % lighter. At semibold the
widest name is 16.95 pt in en and 16.67 pt in de, inside the 18.5 pt column, and the
Dark overlay capture shows every en name whole. ja's names ("日" to "土") take the CJK
fallback face, which CoreText measures at 10.94 pt in every weight, so they fit too.

The columns are sevenths of a 129.5 pt span (7 × 18.5) from the content's left edge to
3 pt before its right edge: the grid's `marginRight: 3` and the weekday row's
`paddingRight: 3` leave it, cells are placed with percentage insets of it, and each
weekday name is a `flex: 1` share of it. The default box gives exactly 129.5, so
every position below holds there to the pixel (before and after captures compared). A
wider box, such as `style={{ width: 240 }}`, shares the extra among the seven columns
evenly: names, cells, selected fill and press tiles all follow the column, and the
header and hairline already span the box. A narrower box keeps the span at 129.5
(`minWidth`) and overflows to the right as the fixed columns did; its weekday names now
overflow with their digits instead of being squeezed out of line with them. The same
minimum keeps a calendar in a crowded row from being squeezed below its content: before,
such a row shrank the default box (3 pt in a 560 pt window holding three calendars) while
its fixed columns overflowed it.

- Box, Light: 137.5 × 147.5, drawn 0.5 pt inside the frame on the left, top and right
  and flush with the bottom, with a square 0.5 pt border (C3-10). The margins are the
  frame's undrawn 0.5 pt; a `margin` in the picker's `style` replaces them.
- Box, Dark: AppKit draws it one device pixel further in on the left, top and right and
  two at the bottom (CUA-4: 273 × 292 px against Light's 275 × 295), while the
  hairline, weekday and digit ink stay on the same pixels. So Dark's box is 136.5 × 146
  with 1 pt margins on every side, 1.5 pt side padding and a −0.5 pt top margin on the
  header (C4-5); every row and column stays where Light has it.
- Bottom edge: AppKit draws it heavier, about 1 pt (CUA-2: 193 then 224 in Light, 58
  then 88 in Dark, against one 0.5 pt pixel of about 232 / 56 on the other sides).
  The box declares one border width on every side (it predates per-side widths, v63),
  so its last child is a 0.5 pt line absolutely placed inside the bottom border (which
  paints over children), in the dim ink 189 / 94.
- Rows: a 21 pt header row, a 14.5 pt weekday row, the hairline (0.5 pt margins above
  and below, at y 37), and a 108 pt grid inside 2 pt side padding, from y 38.5 to
  146.5, ending inside the border.
- Header: the title is 13 pt bold, one row, its ink at x 4. The controls are 14.5 pt
  wide Text centred at x 100.5, 115 and 129.5, about y 10: SF's ◀ and ▶ at 10 pt
  (6.25 pt triangles; AppKit's measure 6 × 7) and ● at 9 pt (a 7.1 pt dot; AppKit's is
  7 pt). Weekday ink is centred at y 28.75.
- Weekday names and day digits are right-aligned on shared edges 18.5 pt apart
  (AppKit's ink edges step 37 device pixels). Both end 2.25 pt left of the selected
  fill's right edge, because AppKit's digit ink ends 3 pt inside the fill and SF's
  digits have about 0.75 pt of right side bearing. A weekday label is a column-wide
  box (18.5 pt) moved 1.25 pt left, so its end is the digits' and a name gets the
  full pitch.
- Cell: AppKit's selected fill, 19 × 16 pt (a column and 0.5 pt), radius 3, at
  x 3.5 + 18.5 × column and y 38.5 + 18 × row. Neighbouring cells overlap by 0.5 pt, and only a selected one
  paints.
- Tile: the digits are a column-wide (18.5 × 18) Text inside the cell, from the
  fill's left edge and 2 pt above it to the fill's bottom, so the tiles meet edge to
  edge. AppKit picks a day for a click in the 2 pt between two rows and gives the whole
  band to the row below, and a click 0.5 pt under the last row picks nothing (CUA-4),
  so each row's tile owns the 2 pt band above its fill and none below (C4-4), and the
  last row's tile ends with its fill, 2 pt short of the grid's end. The first row's tile
  covers y 36.5 to 38.5, the hairline and its margins (by the rule; not clicked).
  Columns meet at the next cell's fill, painted after the tile to its left, which takes
  the 0.5 pt overlap. A press on the tile picks like one on the cell, and native gives
  focus to the cell, its nearest focusable ancestor
  ([primary presses](focus.md#primary-presses-without-a-focus-destination)).
- The tile's 4 pt top padding holds a 14 pt line 1 pt below the fill's top. GPUI splits
  a line's leading evenly (`crates/gpui/src/text_system/line.rs:557` in the pinned Zed
  checkout), so the digits sit where a 16 pt line from the fill's top put them and the
  line fits the tile's content box. Its 1.75 pt right padding keeps the digits' end. The
  ink top stays at y 43.5.

### Colours

Pairs and names, which native turns (HUE-1). `useColorScheme` is read for the geometry of
the Dark box only.

| Role                              | Light                           | Dark                            | Source                                           |
| --------------------------------- | ------------------------------- | ------------------------------- | ------------------------------------------------ |
| Box fill, border                  | #ffffff, #e8e8e8                | #292929, #383838                | NSDatePicker box                                 |
| Day and title ink (label)         | #262626 (38)                    | #dfdfdf (223)                   | AppKit label colour                              |
| Grey and out-of-range days        | #bdbdbd (189)                   | #5e5e5e (94)                    | tertiary label; also the bottom line             |
| Selected accent fill              | `"selection"`, #0064e1 for blue | `"selection"`, #0059d1 for blue | `selectedContentBackgroundColor`                 |
| Selected unemphasised fill        | #dcdcdc (220)                   | #464646 (70)                    | AppKit's unemphasised selection                  |
| Weekdays, arrows, dot (secondary) | #7f7f7f (127)                   | #9f9f9f (159)                   | AppKit secondary label                           |
| Hairline                          | #e6e6e6                         | #3d3d3d                         | NSDatePicker hairline                            |
| Today's digit                     | #2962d9                         | #4f9ef8 (79 158 248)            | Dark is NSDatePicker's lighter today ink (CUA-7) |
| Focus ring                        | `"keyboardFocusIndicatorColor"` | `"keyboardFocusIndicatorColor"` | the system's                                     |

The Dark column is the inline calendar's, from the CUA-2 to CUA-7 captures of November
2026, which do not record their macOS version. The selected fill reads the same 70 on
macOS 27.2. The overlay's calendar sits on
a popover panel, so in Dark four of its colours are those of a graphical NSDatePicker
inside an NSPopover over the 30 window, captured on macOS 27.2 at 2x (POPUP-DARK). Light
and every other colour are the inline calendar's.

| Role in the overlay, Dark  | Inline       | Overlay       | Read on macOS 27.2                    |
| -------------------------- | ------------ | ------------- | ------------------------------------- |
| Box fill                   | #292929 (41) | #373737 (55)  | the NSPopover panel, 55               |
| Box border                 | #383838 (56) | #575757 (87)  | Popover's rim, a choice (no side rim) |
| Grey and out-of-range days | #5e5e5e (94) | #696969 (105) | 105                                   |
| Hairline                   | #3d3d3d (61) | #525252 (82)  | 82                                    |

On the same 55 panel AppKit's day and title ink read 235, its weekday names 155, its arrows
165 and its selected fill 70. Dekto keeps 223 and 159 there, which read 8.9:1 and 4.5:1 on
the panel, and the same 70 fill. The bottom line keeps the inline grey-day ink, 94.

Until hue-8b the selected fill was #2962d9 and #2458ca, which look like the blue accent's own
values read off a P3 display; nobody has compared the new ones with NSDatePicker on screen yet.

The selected day's base look is the unemphasised grey fill, keeping the ink it would
otherwise have, so today stays blue: its digit is a pair and does not
follow the accent. It declares `selectedStyle` with the
accent fill and white ink, split as the fill on the cell and the ink on its digits. The
cell owns both overlays, because an overlay's row is the nearest node at or above it
whose parent declares `focus_group`. Protocol v49 applies that natively only while the
grid holds focus in the active window, so the overlay calendar, which focus never
enters, always shows the grey form. Only the selected cell declares the overlay.
Today's number is at the regular weight, as AppKit draws it. AppKit draws out-of-range
days fainter than grey days (about 62 in Dark); Dekto uses the grey-day ink for both.
The focus ring goes round the whole calendar, as AppKit draws it, while one of the days has the
focus, after a click on a day as well as after a key ([focus](focus.md#after-a-click)). It is declared on a View that is AppKit's 138.5 × 148 frame in both appearances: the
calendar's own box differs from that frame, by more in Dark than in Light. That View's margins
reach from the content to the frame's edges and its padding puts the grid back, so nothing else
moves, and it takes no press from the header under it. Native finds it as the parent of the
focused day's group. A flip of the appearance patches its bottom margin and padding. Not reproduced from CUA-4's Dark captures: the bottom pixels' 58 then
88, the side border's 52 against 56, and a 1 pt darker line (38, 39) under the top
border.

### Keys and edge paging

Arrows are native (protocol v47) and, with automatic activation, press the new cell,
which sets the value. The grid shows the value's month, so landing on a grey day pages
in the same commit, and because cells are keyed by ISO date the focused grey cell keeps
its node across that page. Dates outside [min, max] are not focusable, so Up or Down
onto one lands on the nearest in-range date between, or stays put
([grid groups](focus.md#grid-groups)).

A target past the grid's edge is consumed natively with no move. The focused cell still
receives its key-down, and JS pages there: Up on the first row a week back, Down on the
last row a week ahead, Left on cell 0 and Right on cell 41 a day, clamped to [min, max],
in one commit. JS cannot move native focus, so a day JS picks goes to the focused node:
one swapped pair of React keys (the focused key and the new date's key) moves that node
to the new day's slot. Keys stay unique and the visible grid never depends on the swap.
The node move is a remove and an insert in the same batch, which core applies (golden
`date-calendar-edge-page`), and the node is still an eligible stop afterwards, as List
keyboard reorder relies on.

PageUp, PageDown and their Shift forms are inert. Space presses the focused cell, which
is the value, so nothing changes. Native presses the focused cell on Return too; the
cell records a non-repeated Return key-down and ignores the press it causes, so Return
does nothing in the grid. Where there is a [default button](focus.md#the-default-button)
Return presses that one, and no press of the cell follows. So the record ends with the
key-up and with the cell's blur as well, and only the cell's own `onPress` reads it. A
click lands on the digits, which have a press handler without the record, so no click is
ever ignored because of it. A key-up can go to another window, such as an alert the button
opened. Then the cell ignores one press that is not a click on the digits (VoiceOver's, or
one in the last 0.5 pt of a row), if no other key came first.

### Header paging

Previous month, Next month and Today change only the shown month (a month back, a month
ahead, today's month); the value and `onChange` stay. A month with no day in
[min, max] is never shown: a press that would page there does nothing. The paged month
is JS state tied to the value it was set under, so any new value (typed, picked or set
by the app) and any pick, even of the selected day where the paged grid shows it, shows
the value's month again. Focus stays in the grid, because the buttons are unfocusable
and a press on an unfocusable target moves no focus
([primary presses](focus.md#primary-presses-without-a-focus-destination)), so native
emphasis keeps the selection accent. The focused node may not exist in the shown
month, so a header press gives it, through the same swapped pair, the shown month's day
with the value's day number, clamped to the month's length and to [min, max]; that cell
is always enabled, and paging back to the value's month puts the node on the value.

The first arrow after a header press moves from the value, as AppKit's does (C3-8):
Nov 10 + Right picks Nov 11. When the next day in that direction is in [min, max]
(`grid_destination`'s clamp finds a stop), native has already moved focus from the
stand-in day and, with automatic activation, presses the cell it moved to; the key-down
only records the arrow, and that press picks the value ± 1 or 7 days, which the pressed
node takes through the swapped pair. That commit is the only one. Until it lands (a
frame or more while JS is busy) the ring sits on the stand-in's neighbour in the paged
month and no selection changes.

When native moves nowhere (a disabled neighbour, or a target past the grid's edge), the
key-down moves from the value at once on the focused node and shows the value's month,
with the native-focused node on the value through the swapped pair. An accepting app's
new value overrides that in the same commit through the pending swap, so the accepted
case is one batch, and an app that rejects the day leaves the value's month with the
ring on the value. A move the range refuses (the value at the bound that way, for
example Dec 31 as the maximum, Previous, Right) shows the value's month in one batch,
asks the app nothing, and puts the node on the value (C4-6). The next arrow is an
ordinary native move. Space still picks the stand-in day. Deviation: AppKit keeps
showing the paged month after that first arrow, with the new value off the grid, and
after a refused move shows the paged month with nothing marked; Dekto shows the value's
month (C3-8).

### Focus never rests on a grey day

Tab and Shift+Tab enter the grid through native group entry (CAL-GREY, C5-4), and the
value's cell always declares `selected`. While the value's month is shown, entry lands
on the value. In a month paged away from it (header paging with focus elsewhere, so no
node moves), the grid declares `focus_entry` on the shown month's first day in range,
and Tab and Shift+Tab both land on that day
([declared entry](focus.md#declared-entry-cell), [CAL-ENTRY](../../decisions/CAL-ENTRY.md)).
That day has no fill and no overlay; the value's grey cell, if the paged grid shows it,
keeps its grey fill and its accent while the grid holds focus, because the overlay
follows `selected`. The first arrow from that day still moves from the value. The
overlay calendar declares no entry.

Any pick of another month's day (click, native arrow, Home or End) and any pick while
paged sets the pending swap and shows the value's month with the pressed node on the
value, so an app that refuses the day leaves the ring on the value, never on the grey
day native pressed. A refused day of the value's month leaves the ring where native put
it and sends nothing, and refused edge paging returns to the value the same way. A new
value the app sets while the grid holds focus takes the focused node (one swapped pair,
in the commit that shows the value), so the ring follows the value; a pick's pending
swap overrides it, and a native arrow's pick, already on the focused node, moves no
node. Deviation: AppKit's Tab into a mouse-paged calendar rings the whole calendar and
marks no cell (CUA-5); Dekto rings that first day.

Known gaps: an app that accepts a pick only asynchronously first shows the value's
month for at least a frame; a second arrow pressed before JS's batch for the first one
lands is not handled (DP-FIX-6 item 5); and a refused pick always leaves its pending
swap behind (DP-FIX-6 item 6), so if the value later becomes that day by another route
while a different node holds focus, the stale swap overrides the app-value swap and
that one ring does not follow.

### Today

"Today" is read from `new Date()` with the local getters. One `setTimeout` per mounted
calendar fires at the next local midnight; a new day rerenders and re-arms. The calendar
also subscribes to the environment revision through its own `createEnvironmentStore`,
because the environment (DP-1) republishes on activation after a time-zone change with
an equal locale, which `useLocale` deliberately ignores. Each delivery rereads the day
(a same-day read renders nothing) and re-arms the timer. Unmount clears the timer and
the subscription, and a closed overlay mounts no calendar, so it arms nothing.

## Calendar overlay

`DatePicker` with `calendarOverlay` (fixed at mount, default false) wraps the field in
an anchor View with `onPress` and role `none` (a Stepper posts no press). While open it
portals a passive popover (`navigation: "none"`, side bottom, align start, offset 2)
holding a non-focusable calendar. The native field is then always controlled with
`value_change` on, so typed edits move the calendar and a day click can request the
value; an uncontrolled picker keeps its date in JS state. Layout props in the picker's
`style` apply to the field inside the anchor View.

It opens on a non-repeated, unmodified Return and on a press on the field outside its
arrows, never from the arrows (AppKit: 25 → 26 → 27 → 26) or Alt/Cmd+Down. Return
toggles it, with or without a prior day click, as
AppKit's does (C3-6); a press while open keeps it open. A day click sets the date and
keeps the overlay open, as AppKit does, in one batch with `set_stepper_value`; a click
on the selected day sends nothing. Header buttons page the overlay's shown month only.
It closes on Escape (no rollback), on blur, and on native `request_close` from an
outside press or window deactivation; AppKit's overlay also closes when the app
deactivates and stays closed after reactivation (CUA-2). Each close counts a serial
that keys the layer, because native never shows a dismissed popover again.

Deviations from AppKit: Dekto closes the overlay on blur (Tab), where AppKit keeps it
open, as ComboBox does. After a day click AppKit's overlay day turns accent and the
field's segment fill disappears (its panel appears to become key); in Dekto keys stay
in the field, so the overlay's day stays grey and the field keeps its segment (C3-7,
deferred). Escape inside a modal also reaches the modal's `request_close`, because no
native link ties the field to its overlay.

## Bounds

These are enforced by tests or run gates; timings are not.

- Date keys: every `render_timing --date-keys-only` key draws one frame, converts no
  style, writes no layout, measures no text and shapes at most one line, or the run
  fails (`gate_key`). A numeric Up shapes none. Quiet date frames shape nothing and
  write no layout (gate).
- Idle: five seconds of executor clock over the focused, committed field draw no frame
  and run no queued callback (`gate_idle`).
- Grid keys: the [grid groups](focus.md#grid-groups) visit bound and one frame per key.
- `scripts/benchmark.mjs` `calendar_page` throws on more than one batch per page. Its p50 target of 2 ms (DESIGN §7) is printed, not
  enforced, and Node's JIT runs it, so the timing is a lower bound for the device. A
  page replaces only the cells whose dates change (28 for Nov ↔ Dec 2026, under §7's
  42), but each is three nodes; no test asserts the op counts.
- Bundle size: the gzip test in `packages/dekto/src/date-picker.test.ts` caps the field,
  the overlay path, `DateCalendar` and both together at the `datePickerField`,
  `datePickerOverlay`, `dateCalendar` and `datePickerAndCalendar` entries of
  `packages/dekto/src/bundle-budgets.json`, and requires zero bytes from either module
  when unused.

## Invariants

- Field typing, stepping, commit, the timer, held arrows, assistive actions and grid
  navigation all work while JS is blocked.
- A value change, digit or cursor move does no style or layout work and shapes at most
  the leaf's one line.
- An idle field arms no timer and requests no frame.
- No date code runs for a tree without date leaves beyond one emptiness test.
- Each calendar interaction, paging included, sends at most one batch.

Not verified on screen: the pointer rules (DP-0's pointer calibration was blocked,
DP-9; only the gap's no-op on a focused field was seen, C3-5), a pending or blank
segment, the slot widths and ink positions under the real font, the bezel in both
appearances, the smaller chevrons, the 6.5 pt with-arrows corner, the small bezel's
full 22 pt height, the Dark inactive 161 chevrons, the 1x chevron coverage (an
offscreen probe), calendar parity with `NSDatePicker`, and anything VoiceOver says.

Stage IDs: POPUP-DARK, WEEKDAY-WEIGHT, POPUP-SHADOW, CAL-WIDTH, DP-0, DP-1, DP-3, DP-4, DP-5, DP-8, DP-9, DP-9a, DP-FIX-1, DP-FIX-1b, DP-FIX-2a, DP-FIX-2b, DP-FIX-2c, DP-FIX-3, DP-FIX-4, DP-FIX-5, DP-FIX-6, DP-FIX-7, CAL-GREY, CAL-ENTRY, CUA-2, CUA-3, CUA-4, CUA-5, CUA-7, C3-1, C3-2, C3-3, C3-4, C3-5, C3-6, C3-7, C3-8, C3-9, C3-10, C4-1, C4-2, C4-3, C4-4, C4-5, C4-6, C5-3, C5-4, NP-1, TI-1, CHEV-1, CHEV-ALIGN, hue-13, prs-2
