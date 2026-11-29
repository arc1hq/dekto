# Tabs

`Tabs` (`packages/tansy/src/tabs.ts`) is JS composition of a SegmentedControl bar and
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
activation, with no JS key handler. Focus moves while JS is busy; the panel switch waits
for the commit. Tab leaves the group without selecting.

Each panel's accessibility label is its title. Inactive panels stay mounted with
`hidden`, preserving React and native input state even before their first selection;
`unmountInactive` mounts only the selected panel. `style`, `tabListStyle` and
`panelStyle` style the three wrapper levels; `accessibilityLabel` names the bar. No
`controls` relation is published.

## SegmentedControl colours

SegmentedControl (`packages/tansy/src/segmented-control.ts`) takes its inks from
`useColorScheme()`, so a live appearance change repaints it in one patch batch.
`backgroundColor` and a `style` background set the track, and `fontStyle` and
`activeFontStyle` colours the labels, in both appearances. `tintColor` (default
`controlAccentColor`, `#007AFF`) fills the selected segment and draws the focus ring in
both.

| Part                                        | Light           | Dark             |
| ------------------------------------------- | --------------- | ---------------- |
| Track                                       | black at 20/255 | white at 20/255  |
| Separator, 1 pt, hidden beside the selected | black at 25/255 | white at 25/255  |
| Unselected label                            | `#222222`       | white at 216/255 |
| Selected fill                               | `tintColor`     | same             |
| Selected label                              | white           | same             |
| Disabled selected fill                      | `#91b8f1`       | `#2b538b`        |
| Disabled label                              | opacity 0.2917  | same             |
| Disabled selected label                     | opacity 128/255 | same             |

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
  (desk-5: 67). Tansy draws its separator over the track the same way; before look-5 the
  Light one was an opaque `#c6c6c8` (198).
- Unselected label: the interior of a 40 pt label reads 219/255 with edges at 216, which
  is `labelColor` (216/255) plus glyph rendering. Tansy takes 216.
- Geometry (look-5): NSSegmentedControl is 24 pt tall at `sizeToFit` (its accessibility
  frame adds 1 pt on each side, the 26 pt desk-5 read), its selected fill covers the
  whole face, and each separator is 1 pt wide and 14 pt long, 5 pt from the top and the
  bottom, its end device rows at 78 % of the line. Tansy's control was 31 pt: 2 pt of
  track padding, the 2 pt ring border and 3 pt of segment padding on each side of the
  17 pt default line, with 17 pt separators (the tansy-gpui test `segmented_layout`
  measures both trees). The track now has no padding and a segment pads its label by
  1.5 pt, so the default control is 24 pt and its separators 14 pt, at AppKit's rows;
  a separator's half-point radius rounds its ends over one device pixel. No height is
  fixed, so an app `fontStyle` still sizes the control (a 20 pt label makes it 31 pt).
  Labels stay at Tansy's 14 pt where AppKit draws 13 pt.
- Selected segment: the fill is (6, 125, 255) in Dark and (0, 119, 249) in Light,
  AppKit's shading of `controlAccentColor`, which is (0, 122, 255) in both. Tansy keeps
  the nominal accent in both, as Light already did, so the fill and the focus ring are
  one colour. The selected label is white in both.

A disabled segment (look-4) keeps full opacity, its separator and the track, as AppKit
does (look-4's headless probe reads the track and separators at the same alpha enabled
and disabled), and fades only its label Text. An unselected label fades by the shared
0.2917 and lands on 176 over the Light track (172 over the opaque track before look-5)
and 99 over the Dark one (AppKit 175 and 98). The selected fill needs a key window, which the probe cannot
draw (it draws the grey inactive look), so it is desk-2's on-screen reading of AppKit's
over the track, converted from the capture's display profile to sRGB: (145,184,241) in
Light and (43,83,139) in Dark (the same transform returns Tansy's on-screen accent as
exactly (0,122,255)). The selected label is white at 128/255 over it, as desk-2's
capture solves AppKit's in both appearances ((200,220,249) and (151,169,198)). An app
`tintColor` draws at 111/255 of its alpha while disabled, as a disabled toggle draws an
app colour ([appearance](appearance.md#disabled-controls)). In a window that is not
key, AppKit draws the selected segment as label ink at 50/255 with a label-ink label;
Tansy draws the key look. Not checked on screen: the Dark control beside a real
NSSegmentedControl.

Stage IDs: LS-8, DARK-2
