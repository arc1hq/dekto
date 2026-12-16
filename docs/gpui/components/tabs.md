# Tabs

`Tabs` (`packages/dekto/src/tabs.ts`) is JS composition of a SegmentedControl bar and
labelled `tabpanel` Views.

The nonempty `items` array holds a unique string `key`, a string `title` and optional
`children` per tab; keys keep panel identity across reordering. `selectedKey` with
`onSelectionChange` controls selection; `defaultSelectedKey` sets uncontrolled selection
(otherwise the first item). Combining both throws, as do duplicate keys and keys absent
from the items. Removing the current uncontrolled item falls back to the first remaining
one.

The bar declares `tablist` with automatic horizontal wrapping focus navigation
([focus](focus.md#arrow-keys-and-automatic-activation)): native Left/Right and Home/End
move focus and post the destination's press, which JS handles like pointer and assistive
activation, with no JS key handler. A click on a tab selects it and leaves the focus where it
is ([focus](focus.md#primary-presses-without-a-focus-destination)). Focus moves while JS is busy; the panel switch waits
for the commit. Tab leaves the group without selecting.

Each panel's accessibility label is its title. Inactive panels stay mounted with
`hidden`, preserving React and native input state even before their first selection;
`unmountInactive` mounts only the selected panel. `style`, `tabListStyle` and
`panelStyle` style the three wrapper levels (the outer View declares `maxWidth: "100%"`
and `minWidth: 0` under the app's `style`, [sizing](#sizing)); `accessibilityLabel`
names the bar. No `controls` relation is published.

## Long titles

The bar is a SegmentedControl, whose segments declare `flexBasis: "auto"`, `flexGrow: 1`,
`flexShrink: 1` and `minWidth: 0` and whose labels declare `numberOfLines: 1` (look-7,
look-7c; a standalone control declares the same since tz-3). A Text's
min-content width is its unwrapped width, so with an automatic minimum a segment never
shrinks below its label: in desk-6's 220 pt Tabs box, "A much longer tab title" drew
about 7 pt past the track. NSSegmentedControl keeps every label inside its segment and
cuts a long one with a tail ellipsis (look-6's headless probe), and Tabs does the same
wherever its box is narrower than its titles and gives the bar that width
([sizing](#sizing)). The width the box lacks comes off every segment in proportion to its
label and the 8 pt of margins beside it, so a short title is cut too: in the 220 pt box, "General" shows 34 of its 59 pt
and the long title 135 of its 194, each on one line at the control's 24 pt height, and
"Draft", "Preview" and "Settings", 9 pt too wide together, show 34, 51 and 59 of their 42,
59 and 68 pt. The dekto-gpui test `segmented_layout` lays the tree out (a zero minimum
without the line cap would wrap the long title onto three lines and grow the bar to
58 pt).

### Sizing

Each segment is as wide as its label and chrome (the 2 pt ring border, 4 pt of padding
and the label's 4 pt margin on each side) plus an equal share of the room the bar has left, as NSTabView sizes its
tabs to their labels (look-7c). So segments in a wide bar are not exactly equal. The
outer View declares `maxWidth: "100%"` and `minWidth: 0` (tz-2), so the whole Tabs box,
panels included, is never wider than its parent; the bar's track declares the same bound,
as every SegmentedControl does, which moves none of these cases. `segmented_layout` measures each case
with "Draft", "Preview" and "Settings" (42, 59 and 68 pt whole, 229 pt of bar), or
"General" and "A much longer tab title" (59 and 194 pt, 293 pt of bar):

- A stretching column wider than the titles: the bar is as wide as the column, every
  label whole, and the segments differ by their labels' widths (625.5, 643 and 651.5 pt
  in 1920 pt).
- A row parent: the bar is as wide as its labels together (229 pt, segments of 62, 79
  and 88 pt), every label whole; it does not fill the row. An app `flexGrow: 1` fills the
  room the row leaves and an app `width` sizes the bar, the segments sharing the rest. A
  200 pt sibling keeps its 200 pt beside the bar, and beside a `flexGrow: 1` one.
- A column whose `alignItems` is `center` or `flex-start`, or a parent as wide as its
  content: the bar is its labels' 229 pt, every label whole. In the parent as wide as its
  content, a 200 pt sibling does not narrow it.
- A parent narrower than the titles, whether it stretches the Tabs or not (a column of
  any alignment, or a row): the bar takes the parent's width, 220 pt for the long pair
  in a 220 pt parent, and the labels are cut as above.
- Horizontal margins in a narrow stretching column or row stay inside it: a 10 pt
  `marginHorizontal` in 220 pt gives a 200 pt bar from 10 pt in. The 100 % maximum
  excludes the margins, as in CSS, so in a narrow column that centres or start-aligns
  its children the bar is still 220 pt and the margins fall outside the column (10 pt
  past its right edge when start-aligned). Pad the parent instead.
- A row narrower than the titles with a sibling: the bar and the sibling shrink
  together in proportion to their widths, as CSS flex-shrink does. Beside a 200 pt
  sibling in a 220 pt row the long pair's bar is 131 pt and the sibling 89 pt, the
  titles cut to 17 and 68 pt.
- A parent narrower than the segments' chrome: the 8 pt beside each label is split, 4 pt
  of segment padding and 4 pt of label margin (tz-6), because flex layout never shrinks
  a box below its padding and border. So a segment shrinks to 12 pt (its padding and
  2 pt ring border on each side), its label's room going first, and every segment, its
  accessibility frame and the selected fill stay inside the bar down to 12 pt per
  segment: four segments fit a 50 pt track, as NSSegmentedControl keeps its segments
  inside its bounds; under 12 pt per segment they run past the track again. With 8 pt of
  padding a segment was never under 20 pt: desk-10 saw four segments run 16.5 pt past a
  63.5 pt track. The margins count in a segment's content
  basis, so a segment sizes as before wherever it does not shrink, and the width a
  narrow parent lacks comes off each segment in proportion to its label plus 8 pt (in
  220 pt, 61 and 159 pt for the long pair; 62 and 158 with all 8 pt as padding, 60 and
  160 with all of it as margin, tz-4). The less of it margin, the closer the share is
  to the label's own proportion, which leaves a short label more room: tz-4's all-margin
  split left the selected "Draft" in desk-10's 150 pt bar (a 560 pt window, before gal-1 stacked the gallery's columns) 20.36 pt of
  room, under the 20.52 pt "D…" needs; the 4 + 4 split leaves it 20.85 pt (CoreText
  widths, tz-5; not seen on screen), where a fresh cut now keeps "D…".

A segment whose label room is narrower than one letter and "…" shows a bare "…", and one
narrower than "…" shows no label: every cut is the longest whose shaped width fits
(desk-10 finding 1, decided), whether the label is laid out at that width afresh or
dragged down to it ([text](text.md#shaping-and-caching), tz-6).

A one-line label's min-content width is its whole width, so without the bound a Tabs is
as wide as its titles even where its parent is narrower (tz-1): in a row its automatic
minimum is its labels, and in a column that centres or start-aligns it its width is its
fit-content width, which is never below its min-content width. CSS sizes it the same
way; `max-width: 100%` with `min-width: 0` is the CSS remedy too. The app's `style`
comes after the bound, so its `maxWidth` or `minWidth` replaces that key. To lift the
bound, set both to `"auto"`: the long pair's bar is then 293 pt in a 220 pt row, centring
or start-aligned column and overflows it. `maxWidth: "auto"` alone keeps the zero
minimum, which still fits a row but not those columns.

## SegmentedControl colours

SegmentedControl (`packages/dekto/src/segmented-control.ts`) declares its colours as pairs and names, so native turns it when the appearance or the accent
colour changes, and no batch is sent (HUE-1).
`backgroundColor` and a `style` background set the track, and `fontStyle` and
`activeFontStyle` colours the labels, in both appearances.

A standalone SegmentedControl is Tabs' bar on its own: its segments size from their
labels (`flexBasis: "auto"`, `flexGrow: 1`, tz-2), as NSSegmentedControl's `sizeToFit`
does, and may shrink below them (`flexShrink: 1`, `minWidth: 0`, one-line labels), and its
track declares `maxWidth: "100%"` and `minWidth: 0` under the app's `style` (tz-3).
Wherever its parent does not stretch it (a row, a column whose `alignItems` is `center`
or `flex-start`, or a parent as wide as its content) and is wider than its labels, it is
as wide as its labels: 62, 79 and 88 pt segments, 229 pt in all, every label whole. In a
stretching column wider than its labels each segment is its label plus an equal share of
the rest (185.5, 203 and 211.5 pt in 600 pt), not an equal third: no Dekto style keeps
equal segments and sizes an unstretched track from its labels under Taffy 0.15, whose
definite-space sizing sums zero flex bases (a 60 pt track for three segments before
tz-2). A parent narrower than its labels, of any kind, holds it: the track takes the
parent's width (220 pt in a 220 pt row, stretching, centring or start column, segments
of 59.5, 76 and 84.5 pt) and each label is cut with a tail ellipsis inside its segment
(34, 51 and 59 of their 42, 59 and 68 pt), as NSSegmentedControl cuts a label longer than
its segment. Before tz-3 its segments kept their labels' width and ran past the track
and the parent (desk-9). Margins and a row sibling behave as in [sizing](#sizing):
10 pt margins give 200 pt from 10 pt in inside a 220 pt stretching column or row and fall
outside a centring or start column, and beside a 200 pt sibling in a 220 pt row the
track is 117.5 pt and the sibling 102.5 pt. `maxWidth` and `minWidth` both `"auto"` lift
the bound, and the control overflows a narrower parent at its labels again (229 pt).
`tintColor` (default `"accent"`, `controlAccentColor`) fills the selected segment and
draws the focus ring in both.

| Part                                        | Light                                               | Dark                          |
| ------------------------------------------- | --------------------------------------------------- | ----------------------------- |
| Track                                       | black at 20/255                                     | white at 20/255               |
| Separator, 1 pt, hidden beside the selected | black at 25/255                                     | white at 25/255               |
| Unselected label                            | `#222222`                                           | white at 216/255              |
| Selected fill                               | `tintColor`                                         | same                          |
| Selected label                              | white                                               | same                          |
| Selected fill, held                         | `"accentPressed"`, or the tint and a tenth of black | the same, or a tenth of white |
| Disabled selected fill, whatever the accent | (28,116,244) at 180/255                             | (34,127,254) at 180/255       |
| Disabled label                              | opacity 0.2917                                      | same                          |
| Disabled selected label                     | opacity 128/255                                     | same                          |
| Selected fill, window not key               | black at 33/255                                     | white at 33/255               |
| The same, disabled                          | black at 16/255                                     | white at 16/255               |
| Selected label, window not key              | the unselected label's colour                       | same                          |

The Dark column comes from an offscreen probe (DARK-2): an `NSSegmentedControl`
(`.selectOne`, `.automatic` style, `fillEqually`, three segments, the first selected)
under `darkAqua`, drawn with `cacheDisplay` into an sRGB bitmap over black and again over
white, so each ink is solved for colour and alpha. Fills of `controlAccentColor`,
`labelColor` and `separatorColor` read back exactly through the same path. Nothing is
put on screen. look-5 ran the same probe under `aqua` for the Light track and separator.

- Track: black (Light) or white (Dark) at 20/255, 235 on white and 47.6 on the 30 window;
  desk-5 read AppKit's at 236 and 47 on screen. Before look-5 Light kept an opaque
  `#e5e5ea` (229).
- Separator: 43/255 over the backdrop, which is `separatorColor` (black or white at
  25/255) over the 20/255 track: 212 on white (desk-5: 213) and 67.9 on the 30 window
  (desk-5: 67). Dekto draws its separator over the track the same way; before look-5 the
  Light one was an opaque `#c6c6c8` (198).
- Unselected label: the interior of a 40 pt label reads 219/255 with edges at 216, which
  is `labelColor` (216/255) plus glyph rendering. Dekto takes 216.
- Geometry (look-5): NSSegmentedControl is 24 pt tall at `sizeToFit` (its accessibility
  frame adds 1 pt on each side, the 26 pt desk-5 read), its selected fill covers the
  whole face, and each separator is 1 pt wide and 14 pt long, 5 pt from the top and the
  bottom, its end device rows at 78 % of the line. Dekto's control was 31 pt: 2 pt of
  track padding, the 2 pt ring border and 3 pt of segment padding on each side of the
  17 pt default line, with 17 pt separators (the dekto-gpui test `segmented_layout`
  measures both trees). The track now has no padding and a segment pads its label by
  1.5 pt, so the default control is 24 pt and its separators 14 pt, at AppKit's rows;
  a separator's half-point radius rounds its ends over one device pixel. No height is
  fixed, so an app `fontStyle` still sizes the control (a 20 pt label makes it 31 pt).
  Labels stay at Dekto's 14 pt where AppKit draws 13 pt.
- Selected segment: the fill is (6, 125, 255) in Dark and (0, 119, 249) in Light,
  AppKit's shading of `controlAccentColor`, which is (0, 122, 255) for the blue one. Dekto draws
  the accent itself in both, so the fill and the focus ring are
  one colour. The selected label is white in both.

**Held (hue-10).** A selected segment that is pressed again darkens while it is held, through
`pressedStyle`: `"accentPressed"`, (0,110,230) in Light and (26,135,255) in Dark for the blue
accent, or with a `tintColor` a tenth of black over it in Light and of white in Dark. The
offscreen probe held a segment of an `NSSegmentedControl` in a window that answers that it is key:
(0,108,225) and (30,139,255), which desk-22 read on screen as (3,108,225) and (51,138,255), and a
`selectedSegmentBezelColor` of red, green and purple each a tenth darker in Light and lighter in
Dark. Two looks of the same probe are not followed: a segment that is not selected takes ink at
59/255 in all while it is held, where Dekto's shows nothing, and a held selected one in a window
that is not key 70/255, where Dekto's stays at 50/255.

**A window that is not key (hue-5c).** The selected segment turns grey, whatever the accent, a
`tintColor` or an `activeFontStyle` colour, and its label takes the unselected ones' colour,
`fontStyle`'s when it has one: an ink chosen for the fill could not be read on the grey. Both
are `inactiveStyle`, so native applies them with no JS. The probe drew an `NSSegmentedControl`
offscreen in a window that answers whether it is key, over black and over white, in all four
segment styles (`.automatic`, `.rounded`, `.texturedRounded`, `.capsule`), which read alike, with
and without a `selectedSegmentBezelColor`: the selected segment is black (Light) or white (Dark)
at 50/255 in all, 35/255 when disabled, and its label is `labelColor` (66/255 when disabled, as an
unselected one). Over the track's 20/255 that is 33/255 and 16/255. Track, separators and
unselected labels do not change.

**No transition (hue-5c).** The fill had one of 150 ms, and a label's ink has none, so for the first
frames of a change the new label was white on the light track and the old one dark on the
accent (desk-21). Native has no transition for a text's colour: it runs them for a fill, a
border colour, an opacity and a margin only. Without the fill's, both change in the frame that
applies the batch. The focus ring had the same transition and now also appears at once.

A disabled segment (look-4) keeps full opacity, its separator and the track, as AppKit
does (look-4's headless probe reads the track and separators at the same alpha enabled
and disabled), and fades only its label Text. An unselected label fades by the shared
0.2917 and lands on 176 over the Light track (172 over the opaque track before look-5)
and 99 over the Dark one (AppKit 175 and 98). The selected fill
keeps the accent at 180/255 (hue-10's probe, in a window that answers that it is key:
(0,113,235) at 186/255 in Light and (19,132,255) at 186/255 in Dark with the track under it),
the colour of a disabled on Switch
([disabled faces](button.md#disabled-faces)). Over the track it lands within 3 levels of
desk-22's on-screen (91,153,243) and (38,104,194). The selected label is white at 128/255 over
it: the probe's brightest label pixel is white at 129/255. An app `tintColor` draws at 180/255
of its alpha while disabled, as the probe draws a red `selectedSegmentBezelColor`. In a window that is not
key the disabled selected segment is label ink at 35/255 in all, as AppKit's is (hue-5c,
above). Not checked on screen: the Dark control beside a real
NSSegmentedControl.

Stage IDs: LS-8, DARK-2
