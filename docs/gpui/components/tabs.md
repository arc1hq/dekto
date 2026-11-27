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

| Part                                        | Light          | Dark             |
| ------------------------------------------- | -------------- | ---------------- |
| Track                                       | `#e5e5ea`      | white at 20/255  |
| Separator, 1 pt, hidden beside the selected | `#c6c6c8`      | white at 25/255  |
| Unselected label                            | `#222222`      | white at 216/255 |
| Selected fill                               | `tintColor`    | same             |
| Selected label                              | white          | same             |
| Disabled segment                            | opacity 0.2917 | same             |

The Dark column comes from an offscreen probe (DARK-2): an `NSSegmentedControl`
(`.selectOne`, `.automatic` style, `fillEqually`, three segments, the first selected)
under `darkAqua`, drawn with `cacheDisplay` into an sRGB bitmap over black and again over
white, so each ink is solved for colour and alpha. Fills of `controlAccentColor`,
`labelColor` and `separatorColor` read back exactly through the same path. Nothing is
put on screen.

- Track: white at 20/255. Light draws black at 20/255; the Light column keeps the shipped
  opaque track.
- Separator: 43/255 over the backdrop, which is `separatorColor` (white at 25/255) over
  the 20/255 track. Tansy draws its separator over the track the same way.
- Unselected label: the interior of a 40 pt label reads 219/255 with edges at 216, which
  is `labelColor` (216/255) plus glyph rendering. Tansy takes 216.
- Selected segment: the fill is (6, 125, 255) in Dark and (0, 119, 249) in Light,
  AppKit's shading of `controlAccentColor`, which is (0, 122, 255) in both. Tansy keeps
  the nominal accent in both, as Light already did, so the fill and the focus ring are
  one colour. The selected label is white in both.

Two AppKit states are not followed, in either appearance. A disabled control fades the
selected fill to 123/255 and the unselected label to 78/255 (81 in Light) and leaves the
track and separators; Tansy fades a disabled segment by the shared disabled opacity,
0.2917 ([appearance](appearance.md#disabled-controls)). In a window that is
not key, AppKit draws the selected segment as label ink at 50/255 with a label-ink label;
Tansy draws the key look. Not checked on screen: the Dark control beside a real
NSSegmentedControl.

Stage IDs: LS-8, DARK-2
