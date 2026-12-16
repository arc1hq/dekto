# Button

`Button` (`packages/dekto/src/controls.ts`) composes one Pressable and one Text. Press,
focus and the inactive window are native overlays declared once, so no JS interaction state or
per-frame callback is involved and interaction stays live while JS is busy.

## Props and look

The required string `title` is the visible text and default accessible name;
`aria-label` wins over `accessibilityLabel`, which wins over the title. Hint and tooltip
pass through. Role is fixed to `button`; the other props are `onPress`, `disabled`,
`variant`, `isDefault`, `destructive` and `color`. A value of the wrong type, an unknown `variant` and a
`color` that does not parse throw, whether or not the button is disabled. Equal
declarations, replacement callbacks included, emit no batch.

`Button` is the Mac's grey push button unless its props say otherwise
([HUE-1](../../decisions/HUE-1.md)). The names are
[system colours](../../protocol.md#colour-names):

|                         | `"standard"` (default)        | `"accent"`                      | `"borderless"`                  | with `color`            |
| ----------------------- | ----------------------------- | ------------------------------- | ------------------------------- | ----------------------- |
| At rest                 | face `fill`, title `label`    | face `accent`, white title      | no face, title `secondaryLabel` | the colour, white title |
| `destructive`           | title `destructive`           | face `destructive`, white title | title `destructive`             | no effect               |
| Under the pointer       | no change                     | no change                       | no change                       | RGB at 90%              |
| Held                    | black or white at 43/255      | `accentPressed`                 | no face, title `label`          | RGB at 80%              |
| Held, `destructive`     | as above, title `destructive` | `destructivePressed`            | title `#d72023`, Dark `#ff7073` | no effect               |
| Disabled                | [grey face](#disabled-look)   | the same                        | no face, the same title         | the grey face           |
| Keyboard focus          | 2 pt ring, `#99caff`          | the same                        | the same                        | the same                |
| Window not key          | no change                     | face `fill`, title `label`      | no change                       | no change               |
| In a selected row       | title `selectedLabel`         | no change                       | the same as standard            | no change               |
| Accent, contrast change | follows                       | follows                         | follows                         | fixed                   |

- **No JS for a state.** Each state is a native overlay, and its colours are names, or a
  pair where no system colour has them: the held grey face and the held red title. Button
  reads no appearance, so a change of appearance, accent or contrast renders nothing and sends
  nothing.
- **Size.** 24 pt high, as NSButton is: a 16 pt line of 13 pt text, 2 pt of padding and a
  reserved transparent 2 pt border on each side of it. The border becomes the focus ring
  without moving content. The sides are 12 pt, border included, and the radius is 6.
- **Held fills** (hue-5c's offscreen probe, macOS 27.2). A held `NSButton` filled with the accent
  or with a red `bezelColor` is that colour under 10% of black in Light and of white in Dark:
  blue (0,122,255) becomes (0,111,230) and (25,136,255), red (255,56,60) and (255,66,69) become
  (230,51,54) and (255,85,87). The probe drew the default button of a window that says it is key,
  once with each accent of System Settings (`-AppleAccentColor -1` to `6`, and graphite), into a
  2x sRGB bitmap over black and over white, and solved the pixels. The rule gives every one of
  them within two levels, and desk-21's four on-screen readings. `accentPressed` and
  `destructivePressed` are therefore made natively from the accent and the red of the window.
- **Borderless is `NSButton` with `isBordered = false`**, the button AppKit apps put in a row or
  beside a field. hue-5c's probe reads its title as `secondaryLabelColor` at rest and
  `labelColor` while held, with no face in either state, no change for the pointer and none in a
  window that is not key. `hasDestructiveAction` changes nothing there either, so the red title
  is the one `contentTintColor` gives: while held it is `colorWithSystemEffect(.pressed)` of the
  red, `#d72023` and `#ff7073`, which is no colour name and does not depend on the accent. The
  bezels that also look borderless were measured and not followed: `.accessoryBar` and
  `.accessoryBarAction` have a push button's face at rest (20/255, 43/255 held), which
  `showsBorderOnlyWhileMouseInside` hides until the pointer is over them, `.toolbar` has a face at
  26/255 while held, and `.inline` and `.badge` a grey one. Those are parts of a bar, and
  `Toolbar` draws Dekto's.
- **The title is pressed with its button.** A Text directly in the View that a press goes to takes
  its own `pressed_style` for as long as the View is held
  ([pressed](../../protocol.md#hover-pressed-and-cursor)), by the pointer or by Space. The ink is
  paint only: a press lays out nothing and tells JS nothing (`tests::pressed_labels`).
- **In a selected row** of a list that has the focus the title is white, through the Text's
  `selectedStyle` as any row's text ([colours](../../host-apis.md#text-in-a-selected-row)), so
  native changes it with the selection. hue-5c's probe set the cell's `backgroundStyle` to
  `.emphasized`, as `NSTableRowView` does: the title of a push, a borderless, a red-tinted and a
  destructive button is white at 255 of 255, at rest and held, in both appearances. The face is
  still Dekto's own there, black at 20/255 in Light, where AppKit's push button has white at
  33/255 and 77/255 held. A disabled title is white at 74/255, by the shared disabled opacity, and
  AppKit's at 89/255.
- **Why the face does not follow the row (hue-5d).** `selected_style` is merged over
  `pressed_style` ([TL-5](../../decisions/TL-5.md)), so a `selectedStyle` face at 33/255 would
  also cover the held one, and a press on a button in a selected row would show nothing. The
  title can have one because it is white in both states. The right face needs an overlay for
  "selected and held", which no prop has (test
  `selected_overlay_covers_the_pressed_one_in_both_effective_read_paths`).
- **Held in a window that is not key (hue-5d).** A filled button is grey there and turns to its
  held accent or `color` while it is pressed, because `pressed_style` is merged over
  `inactive_style`; AppKit's is grey at 43/255. It is left so. Dekto's view accepts the first
  click, and that click also makes the window key, so the accent is the colour the button is
  about to have; only a press that leaves the window behind, as a Command-click may, holds it.
  Turning the order round would take the held look from every control that declares an inactive
  one, and the right face needs an overlay for "not key and held".
- **Measured** by look-d's offscreen probe of NSButton on macOS 27.2: the faces at 20/255 at
  rest and 43/255 while held, and the height. hue-5c's probe drew a push, a default and a
  borderless button with the pointer over them and away: they do not change, and have no
  tracking area that could tell them. The bezels of a bar with
  `showsBorderOnlyWhileMouseInside` did change in the same run. The default button turns grey in a window that is not key.
- **The red title is Dekto's choice.** NSButton draws `hasDestructiveAction` as any other
  button outside an alert.
- **Translucent faces.** `fill` and the held grey take on what is behind them. A button that
  floats over other content should be `"accent"`, and even that one is `fill` while its window
  is not key. A `color` is as opaque as it says, always.
- **`color`** is one plain colour and wins over `variant` and `destructive`.
- **`isDefault`** draws as `variant="accent"` unless a `variant` or a `color` is given, and
  Return presses the button ([the default button](focus.md#the-default-button)). A disabled
  Button declares no `press` but keeps `default_action`, so that Return then presses no other
  control.

### Disabled look

A disabled button draws AppKit's disabled push button, whatever its `variant` or `color`: a
face of grey 135 at 21/255 (`#87878715`), except on a borderless one, and the title in
the unset label ink at the shared disabled opacity, 0.2917
([appearance](appearance.md#disabled-controls)), which is `disabledControlTextColor`.
look-2's offscreen probe of a disabled NSButton (cacheDisplay over black and over white,
solved for alpha) gives a face of black at 10/255 under `aqua` and white at 10/255 under
`darkAqua`, 245 on white and 39 on the 30 window, and a title of
`disabledControlTextColor` over it, 184 and 92. desk-1 and desk-2 read 182 on 245 in
Light and 92 on 38 in Dark on screen. The one translucent grey composites to 245 and 38.7
over the two window colours. The title reads about 1.8:1 on the face in Light and 2.2:1 in
Dark, AppKit's own low contrast for a disabled title (`controls-appearance.test.ts` pins
the values and both ratios, and each cell of the table above). Disabled buttons take the
default cursor, declare disabled, and drop press interest, focus and every interaction
overlay, so presses already queued have no handler.

## Focus

Button declares `focusable: "keyboard"` ([focus](focus.md#primary-presses-without-a-focus-destination)):
Tab and `focus()` reach it, and a click presses it without taking the focus, as a push
button does on a Mac. Checkbox, Switch, RadioGroup, SegmentedControl, the bar of Tabs,
Picker's trigger, DisclosureGroup's header and Toolbar's items do the same. A field being edited therefore keeps
its caret and gets no `onBlur`; an app that commits on blur must also commit in `onPress`
([what a click focuses](../../refs-and-layout.md#what-a-click-focuses)).

## Activation keys

These hold for every focused pressable (`Renderer::route_key` in `retained::focus`);
[menu](menu.md) items follow them.

- Enter activates on a non-repeat key-down, where no
  [default button](focus.md#the-default-button) takes the key. Holding Enter still delivers repeat
  `key_down` events to JS but posts no further `press`; pressing again after release
  activates again (test
  `tests::focus::held_enter_presses_once_and_preserves_repeat_key_events`). TextInput
  submit is separate: repeated Enter key-downs can still submit.
- Space starts the pressed state on key-down and posts `press` on release, on the same
  node.

## Checkbox, Switch and RadioGroup colours

Checkbox and Switch (`packages/dekto/src/controls.ts`) and RadioGroup
(`packages/dekto/src/radio-group.ts`) are Views on a pressable row, like Button. Their
colours are pairs and the name `"accent"`, so native turns them when the appearance or the
accent colour changes, and no batch is sent (HUE-1).
Light is unchanged by DARK-3, except the off Switch track and the on thumb (look-5).

| Default ink                                           | Light                     | Dark                                         |
| ----------------------------------------------------- | ------------------------- | -------------------------------------------- |
| Off Checkbox box, radio circle                        | white, #8c9096 1 pt ring  | white at 25/255, no ring (`TOGGLE_OFF_DARK`) |
| Selected radio circle                                 | white, accent ring        | white at 25/255, accent ring                 |
| Off Switch track                                      | black at 25/255           | white at 25/255 (`TOGGLE_OFF_DARK`)          |
| Switch thumb                                          | white, 1 pt edge when off | white at 221/255                             |
| Checked or mixed box, on track, radio dot, focus ring | `"accent"`                | `"accent"`                                   |
| Check mark and dash                                   | white                     | white                                        |

The Dark ring is transparent, not the face colour: the quad shader composites the border
over the background, so the 16 pt shape stays one flat ink as AppKit draws it. An app's
`color`, `trackColor` and `thumbColor` win in both appearances; Checkbox's `color` fills
only a checked or mixed box, so an off box keeps its default face. In a
[window that is not key](#toggles-in-a-window-that-is-not-key) a filled face is grey.

**Measurement (DARK-3).** NSButton checkbox (off, on, mixed), NSButton radio (off, on) and
NSSwitch (off, on), enabled and disabled, drawn with `cacheDisplay` into a 4x bitmap
tagged sRGB, once over black and once over white, each pixel solved for colour and alpha.
Nothing was ordered on screen. A calibration swatch of `controlAccentColor`, `labelColor`,
`separatorColor`, the system fills and `controlColor` reads back exactly as NSColor reports
each in sRGB. Readings on macOS 26:

- An off checkbox or radio is one flat ink with no stroke: black at 25/255 in Light, white
  at 25/255 in Dark. An off NSSwitch track is the same ink.
- On and mixed fill with AppKit's own shade of the accent, (0,119,249) in Light and
  (6,125,255) in Dark, with white marks. Dekto draws the accent itself in both, so
  the fill and the focus ring stay one colour, as SegmentedControl does (DARK-2).
- The NSSwitch thumb is white in Light and white at 221/255 in Dark, in both states; over
  the Dark on track it composites to (218,236,255). Dekto draws it over its track too, so
  over the Dark off track the thumb reads about 3 levels above AppKit's.
- A selected NSButton radio is an accent disc with a white dot. Dekto keeps its own design
  in both appearances: an accent ring and an 8 pt accent dot.
- Disabled: off faces drop to 13/255, filled states to about 111/255 with marks at 183/255,
  and the NSSwitch thumb stays at 219 to 233/255 (see [Disabled faces](#disabled-faces)).
- In an offscreen NSWindow that was never ordered in (not key), filled states turn grey
  (white at 36/255 with marks at 222/255 in Dark). Off faces and tracks do not change
  ([below](#toggles-in-a-window-that-is-not-key)).

Shapes differ on macOS 26 and are not followed: NSSwitch is 54 × 24 pt with a capsule
thumb (Dekto 40 × 24 with a round thumb). The Light literals predate macOS 26, which draws
an off box as black at 25/255 (230 on white) where Dekto draws white with a #8c9096 ring.
The enabled off Switch track follows AppKit since look-5: black at 25/255, 230 on white
(it was an opaque #c9ccd1, 201), as look-5's headless probe reads it again and desk-5 read
227 to 229 on screen away from the thumb ([appearance](appearance.md#enabled-controls)).
The Light off box has not been checked on screen.

### Toggles in a window that is not key

| Ink, window not key                             | Light                       | Dark                        |
| ----------------------------------------------- | --------------------------- | --------------------------- |
| Checked or mixed box, on track, selected circle | black at 36/255, no ring    | white at 36/255, no ring    |
| Check mark, dash, radio dot                     | `"label"`, black at 216/255 | `"label"`, white at 216/255 |
| The same face, disabled                         | black at 19/255             | white at 19/255             |
| The same mark, disabled                         | `"tertiaryLabel"`, 66/255   | `"tertiaryLabel"`, 63/255   |
| Off box, circle and track, thumb                | as in a key window          | as in a key window          |

These are `inactiveStyle`s, so native applies them with no JS. An app's `color` and
`trackColor.true` turn grey too; `trackColor.false` and `thumbColor` stay.

hue-5d's probe (macOS 27.2) drew NSButton's checkbox (off, on, mixed) and radio and an NSSwitch
with `cacheDisplay` into a 4x sRGB bitmap over black and over white, in a window that was never
shown and whose subclass answers whether it is key. Every accent tried (blue, red, green,
purple) and an orange `bezelColor` or `contentTintColor` give the same grey. A mark's pixels total 222/255, and
disabled 80 in Light and 77 in Dark, which is the label ink or the tertiary one over the face.

- **RadioGroup** draws AppKit's disc here, not its own ring and dot: without the accent there
  is nothing the ring would keep. The dot stays 8 pt, where AppKit's is 4.5 pt.
- **Switch** fades its track to the grey and back, over the 150 ms of a toggle. Its on thumb keeps a
  clear edge: white reads better on this track (219 on white) than on an off one (230).

### Disabled faces

A disabled Checkbox, Switch or RadioGroup item keeps its row and face at full opacity and
fades only its label ([appearance](appearance.md#disabled-controls)). Its faces are
AppKit's disabled ones:

| Default ink (disabled)                             | Light                     | Dark                     |
| -------------------------------------------------- | ------------------------- | ------------------------ |
| Off box, radio circle, off Switch track            | black at 13/255, no ring  | white at 13/255, no ring |
| Checked or mixed box, on track, radio ring and dot | `#9ec2fc` (158,194,252)   | `#204a81` (32,74,129)    |
| Check mark and dash                                | white                     | white at 129/255         |
| Switch thumb                                       | white, 1 pt edge when off | white at 219/255         |

- **Off faces and thumbs** come from look-2's offscreen probe (`cacheDisplay` over black and
  over white, solved for alpha; macOS 26.5). An off face composites to 242 on white and 41
  on the 30 window, as desk-2 read AppKit's on screen (Dekto's faded faces read 255 with a
  221 ring, and 36). The Dark thumb reads about 225 over its track (desk-2: AppKit 223,
  Dekto's faded thumb 86 to 91).
- **Filled states** need a key window, which the offscreen probe cannot draw (it draws the
  grey inactive look). They are desk-2's on-screen readings of AppKit's dimmed accent
  over the window colour, converted from the capture's display profile to sRGB (the
  conversion returns the on-screen accent to `controlAccentColor` exactly). The Dark mark
  is white at 129/255, which composites over the Dark fill to desk-2's (145,165,193).
- **In doubt on macOS 27.2:** hue-5d's probe, whose window answers that it is key, draws a
  disabled checked box and a disabled selected radio grey in that window too, the 19/255 above,
  where desk-2 read a dimmed accent on macOS 26.5. Its disabled NSSwitch is a dimmed accent.
  Dekto keeps desk-2's values until a screen answers.
- **App colours:** a disabled control draws an app's `color` or `trackColor` at 111/255 of
  its alpha (DARK-3's probe of AppKit's disabled filled states); an app `thumbColor` is
  drawn as declared.
- **Kept from Dekto's design:** a selected radio is a ring and dot over the off face, not
  AppKit's filled disc.
- **Light thumb edge (look-4, look-5, look-6):** NSSwitch separates its thumb from the off track
  with a soft shadow, enabled and disabled alike: look-4's headless probe solves the
  pixels next to the thumb to black at 9/255 more than the track, and on screen desk-3
  read a 2 pt ring about 12 levels below the track at the sides (226 to 234 beside a
  disabled 240 track) and about 21 at the bottom. Dekto maps no shadow style key, so an
  off Light thumb, whatever its `thumbColor`, takes a 1 pt border; the quad shader draws
  it over the thumb's own fill, inside its 20 pt box, so the layout does not move.
  Disabled, the border is black at 26/255 (`#0000001a`), 229 over the white face: the
  disabled Light thumb, before white on its 242 track and nearly invisible, stands off
  it. Enabled, it is black at 39/255 (`#00000027`), 216, 14 levels below look-5's 230
  track, where desk-6 read AppKit's shadow at 216 to 218 at the sides (13 to 23 below
  its track) and the 229 edge one level below the track, invisible (look-6). The border is not a drop shadow: AppKit's is darker below the thumb. On the
  blue AppKit draws no grey ring (desk-5: the blue darkens towards the thumb instead,
  which Dekto does not imitate), so an on thumb's border is clear (look-5). Dark and the
  on state keep the 1 pt width with a transparent colour, so a flip, a toggle or a
  disable patches only the colour.
- **Label View:** a Checkbox's or Switch's `children` sit in one View with the row's
  layout (`direction: row`, `align: center`, `gap: 8`) whether or not it is disabled, so
  disabling patches its opacity and never remounts the label. It is one more node per
  labelled Checkbox or Switch; with no children (or `null` or a boolean) there is none.
  An app child that relied on being a flex item of the row itself (`flexGrow`, a
  percentage width, or a row `justifyContent` that spaces the label) now lays out inside
  that View.
- **Long labels:** a Text's min-content width is its unwrapped line (as GPUI's text
  element measures it), and a flex item's automatic minimum width is its min-content
  width, so in a row a Text wraps only where neither it nor a View between it and the
  row keeps that floor. The label View sets `minWidth: 0` (look-3), so an app's label
  Text with `style={{ minWidth: 0 }}` wraps inside a narrow row, as it does in any row;
  before, the View kept the line's width and the label ran past the row and the window
  edge whatever the Text declared. A plain `<Text>` label still keeps its own floor and
  runs past the row. RadioGroup's label is the group's own Text, directly in the row, and
  carries `minWidth: 0` before `labelStyle`, so long item labels wrap in a vertical
  group. The faces (the Checkbox box, the Switch track and the radio circle) declare
  `flexShrink: 0`: before look-3 a long label took their width (in the headless test a
  16 pt box with no content shrank to 0 beside an overflowing label, and to 9 pt beside a
  wrapping one; on screen desk-3's long label started at 80 px against 85 px beside a
  short one). dekto-gpui
  `tests/toggle_label.rs` pins each case.

Stage IDs: BUTTON, ENTER-REPEAT, DARK-3
