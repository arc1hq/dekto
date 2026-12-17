# HUE-1: Controls, colours and alerts look and act as a Mac's do by default

## Context

A new Dekto app looked like a web page until its author styled it. `Button` was white on a
fixed blue, a bare `TextInput` was invisible, and a colour that followed Dark Mode needed a
hook and a render. A click on a button took the keyboard focus from the field being typed
in, and no button answered Return. `Alert` refused a destructive button, so an app had to
write "Delete" as an ordinary one, and Dekto then started the keyboard focus on it: by the
code, one Space deleted.

The stream is hue-1 to hue-10, hue-5b to hue-5d, hue-11a, hue-11c, hue-11e, hue-11f, hue-12,
hue-13 and hue-14. All of them are in.

## Decision

**Alerts (hue-1).**

- An alert button can be `style: "destructive"`, and one default-style button can be
  `isPreferred`. Both names are React Native's.
- Return answers the preferred button. Without one it answers the first button when that is
  default-style, as AppKit has it, and nothing when it is a cancel or destructive one. Only
  `isPreferred` adds to AppKit's rule, so no alert written before this changed.
- `isPreferred` on a cancel button, a destructive one or a second button is refused. A
  button has one key, so a preferred cancel button would lose Escape, and AppKit takes
  Return from a destructive button.
- The keyboard focus starts where GPUI's prompt puts it, on the last button that is neither
  first nor cancel-style. When that button is destructive it starts on Cancel instead, or
  else on the first button that is not destructive. An alert with only destructive buttons is
  left to AppKit, which starts on none.
- Only an alert that uses a new field goes through Dekto's own `NSAlert`, which the "Quit
  Anyway" question already had ([QUIT-2](QUIT-2.md)). Every other alert stays on
  `Window::prompt`.
- `Alert.show` rejects what `Alert.alert` throws for, as every other promise of the host
  APIs does.
- There is no alert with a text field. With the units below, a `Sheet` with a field is
  short, and a prompt would need a second native text path.

**Colours (hue-2, hue-3, hue-8a, hue-8b).**

- A colour can be a name macOS defines (`"secondaryLabel"`), which an editor completes, or a
  pair `{ light, dark }` of two plain colours. No names inside a pair. The type keeps plain
  strings for hex and `rgb()`, so it cannot catch a misspelt name; the commit refuses one.
- Rust resolves them per window, a style's when it is applied. A slider's parts, a split's
  dividers and a chevron's ink are no style, so they are resolved where a frame records them. A
  change of appearance, accent or contrast is one pass over the live nodes. It runs no JS, lays
  nothing out, and snaps: a colour transition in flight whose target moves is dropped, and
  opacity, margins and other colours run on.
