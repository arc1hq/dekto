# Appearance

The shared mechanism by which native follows the system appearance, or the app's own
([below](#the-apps-own-appearance)): the per-window palette of system colours
(`dekto_gpui::selection_colors`, `SelectionColors`), the window background, the Reduce
motion preference (`dekto_gpui::motion`), and the AppKit Light and Dark measurements that
JS components take their fills from. Each component's own inks are in its doc. JS reads
the appearance through `useColorScheme` ([services](services.md)); the native palette has
its own subscription and never waits for JS.

## The app's own appearance

`Appearance.setColorScheme` ([host.md](../../host.md#app-appearance-host-interface-6))
reaches `dekto_gpui::Handle::set_color_scheme`, which stores the newest request in the
session's lane (`dekto_gpui::appearance`: one atomic byte and a one-slot wake) and never
waits. A task of the running session, beside its command and quit tasks, applies it on
the main thread (`appearance::apply`): GPUI's `App::set_window_appearance` sets
`NSApplication.appearance` (nil to follow the system again), which every window,
sheet and native control inherits, and the surface re-resolves at once what an
appearance change re-resolves (`Surface::follow_appearance`: the environment sample and
`refresh_selection_colors`, so the palette, the text inks, the window fill and the
tooltip palette).

Every per-appearance reader takes the effective appearance from
`appearance::effective`: the forced one while one is forced, else GPUI's
`App::window_appearance`, the live `NSApplication.effectiveAppearance` the window
inherits (GPUI sets no per-window appearance). They do not read `Window::appearance`:
GPUI refreshes that cached value only in a task after AppKit's notice, so a sample taken
in the same turn as a change would see the old one. On a platform where GPUI's setter
does nothing, and on GPUI's test platform, the forced appearance still reaches every
reader. When AppKit's own notice follows, its observers find nothing changed.

A session's override stays with its last frame (hue-15). `Process::replace` takes the next
session's first sample in the system's look (`appearance::as_system`, which forces the old
look again in the same call, also when the sample is refused), so that session starts
following the system. While the frame is held, a request of the new session is kept and not
forced (`appearance::apply`). `Held::show` forces the newest one, or lets go, before it builds
the surface (`Newest::begin`), so page and title bar turn in one update, and equal looks tell
the platform nothing. Tests: `tests/session_appearance.rs` (lane, coalescing,
the held look, refusal, first sample), `tests/text_ink.rs` and `tooltip_paint.rs` (forced inks),
and dekto-runner's `tests/appearance.rs` (a bundle end to end). That AppKit carries
`NSApplication.appearance` to the window's `effectiveAppearance` and its dynamic colours
in the same turn needs a real display.

## The palette

`SelectionColors` is one `Copy` value per window. The renderer caches it and paint only
reads it; no render, layout or paint path calls AppKit.

- **Resolution.** The reader resolves every member inside
  `performAsCurrentDrawingAppearance` of the window's `effectiveAppearance` (appearance,
  Increase Contrast, accent), in sRGB with alpha kept, using only safe binding calls.
- **Fallbacks.** `with_appearance` sets each member's measured value for GPUI's
  `WindowAppearance`; a system read replaces a member only when it converted to finite
  values. GPUI's test window and non-macOS builds use the fallbacks throughout.
- **Refresh points.** `Surface::install_selection_colors` reads before the first frame,
  so a window opened in Dark creates everything in Dark. It then re-reads on GPUI's
  `observe_window_appearance` (its own subscription, not the throttled environment
  delivery JS uses), when the app forces an appearance, and on every window activation
  (`Surface::activation_changed`),
  because accent and contrast change in System Settings while another app is in front.
  The caret settings ride the same points ([text input](text-input.md#blink-settings)).
- **Push.** The reader returns `WindowColors`: `SelectionColors`, which every paint copies,
  and `SystemColors`, which a style ([below](#colour-pairs-and-names)) and the
  [scroll indicators](scroll-indicator.md#colour) read.
  `Renderer::set_selection_colors` compares both; only a change calls `cx.notify()`. A
  changed `SystemColors` runs `Renderer::recolor`; changed text inks alone run
  `Renderer::refresh_text`, which rebuilds each paragraph and input look. Each is one pass
  over the live nodes. Nothing relays out and no JS runs.
- **Lifetime.** Closing the window drops the subscription and the reader.

| Member                                       | System colour                                                                  | Used by                                                                              |
| -------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------ |
| `active`, `inactive`                         | `selectedTextBackgroundColor`, `unemphasizedSelectedTextBackgroundColor`       | text selections ([selectable text](selectable-text.md), [text input](text-input.md)) |
| `content_active`, `content_inactive`         | `selectedContentBackgroundColor`, `unemphasizedSelectedContentBackgroundColor` | list, table and outline rows ([list selection](list-selection.md))                   |
| `secondary_label`, `alternate_selected_text` | `secondaryLabelColor`, `alternateSelectedControlTextColor`                     | outline chevrons ([outline](outline.md))                                             |
| `stepper`                                    | `keyboardFocusIndicatorColor` (`ring`) and measured chrome                     | [stepper](stepper.md), [date picker](date-picker.md), the text-field ring            |
| `stripes`                                    | `alternatingContentBackgroundColors`                                           | [table](table.md)                                                                    |
| `sheet_backdrop`                             | measured wash                                                                  | [sheet](sheet.md)                                                                    |
| `ink`                                        | `labelColor`, `placeholderTextColor`                                           | [text](text.md#default-text-ink), [text input](text-input.md)                        |
| `insertion_point`                            | `textInsertionPointColor` (macOS 14+)                                          | [text input](text-input.md#insertion-point-colour)                                   |
| `window_background`                          | `windowBackgroundColor`                                                        | the window fill (below)                                                              |

## System selection colours

Text selections fill with the emphasised pair member or the unemphasised one; each
control states when it is emphasised ([selectable text](selectable-text.md#paint),
[text input](text-input.md#selection-emphasis), [list selection](list-selection.md)).
Every path multiplies the system alpha by the accumulated element opacity once. The
reorder gap line uses the active colour at alpha 1 and the reorder preview's placeholder
uses it at the preview opacity ([reorder](reorder-dnd.md)). Failed members fall back
independently: translucent blue (hsla 0.58, 0.9, 0.55, 0.35) for the four
backgrounds, grey for ordinary chevrons and white for selected ones.

Tests install a counting `TestReader` global and call `Surface::refresh_selection_colors`
directly, because GPUI's test window keeps its appearance callback private at this pin.
Whether the colours match `NSTextView` across accents and Increase Contrast needs a real
display.

## Default text inks

`TextInks { label, placeholder }` holds `labelColor` and `placeholderTextColor`, used by
[text](text.md#default-text-ink) and [text input](text-input.md#value-and-placeholder-inks).
The fallbacks (`TextInks::LIGHT`, `DARK`) come from an offscreen `NSAppearance(named:)`
probe:

| Appearance                           | `labelColor`             | `placeholderTextColor` fallback |
| ------------------------------------ | ------------------------ | ------------------------------- |
| `aqua`, high-contrast `aqua`         | 0, 0, 0 at 216/255       | black at 0.5 (probe 127/255)    |
| `darkAqua`, high-contrast `darkAqua` | 255, 255, 255 at 216/255 | white at 140/255                |

Whether a window under Increase Contrast resolves `labelColor` differently from the named
high-contrast appearances was not measured.

## Colour pairs and names

A style colour may be a light and a dark colour, or the name of one macOS defines
([protocol.md](../../protocol.md#colour-names), [HUE-1](../../decisions/HUE-1.md)).
`style::resolve` turns it into one `Hsla` where a style is applied: a node's decoration, a
paragraph's runs and lines, an input's and a date field's look, a spinner's arc. Paint,
scrolling and hover read the result.

- **`SystemColors`** (`system_colors.rs`) is one value per renderer
  (`Renderer::system_colors`): the scheme, which is `appearance::scheme` of
  `appearance::effective` and chooses a pair's member, and the seventeen named colours. It
  is kept apart from `SelectionColors`, which every paint copies.
- **Names** are read by the palette's reader, in the same
  `performAsCurrentDrawingAppearance`. The two pressed names are made from the accent and the
  red the window reads (`system_colors::held`). A name with no finite value keeps a measured
  one (`system_colors::measured`): look-d's offscreen probe on macOS 27.2, or this crate's
  older number where there was one, so that it draws the same as Dekto's own use of that
  colour. `fill` is asked only from macOS 14.
- **A change** of any of them, so also of the accent or of Increase Contrast, runs
  `Renderer::recolor` (`retained/recolor.rs`) in place of the text pass above. It visits every live node once, hidden and detached ones too, decorates it again
  and re-reads its text. No list of nodes that hold a pair or a name is kept, so a commit pays
  nothing for the pass (`Counters::recolored` stays 0). Nothing is styled, laid out or
  measured. A paragraph on screen and an input whose colour changed are shaped again, as
  for new text inks.
- **Transitions.** The pass starts none. It drops a background or border colour in flight
  whose target moved (`Animations::snap_colors`), or it would end on the old appearance's
  colour; opacity, margins and unchanged colours run on.
- **Two windows.** The appearance is the app's, so two windows differ only between one
  window's notice and the next one's. Each keeps its own `SystemColors`, and a commit in
  between resolves by those of the window it lands in.
- **Placeholders.** An input's explicit colour, pair or not, draws the placeholder at half
  its alpha.

Tests: `tests/color_pairs.rs`, `tests/system_colors.rs`. The `TestSystemColors` global gives the
names a test's window draws; `TestReader` gives the selection colours alone.

## Window background

A window whose `dekto_gpui::Options::background` is `None` (the default, used by the
runner and every example) fills with the palette's `window_background`,
`windowBackgroundColor`. Unset text is near-white in Dark, so the fill must follow the
appearance too.

- `Renderer::window_fill(explicit)` returns the explicit colour when the options set one,
  else the cached `window_background`. `RetainedElement::paint` passes it as the fill
  `record_frame` paints first. No `NSColor` call happens per frame.
- Measured fallbacks: 255 in Light and 30 in Dark (`controlBackgroundColor` reads the
  same). `SelectionColors::FALLBACK`'s `window_background` is white, so GPUI's test window
  and non-macOS builds paint a Light window.
- A changed `window_background` makes `set_selection_colors` report a change, so the next
  frame paints the new fill together with the new inks. A background-only change rebuilds
  no paragraph.
- An explicit `Some(colour)`, white included, never reads the palette.

Modal's opaque fill and Sheet's panel are the same colour by name, `"windowBackground"`
(`packages/dekto/src/modal.ts`, `sheet.ts`), so they turn in the pass that turns the window
fill. NSPanel's offscreen frame matches: 255 and 30.

## Reduce motion

`motion::Preference::platform` reads
`NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion` and sets GPUI's
`App::set_reduce_motion`. The reads run on GPUI's main thread, outside layout and paint:

- once when the production surface starts (`Surface::follow_motion`);
- on every window activation (`Surface::refresh_preferences`);
- at most once per batch that opens, closes or re-declares an animated layer
  (`commit::refresh_layer_motion`, see [sheet](sheet.md#reduce-motion-without-activation)).

With the flag set, ActivityIndicator draws a static arc and transitions snap to their
targets without requesting frames; a change mid-transition snaps it at the next read.
Headless surfaces inject a reader (`Preference::new`); non-macOS readers leave GPUI's flag
alone ([workarounds §7](../workarounds.md#7-animation-scheduling-one-coalesced-next-frame-request)).

At objc2-app-kit 0.3.2 `NSWorkspace::sharedWorkspace`
(`objc2-app-kit-0.3.2/src/generated/NSWorkspace.rs:50`) and the setting's getter
(`generated/NSAccessibility.rs:166`) are safe bindings. Registering for the change
notification in objc2-foundation 0.3.2 needs unsafe calls
(`objc2-foundation-0.3.2/src/generated/NSNotification.rs:145`, `:212`), so Dekto reads at
activation and layer boundaries instead; a change made while Dekto stays active and opens
no animated layer is seen at the next activation.

## AppKit Light and Dark measurements

The probe draws each control with `cacheDisplay` into a device-RGB bitmap at 2x over a
chosen backdrop (0, 30, 40, 255, or none for raw alpha), macOS 26, no window on screen.
Translucent parts vary by a few levels between colour paths (NSBox: 37 or 40 on 30), so
the canonical numbers are raw (unpremultiplied) alpha plus arithmetic, checked against
on-screen points where they exist.

| Part                                       | Light                            | Dark                                   |
| ------------------------------------------ | -------------------------------- | -------------------------------------- |
| NSTextField / NSComboBox fill              | opaque 255 on every backdrop     | opaque 30 on every backdrop            |
| Their bezel line                           | black at 23/255: 232 on 255      | grey 127 at 22/255: 39 on 30, 47 on 40 |
| NSSearchField fill                         | opaque 255                       | opaque 30                              |
| NSSearchField line                         | black at 23/255, as above        | white at 22/255: 49 on its 30 fill     |
| Field inside `.popover`                    | 255 on a 241 panel, line 219     | 30 on a 36 panel, line 44              |
| `.popover`, within window                  | 241 over 255                     | 27 over 0, 36 over 30, 40 over 40      |
| `.popover`, behind window                  | 199 on any backdrop (a fallback) | 75 on any backdrop (a fallback)        |
| NSPanel frame (titled, utility, doc-modal) | 255                              | 30                                     |
| NSBox fill                                 | 249 on 255                       | 40 on 30                               |

- The bezel line sits 1 pt outside the control's frame, over what is behind the control.
- Under `vibrantDark` and `vibrantLight` a field draws the same pixels as under `darkAqua`
  and `aqua`.
- NSAlert on macOS 26 is an `NSGlassView` hosting SwiftUI and draws nothing offscreen, so
  it is unprobed.
- **Calibration.** In Dark the offscreen field line (39) matches the on-screen date field
  and ComboBox bezels (39 to 40). In Light it does not: offscreen 232, on screen 243. An
  NSPopover read 20 on screen with black around it, which is its value over black; the
  offscreen material gives 27 over black, about 8 levels high, so the offscreen value over
  30 is uncalibrated.

## Per-component Dark choices

Full ink tables are in each component's doc; this is the reasoning from the table above.

Every component declares these colours as [pairs and names](#colour-pairs-and-names), chevrons,
split dividers and slider parts included, so native turns them, open or not, and JS sends
nothing. A name stands only where what it draws is the component's colour in both appearances:
`"windowBackground"`, `"controlBackground"` (Table), `"textBackground"` (the field fills),
`"fill"` (the face of Picker, the track of SegmentedControl), `"label"`, `"selection"`
(DateCalendar's focused day) and `"accent"`. Every other colour is a pair of the measured values.

- **One accent.** `"accent"` is the fill of Checkbox, Switch, RadioGroup, SegmentedControl, Tabs,
  ProgressBar and Slider, so they agree with Button and with a list's selection whatever accent
  the person chose. No control declares a colour for its focus ring, which is the system's
  ([focus](focus.md#the-focus-ring)). In a window that is not key
  their filled parts are grey ([HUE-1](../../decisions/HUE-1.md)). The faces of a disabled
  filled control are AppKit's dimmed blue: no system colour is that shade of another accent.
- **Layout and opacity** never change with the appearance, as native changes colours alone. So a
  Sheet has its 1 pt border and padding 19 in Light too, where the border is clear, and a disabled
  Picker fades by one opacity. DateCalendar's box has another geometry in Dark, and is the one
  component that still reads `useColorScheme`.

- **[Popover](popover.md) and [Menu](menu.md).** On macOS 27.2 a real NSPopover and a
  real NSMenu, captured on screen in Dark over the 30 window at 2x, are both 55
  (POPUP-DARK), so the Dark panels are `#373737`. macOS 26.5 drew both 25 (desk-1). The
  opaque 1 pt rim `#575757` (87) is desk-1's 26.5 reading, kept as a choice because
  27.2's top and bottom highlight needs more than one border colour. The offscreen
  within-window `.popover` blend (36) was a proxy and is replaced. Light Popover stays
  `#ffffff`; the offscreen 241 is a fallback, not evidence. A field's opaque 30 fill sits
  below the 55 panel, as AppKit's 27 does. The overlay of DatePicker's calendar takes
  the same panel and rim in Dark ([DatePicker](date-picker.md)).
- [SearchField](search-field.md), [ComboBox](combobox.md), [Menu](menu.md),
  [Picker](picker.md) (including `highlightColor`), SegmentedControl
  ([Tabs](tabs.md#segmentedcontrol-colours)), Checkbox, Switch and RadioGroup
  ([Button](button.md#checkbox-switch-and-radiogroup-colours)) and
  [ProgressBar](progress-bar.md#appearance) state their own choices.
- **[Sheet](sheet.md).** The panel is the window colour, 30 in Dark:
  an AppKit sheet captured on screen in Dark over a 30 window is 30 (desk-1), as the
  offscreen `.sheet` material read, with a 1 pt rim at 75 inside its edge (desk-2), which
  Dekto draws as a `#4b4b4b` border, clear in Light. Unset text draws at 221 on it, about 12:1.

## Gallery

In Dark, `examples/gallery/src/kit.tsx` uses NSBox's 40 for cards (`DARK_CARD`), 30 for
fields and dialogs, and 47 for field borders (`DARK_FIELD_BORDER`, NSTextField's line on
the 40 card); `text-ink.test.tsx` checks these fills and a 3:1 contrast floor in Dark.

Unprobed on screen: Dekto's new Dark Popover, Menu and Sheet beside the AppKit captures;
the SearchField's lines (235 and 49 expected; desk-23 read AppKit's at 235 and 41); NSAlert's glass panel against the 30
dialogs; the 47 border against an `NSTextField` on an `NSBox`; a System Settings flip
repainting fill and text together.

## Enabled controls

The enabled faces follow the same rule as the disabled ones below: AppKit's own ink, as a
headless probe solves it, as a translucent colour, so it keeps AppKit's relation to
whatever is under it. look-5's probe draws each control at `sizeToFit` with
`cacheDisplay` at 2x into sRGB, once over black and once over white, and solves each
pixel for colour and alpha (look-2's method; macOS 26.5, no window on screen). Greys
convert 1:1 between the probe and desk-5's on-screen readings within about one level;
desk-5's chromatic values went to sRGB through each capture's ICC profile.

| Control (enabled)        | AppKit, probed                                         | Dekto                                        | AppKit on screen (desk-5, desk-6) |
| ------------------------ | ------------------------------------------------------ | -------------------------------------------- | --------------------------------- |
| Picker trigger face      | black / white at 20/255, no stroke, 24 pt tall         | the name `fill`, the same; clear 1 pt border | 236 / 47, 26 pt AX frame          |
| SegmentedControl track   | black / white at 20/255, 24 pt tall                    | the same; no track padding                   | 236 / 47                          |
| Its separator            | 43/255 over the track, 14 pt, 5 pt from top and bottom | `separatorColor`, 25/255, over the track     | 213 / 67                          |
| Off Switch track         | black / white at 25/255                                | the same                                     | 227–229 / 52                      |
| Off Switch thumb (Light) | a soft shadow: 221 beside the thumb on a 230 track     | white, shadows of 0.095 and 0.075 (hue-12)   | 216–218 at the sides              |
| On Switch thumb (Light)  | no grey ring; the blue darkens towards the thumb       | the same thumb and shadow                    | no ring                           |
| Picker value, chevrons   | `labelColor`: black / white at 216/255                 | the same                                     | 36 / 223                          |
| Picker chevron position  | ink ends 10 pt from the right edge at any width        | the same (desk-6: 23.5 pt before)            | 10 pt                             |

- **Height.** NSPopUpButton and NSSegmentedControl are both 24 pt at `sizeToFit`, filled
  edge to edge; their accessibility frames add 1 pt on each side, the 26 pt desk-5 read
  (its edge profiles show the face starting 2 device pixels inside the frame). The Picker
  trigger was already 24 pt. The SegmentedControl was 31 pt, all chrome around its 17 pt
  line, and is now 24 pt ([tabs](tabs.md#segmentedcontrol-colours)).
- **Composites.** 20/255 lands on 235 on white and 47.6 on the 30 window, 25/255 on 230
  and 52, and a separator on 212 and 67.9. desk-5's Light switch track read 223 to 225
  inside the thumb's shadow and 227 to 229 away from it, over a 249 to 254 window.
- **look-6.** `NSColor.labelColor` resolves under aqua to black at exactly 216/255
  (darkAqua: white at 216/255), so the enabled Light Picker value and chevrons take it:
  36 on the 235 face, AppKit's ink (desk-6: Dekto's black read 0). The chevrons end
  10 pt from the face's right edge, where NSPopUpButton ends them at every width; the
  trigger's 100 pt minimum stays, because without it a "Medium" trigger is 86.5 pt
  (AppKit 97: it has no minimum, but spaces its value and chevrons 19 to 20 pt apart and
  starts its value 12 to 13 pt in, Dekto 8 and 9) ([picker](picker.md#appearance)).
- **Kept from Dekto's design:** 14 pt segment labels (AppKit 13 pt), the Picker's 100 pt
  minimum width, its 8 pt value-to-chevron gap and 9 pt value inset, and the accent
  itself and not AppKit's shade of it for selected fills. The Switch's size is AppKit's since
  hue-11a and its thumb's shadows since hue-12 ([button](button.md#shapes)).
- **Shared with the disabled looks.** The track and separators are the same enabled and
  disabled, as look-4's probe read them, so the disabled SegmentedControl draws the new
  track too; its segment styles are unchanged. A disabled Picker's face and a
  disabled off Switch track are unchanged.

## Disabled controls

Disabled text fades by one shared opacity, `AppKitOpacity.DISABLED` in
`packages/dekto/src/appkit-palette.ts`: 0.2917, which is
`NSColor.disabledControlTextColor` (black at 63/255 under `aqua`, white at 63/255 under
`darkAqua`, a headless NSColor probe on macOS 26.5) over `labelColor` (216/255). Text in
the unset label ink then draws exactly in AppKit's disabled control ink: 192 on white
(desk-1 measured AppKit's disabled field text at 191, the named colour at 192 and a
disabled button title at 182 on its 245 face) and 86 on the 30 Dark window. Before,
Dekto's disabled text read 147 on white and 131 on a 40 card.

- **Checkbox, Switch and RadioGroup** fade only their label: a Checkbox's or Switch's
  children sit in one row View (gap 8, centred, the row's own layout) that takes the
  opacity, and a RadioGroup item's own Text takes it. Colour does not inherit from a View,
  so a View's opacity is the only treatment that reaches labels an app passes as
  children. The row and its face keep full opacity and draw AppKit's disabled faces
  ([button](button.md#disabled-faces)), as desk-2 measured them on screen (labels 192 and
  86 already matched; the faded faces did not).
- **Button** draws AppKit's disabled push button: a grey face and its title in the unset
  label ink at this opacity, so the title is `disabledControlTextColor`
  ([button](button.md#props-and-look)).
- A **Picker trigger** (look-4) keeps full opacity and draws a disabled NSPopUpButton's
  face, the disabled push button's (`AppKitColor.DISABLED_FACE`, 245 on white and 38.65
  on the 30 window; desk-2 read AppKit's at 245 and 38), with no border. Only its content
  View fades, by this opacity in both appearances, since an opacity cannot turn with the
  window (hue-8a). Dark's `labelColor` lands on 92 (AppKit 92). Light's value is black at 230/255
  there, darker than `labelColor`, and lands on 181 (AppKit 181), where opaque black at 67/255
  did before. An app's own `itemStyle` colour and the placeholder therefore fade a little less in
  Light than they did, 0.29 against 0.26 ([picker](picker.md)).
- A **SegmentedControl segment** (look-4) keeps full opacity, its separator and the track
  (look-4's headless probe draws both unchanged when disabled), and fades only its label
  Text: an unselected label by this opacity, 176 on the Light track (172 on the opaque
  track before look-5) and 99 on the Dark one (AppKit 175 and 98), and the selected label, white, by 128/255, as
  desk-2's capture solves AppKit's in both appearances. A selected disabled segment
  is the dimmed accent of a disabled on Switch
  ([disabled faces](button.md#disabled-faces)), which lands on desk-22's readings of
  AppKit's over the track within 3 levels, (91,153,243) in Light and (38,104,194) in Dark; an app
  `tintColor` draws at 180/255 of its alpha instead.
- A **DisclosureGroup header, Menu item and Toolbar item** fades its whole row by this
  opacity. Text with its own opaque ink fades from that ink: Menu's Light `#000000`
  reaches 181 and a Toolbar label's `#1d1d1f` 189 on white (AppKit's disabled toolbar
  label: 191). Their faces fade too.

A TextInput with `editable={false}` keeps the label ink, as a non-editable `NSTextField`
does. A disabled DateCalendar keeps opacity 0.5 over its own measured day inks.

## Invariants

- No render, layout or paint path calls AppKit. Appearance, accent and preference reads
  happen at install, on appearance change, on activation and at layer boundaries.
- An appearance change never runs JS, relays out or sends a batch on the native side.
- A refresh that changes nothing repaints nothing.
- An open Sheet, Popover, Menu and Picker are drawn in the new appearance's colours while JS is
  blocked (dekto-runner's `tests/blocked_flip.rs`), and each component's test holds that it sends
  the same batch in both appearances. After the release the app has nothing to send.

Stage IDs: POPUP-DARK, SEL-COLOR, DARK-TEXT-1, DARK-TEXT-2, DARK-TEXT-3, DARK-POLISH, RM-1, CUA-6, C6-3, C7-3, DARK-2, DARK-3
