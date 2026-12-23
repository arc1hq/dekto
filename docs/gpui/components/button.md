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

|                         | `"standard"` (default)                       | `"accent"`                      | `"borderless"`                  | with `color`            |
| ----------------------- | -------------------------------------------- | ------------------------------- | ------------------------------- | ----------------------- |
| At rest                 | face `fill`, title `label`                   | face `accent`, white title      | no face, title `secondaryLabel` | the colour, white title |
| `destructive`           | title `destructive`                          | face `destructive`, white title | title `destructive`             | no effect               |
| Under the pointer       | no change                                    | no change                       | no change                       | RGB at 90%              |
| Held                    | black or white at 43/255                     | `accentPressed`                 | no face, title `label`          | RGB at 80%              |
| Held, `destructive`     | as above, title `destructive`                | `destructivePressed`            | title `#d72023`, Dark `#ff7073` | no effect               |
| Disabled                | [grey face](#disabled-look)                  | the same                        | no face, the same title         | the grey face           |
| Keyboard focus          | [the system's ring](focus.md#the-focus-ring) | the same                        | the same                        | the same                |
| Window not key          | no change                                    | face `fill`, title `label`      | no change                       | no change               |
| In a selected row       | title `selectedLabel`                        | no change                       | the same as standard            | no change               |
| Accent, contrast change | follows                                      | follows                         | follows                         | fixed                   |

- **No JS for a state.** Each state is a native overlay, and its colours are names, or a
  pair where no system colour has them: the held grey face and the held red title. Button
  reads no appearance, so a change of appearance, accent or contrast renders nothing and sends
  nothing.
- **Size.** 24 pt high, as NSButton is: a 16 pt line of 13 pt text and 4 pt of padding
  on each side of it. The sides are 12 pt and the radius is 6. The focus ring is native paint over
  the edge and takes no layout, so no border waits for it.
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
- **Held in a window that is not key (hue-10).** A filled button stays grey there with its dark
  title while it is held: `inactive_style` is merged over `pressed_style`
  ([TL-5](../../decisions/TL-5.md)). Only a press that leaves the window behind, as a
  Command-click does, holds it for long. A plain click makes the window key, and from that frame
  the button shows its held face and white title together. With the order the other way round, as
  hue-5d left it, a Command-click put the near-black title on blue or red (desk-22), and so would
  the first frames of a plain click, as GPUI hears of the press before it hears that the window
  is key. AppKit darkens its grey from 36/255 to 43/255 while held; Dekto's does not, as that
  needs an overlay for "not key and held", which no prop has.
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

| Default ink                                     | Light                         | Dark                                |
| ----------------------------------------------- | ----------------------------- | ----------------------------------- |
| Off Checkbox box, radio circle and Switch track | black at 25/255               | white at 25/255 (`TOGGLE_OFF_DARK`) |
| Checked or mixed box, selected circle, on track | `"accent"`                    | `"accent"`                          |
| Check mark, dash, radio dot                     | white                         | white                               |
| Switch thumb                                    | white, [two shadows](#shapes) | the same                            |

No face has a line round it. An app's `color`, `trackColor` and `thumbColor` win in both
appearances; `color` fills only a checked or mixed box or a selected circle, whose marks stay
white, so an off face keeps its default. In a
[window that is not key](#toggles-in-a-window-that-is-not-key) a filled face is grey.

### Shapes

They are AppKit's, by hue-11's offscreen probe (8x, macOS 27.2) of NSButton's checkbox and radio
and of NSSwitch:

| Shape          | Size                                              | Corners |
| -------------- | ------------------------------------------------- | ------- |
| Checkbox       | 16 × 16                                           | 5.5     |
| Check mark     | 10 × 9.5 at (3, 3.5) of the box, at 2x            |         |
| Mixed dash     | 7 × 2 in the middle of the box                    | 1       |
| Radio circle   | 16 × 16                                           | 8       |
| Radio dot      | 5 × 5                                             | 2.5     |
| Switch track   | 54 × 24, at every `controlSize` of AppKit's       | 12      |
| Switch thumb   | 32 × 20, 2 pt inside the track; it travels 18     | 10      |
| Thumb's shadow | black at 0.095, 2.5 pt down, blur 10; and over it |         |
|                | black at 0.075, 1 pt down, blur 1.75              |         |

- **The two shadows are the thumb's only edge**, on and off, enabled and disabled and in a window
  that is not key, as NSSwitch's are. desk-23 fitted them to NSSwitch and NSSlider on a screen
  ([slider](slider.md)): within 20 pt of a Switch's thumb they differ from AppKit's picture by 0.73
  grey levels of 255 (rms) in Light, where one shadow of 3 at 0.15 differed by 2.46, and in Dark by
  one level at most. Until hue-11a a 1 pt line stood for them.
- **The thumb is two Views** since hue-12: a View casts one shadow, so the box that moves casts the
  wide one and the face that fills it casts the tight one and has the colour. Only the box has a
  margin and a transition, so a toggle still patches one node of the two. The second costs a node
  for each Switch. A mark that native draws would cost no node, but would need a wire field and a
  second way to animate it.
- **One more draw batch** for each Switch in view: a shadow is not a quad
  ([shadow.rs](../../../crates/dekto-gpui/src/retained/paint/shadow.rs)), and GPUI draws the two
  together.
- **How far they reach:** the wide one fades out about 20 pt from the thumb. A clip cuts it, as it
  cuts AppKit's. The label, 10 pt from an on thumb, gets at most 3 levels of 255.
- **An app's light `trackColor`** leaves the white thumb with its shadows alone to stand off it.
- **The check mark is a glyph**, "✓" in the bold system font at 13.5 pt. By CoreText its ink is 9.66
  × 9.25 pt, from (3.2, 3.7) to (12.9, 13.0) of the box with the baseline on a device pixel, at 1x
  and at 2x; NSButton's lies from (3.0, 3.6) to (12.75, 12.9) in hue-12's offscreen probe. Every
  row of the two agrees to 0.4 pt. The stroke is 2.1 pt wide where AppKit's is 2.5, and there is no
  heavier weight to ask for. Until hue-12 it was 12 pt and a point smaller, and the dash was 8 × 2
  with square ends.
- **The radio's dot** starts 5.5 pt into its circle: a whole pixel at 2x, half a pixel at 1x, where
  its edge is blurred.
- Before hue-11a the track was 40 × 24 and the thumb 20 × 20, so a Switch's label stands 14 pt
  further right now. The box and the circle kept their size.

**Measurement (DARK-3).** NSButton checkbox (off, on, mixed), NSButton radio (off, on) and
NSSwitch (off, on), enabled and disabled, drawn with `cacheDisplay` into a 4x bitmap
tagged sRGB, once over black and once over white, each pixel solved for colour and alpha.
Nothing was ordered on screen. A calibration swatch of `controlAccentColor`, `labelColor`,
`separatorColor`, the system fills and `controlColor` reads back exactly as NSColor reports
each in sRGB. Readings on macOS 26:

- An off checkbox or radio is one flat ink with no stroke: black at 25/255 in Light, white
  at 25/255 in Dark. An off NSSwitch track is the same ink.
- On and mixed fill with AppKit's own shade of the accent, (0,119,249) in Light and
  (6,125,255) in Dark, with white marks. Dekto draws the accent itself in both, as
  SegmentedControl does (DARK-2). The ring is the system's colour, whatever the fill.
- The NSSwitch thumb read white in Light and white at 221/255 in Dark on macOS 26. On 27.2 it
  is opaque white in every state (hue-10's probe: on and off, enabled and disabled, in a window
  that is key and in one that is not, both appearances), and desk-22 saw it white on screen, so
  Dekto's is white.
- A selected NSButton radio is an accent disc with a white dot, and so is Dekto's (hue-11a).
- Disabled: off faces drop to 13/255 (see [Disabled faces](#disabled-faces)).
- In an offscreen NSWindow that was never ordered in (not key), filled states turn grey
  (white at 36/255 with marks at 222/255 in Dark). Off faces and tracks do not change
  ([below](#toggles-in-a-window-that-is-not-key)).

The enabled off Switch track follows AppKit since look-5: black at 25/255, 230 on white
(it was an opaque #c9ccd1, 201), as look-5's headless probe reads it again and desk-5 read
227 to 229 on screen away from the thumb ([appearance](appearance.md#enabled-controls)).
desk-22 read an off NSButton box at 230 on white on screen.

### Toggles in a window that is not key

| Ink, window not key                             | Light                       | Dark                        |
| ----------------------------------------------- | --------------------------- | --------------------------- |
| Checked or mixed box, on track, selected circle | black at 36/255             | white at 36/255             |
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

- **Switch** turns grey and back in one frame, as AppKit's does (desk-22); only a toggle takes the
  150 ms. No transition runs for a [change of the key window](window.md#activation) (hue-10).

### Disabled faces

A disabled Checkbox, Switch or RadioGroup item keeps its row and face at full opacity and
fades only its label ([appearance](appearance.md#disabled-controls)). Its faces are
AppKit's disabled ones:

| Default ink (disabled)                  | Light                     | Dark                      |
| --------------------------------------- | ------------------------- | ------------------------- |
| Off box, radio circle, off Switch track | black at 13/255           | white at 13/255           |
| Checked or mixed box, selected circle   | black at 19/255           | white at 19/255           |
| Check mark, dash, radio dot             | `"tertiaryLabel"`, 66/255 | `"tertiaryLabel"`, 63/255 |
| On Switch track                         | (28,116,244) at 180/255   | (34,127,254) at 180/255   |
| Switch thumb                            | as enabled                | as enabled                |

- **Off faces** come from look-2's offscreen probe (`cacheDisplay` over black and
  over white, solved for alpha; macOS 26.5). An off face composites to 242 on white and 41
  on the 30 window, as desk-2 read AppKit's on screen (Dekto's faded faces read 255 with a
  221 ring, and 36).
- **A checked or mixed box and a selected radio are grey (hue-10)** in a key window too, the look
  they have [while the window is not key](#toggles-in-a-window-that-is-not-key). hue-10's probe
  draws an NSButton in a window that answers that it is key: a face of 19/255 whose mark totals 80
  in Light and 77 in Dark, whatever the accent, `bezelColor` or `contentTintColor`. desk-22 read
  the faces on screen beside Dekto's, 236 and 46. An app's `color` is not drawn. Before, all
  three were a dimmed accent, desk-2's reading of macOS 26.5.
- **An on Switch keeps the accent (hue-10)**, at 180/255: the probe solves a disabled on NSSwitch
  to (0,116,243) at 180/255 in Light and (11,128,255) at 180/255 in Dark. desk-22 read it on
  screen as (95,157,247) and (33,98,188), which has 16 to 20 levels more red than those make over
  the window, as AppKit blends in the display's colour space and Dekto in sRGB. Dekto keeps the
  alpha and takes the colour that lands on the screen's values: (95,157,247) on white and
  (33,99,188) on the 30 window. No system colour is that dimmed accent, so it is the blue one's
  whatever the accent.
- **App colours:** a disabled Switch draws an app's `trackColor.true` at 180/255 of its alpha, as
  the probe's disabled NSSegmentedControl draws a red `selectedSegmentBezelColor` (NSSwitch takes no
  colour), and `trackColor.false` at 111/255. An app `thumbColor` is drawn as declared.
- **Label View:** a Checkbox's or Switch's `children` sit in one View with the row's
  layout (`direction: row`, `align: center`, `gap: 8`) whether or not it is disabled, so
  disabling patches its opacity and never remounts the label. It is one more node per
  labelled Checkbox or Switch; with no children (or `null` or a boolean) there is none.
  An app child that relied on being a flex item of the row itself (`flexGrow`, a
  percentage width, or a row `justifyContent` that spaces the label) now lays out inside
  that View.
- **Plain text labels (controls-1):** when every child is a string or a number, as in
  `<Switch>Lamp</Switch>` or `<Checkbox>Lamp {count}</Checkbox>`, they go into one Text in
  that View (`controls-label.ts`). Native gets the tree an app's own `<Text>` child gives, so
  the label's ink, fade, centring and the name of an unlabelled control are that Text's;
  `controls-label.test.ts` pins the batches equal. Before, such a label type-checked and then
  stopped the app, since a View refuses raw text. Any other mix, such as a Text beside a
  string, is left as it is and is still refused.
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
