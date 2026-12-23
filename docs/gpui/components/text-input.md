# TextInput

TextInput is the native editable field, single-line or multiline. Editing state and
commands live in `dekto_core::editing`. Shaping, look and paint are `retained::input`
(multiline rows in `retained::input_lines`), the insertion point's ink and blink are
`retained::input_caret`, and the focus ring is drawn by `retained::paint::focus_ring`
(`field_box`, `record_focus_ring`) from the rule in `retained::focus` (`is_text_field`). Input methods,
grapheme carets, candidate bounds, retained shaping, and multiline scrolling (the caret
row kept flush with the content box bottom), keys and their benchmarks are in
[workarounds](../workarounds.md) §1, §3, §6, §11, §15 and §16. This file holds the
field's look: its frame, inks, selection emphasis, the bullets of a secure input, single-line
horizontal scroll, focus ring and caret.

## The frame

An input that declares `frame` draws the Mac's text-field frame (HUE-1). JS sends it when the
app's style sets no background, border or corner radius ([protocol](../../protocol.md#textinput)).
`retained::field_frame` fills the style fields the effective style leaves unset, and layout,
decoration and `Look` all read the filled style. So paint, hit testing, scrolling and the
focus ring have no case for it.

| Field                      | Value                                 | From                                                       |
| -------------------------- | ------------------------------------- | ---------------------------------------------------------- |
| `background`               | Light 255, Dark 30                    | The date field's bezel, `StepperColors::bezel`             |
| `border_color`             | Light 243, Dark 40                    | The date field's bezel line, `StepperColors::bezel_border` |
| `border_width`             | 1                                     | The same                                                   |
| `border_radius`            | 6.375                                 | The bezel corner under [Focus ring](#focus-ring)           |
| `padding`                  | 3 above and below, 5 at the sides     | With the line, text 4 pt from the top and 6 from the side  |
| `font_size`, `line_height` | 13 and 16, when no `font_size` is set | 24 pt in all for one line                                  |

- The two colours are pairs, resolved like any pair an app declares, so a change of
  appearance repaints the frame with no batch and no layout. They do not follow Increase Contrast.
- The fill comes after the overlays, so a `focus_style` that sets only `border_color` keeps the
  rest of the frame.
- An app's `font_size` without a `line_height` keeps the usual 1.2 times that size.
- `field_frame::inks` gives a framed input that declares `accessibilityState.disabled` the label
  ink at 63/255 for its value and its placeholder: a disabled `NSTextField` keeps its frame and
  greys its text. Only the value was measured. A commit that changes nothing but the
  accessibility declaration re-reads the inks (`refresh_disabled`). An input with no `frame`
  keeps its ink, since its box is the app's too.
- A `frame` patch with no style change lays the input out again (`Renderer::frame_changed`).
- A multiline input is framed the same way and grows with its lines.

## Value and placeholder inks

An input whose style declares no colour draws its value and marked-text underline in
`TextInks::label` (`NSColor.labelColor`) and its placeholder in `TextInks::placeholder`
(`NSColor.placeholderTextColor`), both from the window's palette
([appearance](appearance.md#default-text-inks)). On screen an editable `NSTextField` draws
its value at 38 to 39 on white and 221 on 30: that is `labelColor` (about 0.85 alpha), not
the opaque `textColor`. Its Dark placeholder reads 154 on 30, white at 140/255.

An explicit style colour wins for the value and keeps its placeholder at
`PLACEHOLDER_ALPHA` (0.5) of itself. `Look::of` resolves both into `Look`'s `color` and
`placeholder_color`, which all three placeholder sites (single-line shaping, the reorder
preview, multiline rows) read. A flip changes `Look`, so the palette refresh drops the
input's shapes and multiline rows.

## Monospace family

`font_family: "monospace"` on a TextInput (and so on SearchField's input) shapes the
value, placeholder, reorder preview and multiline rows with the macOS monospaced system
font ([text](text.md#monospace-family)). `font_style: "italic"` (v61) selects the family's
italic face the same way ([text](text.md#italic-underline-and-strikethrough)), and
`font_numeric_spacing: "tabular"` (v62) its tabular digits ([text](text.md#tabular-digits)).
`Look::of` builds the `gpui::Font` once per restyle from the family, weight, face and digit
spacing (`style::font_of`), and every shaping and line-wrapper site clones it, so caret,
selection and hit testing read the same glyph positions as paint. An input draws no
declared underline or strikethrough: JS refuses the decoration keys on TextInput, and
core's stored fields have no effect on it.

## Custom families

`font_family` naming a family the app declares ([fonts](../../fonts.md)) shapes the value,
placeholder, reorder preview and multiline rows in the face the session's matcher picks for
the input's weight and slant, the same `gpui::Font` a Text run gets
([text](text.md#custom-families)). `Look::of` builds it once per restyle with
`style::font_of` and the renderer's `SessionFonts`, so caret, selection, hit testing and the
line wrapper read the advances paint uses. A restyle that switches family rebuilds `Look`
and reshapes, as a weight change does. A declared family with no verified face draws as the
system font. New session fonts rebuild every input's `Look` once (`Renderer::use_fonts`), so
an input laid out before they arrived takes its face, and a multiline input rewraps its rows
and remeasures its height (`tests::declared_fonts`).

## Selection emphasis

A TextInput's selection uses the active system colour
([appearance](appearance.md#system-selection-colours)) while the window is active, the
surface holds GPUI focus and the input is the focus target (`Renderer::emphasized_input`),
else the inactive one. A single-line input hides its highlight when it is not the focus
target, as `NSTextField` does, keeping the range for refocus. A multiline input keeps
drawing its unfocused range in the inactive colour, as `NSTextView` does. The caret,
input-method coordinates and edit routing follow focus, not emphasis.

## Secure input

A single-line input declared `secure` (v69, [PWD-1](../../decisions/PWD-1.md), pwd-3)
shapes a line of bullets instead of its text: one [bullet](#the-bullet) per extended grapheme
cluster, in the field's own font and value ink. The code that shapes and paints it never
keeps the text, so no shaped line, paint operation or cached layout holds it. The
placeholder is not a secret and is drawn as written.

- **Offsets.** `retained::input::drawn` is the only place that knows the line is not the
  text. It keeps the byte and UTF-16 offset of every cluster edge, and no text. Caret,
  selection, clicks, scroll and the platform's range, bounds and point queries are
  computed on the bullet line and translated there, so the field measures exactly as a
  plain input that holds the same bullets. Right-to-left text runs left to right, since
  its bullets do.
- **Inside a cluster.** The platform may set an offset there. A caret shows at the
  cluster's end, and a non-empty selection or mark covers every bullet it touches. The
  offsets in the edit state are not moved.
- **Marked text** is bullets too, underlined like any mark. An input method's own
  candidate window is not Dekto's to mask.
- **Copy and Cut** do nothing, from the keys, the Edit menu and a role menu item, and
  both items are off. Cut deletes nothing. Paste, Select All, Undo and Redo work.
- **Platform text reads.** `text_for_range` answers `None`. The selected range, marked
  range, text length, bounds and point queries answer as for any input, since an input
  method places its window with them; they show how long the text is.
- **A toggle** shapes the line again with the same text, selection, undo history and
  edit revision, and a focused field reveals its caret again because the line has a new
  width. It ends a composition in progress, whose marked text stays in the value.
  Turning `secure` on drops the old line and its placement when the commit is applied,
  not at the next frame, which an input scrolled out of view may never get. Until the
  next frame such an input has no input-method geometry, as before its first one.
- **Cost.** A plain input does no added work per frame: its offsets are the line's own,
  and a stable field still returns at the revision check. A secure input builds its table
  once per text change, linear in the text; a frame finds its caret, selection and mark in
  the table by binary search. A caret move compares the table with the text, without
  allocating or shaping.

### The bullet

`NSSecureTextField` draws a character of the field's own font, at the field's size. It takes the
first of these that the font has a glyph for, and `drawn::Bullet` does the same (hue-5b):

| Character | Fonts that get it                                                                   |
| --------- | ----------------------------------------------------------------------------------- |
| U+F79A    | the system font, upright, every weight: Apple's private `mediumsmallblackcircle`    |
| U+2981    | the system font's italic, SF Rounded, Apple's Korean fonts, an app font that has it |
| U+2022    | the monospaced system font and most others                                          |
| `*`       | a font without any of them; one that lacks `*` as well borrows it from another font |

- **How it was read.** A program drew an `NSSecureTextField` off screen into a bitmap at 8x
  (`cacheDisplayInRect:toBitmapImageRep:`), and asked its cell for `_bulletCharacter` in every
  installed font, on macOS 27.2. All 513 fonts follow the order above. desk-21 saw the same bullet
  on screen, about 6 pt wide at a pitch of 8.
- **In the system font**, where U+2022 is under half as wide:

  | Font size | Diameter | Pitch    | U+2022: diameter, pitch |
  | --------- | -------- | -------- | ----------------------- |
  | 11 pt     | 4.81 pt  | 6.96 pt  | 2.20 pt, 5.25 pt        |
  | 13 pt     | 5.65 pt  | 8.08 pt  | 2.60 pt, 6.06 pt        |
  | 17 pt     | 7.35 pt  | 10.25 pt | 3.40 pt, 7.59 pt        |
  | 24 pt     | 10.06 pt | 14.67 pt | 4.63 pt, 10.55 pt       |

- **One difference.** AppKit looks for U+F79A in every font. Dekto asks only the system font,
  because the private character of an app's icon font can be any picture.
- **Height.** The box and the line height come from the declared text style and the baseline from
  the field's font, so no bullet moves them, a borrowed one included: a field is as tall with
  bullets, with its text and empty.
- **Other platforms** always draw U+2022, borrowed if the font lacks it, and ask no font. GPUI's
  Windows text system reports the box for a missing character as a glyph the font has, so there every
  font would seem to have U+F79A.
- **Cost.** The font is asked when a line is shaped, so not on an unchanged frame.

The accessibility node (pwd-4) is always a secure text field (`AXSecureTextField`) with an
empty value, as `NSSecureTextField`'s is, whatever role or `checked` the app declares. The
input adds nothing, not even a declared label, to the name of a row, Switch or other
container named from its content, and menu type-ahead cannot match it. Nothing in the tree
depends on the text or its length: without text runs, macOS reads a character count and a
selection of 0. An [assistive value set](#assistive-value-set) works and reads back empty.

### System protection

While a password may be typed, the system keeps other processes from reading the keys and
offers Roman input sources only, as for `NSSecureTextField` (pwd-5). The condition is one
function, `Renderer::takes_secret`: the window is key and its focus target is an editable
`secure` input. A read-only one takes no keys, so it holds nothing.

- **One owner.** `secure_input.rs` holds both settings for at most one window of the
  process. The system counts the calls that turn secure event input on and off, so the
  owner keeps that count at 0 or 1. Each window's surface has a claim, and only the claim
  that holds the protection can release it.
- **When it is settled.** After every focus change, after every commit and at every
  activation change of the window, inside that call and without asking JS. So blur,
  unmounting, `hidden`, `editable: false` and "Show password" release it, and so does
  everything that takes key status: another app or window, Cmd-H, minimising, a native
  sheet. A field focused in a background window takes it when the window becomes key.
- **When it ends for good.** The window closes, a commit fails, the stop notice shows, or
  a reload or update replaces the session. The last frame of such a session still takes
  focus, but no longer the protection. A quit releases it before the runner's own
  shutdown work. After a crash the system turns it off.
- **Two windows.** GPUI tells the old key window before the new one, so moving between
  two password fields turns secure event input off and at once on again.
- **A refused call.** If `EnableSecureEventInput` returns an error, the field works as
  before without that protection, and nothing reports it. The owner does not ask again
  until a password field takes the protection anew, and does not turn off what it never
  turned on.
- **Input sources** follow one task later (`NSTextInputContext.allowedInputSourceLocales`),
  because AppKit may call the input handler back from inside the change, when the surface
  is leased. The task sets the latest state, so changes made together cost one call.
- **Tests** install a recorder. The real calls (`secure_input/macos.rs`) are compiled out
  of unit tests and installed only by `run_process`, so a test cannot turn on secure event
  input for the Mac it runs on. `ioreg -l -w 0 | grep SecureInput` names the process that
  holds it.

A letter held in a secure input repeats instead of opening the accent popup, which would
show the letter: `TextHandler` answers GPUI's press-and-hold question with no for it and
passes everything else to GPUI's own handler.

## Horizontal scroll

A single-line input wider than its content box scrolls horizontally only while it is the
focus target. `NSTextField` draws an unfocused field from the start of its text: the
field editor, which scrolls, exists only while the field is first responder.

- **Unfocused.** The offset is zero at every width, after a value JS sets and after a
  caret moved natively, whatever the caret. The caret and selection are kept for refocus.
- **Focus in.** The offset is the smallest scroll that shows the caret (`reveal`), so a
  field focused by Tab with its caret at the end shows the end. A click places the caret
  on the field as drawn from its start, so focus in scrolls at most the few points that
  show a caret placed past the clip's right edge.
- **Focused.** Each change of the text, selection, content width or shaping reveals the
  caret again, except a selection that a double or triple click made, which scrolls
  nothing ([Words and paragraphs](#words-and-paragraphs)); nothing else moves the offset.
- **Focus out.** The offset returns to zero.
- **Window deactivation** keeps the focused field's offset. The retained focus target is
  unchanged while the window is inactive (Window deactivation under protocol
  [Focus and keyboard](../../protocol.md#focus-and-keyboard)), as AppKit keeps the field
  editor of an inactive window.
- **Multiline inputs** keep their own vertical offset when they lose focus, as
  `NSTextView` does, and regaining focus with no edit or caret move scrolls nothing.

`InputState::record` keys the offset on (revision, content width, shaping generation)
only while the frame's `focus_target` is set, and on nothing otherwise, so a stable
field, focused or not, recomputes nothing per frame (`input_reveals`). The added paint
work is one bool read on a path that already compares the key. Accessibility publishes no
single-line scroll, caret or visible range, and input-method geometry is answered only
for the focused field, whose offset is unchanged.

## Focus ring

AppKit rings an editable `NSTextField`, `NSSearchField` or `NSComboBox` while it is first
responder of the key window, after a click as well as after Tab, and an inactive window
hides it. Dekto matches that.

- `focus::is_text_field` is an editable TextInput, single-line or multiline, whose
  accessibility state does not declare it disabled. `Focus::text_field` caches the answer for the focus
  target. `move_focus` sets it and `refresh_text_field` re-reads it after every commit
  (one tree read), so an `editable` or accessibility patch takes effect in that commit.
- `Focus::shows_ring_on` is true for the focus target of an active window while focus is
  keyboard-visible or the target is a text field. It is the single predicate behind
  `focus_style`, overlay cursors, paragraph activity and the Slider and Stepper rings.
  `window_active` restyles a text field, so its overlay leaves and returns with
  activation.
- `Focus::visible`, the keyboard modality, is unchanged: a click never sets it. A modal or
  menu opened after a click in a field still focuses its first control without
  focus-visible.
- So a declared `focus_style` on an editable TextInput applies after pointer focus too, as
  Chromium's `:focus-visible` does for text inputs.
- A multiline input has no ring (a text view has none), so without a `focus_style` nothing but
  its caret shows the focus.
- Read-only inputs and inputs that declare `accessibilityState.disabled` keep the
  keyboard-only rule, as do buttons, sliders, steppers and lists. The date field keeps its own ([date picker](date-picker.md)).

While a focused single-line text field shows its focus style and declares no `focus_style` of its own,
paint rings one box. A declared overlay is the field's indicator instead, as for Slider
and Stepper.

- **Box.** The input's own box when it paints a border or a fill. A box paints a border
  when any side is wider than zero (v63) and its colour is visible, so an input with only
  a bottom line is its own box. Otherwise its parent's
  box when the parent paints a border: the bezel View that a
  [SearchField](search-field.md) and a [ComboBox](combobox.md) draw around their
  borderless input. Otherwise the input's own box. The rule reads retained `Decoration`,
  so no wire field names the box.
- **Geometry.** One border-only quad from 2 pt outside the box's border box to 1.5 pt inside
  it (`Ring::FIELD`), 3.5 pt wide. At the edge of a clip a side moves in and keeps its width
  ([focus](focus.md#the-focus-ring)). AppKit's bezel line
  runs from 1 pt outside the control frame to the frame (a Dekto field box's border box
  is its outer edge) and its ring from 3 pt outside the frame to 0.5 pt inside. Each outer
  corner radius is the box's at that corner plus 2.75, clamped
  to half the ring's shorter side, because `Window::paint_quad` passes radii to the shader
  unclamped.
- **Colour.** `keyboardFocusIndicatorColor` at its own alpha (`SelectionColors::stepper.ring`),
  multiplied by the box's inherited opacity.
- **Order.** `record_node` defers the ring before the box's border, so it pops after the
  box's children and border, under the ancestors' clip. AppKit's ring tints the bezel line
  rather than sitting under it, and the ring stays below later siblings and layers.
- **Cost.** `ring_target` and `ring_box` run once per frame, for a field as for any control:
  nothing without a focus that shows, otherwise a few node reads. The paint loop has one slot
  compare per painted node and calls the cold `record_focus_ring` for the ringed box.

AppKit measurements (offscreen probe on macOS 26, on-screen captures for the radii), the
same for all three controls and both appearances:

- The bezel corner fits a 6.375 pt circle and the ring's outer corner 9.125 pt, against
  an emulation of GPUI's quad shader (plain row fits read both 0.125 pt low). So
  ComboBox declares 6.375 and the ring adds 2.75; SearchField's ends are round (13), so its
  ring is held at half its height. The offset is empirical:
  AppKit has one bezel radius, so a box of another radius gets it untested. GPUI's inner
  corner is then 5.625 against AppKit's fitted 4.7; a uniform border quad cannot draw
  both.
- `keyboardFocusIndicatorColor` is sRGB (0, 103, 244) in Light and (26, 169, 255) in
  Dark, both at alpha 0.498, and the ring composites at exactly that alpha.
- `NSTextField` refuses first responder when read-only or disabled, `NSSearchField` and
  `NSComboBox` when read-only (disabled probed on `NSTextField` only).

## Insertion point colour

The caret of a focused editable TextInput, single-line or multiline, draws in
`SelectionColors::insertion_point`, whatever `color` its style declares. AppKit's
insertion point does not follow `textColor`: a field editor whose `textColor` is
`systemRed` and an `NSTextView` whose `textColor` is green both keep
`textInsertionPointColor`.

- `textInsertionPointColor` (macOS 14+, behind `objc2::available!`) resolved to sRGB
  (0, 122, 255), opaque, in every appearance, the same as `controlAccentColor` (on screen
  (52, 120, 246) after colour management). A failed or missing read keeps
  `INSERTION_POINT`. It refreshes with the palette and is not baked into `Look`.
- A read-only input, or one whose accessibility state declares `disabled`, keeps a steady
  caret in its value ink. The marked-text underline always keeps the value ink.
- AppKit's bar is 2 pt wide (radius 1.1) but reads about 1 pt on screen, so `CARET_WIDTH`
  is 1 pt.

## Blink

AppKit (`NSTextInsertionIndicator`, macOS 26) runs one repeating animation group on the
indicator's opacity: an on segment (`NSTextInsertionPointBlinkPeriodOn`, 650 ms unset)
ramping 0 to 1 in four 37.5 ms steps and holding, then an off segment (`…Off`, 350 ms)
ramping back the same way. Below 150 ms the four steps spread over the whole segment (a
100 ms segment has 25 ms steps). An edit removes the group and shows the caret solid for
one on segment, then re-adds it starting at its off segment. A window that resigns key
hides the indicator, and a non-empty selection hides it.

Native paints the caret on or off and switches where AppKit's ramp crosses half opacity,
`BlinkPeriods::half_ramp` = `min(75 ms, segment / 2)`, so each toggle is one repaint
([decision](../../decisions/CARET-1.md)).

- From a restart the caret is shown for `on + half(off)`, hidden until
  `on + off + half(on)`, then repeats every `on + off`: by default shown 725 ms, then
  hidden 350 / shown 650 ms. A boundary belongs to the phase it starts and the next
  deadline is strictly later, so no zero-length timer can arm.
- The phase is keyed on (input, `EditState::revision`). Core bumps the revision on every
  text, selection and marked-text change, so an edit, a caret move, a selection change,
  an input-method update and a focus change restart it solid. Regaining key restarts it
  too: an inactive frame draws no caret, which clears the key.
- A focused editable input hides its caret while its selection is non-empty, and nothing
  wakes; read-only and disabled inputs keep theirs.
- A hidden phase or range skips only the caret quad. Caret geometry, `caret_bounds`,
  `Coordinates` and every IME rectangle stay unchanged.

It blinks only when all of these hold: a focused editable input, an active window, an
empty selection, blinking allowed by the settings, a caret the frame recorded
(`drew_caret`: not culled, and the multiline caret row inside the viewport), and a
renderer clock. The clock is read only once the rest hold. Otherwise there is no deadline
and no timer.

`Renderer::caret_frame` (`#[inline(never)]`) runs once after the recording pass, reads the
executor clock once and returns a `Caret`, which `emit` passes in `Marks` to the
`PaintOp::Input` arm alone. `Surface::arm_caret_timer` runs from the element's paint and
keeps at most one task, replaced when the deadline changes and dropped when there is none.
Its wake only calls `cx.notify()`, so a blink lays out, shapes and measures nothing, sends
no batch, runs no JS, and keeps going while JS is blocked.

## Blink settings

`CaretSettings { periods, steady }` lives in the renderer's blink state, not in
`SelectionColors`, so `Traversal` does not grow, and `selection_colors::caret_reader` reads it at the palette refresh
points. A change repaints once and restarts the caret. GPUI's test window reads AppKit's
defaults, so no test reads the user's settings.

- **Periods.** `NSUserDefaults.doubleForKey:` reads `NSTextInsertionPointBlinkPeriodOn`
  and `…Off`, so launch arguments, the app domain and the global domain apply as for
  AppKit. `BlinkPeriods::from_milliseconds` follows the probe: each key falls back alone
  to its default when not a positive finite number. AppKit honoured every positive value
  probed (0.01 ms to 10^8 ms); native clamps to [1 ms, 10^8 ms]
  (`MIN_SEGMENT_MILLISECONDS`, `MAX_SEGMENT_MILLISECONDS`) to keep the cycle non-zero and
  every deadline representable.
- **Prefer non-blinking.** `AXPrefersNonBlinkingTextInsertionIndicator` (macOS 15+) and its
  change notification are read through `non_blinking` ([decision](../../decisions/CARET-1.md)).
  With it on, the caret stays shown and no timer runs. A per-surface observer on the
  default notification center (`com.apple.accessibility.non.blinking.cursor.status` on
  macOS 26) posts on a channel and the surface re-reads the settings.
- `NSUserDefaultsDidChangeNotification` is not observed (Foundation does not post it for
  another process's changes), so a defaults change waits for the next activation or
  appearance change.

## Assistive value set

Assistive technology and UI automation set a field's value with `AXValue`, which the
pinned AccessKit adapter sends as SetValue with a string. `NSTextField` applies it as an
edit, and so does Dekto (`application::accessibility_request::set_text`):

- Only on a TextInput that is `editable` and whose accessibility state does not declare
  `disabled`, single-line or multiline, focused or not. Only such an input advertises
  SetValue, so macOS lets `AXValue` be set only there
  ([workaround](../workarounds.md#textinput-settable-value)). Anything else, a numeric
  value, a stale, hidden or out-of-scope target, is a no-op.
- One native edit, a ranged `EditCommand::Replace` over the whole text: exactly a paste
  over a full selection. Line breaks are normalized as paste normalizes them (spaces in
  a single-line field, LF in a multiline one). `max_length_utf16`, `MAX_TEXT_BYTES` and
  the tree's text budget refuse a value whose result is over the limit whole, as they
  refuse a paste; nothing is cut, and an empty value always applies.
- The caret goes to the end of the new text, focus does not move, and exactly one
  `change_text` (`sync: false`) is posted when the text or selection changed; a value
  equal to the text, with the caret already at its end, posts nothing.
- It is one undo unit of its own, never merged with typing before or after it.
- A marked range is replaced by the same edit, so the snapshot already reports
  `composing: null`, and the platform input-method session is then discarded. Undo
  after a set made mid-composition takes back the set and the preedit together, as a
  commit of that preedit would have been. A composition in another input is left alone.
- It reaches the combobox and multiline paths a paste reaches: a shown popup's list
  selection is cleared, and a focused multiline field reveals its caret row. An
  unfocused multiline field remeasures and relayouts to the new text like a focused one.
- The next frame republishes the value (`Renderer::a11y_text_set`), so a client that
  reads `AXValue` back gets the new text. The accessibility cache key follows only the
  focus target's edit revision, which an unfocused set does not move.

## Enter in a field that does not submit

On a single-line field without `submit`, Enter goes to the
[default button](focus.md#the-default-button) of its sheet or window, if there is one.

## Submitting while an input method composes

An app needs no check of its own in `onSubmit`. While there is marked text, GPUI offers every
key to the input method first (`handle_key_event` in gpui_macos/src/window.rs), and the Enter
that accepts a candidate ends there: the app gets neither its `key_down` nor a `submit`. What
the input method passes on reaches the input's keys as ever. Cmd+Enter is one such key, and an
input method may pass on a plain Enter too. `Surface::run_input_action` then commits the marked
text before it posts `submit`, so the app hears `change_text` with `composing: null` and the
whole text, then `submit`, and the platform session is discarded once, as after any other
commit. A controlled input that the app clears in `onSubmit` is therefore cleared: a
`set_input_state` is refused only while text is marked.

`a_submitting_key_the_input_method_passes_on_ends_the_composition_first` covers the key that is
passed on. No test drives a real input method, so that Enter stays with it is read from GPUI's
source.

## First click

A first click on a window behind focuses a single-line field and places its caret. With the
focus, and always in a multiline field, only one on the field's own selection does anything, as
in an `NSTextView` ([the first click](window.md#the-first-click), hue-13). A click with Command alone
held is no first click: it places a single-line field's caret as in a key window (prs-1).
`InputState::on_selection` reads the highlight the last frame drew.

In a multiline field a click with Command alone held only takes the focus, in a key window too:
the caret and the selection stay, as in an `NSTextView` (desk-25, prs-2). A drag selects from the
press. An `NSTextView` adds that range to the selection it has, and takes the range away again
when the drag began in the selection; an input here holds one range, so the drag replaces it.

## Words and paragraphs

A press reads its click count, as `NSTextField` and `NSTextView` do (txt-2,
`Renderer::press_input` in `retained/input/edits.rs`). The units are selectable Text's
([units](selectable-text.md#units)): `retained::selection::Unit` over `editing::word_at` and
`editing::paragraph_at`, the boundaries Option-arrow moves by.

- **Double click.** The word, whitespace run or punctuation under the pointer: the right half of
  a word's last letter is that word's, a full stop between two letters joins them
  ("gamma.delta"), a colon splits. Past the end of a row that has text it takes the row's last
  cluster: a line's last word, space or full stop (txt-3), the space a wrapped row wrapped at,
  and past the text's end or below the last row the last word. On an empty line it selects
  that line's break.
- **Triple click** and more. In a multiline field the paragraph with its line break, the last one
  without; in a single-line field, which holds no line break, the whole text.
- **Drag after either.** The first unit stays whole, both ways round, and a move within it
  changes nothing. A word drag reaches, from the boundary nearest the pointer, the word edge on
  its side: that boundary itself where a word starts there, else the edge of the word it falls
  in (txt-3). So the near half of a one-character word (`:`, `,`, a space) stops before it and
  its far half takes it in, a word's own letters take all of it, and past a line's end or on an
  empty line the drag stops at that line's break or start. A paragraph drag takes the
  paragraph at the nearest boundary whole.
- **Shift-click after either** extends by that unit, from the nearest boundary as a drag does:
  the end nearer the click moves to the unit's edge there. The unit holds while
  its selection stands: a key, JS or a plain click that changes the selection ends it, and then
  Shift extends by characters from the anchor, as before.
  A Shift-click ignores its own click count.
- **Password field.** A double or triple click, its drag and a Shift-click after it select the
  whole text, as in `NSSecureTextField`. The declared `secure` is read at each use, so a field
  that "Show password" turns back into a password after a double-click extends to all of it.
- The first click of a series may be the one that focuses the field. In a window behind, a text
  view refuses the first click off its selection ([first click](#first-click)), and the second
  click of the pair selects the word in the window that is key by then. With Command alone held a
  multiline field keeps its selection whatever the count (prs-2).
- SearchField, ComboBox's field and a toolbar's search are TextInputs and act the same. Date fields
  and Steppers have no text selection.
- A press ends an input method's composition first (the `Commit` claimant), as any press does. JS
  hears one `change_text` per press or move that changes the selection, and none for a repeat.
- **Scrolling.** A double or triple click scrolls nothing: not a long single-line field to the
  end its select-all leaves the head at, not a multiline field or its scroll ancestors to a
  paragraph's end below the viewport, as in AppKit (txt-3). `InputState::still` holds the edit
  revision that click made, for which `record` keeps the single-line offset (clamped to the
  line) and `MultilineState::reveal_caret` and the ancestor reveal do nothing, an input-method
  query included. A drag, a Shift-click, a key or JS makes another revision and reveals the
  head again.
- **Highlight.** In a multiline field a row's band reaches the content box's right edge exactly
  when the selection runs past the row's end, through its line break or on past a soft wrap:
  an empty line whose break is selected gets a full-width band, and a row selected only up to
  its end, the text's last row or a wrapped row up to its wrap, gets one over its text, as
  `NSTextView` draws them (txt-3, `fragment` in `retained/input/multiline.rs`). Selectable Text
  draws by the same rule ([geometry](selectable-text.md#geometry)).

Probed with views that are never ordered onto the screen (`mouseDown(with:)` called directly,
the drag and the release posted to the queue): every case above, Shift-click after a double and a
triple click, `NSTextField` and `NSSecureTextField`. txt-2's probe read `layoutManager`, which
turns a text view to TextKit 1; txt-3 probed again with TextKit 2, the one an app gets and the
one desk-27 compared on the screen: the line ends, the drag and Shift-click edges, the bands
(`enumerateTextSegments` of type `.selection`) and the scroll after a double and a triple click
in a text view in a scroll view. They differ in one case here: after a double click on "beta" in
"alpha beta", a Shift-click on the right half of alpha's last letter selects " beta" with
TextKit 2 and "alpha beta" with TextKit 1. The single-line scroll is from the screen (desk-27):
a field editor that is never ordered in reports no scroll. Assumed, not probed: that the second
click of a pair in a window behind gets a word (only the window's key state was simulated); that
the nearer end moves for a unit Shift-click inside a selection of several units (extrapolated from
the Shift-clicks probed inside one unit and from the plain ones); and a click exactly halfway.

Differences:

- `NSTextView`'s plain Shift-click moves the selection's nearer end and keeps the whole selection
  (probe: 12..23 Shift-clicked at 14 gives 14..23, at 2 gives 2..23). A field here keeps the anchor
  for a Shift-click by characters, as before txt-2.
- A Shift-drag after a unit Shift-click continues from the whole new selection, so it can grow on
  both sides; `NSTextView` does the same in the one case probed (6..23 dragged to 3 gives 0..23).
- `NSTextView` adds the word of a Command double-click to its selection as a second range; an
  input holds one range, so it keeps the selection it had.
- A double click in right-to-left text picks the cluster by logical order, as selectable Text does.

## Differences from AppKit

- Not reproduced: the four-step ramp, the ~0.2 s fade-in on regaining key and about 50 ms
  of restart latency.
- Unmeasured: whether AppKit restarts on a key or click that changes neither text nor
  selection (native does not); AppKit's caret with "Prefer non-blinking" on; which center
  the system posts that change to (the default one is documented, and activation re-reads
  anyway); a selection inside marked text.
- Not captured on screen beside `NSTextField`: Dekto's blink, accent caret, ring, value
  ink and Dark placeholder.

## Invariants

- No caret, ring or ink path calls into JS or reads AppKit during render, layout or paint.
- At most one caret timer per surface; no timer without a blinking caret.
- A blink changes no geometry and no input-method coordinates.

Stage IDs: TI-1, CB-FIX-4, CUA-4, DARK-TEXT-3, CUA-6, CARET-1, CARET-1b, CUA-7, C7-2, MTI-5, MTI-6, PWD-1, pwd-3, pwd-4, pwd-5, api-1, hue-5b, hue-13, prs-2, txt-2, txt-3