- There are seventeen names, each one `NSColor` or made from one. They are read with the
  window's selection colours, at the same moments: before the first frame, at a change of
  appearance and when the window becomes active, since the accent and Increase Contrast change
  in System Settings.
  Two of them are not read but made: `"accentPressed"` and `"destructivePressed"` are the accent
  and the red under 10% of black in Light and of white in Dark, which is how AppKit draws the
  face of a held button under each of its accents (hue-5c's probe, and desk-21 on a screen).
  `colorWithSystemEffect(.pressed)`, which they were at first, moves twice as far.
- dekto-core keeps `Color` and adds `ColorValue` for the four style fields that take one.
  Since hue-8b a slider's three colours, a split's divider and a chevron's two take one too, and
  with them `Slider`'s tints, `SplitView`'s `dividerColor`, `ActivityIndicator`'s `color` and a
  `Picker`'s `itemStyle.color`. A shadow's colour and every other colour prop of a component
  refuse a name and a pair, by the component's and the prop's name, and never ignore one.
- Dekto's panels, menus and fields declare their own colours this way (hue-8a), so an open one
  turns with the window while JS is busy. They name a colour only where the name draws what they
  drew, and are a pair otherwise: `"separator"`, for one, is not the line a menu has. What is not
  a colour has to be the same in both appearances. A `Sheet` therefore keeps the point of its Dark
  rim in Light, with a clear border and one point less padding, and a disabled `Picker` fades by
  one opacity with a darker ink in Light.
- The controls draw the person's accent by its name (hue-8b): `Checkbox`, `Switch`,
  `RadioGroup`, `SegmentedControl`, `Tabs`, `ProgressBar`, `Slider` and `DisclosureGroup` agree
  with `Button` and a list's selection. A focused `DateCalendar`'s selected day is `"selection"`:
  the blues it had were that colour read off a P3 display. `Table`, `Toolbar` and `SplitView` are
  on pairs. Only `DateCalendar` still reads the appearance, for its box's geometry.
- A `SegmentedControl`'s selected segment, so a tab's too, is grey in a window that is not key,
  whatever its tint, with the unselected labels' ink (hue-5c). Its fill has no transition any
  more: a label's ink cannot have one, so the two were apart for the first frames of a change.
- A checked or mixed `Checkbox`, an on `Switch` and a selected `RadioGroup` item are grey in such
  a window too, whatever their colour, with marks in the label ink (hue-5d,
  [button.md](../gpui/components/button.md#toggles-in-a-window-that-is-not-key)). The
  selected radio is AppKit's disc with a dot in both windows (hue-11a). A
  disabled `Checkbox` and `RadioGroup` item have that grey in a key window as well, as AppKit's
  do; a disabled on `Switch` and a disabled selected segment keep the accent at 180/255 (hue-10).
- The filled part of a `ProgressBar` is opaque grey 170 in such a window, in both appearances and
  whatever its colour (hue-5d). A `Slider`'s is black or white at 36/255 over its track, which is
  black or white at 25/255, and grey 170 only over a track colour of the app's own (hue-10).
  `ProgressBar` declares it; native knows it for a slider, which has no `inactive_style`
  ([slider.md](../gpui/components/slider.md#paint)).
- Behind an open sheet every control takes its look for a window that is not key (hue-11c). The look
  is apart from the window's state: `focus.inactive` decides what keys and the pointer do, and a
  sheet does not touch it. The Dark wash is grey 20 at 0.6, where it was black at 0.55 (nine colours
  behind AppKit's, desk-22).
- A held segment that is selected has `"accentPressed"`, or its `tintColor` with a tenth of black
  in Light and of white in Dark (hue-10).
- Native's own default for a split's divider is a pair, and for a slider's fill the accent, so JS
  sends neither.
- Nothing is done for Reduce Transparency, because Dekto draws nothing transparent.

**Shapes (hue-11a).** The controls have the sizes AppKit draws them in, and that moves layouts: a
`Switch` is 54 × 24 and not 40 × 24, 14 pt wider; a `Slider` without a height is 16 high and not
20; a `ProgressBar` without one is 8 high and not 4. `Checkbox` and the radio circle keep their
16 pt and lose their line: the off face is the ink of the off Switch track, the checked one a filled
box and a filled disc with a white dot. The thumbs of `Switch` and `Slider` are capsules whose edge
is two shadows, as AppKit's (hue-12). A disabled `Slider` has a grey fill. An app that set a size itself keeps it
([button.md](../gpui/components/button.md#shapes), [slider.md](../gpui/components/slider.md#paint),
[progress-bar.md](../gpui/components/progress-bar.md)). Since hue-12 a date field with arrows ends
its line 2.75 pt after the last digit and has AppKit's widths in every field order, 98 pt in en-US as
before; without arrows it is a quarter point narrower
([date-picker.md](../gpui/components/date-picker.md#size)).

**Focus ring (hue-11e).** Every control has the system's focus ring, in the system's colour, on the
box AppKit rings. A View declares it with `focusRing`; native finds the one box per frame from the
focused node, so a move of the focus by key sends no batch and lays nothing out. The clear borders
that kept room for the old ring are padding of the same width, so a control keeps its size. That
moves a layout in one case: a `Checkbox`, `Switch`, `RadioGroup` item or `DisclosureGroup` header to
which the app gives a `padding` of its own is 4 pt smaller each way, as the 2 pt border that stood
beside that padding is gone. A `Picker` with a `paddingHorizontal` of its own is 2 pt narrower, or
has 2 pt more for its value where its width is given. The Picker's corner radius is 6 and not 5. An
app that set only `borderColor` on one of these controls has to set `borderWidth` too. At the edge of
a `ScrollView` the ring moves inside rather than being cut
([focus.md](../gpui/components/focus.md#the-focus-ring)). A click shows no ring, but for a text field
and, since hue-12, a `DateCalendar`, as `NSDatePicker`
([after a click](../gpui/components/focus.md#after-a-click)).

**Title bar behind a sheet (hue-11f).** An open sheet also washes a standard title bar, as AppKit's
does: a view of Dekto's below the window's buttons shows the colour and alpha the frame laid over
the page. It is found through public accessors only (`standardWindowButton:` and its `superview`),
and a bar that is not as wide as its window, or not above the content, is left as AppKit draws it
([sheet.md](../gpui/components/sheet.md#the-title-bar)). The notice of a stopped app washes the bar
in the same way (hue-13). While that wash changes, AppKit asks for the frame, so GPUI presents it in
the transaction the bar's change goes out with, and the two change in one picture (hue-14). The
view of the wash is in the bar, drawn and covering nothing, before such a frame, and leaves it after
one, so the frame changes nothing but how much it covers (hue-15).

**The first click (hue-13).** A press on a window behind does what AppKit's control does with the
click that brings its window forward. Most take it. A date field, a calendar, a table's header, a
text view off its own selection and a place without a control do not, and there the click only
brings the window forward ([window.md](../gpui/components/window.md#the-first-click)). A click with
Command alone held, about which AppKit asks no view, acts on them as in a key window (prs-1), but where AppKit's own control does something else with it (prs-2): a calendar behind only
takes the focus and a place without a control behind keeps a text selection, and in every window a
column's title ignores it and a multiline field leaves its caret and selection alone.

**Buttons and focus (hue-4, hue-5, hue-6).**

- `Button` is the Mac's grey push button by default. `variant="accent"`, `"borderless"`,
  `destructive` and `isDefault` ask for the others. There is no hover look. A filled button
  turns grey while its window is not key. A borderless one is AppKit's `isBordered = false`
  (hue-5c): a grey title and no face, and only the title darkens while it is held. For that a Text
  directly in the View a press goes to is pressed with it, in native, so a press still runs no
  JS. `color` still gives a face of the app's own, which wins over the others and keeps its hover
  and held shades.
- In a selected row of the focused list, the title of every button that is not filled is white,
  the red one too, as AppKit's is (hue-5c). It is the `selectedStyle` any row's text has.
- Two faces stay unlike AppKit's, because each needs an overlay for two states at once: a
  standard button's in a selected row (hue-5d), and any button's or segment's while it is held in
  a window that is not key, which looks as if it were not held (hue-10, [TL-5](TL-5.md),
  [button.md](../gpui/components/button.md)).
- A destructive `Button` has a red title, or a red face when it is filled. AppKit draws no
  difference outside an alert; a prop that shows nothing would be useless. The red is the
  system's. An app that wants more contrast gives the button a `color`, or draws its own text
  in a pair.
- A click on one of Dekto's eight button-like controls no longer takes the focus. They use
  `focusable: "keyboard"`, a third value of the prop there is. `onBlur` therefore no longer
  fires when the next click is on a button, which the docs must say. Toolbar's » counts
  as one of the items, and the bar of Tabs is a SegmentedControl.
- VoiceOver's press still focuses such a control before pressing it. A menu it opens has to
  return the focus to its own button, and the cursor is there already. Selecting Text
  inside such a node still clears the focus, or Command-C would copy from the field.
- `isDefault` answers Return also while another button has the focus, and Space presses the
  focused one. Compared on a screen (desk-21), Return in an AppKit sheet of Cancel and a default OK
  pressed OK with the focus ring on Cancel, and Space pressed Cancel. The same Dekto sheet
  answered Return with Cancel, which hue-6b changed. Where no button is a default one, Return
  presses the focused control.
- While the default button is disabled, Return presses nothing. An OK that saves often disables
  itself first, and a second Return would otherwise cancel the sheet and lose the work. Space still
  presses the focused control. For this a disabled `Button` still declares `default_action`.
- A focused element keeps Return when the key does more to it than press it, or is the key it is
  known by. A field's own `onSubmit` wins, so that a form never fires twice. So does the
  highlighted item of an open menu, and a declared link, as on the Mac and on the web. A day of
  `DateCalendar` does not, since Return does nothing there.
- A focused list with a current row and a focused date field keep Return, whether or not the
  app gave them something to do with it. Both act on the key in JS, so native cannot see the
  difference; pressing the button as well would do two things for one key.
- With several default buttons in one sheet or window, the first in the tree that can be pressed
  answers.
- No button has a cancel prop. Escape keeps its one route, `onRequestClose`.

**The text field's frame (hue-7).**

- A `TextInput` whose own style sets no background, border or corner radius draws the Mac's
  frame. One of those keys takes the whole frame off, and `borderWidth: 0` is the plain way.
- JS decides it and sends `frame: true`, so that a raw wire input and an old batch keep their
  meaning.
- The frame is not one look but a filling of the style fields the app left unset, so each metric
  and each overlay of the app's own wins by itself. An app's font size keeps the line height that
  follows it, not the frame's 16 points.
- The bezel is the date field's, whose colours are measured per appearance, so it does not follow
  Increase Contrast.
- A multiline field has the frame and no default ring, as AppKit rings no text view. Its
  `focusStyle` applies after a click too, as a single-line field's does.
- `accessibilityState.disabled` greys the text of a framed field only. A field with a box of the
  app's own is the app's to grey.

**For all.** The wire stays 69 and the host interface 10, which no release carried before
these fields. `minimalApp` may rise to 64,170 bytes in three steps, each unit only as far as it
needs.

## Why

- **Space is the dangerous key.** It presses the focused button, and an alert can come up
  while the person types. So the focus rule, and not only the Return rule, has to know which
  button destroys something.
- **No guess at a default button.** Giving Return to the first button that is not Cancel
  would have put it on Delete in an alert of Cancel and Delete.
- **Names instead of `PlatformColor()`.** A name freezes in `StyleSheet.create`, completes in
  an editor and costs few bytes, as `fontFamily` showed.
- **Grey by default now.** Nothing is released, and a Mac window has at most one accent
  button. Later it would be a real break.

## Consequences

- GPUI sets no appearance per window, so `NSApplication`'s counts for all of them: two windows of
  one app differ only between one window's notice of a change and the next one's.
- An input's text is shaped again when its colour changes, as it has been since v51.
- No name stands for AppKit's dimmed accent, so an on switch and a selected segment that
  are disabled keep the blue accent's measured face whatever the accent is. The
  digit of today in a `DateCalendar` stays blue for the same reason.
- macOS has the colour of `"fill"` from version 14, so before it that one name draws a measured
  value. Off macOS and on GPUI's test window all of them do: there they follow Light and Dark,
  but not the accent.
- AppKit's own first focus, measured on macOS 27.2 on alerts that were never shown, is Cancel in
  every alert of one other button and Cancel. Dekto keeps GPUI's rule for buttons that are not
  destructive, so in an alert of Cancel and an ordinary Delete, Space deletes. The answer is
  to say `destructive`.
- AppKit gives "Don't Save" Command-D for its title. Dekto's own alert keeps such a key on a
  button that has no Return and no Escape of its own.
- In dekto-core a preferred button is a style of its own (`AlertButtonStyle::Preferred`), not
  an index, so that a preferred cancel or destructive button cannot reach the platform code.
- Off macOS, and on GPUI's test window, a destructive or preferred button is an ordinary one of
  GPUI's prompt.
- A grey `Button` is translucent, as AppKit's is, so one that floats over text should be an accent
  one. That one is grey too in a window that is not key, and the text then shows through it.
  Only a `color` is opaque in every window. An app puts an opaque View right behind such a button,
  as the chat and the gallery do ([appearance.md](../appearance.md#a-button-that-floats-over-text)).
- The chat example has no theme file and reads no appearance (hue-9). What it has left of its own
  are two pairs, for its sidebar and its notice, which macOS names no colour for.
- A click keeps the focus, but a button that goes away or becomes disabled when it is pressed loses
  a focus that Tab gave it. An app moves the focus itself there, as the chat does after Send, Stop
  and Retry.
- `Button` reads no appearance and is 24 pt high, 3.6 pt less than before.
- Which button a key really presses has to be checked on a screen: no test presses one.

Units: hue-1 (alerts, this record), hue-2 (colour pairs), hue-3 (colour names), hue-4 (a click
keeps the focus), hue-5 (Button looks), hue-5c (held, borderless and selected-row buttons and the
segments of an inactive window, as AppKit draws them), hue-5d (every other control of an
inactive window), hue-6 (the default button), hue-6b (Return
is its key while another button has the focus), hue-7 (the field's frame),
hue-8a (panels on the new colours), hue-8b (controls on them, last and droppable), hue-9 (the
chat and the gallery), hue-10 (what a second look beside AppKit found wrong in the controls'
colours), hue-11a (the controls' shapes and sizes), hue-11c (a drawn magnifier, and the window
behind its sheet), hue-11e (the system's focus ring), hue-11f (the sheet's
wash on a standard title bar), hue-12 (what the look at hue-11 on a screen
found: the thumbs' shadows, the ring after a click on a day, the Checkbox's marks, the ProgressBar's
ends and edge, the date field's line), hue-13 (the first click on a window behind, and the stopped notice on the
title bar), hue-14 (a sheet's fade in one picture with the title bar), hue-15 (the first wash of a
title bar, the look of a window between two sessions, a Stepper that is partly cut off).
