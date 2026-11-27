# Button

`Button` (`packages/tansy/src/controls.ts`) composes one Pressable and one Text. Hover,
press and focus are native overlays declared once, so no JS interaction state or
per-frame callback is involved and interaction stays live while JS is busy.

## Props and look

The required string `title` is the visible text and default accessible name;
`aria-label` wins over `accessibilityLabel`, which wins over the title. Hint and tooltip
pass through. Role is fixed to `button`; the other props are `onPress`, `disabled` and
`color`. The accent defaults to #007AFF with white 13 pt text, radius 6 and padding 4
vertical, 12 horizontal. Hover and press darken the accent's RGB to 90% and 80%,
preserving alpha. A reserved transparent 2 pt border turns pale blue (#99caff) as the
focus ring without moving content. Disabled buttons use half opacity, not the shared disabled opacity
([appearance](appearance.md#disabled-controls)): their title is white on the accent, so that
opacity would leave it at about 1.4:1 (AppKit draws a disabled push button as a grey
182 title on a 245 face, which Button does not draw yet). They take the default cursor,
declare disabled, and drop press interest, focus and every interaction overlay,
so presses already queued have no handler. Equal declarations, replacement callbacks
included, emit no batch.

## Activation keys

These hold for every focused pressable (`Renderer::route_key` in `retained::focus`);
[menu](menu.md) items follow them.

- Enter activates on a non-repeat key-down. Holding Enter still delivers repeat
  `key_down` events to JS but posts no further `press`; pressing again after release
  activates again (test
  `tests::focus::held_enter_presses_once_and_preserves_repeat_key_events`). TextInput
  submit is separate: repeated Enter key-downs can still submit.
- Space starts the pressed state on key-down and posts `press` on release, on the same
  node.

## Checkbox, Switch and RadioGroup colours

Checkbox and Switch (`packages/tansy/src/controls.ts`) and RadioGroup
(`packages/tansy/src/radio-group.ts`) are Views on a pressable row, like Button. Each reads
`useColorScheme()`, so a live appearance change repaints them in one patch-only batch.
Light is unchanged by DARK-3.

| Default ink                                           | Light                    | Dark                                         |
| ----------------------------------------------------- | ------------------------ | -------------------------------------------- |
| Off Checkbox box, radio circle                        | white, #8c9096 1 pt ring | white at 25/255, no ring (`TOGGLE_OFF_DARK`) |
| Selected radio circle                                 | white, accent ring       | white at 25/255, accent ring                 |
| Off Switch track                                      | #c9ccd1                  | white at 25/255 (`TOGGLE_OFF_DARK`)          |
| Switch thumb                                          | white                    | white at 221/255                             |
| Checked or mixed box, on track, radio dot, focus ring | #007AFF                  | #007AFF                                      |
| Check mark and dash                                   | white                    | white                                        |

The Dark ring is transparent, not the face colour: the quad shader composites the border
over the background, so the 16 pt shape stays one flat ink as AppKit draws it. An app's
`color`, `trackColor` and `thumbColor` win in both appearances; Checkbox's `color` fills
only a checked or mixed box, so an off box keeps its default face.

**Measurement (DARK-3).** NSButton checkbox (off, on, mixed), NSButton radio (off, on) and
NSSwitch (off, on), enabled and disabled, drawn with `cacheDisplay` into a 4x bitmap
tagged sRGB, once over black and once over white, each pixel solved for colour and alpha.
Nothing was ordered on screen. A calibration swatch of `controlAccentColor`, `labelColor`,
`separatorColor`, the system fills and `controlColor` reads back exactly as NSColor reports
each in sRGB. Readings on macOS 26:

- An off checkbox or radio is one flat ink with no stroke: black at 25/255 in Light, white
  at 25/255 in Dark. An off NSSwitch track is the same ink.
- On and mixed fill with AppKit's own shade of the accent, (0,119,249) in Light and
  (6,125,255) in Dark, with white marks. Tansy keeps the nominal accent in both, so the
  fill and the focus ring stay one colour, as SegmentedControl does (DARK-2).
- The NSSwitch thumb is white in Light and white at 221/255 in Dark, in both states; over
  the Dark on track it composites to (218,236,255). Tansy draws it over its track too, so
  over the Dark off track the thumb reads about 3 levels above AppKit's.
- A selected NSButton radio is an accent disc with a white dot. Tansy keeps its own design
  in both appearances: an accent ring and an 8 pt accent dot.
- Disabled: off faces drop to 13/255, filled states to about 111/255 with marks at 183/255,
  and the NSSwitch thumb stays at 219 to 233/255. Tansy fades the row by the shared
  disabled opacity, 0.2917, so the unset label draws in `disabledControlTextColor`
  ([appearance](appearance.md#disabled-controls)); the faces fade with it.
- In an offscreen NSWindow that was never ordered in (not key), filled states turn grey
  (white at 36/255 with marks at 222/255 in Dark). Off faces and tracks do not change.
  Tansy draws the key look.

Shapes differ on macOS 26 and are not followed: NSSwitch is 54 × 24 pt with a capsule
thumb (Tansy 40 × 24 with a round thumb). The Light literals predate macOS 26, which draws
an off box as black at 25/255 (230 on white) where Tansy draws white with a #8c9096 ring,
and an off track as 230 on white where Tansy draws #c9ccd1. Neither the Dark controls
beside real AppKit ones nor these Light differences have been checked on screen.

Stage IDs: BUTTON, ENTER-REPEAT, DARK-3
