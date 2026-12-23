# Host APIs for apps

Import these APIs from `@dekto/core`. They describe the main window, the native startup
window, except where [Windows](#windows) says otherwise, and require a protocol-v31
binary (`Window` and `useIsKeyWindow` need protocol v65, `StatusItem` protocol v68, the
`secureTextEntry` prop, colour pairs and colour names protocol v69). Their familiar names
do not imply full React Native compatibility. There is no browser `window` or `navigator`.
`fetch` and the web globals around it are globals, not imports ([Networking](#networking)).

## What the `@dekto/core` entry exports

The `@dekto/core` entry (`packages/dekto/src/index.ts`) exports components, hooks, the host
APIs below, and the types an app meets in their props, event payloads and hook results.
Of the wire protocol it exports only the 20 types that appear in such a signature:
`AccessibilityRole`, `AccessibilityState`, `AccessibilityValue`, `ChangeTextEvent`,
`FocusGroup`, `ImageErrorCode`, `ImageErrorEvent`, `ImageLoadEvent`, `ImageSource`,
`KeyEvent`, `KeyUpEvent`, `LayerAnimation`, `Locale`, `MenuRole`, `Modifiers`,
`ResizeMode`, `TextRange`, `TextSelection`, `Titlebar` and `TransitionEasing`.
Five of its types exist only to type native modules and add nothing to a bundle:
`NativeModuleTypes`, `TypedNativeModule`, `NativeModuleFor`, `NativeModuleType` and
`NativeFunctionType` ([Typed native modules](#typed-native-modules)). The menu bar
icon's types, `StatusItemProps`, `StatusItemIcon`, `StatusMenuItem` and
`StatusMenuRole`, are the package's own, beside the `StatusItem` component
([Menu bar icons](#menu-bar-icons)), and so are `NotificationContent`,
`NotificationError`, `NotificationPermission` and `NotificationResponse`, beside
`Notifications` and `useNotificationResponse` ([Notifications](#notifications)).
`OpenOptions`, `SaveOptions` and `SaveTarget` sit beside `Dialogs` and `useDialogs`
([Open and save dialogs](#open-and-save-dialogs)), and `FileHandle`, `PickedFile` and
`FileListing` beside `Files` ([Files](#files)); `Dialogs` is also the type of
`useDialogs()`'s result. `ViewHandle` is what a `ref` on a host component or on a control
that takes focus holds ([Refs and layout](refs-and-layout.md#focus)), `ScrollViewHandle` is
what one on a `ScrollView` holds ([Scrolling](refs-and-layout.md#scrolling)), and
`LayoutEvent` is what `onLayout` receives ([Layout events](refs-and-layout.md#layout-events)).
`QuitRequestHandler` is what `useQuitRequest` takes
([Asking before the app quits](#asking-before-the-app-quits)). `ColorValue` is what a
style's colours take, `ColorPair` the two-colour form of it and `SystemColor` the names
macOS defines ([Colours for Light and Dark](#colours-for-light-and-dark)). `DektoError` is
what `isDektoError` tells from any other error
([Concurrency, rates and errors](#concurrency-rates-and-errors)).

Ops, batches, node props, native events, `PROTOCOL_VERSION` and every `MAX_*` limit are
internal and change with the protocol. There is no `dekto/protocol` subpath; package
tests, gallery tests and scripts import them from `packages/dekto/src/protocol.ts` by
relative path. `packages/dekto/src/public-api.test.ts` pins the exact export list, so
adding or removing a public name edits that list in the same change.

No limit is part of the app contract. Text that is app data is repaired in JS: a lone
surrogate (half an emoji, left by a UTF-16 slice) becomes U+FFFD in every Text,
accessibility text, input text, window title and menu label; accessibility text over
4096 UTF-8 bytes, a window title over 1024 and a menu label over 256 are cut to it on a
code point; a single-line input turns each line break in its `value`, `defaultValue` or
`placeholder` into one space (CRLF into one), as typing and paste do; a title or label
turns each control character into a space, and an empty menu label becomes one space.
In production a List's repeated `keyExtractor` keys get keys of their own and
`stickyHeaderIndices` outside the data are dropped; development throws for both at
render. Values only a developer writes throw a JS error at render, which an error
boundary above catches: one Text string or input text over 1 MiB, a `maxLength` that
is not an integer from 0 to 1,048,576, a menu shortcut native refuses, menu labels over
64 KiB in all, and `accessibilityRole="searchbox"` outside a TextInput. An
accessibility label, hint or tooltip that untyped code (`any`, JSON) passes as a number
or bigint is spoken as `String()` writes it; any other non-string throws at render,
naming the prop unless it is a function or an array. Many other prop
limits throw at render too, and services reject an oversized request with `too_large`.
A TextInput's `maxLength` bounds only what the user types, pastes or composes, as HTML's
`maxlength` does: a `value` or `defaultValue` the app sets may be longer, and the field
shows it unchanged.

Limits apps can still reach that JS does not check, so a value over one stops the
session: more than 100,000 native
operations in one commit (about 16,000 `View`-and-`Text` rows in a ScrollView, and
about 12,000 in a List without windowing, which takes 8 operations a row; the session's
stop says how many it needed); a tree deeper than 256; more than 65,536
list metadata rows; a SplitView with more than 256 panes; and the per-commit and
retained totals of text (16 MiB), image data (32 MiB per commit, 64 MiB retained) and
list metadata. When native refuses an app's value, the logged error names the public
API it came through.

Values of the wrong type that only untyped code (`any`, JSON) can pass throw a
TypeError at render that names the prop, which an error boundary above catches: a
truthy `accessibilityState` that is not an object (a falsy one declares nothing), a
`selected` or `expanded` in it that is not a boolean, a `checked` that is neither a
boolean nor `"mixed"`, a TextInput `editable`, `useWindowTitle`'s `edited`, a menu
item's `checked` or `disabled`, a Modal or Sheet `visible`, a Button `disabled`,
`destructive` or `isDefault` and a ToolbarItem `selected` that is not a boolean (for example
`accessibilityState.selected must be a boolean`, `selected must be a boolean`); an unknown
`accessibilityRole`, menu item `role`, standard menu name, Modal `animationType`,
Button `variant` or ToolbarItem `visibilityPriority` throws naming the value too (`Unknown
accessibilityRole "heading"`, `visibilityPriority must be "low", "standard" or "high":
medium`). A truthy `secureTextEntry` that is not `true` hides the text
([Password and key fields](#password-and-key-fields)). `null` in an
`accessibilityState` field declares nothing, as `undefined` does, and a `null`
`edited`, menu item `checked` or `disabled`, Modal or Sheet `visible`, Modal
`animationType`, Button `variant` or `color` or ToolbarItem `selected` takes its default (for `selected`, a plain
item that is not a toggle). A number as a window title or menu label, a bigint
in either, a missing menu label and a number ComboBox item do not stop the session.

## Appearance and window dimensions

`Appearance.getColorScheme()` and `useColorScheme()` return `"light"`, `"dark"`,
or `null` when a backend cannot identify the window's effective appearance.
Native captures the initial value before your bundle runs.
`Appearance.addChangeListener(({ colorScheme }) => …)` returns a subscription
with an idempotent `remove()` method; it reports later changes, not the initial value.

`Appearance.setColorScheme(scheme)` (needs host interface 6) chooses the app's own
appearance, as React Native's does, for a Settings → Appearance choice of System, Light
or Dark: `"light"` or `"dark"` overrides the system, and `"unspecified"`, `null` or
`undefined` follows the system again. The window, its native controls, sheets and
system colours switch at once; `getColorScheme()`, `useColorScheme()` and change
listeners report the new effective scheme with the next sample, not synchronously, so
read the scheme from them rather than from what you asked for. While a scheme is forced,
a system switch changes nothing. The choice lasts for the session: a `dekto dev` reload
or an update starts following the system, and the new bundle's first render sees the
system's scheme, until it calls `setColorScheme` again. So a bundle that applies a
stored choice at startup renders first in the system's scheme and then, one sample
later, in its own. Call it before the first render, where the bundle starts, and the window
never shows the system's look in between: it keeps the look it had until the new bundle's
first frame. Called in an effect, it comes after that frame, which is then in the system's
look. Asking again for the scheme in force does nothing. Any other value
throws a `TypeError` with `code: "invalid_argument"` that names it.

`Dimensions.get("window")` and `useWindowDimensions()` return a frozen
`{ width, height, scale, fontScale }`. Width and height are content dimensions in
logical points, excluding title bar and chrome. `Dimensions` always describes the main
window; inside a `<Window>`, `useWindowDimensions()` describes that window
([Window hooks](#window-hooks)). `scale` is device scale; `fontScale`
is always 1. Do not multiply logical layout sizes by device scale.
`Dimensions.addEventListener("change", ({ window }) => …)` also returns
`{ remove() }` and reports only later size or scale changes. Only `"window"` is
supported; `"screen"` throws `unavailable` (and is excluded by the TS signature).
Unknown names/events and non-function listeners throw `invalid_argument`.

Getters read a synchronous JS-thread cache and are safe during render. Hooks subscribe
only their callers. Dimensions retain object identity across appearance-only changes;
size-only changes do not notify appearance subscribers. Native publishes at most one
sample per 100 ms (10 samples/s), retaining the latest pending sample. Samples are
**eventually current**, with no ordering guarantee against presses or commits. Native
layout and scrolling update independently, even while JS is blocked. Prefer flex
layout for immediate sizing; use these samples for coarse responsive choices.

Keep subscriptions outside large lists. A stable boundary looks like this (with
`stableItems`, `stableKey`, `stableRenderItem` and your `Toolbar` defined by the app):

```tsx
import { memo } from "react";
import { List, useWindowDimensions, View } from "@dekto/core";

const StableRows = memo(function StableRows() {
  return (
    <List
      data={stableItems}
      keyExtractor={stableKey}
      renderItem={stableRenderItem}
      itemExtent={32}
    />
  );
});

function App() {
  return (
    <View style={{ flex: 1 }}>
      <ResponsiveToolbar />
      <StableRows />
    </View>
  );
}

function ResponsiveToolbar() {
  const { width } = useWindowDimensions();
  return <Toolbar compact={width < 700} />;
}
```

Only the toolbar subscribes; the list still relayouts natively. `List` calls
`renderItem` for every mounted row whenever it renders. A subscribing parent that
recreates list props can therefore rerender 20,000 eager rows on every sample.
Stable keys alone do not prevent that work; windowed lists can still rerender every
mounted row. If a parent must subscribe, keep data, keyExtractor, renderItem and style props
stable behind a memoized boundary. **Rows that subscribe to dimensions request their
own rerenders**; avoid that pattern for large lists. Appearance subscriptions have
the same boundary considerations.

`StyleSheet.hairlineWidth` is the constant 1 point, not `1 / scale`: a window's
`scale` changes as it moves between displays, while a `StyleSheet.create` style is
normalized once, so a value derived from the startup sample would stay wrong on the
other display. One point is a macOS separator's width.

### Colours for Light and Dark

How to build an app that looks right with these, and with the buttons and fields below, is in
[appearance.md](appearance.md).

`backgroundColor`, `borderColor`, `color` and `textDecorationColor` take, besides a plain
colour, the name of a colour macOS defines or a pair of your own, in `style`, in every
overlay (`hoverStyle`, `selectedStyle` and the rest) and in `StyleSheet.create`:

```tsx
const styles = StyleSheet.create({
  subtitle: { color: "secondaryLabel" },
  row: { borderColor: "separator" },
  notice: { backgroundColor: { light: "#fff4ce", dark: "#4a3d12" } },
});
```

Native draws what the name or the pair means in the window's appearance. When the
appearance changes, by the system or by `Appearance.setColorScheme`, it swaps the colours
itself: no component renders, and it works while JS is busy. The change is immediate; a
`transitionDuration` animates other changes, such as a hover, and not this one.

**Names.** `SystemColor` is the type of these seventeen, and an editor completes them:

| Name                   | `NSColor`                           | For                                         |
| ---------------------- | ----------------------------------- | ------------------------------------------- |
| `"label"`              | `labelColor`                        | Text; what text with no colour draws in     |
| `"secondaryLabel"`     | `secondaryLabelColor`               | Text of less importance, such as a subtitle |
| `"tertiaryLabel"`      | `tertiaryLabelColor`                | Text of still less importance               |
| `"placeholder"`        | `placeholderTextColor`              | The hint in an empty field                  |
| `"link"`               | `linkColor`                         | A link                                      |
| `"separator"`          | `separatorColor`                    | A line between two parts of one content     |
| `"windowBackground"`   | `windowBackgroundColor`             | What a window fills itself with             |
| `"controlBackground"`  | `controlBackgroundColor`            | Behind a list or a table                    |
| `"textBackground"`     | `textBackgroundColor`               | Behind text that can be edited              |
| `"fill"`               | `secondarySystemFillColor`          | The translucent grey face of a push button  |
| `"accent"`             | `controlAccentColor`                | The accent colour chosen in System Settings |
| `"accentPressed"`      | `controlAccentColor`, held          | An accent face under a held mouse button    |
| `"selection"`          | `selectedContentBackgroundColor`    | Behind a selected row                       |
| `"selectedLabel"`      | `alternateSelectedControlTextColor` | Text on `"accent"` or `"selection"`         |
| `"destructive"`        | `systemRedColor`                    | What deletes something                      |
| `"destructivePressed"` | `systemRedColor`, held              | The same for a red face                     |
| `"focusRing"`          | `keyboardFocusIndicatorColor`       | The ring around what takes keys             |

They also follow the accent colour and Increase Contrast, which native reads again when the
window becomes active. "Held" is how a Mac button's face looks while it is held: the colour under
10% of black in Light and of white in Dark, whatever the accent is. Some names are translucent,
such as `"secondaryLabel"`, `"separator"` and `"fill"`, so they take on what is
behind them. A name is spelled exactly so; any other word throws at commit:
`Text style.color: invalid value secondarylabel`. `"fill"` is macOS's own from macOS 14 and a
measured grey before it.

**Pairs.** Both members are plain colours: `"#rgb"`, `"#rrggbb"` with or without alpha,
`rgb()`, `rgba()` or `"transparent"`. A name, a missing member or a third key throws at commit
with its name: `View style.backgroundColor.dark: invalid value accent`.

Besides those four keys, `Slider`'s three tints, `SplitView`'s `dividerColor` and
`ActivityIndicator`'s `color` take a name or a pair. `shadowColor` and the other colour props of
components (`Button`'s `color`, `Switch`'s `trackColor`, `Menu`'s `highlightColor` and the rest)
take one plain colour and refuse both, naming the prop. `useColorScheme()` remains the way to choose
those, and anything that is not a colour. It answers a render later than native does, so in
one view a colour chosen with the hook can change a moment after a name or a pair.

Dekto's own controls draw the accent colour by its name, so they follow what the person chose in
System Settings: the filled `Checkbox`, `Switch`, `RadioGroup`, `SegmentedControl`, `Tabs`,
`ProgressBar` and `Slider`. A `color` of your own replaces it. Their focus ring is the
system's, whatever colour you give them. In a window that is not key, and [behind an open
`Sheet`](appearance.md#behind-a-sheet-and-in-a-window-that-is-not-in-front), their filled
parts are grey, in a colour of your own too, as AppKit's are. A `Picker` draws its
chevrons in the `color` of its `itemStyle`, whichever form that has.

#### Text in a selected row

A selected row of a `List`, `OutlineList` or `Table` is drawn in the accent colour while the list
has the focus, and dark or grey text on it is hard to read. The titles of Dekto's `Button`s and
a `TableText` turn white there. Every other Text you put in a row needs a `selectedStyle`, which
native applies in the same frame, without a render:

```tsx
<List
  data={mails}
  keyExtractor={(mail) => mail.id}
  itemExtent={36}
  selectionMode="single"
  renderItem={({ item }) => (
    <View style={styles.row}>
      <Text selectedStyle={styles.onSelection}>{item.sender}</Text>
      <Text style={styles.date} selectedStyle={styles.onSelection}>
        {item.date}
      </Text>
      <Button title="Reply" variant="borderless" onPress={() => reply(item)} />
    </View>
  )}
/>;

const styles = StyleSheet.create({
  row: { flexDirection: "row", gap: 8, padding: 6 },
  date: { color: "secondaryLabel" },
  onSelection: { color: "selectedLabel" },
});
```

When the list loses the focus or its window is no longer the key one, the selection turns grey
and `selectedStyle` stops applying, so the text has its own colour again. The `selected` that
`renderItem` receives stays true then: text made white with it could not be read on the grey.

### Buttons

A `Button` is the Mac's grey push button. These props change what it says:

```tsx
<Button title="Cancel" onPress={close} />
<Button title="Save" isDefault onPress={save} />
<Button title="Delete" destructive onPress={askDelete} />
```

| Prop                   | Look                                                    | For                                                           |
| ---------------------- | ------------------------------------------------------- | ------------------------------------------------------------- |
| `variant="standard"`   | Grey, with the title in the label colour. The default   | Most buttons                                                  |
| `variant="accent"`     | Filled with the accent colour chosen in System Settings | The one main action of a window or sheet                      |
| `isDefault`            | `variant="accent"`, unless you give a `variant`         | The main action when Return should do it ([below](#return))   |
| `variant="borderless"` | A grey title with no face, which darkens while held     | Small actions beside content                                  |
| `destructive`          | A red title, or a red face with `variant="accent"`      | What deletes or discards something                            |
| `color`                | A face in your own plain colour, with a white title     | A brand's button. It wins over the others and follows nothing |

They all follow the appearance, the accent and Increase Contrast with no render, except
`color`. The grey face is translucent, and an accent button turns grey while its window is
not the key one, so put an opaque View right behind a button that floats over text
([appearance.md](appearance.md#a-button-that-floats-over-text)). Numbers and states are in
[button.md](gpui/components/button.md#props-and-look).

#### Return

`isDefault` makes Return press the button, wherever the focus is in its sheet or window, as on
the Mac. Space presses the control that has the focus. Give `isDefault` to one button there. Of
several, the first in the tree that can be pressed answers.

```tsx
<Sheet visible={open} onRequestClose={close}>
  <TextInput value={name} onChangeText={setName} autoFocus />
  <Button title="Cancel" onPress={close} />
  <Button title="Rename" isDefault onPress={rename} />
</Sheet>;
```

Only the topmost open sheet, modal, menu or popover counts, so the button of the window behind it
is never pressed. Return goes to the button also while another Button, a Checkbox, a Switch, a
radio button, a segment, a Picker or anything else with `onPress` has the focus. Only these keep
Return for themselves while they have the focus:

| Focused                                        | What Return does                            |
| ---------------------------------------------- | ------------------------------------------- |
| A field with `onSubmit`                        | Submits                                     |
| A SearchField or ComboBox, `onSubmit` or not   | Submits, or takes the row of an open popup  |
| A multiline field                              | Starts a new line, or submits               |
| A field that is composing text (Japanese, say) | Ends the composition                        |
| A list with a current row                      | Calls `onRowAction`, or nothing without one |
| A DatePicker                                   | Opens or closes its calendar, if it has one |
| An item of an open menu                        | Takes the item                              |
| Anything with `onPress` and the role `link`    | Presses it                                  |

- A sheet starts with the focus on its first control. In one with only buttons, such as Cancel and
  OK, that is Cancel: Return still presses OK when OK has `isDefault`, and Space presses Cancel.
- While the default button is `disabled`, or has no `onPress`, Return presses no other control
  either; Space still does. So if OK disables itself while it saves, a second Return does not
  press Cancel. Only in a sheet or window where no shown button has `isDefault` does Return press
  the focused control, as Space does.
- Use `onSubmit` or `isDefault` for a form, not both for the same action: the field's
  `onSubmit` comes first and the button is not pressed. In a SearchField or ComboBox, `onSubmit`
  is the only way.
- Return with Shift, Command, Control or Option does not press it, but still presses a focused
  control, also while the default button is disabled. Holding the key presses once.
- A View's own `onKeyDown` hears the key but cannot keep it from the button, and neither does its
  `onPress`. Leave `isDefault` out where Return has to reach that View.

### A control of your own

`focusRing` gives a View the Mac's focus ring, the one every Dekto control has. Native draws it
round the View's edge, in its corner radius, after Tab or an arrow key reached the control, and not
after a click. (Only a `focusGroup` with `accessibilityRole="grid"` that is ringed as a whole, a
calendar, has it after a click too.) The ring takes no room, so reserve no border for it, and it follows the person's
accent colour, the appearance and the window with no render.

```tsx
function Star({
  on,
  onChange,
}: {
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <View
      focusable="keyboard"
      focusRing
      onPress={() => onChange(!on)}
      accessibilityRole="button"
      accessibilityLabel="Favourite"
      accessibilityState={{ selected: on }}
      style={styles.star}
    >
      <Text style={{ color: on ? "accent" : "secondaryLabel" }}>★</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  star: { padding: 4, borderRadius: 6 },
});
```

| The focus is on                      | Put `focusRing` on                                                     |
| ------------------------------------ | ---------------------------------------------------------------------- |
| The whole control                    | The focusable View itself                                              |
| A row of which only a part is ringed | The row's first child, as a `Checkbox` rings its box and not its label |
| A cell of a `focusGroup`             | The group's View, or its parent, to ring the group as one control      |

- A `focusStyle` on the focused View replaces the ring. Use it for a look of your own.
- Leave 3 points free round the control. At the edge of a ScrollView or of a View with
  `overflow: "hidden"` the ring moves inside the control instead of being cut off.
- A first child that takes the focus itself, as a `Button` in a focusable card, is not the card's
  part: give the card the ring.
- Take `focusRing` off a disabled control, or leave it: what cannot be focused has no ring.

### Text fields

A `TextInput` with no box of its own draws the Mac's text-field frame: the line and fill that
follow the appearance, 13-point text, and 24 points of height for one line.

```tsx
<TextInput placeholder="Name" value={name} onChangeText={setName} />
<TextInput multiline numberOfLines={3} value={note} onChangeText={setNote} />
<TextInput style={{ borderWidth: 0 }} value={query} onChangeText={setQuery} />
```

| The field's own `style` has                                         | What is drawn                                                              |
| ------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| No background, border width, border colour or corner radius         | The frame                                                                  |
| Any one of them, on any side or corner, also `0` or `"transparent"` | What the app wrote and none of the frame. `borderWidth: 0` is a bare field |
| `fontSize`, `lineHeight`, `padding`, a size                         | The frame, with that metric. One padding key replaces all four sides       |

- A single-line field gets the focus ring while it has the focus in the front window, and a
  `focusStyle` replaces the ring. A multiline one has no ring, as a text view has none, so give it
  a `focusStyle` when it should show the focus. It applies after a click and after Tab.
- The hover, pressed, focus and inactive styles change the frame's parts one by one and never take
  it off.
- `accessibilityState={{ disabled: true }}` greys the text, unless the field has a `color`.
  `editable={false}` looks like an editable field and takes no ring.
- `SearchField` and `ComboBox` draw a frame of their own around their input.

The numbers are in [text-input.md](gpui/components/text-input.md#the-frame).

## Pane sizes and column widths

A `SplitView` pane and a `Table` column each have a size of their own: the one a person
dragged it to, your app asked for (`defaultSize`, `width`, `defaultColumnWidths`,
`setPaneSize`, `setColumnWidth`) or the first layout gave it. A window too narrow for
these sizes draws some panes smaller, lowest `holdingPriority` first, and a wider one
gives every pane its own size back before the lowest priority takes what is left over.

`onPanesChange` and `onColumnWidthsChange` report those own sizes, so what you save is
never a squeeze, and neither is called when a window resize is all that happened. Save
when `active` is false and pass the sizes back as `defaultSize` or
`defaultColumnWidths`. A divider moved, or a pane sized or collapsed by your app, while
the window is narrow keeps the other panes as they are on the screen at that moment. To
act on the size a pane is drawn at, put `onLayout` on a View that fills it
([Layout events](refs-and-layout.md#layout-events)).

## Windows

`<Window>` opens a native window beside the main window while it is mounted and renders
its children into it. The **main window** is the startup window that `render()` fills;
the runner opens it with the launch options (`--title`, `--width`, `launch.json`), and
it is not a `<Window>`. A `<Window>` is a portal inside the app's one React tree, so
state, context and stores reach it as they reach any child, and opening a window and
filling it is one commit, as emptying and closing it is.

```tsx
import { useState } from "react";
import { Text, useMenuBar, Window } from "@dekto/core";

function App() {
  const [settingsOpen, setSettingsOpen] = useState(false);
  useMenuBar({
    appItems: [
      {
        label: "Settings…",
        shortcut: "cmd+,",
        onSelect: () => setSettingsOpen(true),
      },
    ],
  });
  return (
    <>
      <Editor />
      {settingsOpen && (
        <Window
          title="Settings"
          width={480}
          height={360}
          minWidth={360}
          minHeight={240}
          resizable={false}
          onRequestClose={() => setSettingsOpen(false)}
        >
          <SettingsPane />
        </Window>
      )}
    </>
  );
}
```

Document windows are a list in state, `docs.map((doc) => <Window key={doc.id} … />)`. A
new `key` closes the window and opens another.

A window you open while the person has the app hidden (Cmd-H) waits: it comes on screen when
the app does.

`WindowProps`:

| Prop                    | Meaning                                                                                                                                      |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `title`                 | The window's title, repaired as `useWindowTitle` repairs one. It follows later renders                                                       |
| `edited`                | Shows the edited dot in the close button; false by default. It follows later renders                                                         |
| `width`, `height`       | The content size the window opens with, in points                                                                                            |
| `minWidth`, `minHeight` | The smallest content size the person can resize it to, each at most the opening size on its axis; absent, the system minimum                 |
| `resizable`             | Whether the person can resize it; true by default                                                                                            |
| `titlebar`              | The system titlebar (the default), or `{ transparent: true, height? }`: content beneath a transparent bar of 28 to 96 points (52 by default) |
| `onRequestClose`        | Called when the person asks to close the window; unmount the `Window` to close it                                                            |

The size props, `resizable`, `titlebar` and whether `onRequestClose` is set are read
when the window opens. Development warns once when one of them changes later, and the
change is ignored. Development also warns about a `Window` without `onRequestClose`.

**Closing.** The close button, Cmd-W and Close Window in the Window menu do not close a
window by themselves: they call `onRequestClose`, and the window closes when the app
unmounts it, as a `Modal` closes. A window that opened without `onRequestClose` has its
close button disabled, and Cmd-W does nothing in it. `onRequestClose` is also called
when the system could not open the window, so the app can unmount it; the app goes on.
While a sheet is up in a window, its close button is off and Close Window is
unavailable in it; while an alert is up, Close Window is unavailable in every window.
Closing the main window quits the app, and the app can ask first
([Asking before the app quits](#asking-before-the-app-quits)). A quit closes every window
without calling `onRequestClose`. After an uncaught error stops the app, every window shows the stop notice and
can be closed with its close button or Cmd-W, `onRequestClose` or not. A `dekto dev`
reload, the error screen and an update applied now close every window beside the main
one; the new bundle's first render opens the ones it mounts, at new positions.

**Placement.** A new window opens 22 points right of and below the app's key window, or
centred when none of the app's windows is key. Positions and sizes are not restored on the
next launch.

**Inside a window.** `Modal`, `Sheet`, `Popover`, `Menu`, `Picker` and the date
calendar open in the window they are rendered in. `useWindowTitle` there sets that
window's title. `useMenuBar` declares the app's one menu bar wherever it is called,
and a `StatusItem` is the app's wherever it renders ([Menu bar icons](#menu-bar-icons)).
`useDialogs()` shows its open and save panels on the window it is called in
([Open and save dialogs](#which-window-a-dialog-shows-on)).
Each window keeps its own focus: when the person switches windows, the focused field
of the window left behind keeps focus and gets no blur. Put an error boundary inside
each `Window`: a render error no boundary catches stops the whole app, every window
included.

**Main window only.** The menu bar, `Alert.alert` (a sheet on the main window),
`Dialogs` (whose panels are sheets on the main window), `Dimensions.get("window")` and
`Dimensions.addEventListener` describe or use the main window wherever they are called.

**Limits.** These throw at render, for the nearest error boundary:

- a `RangeError` for a size that is not a number above 0 and at most 2^24 points, a
  minimum above the opening size, a titlebar height outside 28 to 96 points, a 16th open
  window (15 besides the main one; a window closed in the same commit does not make
  room, since a commit opens before it closes), and once the session has opened 65,535
  windows ("Window identity space exhausted; restart runtime");
- a `TypeError` for a `resizable` or `edited` that is not a boolean, a `titlebar` of
  another shape, and an `onRequestClose` that is not a function.

The open-window count counts the windows committed open and the windows rendered to
open since the last commit, in the same task. A transition that yields between renders
counts fewer, and then native refuses the 16th window, which stops the session.

### Window hooks

`useWindowDimensions()` and `useTitlebar()` answer for the window the calling component
renders in: its `<Window>`, or the main window outside any. Until a window's first
native sample arrives, they answer from its props and the main window:
`useWindowDimensions()` returns the opening `width` and `height`, the main window's
`scale` and `fontScale: 1`; `useTitlebar()` returns
`{ style: "standard", height: 0, leading: 0 }` for a standard titlebar, or
`{ style: "transparent", height, leading: 0 }` with the declared bar height for a
transparent one. After the first sample they follow that window only; a sample of
another window never changes them. `useColorScheme()`, `Appearance` and `useLocale()`
are the app's, the same in every window.

`useIsKeyWindow(): boolean` is true while the calling component's window is the one of
the app's windows that last became key. The main window is key at start. A `<Window>`
is key from the render that opens it, because the system makes a new window key; when
one commit opens several, the last one opened (the highest root, the outer one of
nested windows) is key. After that the hook follows the key window as the person
clicks between windows. When the key window closes, the window key before it is key
again, unless the system makes another window key, which the hook then follows.
Activating another app changes nothing. The hook rerenders only the components whose
answer changed. To make a menu command act on the front document, register its handler
in a component inside that document's `<Window>` while `useIsKeyWindow()` returns true.

## Alerts

```tsx
import { Alert } from "@dekto/core";

async function askDelete(note: Note) {
  const answer = await Alert.show(
    `Delete “${note.title}”?`,
    "You cannot undo this.",
    [
      { text: "Cancel", style: "cancel" },
      { text: "Delete", style: "destructive" },
    ],
    { level: "warning" },
  );
  if (answer.kind === "button" && answer.index === 1) remove(note);
}
```

`Alert` shows a native alert as a sheet on the main window, with one to three buttons in
the order given, or one OK button when none are. Call it from an event handler or an
effect.

| Function                                           | What it does                                                                                                                                                                                           |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Alert.show(title, message?, buttons?, options?)`  | Resolves `{ kind: "button", index }`, or `{ kind: "dismissed", reason }` with `"window_closed"` or `"native_cancelled"`. Rejects everything that goes wrong, invalid input and an alert already up too |
| `Alert.alert(title, message?, buttons?, options?)` | Returns nothing; each button's `onPress` and `options.onDismiss` hear the answer. Throws invalid input and an alert already up; `options.onError` hears a failure after that                           |

**Which key presses which button.**

| Button                                                         | Return                                 | Escape |
| -------------------------------------------------------------- | -------------------------------------- | ------ |
| ordinary (`style: "default"`, or none)                         | when it is first and none is preferred | no     |
| `isPreferred: true`, on one ordinary button                    | yes, wherever it stands                | no     |
| `style: "cancel"`, on at most one                              | no                                     | yes    |
| `style: "destructive"`, on any that does what cannot be undone | no                                     | no     |

Space presses the button that has the keyboard focus. The focus starts on the last button
that is neither first nor Cancel; when Cancel stands behind the only other one, it starts on
Cancel. Where it would start on a destructive button, it starts on Cancel instead, or on the
first button that is not destructive when there is no Cancel. macOS also gives a button
titled "Don't Save" Command-D.

So say `destructive` whenever a button throws something away. An alert of Cancel and an
ordinary Delete starts with the focus on Delete, and Space deletes. With `destructive` Escape
and Space both cancel, Return does nothing, and macOS marks the button. An alert whose only
button is destructive is answered by a click alone, so give it a Cancel.

`isPreferred` on a cancel or destructive button, or on two buttons, is refused with a
`TypeError`. `options.level` (`"info"`, `"warning"`, `"critical"`) is how severe the alert is
and changes no button. [alert.md](gpui/components/alert.md) has the rest.

## Asking before the app quits

`useQuitRequest(handler)` asks the app before it quits because the person asked it to, so
that unsaved work is not lost. Pass a function while there is something to ask and `null`
while there is not: with `null` the app quits at once, without waiting for JavaScript.

```tsx
import { Alert, useQuitRequest, useWindowTitle } from "@dekto/core";

function Editor({ doc }: { doc: Doc }) {
  useWindowTitle(doc.name, { edited: doc.dirty });
  useQuitRequest(
    doc.dirty
      ? async () => {
          const result = await Alert.show(
            `Save changes to “${doc.name}”?`,
            "Your changes are lost if you do not save them.",
            [
              { text: "Save" },
              { text: "Cancel", style: "cancel" },
              { text: "Don’t Save" },
            ],
          );
          if (result.kind !== "button" || result.index === 1) return false;
          if (result.index === 0) await doc.save();
          return true;
        }
      : null,
  );
  return <DocumentView doc={doc} />;
}
```

The handler runs on after its `await` with the values of the render that made it, and the app can
change while the alert is open. So keep what it saves in a ref, or in an object like `doc` that
has the latest, as `examples/chat/src/app.tsx` does.

The gallery's card 50, Unsaved changes (`examples/gallery/src/cards/unsaved-changes.tsx`),
asks this way while its letter is edited, and has a switch that makes it never answer.

**The answer.** The handler (`QuitRequestHandler`) returns a boolean or a promise of one.

| The handler                                                               | What happens                                                                                                         |
| ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| returns `true`                                                            | The app quits                                                                                                        |
| returns `false`, nothing, or a value that is not `true`, a truthy one too | The app stays open, and the next quit asks again                                                                     |
| throws, or its promise rejects                                            | The app stays open, and the error is reported as [an uncaught rejection](#concurrency-rates-and-errors) is           |
| has not answered yet                                                      | The app stays open for as long as it takes. When the person asks again, [Dekto's own alert](#dektos-own-alert) comes |

So a save that fails keeps the app open; catch its error to tell the person why. The answer
is all that JavaScript has: no function starts a quit.

**Await before `true`.** The app quits as soon as it has the `true`. Await every `Files`
write, `fetch` and native module call the work needs: after the quit a `Files` write still
running gets at most 1 s and a request is cancelled. `Storage` and `AsyncStorage` changes
need no wait of their own once the call has returned or its promise has resolved, because a
clean quit writes them, waiting at most 1 s ([storage.md](storage.md)).

**What asks.**

| The person                                                                                            | Asks?                                                              |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| Cmd-Q, Quit in the app menu, a `{ role: "quit" }` item, Quit in the Dock, a script that quits the app | Yes                                                                |
| Closes the main window, with its close button or Cmd-W                                                | Yes, and the window stays open meanwhile                           |
| Closes the main window of a menu-bar-only app                                                         | No: that only hides it. Its Quit shows the window again, then asks |
| Logs out, restarts or shuts down                                                                      | Yes ([below](#logging-out))                                        |
| Closes another `<Window>`                                                                             | No: its `onRequestClose` is called, and the app does not quit      |
| Chooses Force Quit, or the power goes                                                                 | No: nothing can ask then                                           |

A `dekto dev` reload, `q` and Ctrl-C, an update applied with `Updates.applyPending()` and an
app that stopped because of an error never ask. Before `applyPending()` the app asks its own
questions, since the new bundle starts without the old one's state.

An alert or an open or save panel of the app's that is up when the person asks ends first,
with `window_closed` as its result, so the handler's own alert is not refused as `busy`. A
`Modal` or `Sheet` stays as it is. The main window comes to the front.

**Several handlers.** Any component may call the hook, inside a `<Window>` too, and the app
has one question for all of them. The handlers are asked one after the other, in the order
their components mounted, a child before its parent, until one answers anything but `true`;
the app quits when every one said `true`. A component keeps its place while its handler is
`null`. Each handler is asked when its turn comes: one that became `null` or unmounted
meanwhile is skipped, and one that came meanwhile is still asked.

The handler of the latest render is the one called, and a new function on every render costs
nothing. A component that `Suspense` or `Activity` hides is still asked, since its work is
still unsaved. A `handler` that is neither a function nor `null`, which untyped code can
pass, throws a `TypeError` at render. On a runner older than host interface 10 the hook does
nothing, and the app quits at once.

### Dekto's own alert

A person must always be able to quit, also when the app hangs or keeps refusing. So in
these cases Dekto shows an alert of its own, with Cancel and Quit Anyway, that runs no
JavaScript ([QUIT-2](decisions/QUIT-2.md)):

- JavaScript did not take the question within 2 s, because it is busy with a long task or an
  endless loop. The handler never hears of that question.
- The person asks again, at least 1 s later, while the handler has not answered. An alert of
  the app's that is up ends with `window_closed`, and what the handler answers afterwards
  counts for nothing.
- The app refused twice within 30 s, or five times in one session, and the person asks once
  more. Dekto cannot tell a refusal from a Cancel in the app's own alert, so a person who
  cancels that often meets it too.

Quit Anyway quits as `true` does: storage is still written. Cancel keeps the app open, and
the next quit asks the app again. No text or setting of the app's changes this alert.

A handler that hears the next question while it still works on the last one, for example on
a slow save, is called a second time. Keep the promise of a running save and await it again
instead of starting another.

### Logging out

Logging out, restarting and shutting down ask as Quit does, and macOS waits while the app
decides. With `true` the app quits and macOS goes on; any other answer tells macOS that the
person cancelled and the app stays open. An app with nothing to ask quits at once. While a
handler is mounted an app that hangs holds the log out until the person clicks Quit Anyway,
so pass `null` whenever nothing would be lost.

## Menu bar icons

`<StatusItem>` puts an icon in the right-hand side of the macOS menu bar, with an
optional title, tooltip and menu ([TRAY-1](decisions/TRAY-1.md)). While it is mounted,
the app has the item; it renders nothing in the window. In this example `usePendingCount`,
`syncNow` and `Settings` are the app's own:

```tsx
import { useState } from "react";
import { StatusItem, Text, Window } from "@dekto/core";

function App() {
  const [paused, setPaused] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const pending = usePendingCount();
  return (
    <>
      <StatusItem
        icon={{
          symbol: paused ? "pause.circle" : "arrow.triangle.2.circlepath",
        }}
        title={pending > 0 ? String(pending) : ""}
        tooltip={paused ? "Syncing is paused" : `${pending} files waiting`}
        accessibilityLabel="Sync"
        menu={[
          { label: "Sync Now", disabled: paused, onSelect: syncNow },
          {
            label: "Pause Syncing",
            checked: paused,
            onSelect: () => setPaused((p) => !p),
          },
          { type: "separator" },
          {
            label: "Settings…",
            activates: true,
            onSelect: () => setSettingsOpen(true),
          },
          { role: "open" },
          { role: "quit" },
        ]}
      />
      {settingsOpen && (
        <Window
          title="Settings"
          width={420}
          height={300}
          onRequestClose={() => setSettingsOpen(false)}
        >
          <Settings />
        </Window>
      )}
      <Text>Main window content</Text>
    </>
  );
}
```

The gallery's card 48, Menu bar icon (`examples/gallery/src/cards/status-item.tsx`),
shows a star titled with a counter while the card is mounted. Its menu has checked,
disabled and nested commands, opens a window with and without `activates`, and ends
with the `open` and `quit` roles; the card's buttons add, restyle and remove a second
item and block JS for 3 s, to show the menu still opens, and it shows the last command
chosen.

`StatusItemProps`:

| Prop                 | Meaning                                                                                                               |
| -------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `icon`               | `{ symbol }`, an SF Symbols name, or `{ bundle, template? }`, a PNG in the app's assets ([icons](#status-item-icons)) |
| `title`              | Short text beside the icon, or alone: a counter, a short status, a clock. At most 64 UTF-8 bytes                      |
| `tooltip`            | Shown when the pointer rests on the item. At most 256 UTF-8 bytes                                                     |
| `accessibilityLabel` | What VoiceOver reads for the item. At most 256 UTF-8 bytes                                                            |
| `menu`               | The menu a click opens (`StatusMenuItem[]`); without one the item is an indicator and a click does nothing            |

An item needs an `icon` or a `title`, so the person can see it. Items keep the order
they first mounted in; an item that unmounts and mounts again goes after the others.
A `<StatusItem>` inside a `<Window>` is still the app's: it does not depend on that
window, and it goes away when React unmounts it with the window.

**The menu.** A click opens it natively, even while JS is busy, and JS runs only when
the person picks a command. Entries (`StatusMenuItem`) are:

- a command, `{ label, onSelect, checked?, disabled?, activates?, id? }`: `onSelect`
  runs when the person picks it, `checked` shows a checkmark, `disabled` greys it out,
  and `id` is the app's own metadata, never sent to native;
- a separator, `{ type: "separator" }`;
- a submenu, `{ label, items }`, up to four levels deep counting the item's own menu;
- a native role (`StatusMenuRole`): `{ role: "open" }` is "Open _App_", which brings the
  app to the front and shows its main window, and `{ role: "quit" }` is "Quit _App_",
  which quits as the app menu's Quit does, so it asks an app that uses
  [`useQuitRequest`](#asking-before-the-app-quits) first. _App_ is the app's name. Roles
  post no event to JS and work even after the app stopped.

Status menus take no keyboard shortcuts.

**`activates`.** Opening a `<Window>` does not bring the app to the front, and the
person picks a status menu command while another app is in front. A command with
`activates: true` brings the app to the front before `onSelect` runs, so a Settings
window it opens appears in front. Leave it off for commands that change something in
the background ("Pause Syncing"), so the app the person is using stays in front.

**Updates.** Change the props and the item follows: the menu bar shows the latest props
at most 10 times a second, so a title can tick like a clock, and changes in between are
skipped. An icon swap from JS is fine; a bundle PNG is loaded once and kept while it is
one of the 8 most recently used.

### Status item icons

- `{ symbol: "cloud.fill" }` names an SF Symbol: lowercase letters, digits and single
  dots, at most 64 bytes. It is drawn in the menu bar's own ink in Light, Dark and when
  the item is highlighted.
- `{ bundle: "icons/sync.png" }` names a PNG in the app's `assets` folder (at most 1024
  UTF-8 bytes, no control characters), the folder Image's `{ bundle }` sources come
  from. It is drawn 18 points tall at any size, as wide as its aspect ratio makes it, so
  **ship it 36 px tall** to be sharp on a Retina display; a 16 or 18 px PNG looks soft
  there. At most 256 KiB, 256 px a side, and 4 times as wide as tall. PNG only.
- A PNG is a template unless you say `template: false`: draw it black on transparency,
  and only its alpha counts; it is drawn in the menu bar's own ink like an SF Symbol.
  `template: false` keeps its colours, for a red recording dot for example.

An icon that cannot show is not an error: an SF Symbol name the system does not have,
or a PNG that is missing, outside the assets folder, not a PNG, over the limits or
broken. The item shows its title, or the app's name without one, and the app goes on.
`dekto dev` prints one warning per icon, for example `[runner] render: status item 0:
its icon file is missing; showing its title or the app's name` (items counted from 0
in mount order; the path is not printed). A packaged or plain runner prints it on
stderr as `[warn] render: …`. While a PNG loads, a new item waits up to 250 ms for it
before it shows, and a shown item keeps its old icon for as long; a slower file shows
the text until it arrives.

### Status item text and limits

Text is repaired as `useMenuBar` repairs labels: a control character becomes a space,
a lone surrogate U+FFFD, a value that is not a string is converted with `String`, and
the text is cut on a code point to its limit. An empty title, tooltip or accessibility
label counts as absent, and an empty menu label becomes one space. An icon path is
never repaired, since it would name another file.

At render `StatusItem` throws, for the nearest error boundary:

- a `TypeError` for an item with neither an icon nor a title, a symbol name or icon
  path native refuses, a `template`, `checked`, `disabled` or `activates` that is
  neither a boolean nor absent (`null` is absent), an unknown role, an `onSelect` that
  is not a function, menus nested deeper than four levels, or more than 256 menu
  entries or 32,768 bytes of menu labels over all of the app's items;
- a `RangeError` for a fifth item: an app has at most four.

The totals and the item count are over all of the app's items: those mounted and those
rendered in the same task, an item rendered again counting as it renders now. An item
that unmounts in the same commit still counts, so replacing one of four items with
another in one commit throws: unmount first, or keep the item and change its props. A
render that React splits over several tasks (a long transition) counts only the items
rendered in the task it is in, so it can still reach native with too many items or
entries; native then refuses the batch and the session stops with "Dekto rejected a
malformed commit at …" naming the place, as for `<Window>`'s count.

Children of a `<StatusItem>` are ignored; a development build warns once per item.

### Status items across reloads and errors

The items belong to the app's process, not to one bundle. A `dekto dev` reload or an
update applied now keeps them on screen, inert, until the new bundle's first commit:
until then their commands do nothing, while Open and Quit still work. The new bundle
then shows its own items on the same native items, which are updated in place rather
than removed and added again, so nothing flickers; items it does not declare go away. The `dekto dev`
error screen removes them. After an uncaught error stops the app, every item keeps its
icon and title, and its menu becomes "This app stopped because of an error.", "Open
_App_" and "Quit _App_".

### Menu-bar apps

An app can run from the menu bar only: no Dock icon, and a main window that stays hidden
until the person asks for it. package.json turns it on, and only package.json: neither the
bundle nor an update can change it.

```json
{
  "dekto": { "app": "com.example.timer", "title": "Timer", "menuBarApp": true }
}
```

`dekto dev` and `dekto package` both follow the key
([dev.md](dev.md#configuration), [packaging.md](packaging.md#what-it-reads)). It works on
macOS; on other platforms the runner ignores it and the app starts with its window.
`examples/menu-bar` is a whole app of this kind in one file, a focus timer.

**The main window** is the one `render` fills, as in any app:

- It opens hidden, and the app does not take the keyboard at launch. JS runs and React
  renders into the window as usual.
- `{ role: "open" }` in a status menu shows it and brings the app to the front. So does
  opening the app again, from Finder or Spotlight.
- Its close button and Cmd-W hide it and ask nothing. The app runs on: components stay
  mounted, and their state, timers and requests go on. When that leaves none of the app's
  windows on screen, the app that was behind comes to the front.
- An alert, an open or save panel, or a quit question that goes to the hidden main window
  shows it first and brings the app to the front, so the person sees what they have to
  answer. When the window is on screen behind another app, an alert or a panel leaves it
  there, and a quit question brings it to the front, as in any app.
- JS has no call that shows or hides it. For something that comes and goes with the app's
  state, render a [`<Window>`](#windows).

**A `<Window>` from a status menu** needs `activates: true` on the command that opens it.
Without it the window opens, but the app the person was using keeps the keyboard.

**Open and Quit are always there.** While the app shows no status item, for example because
it declares none, Dekto shows one of its own with "Open _App_" and "Quit _App_". When no menu
of the app's has the `quit` role, Dekto adds "Quit _App_" at the end of its first item's
menu. Quit asks an app that uses [`useQuitRequest`](#asking-before-the-app-quits), as
everywhere.

### What status items do not do

Status items show on macOS only; on other platforms the declaration is checked and
kept, and nothing is shown. Not in this version: a popover or window under the item, a
press event for an item without a menu, keyboard shortcuts and icons in status menus,
`data:` and file icon sources, and positions remembered across launches.

## Updates

```ts
import { Updates, useUpdateStatus } from "@dekto/core";

const { running, pending, check } = Updates.getStatus();
```

`Updates.getStatus()` and `useUpdateStatus()` return this session's update status, a frozen
`{ running, pending, check }` (needs host interface 4). It is read-only: nothing in it can
change what runs.

- `running` is `{ kind, sequence, trial }`, what this session runs: `kind` is `"embedded"`
  (the package given to the runner) or `"stored"` (a package from the update store),
  `sequence` its signed sequence, and `trial` whether it is a new install still being judged.
- `pending` is the sequence of an installed package the next launch tries, or `null`.
- `check` is this launch's check of its update source: `"none"` (no source, a trial launch,
  a busy store), `"checking"`, then `"installed"`, `"nothing_newer"` or `"failed"`.

A runner without update settings (`dekto-runner bundle.js`, `dekto dev`) runs its bundle as
embedded package 0, below every sequence `dekto build` writes:
`{ running: { kind: "embedded", sequence: 0, trial: false }, pending: null, check: "none" }`.
So a sequence can be compared without a null check, and `check: "none"` claims no check.

Native fills the status before your bundle runs, so the first render already sees what the
launch chose. It changes at most twice in a session: when the check ends (`check` and, for
an install, `pending`) and when a trial is judged (`trial` becomes `false`; one that is
rejected is replaced in the window, and the session that replaces it starts with the status
of what it runs). `Updates.addChangeListener((status) => …)` reports each later change, once,
never the current value, and returns a subscription with an idempotent `remove()`; a
listener that is not a function throws `invalid_argument`. The status carries no error text,
path, URL or key: the runner's `[update]` lines on standard error say why
([ota.md](ota.md#running-with-updates)). An app that imports neither name pays nothing for
them in its bundle.

`Updates.applyPending()` tries the pending package now, in the same window, instead of at the
next launch. It returns nothing and never waits: it only asks, and native decides on a thread
of its own. It throws `code: "unavailable"` (an `Error`) when nothing can be applied: `pending`
is `null`, this session runs a trial, `check` is still `"checking"`, an apply was already
asked for in this process (whatever came of it), or the runner has no update settings
(`dekto dev` included). A taken request goes on exactly as a launch of that trial would
([ota.md](ota.md#applying-the-pending-package-now)):

- The window shows the package in a new session, whose status is `running: { kind: "stored",
  sequence: N, trial: true }` with `pending: null`; this session ends, so save what the user
  would lose first. Until the new session's first commit the window keeps this one's last
  frame, inert.
- When it settles (10 s after its first commit) it is committed and its status changes to
  `trial: false`; the next launch runs it.
- When it throws or never commits within 30 s it is rejected, and what ran before (or the
  package before that) replaces it in the window, without a "stopped" notice.
- When it cannot be tried at all (its files changed on disk, say), or the window cannot
  start its session, nothing changes: this session goes on, its status still names the
  package as `pending`, the reason is an `[update]` line, and the app cannot ask again until
  the next launch.

## Clipboard

```ts
await Clipboard.setString("Hello from Dekto");
```

`setString(text): Promise<void>` submits plain text, including empty text, NUL,
line breaks and Unicode, up to **1 MiB (1,048,576 UTF-8 bytes)**. Oversized text and
lone surrogates reject; nothing is coerced or truncated. Success means best-effort
native submission, without a guarantee of clipboard persistence. There is no rich
text, image or synthesized file-path API.

`getString(): Promise<string>` currently rejects `permission_denied` by default.
Even with a native read grant it rejects `unavailable`: no bounded native clipboard
reader has been established. These rejections never call the platform reader.
A `getString()` or `setString()` whose rejection nobody catches is reported (in the
terminal, and on the error screen under `dekto dev`) and the app goes on.

Native Edit Copy/Paste and keyboard shortcuts are separate. They follow native focus
and selection, work while JS is blocked, and do not route through these Promises or
use these explicit-service grants. These methods do not expose selected text.

## Linking

`Linking.canOpenURL(url): Promise<boolean>` checks native policy and whether an OS
handler is currently discoverable. It opens nothing. A syntactically valid denied
URL resolves `false` without probing OS handlers, as does an allowed URL with no
handler. Invalid input rejects. A `true` result cannot guarantee a later open succeeds.

`Linking.openURL(url): Promise<void>` resolves when the OS accepts the request;
it does not promise page loading, network success or a safe navigation destination.
OS refusal rejects `open_failed`. The adapter is implemented on macOS; unsupported
platforms reject `unavailable`.
A rejection nobody catches is reported (in the terminal, and on the error screen under
`dekto dev`) and the app goes on.

HTTPS is allowed by default. HTTP and address-only mailto require native grants;
file, javascript, data and custom schemes are always denied. Denied opens reject
`denied`. URLs must be absolute primitive strings of 1–8,192 UTF-8 bytes. HTTP(S)
requires a host and forbids credentials. Supply Unicode hosts as ASCII IDNA and
Unicode paths as percent-encoded URI text. Hosts accept ASCII DNS, canonical IPv4
or bracketed IPv6 without zone identifiers; ports must be decimal in 0–65535.
Whitespace, controls, backslashes, lone surrogates, malformed percent escapes and
encoded C0/DEL controls reject. Mailto accepts one ASCII dot-atom address with a
DNS/IPv4 domain, without headers, query, fragment or percent escapes. Its local part
uses letters, digits and `!$&'*+-/=_~.` only, and cannot start with `//`; the
other RFC 5322 characters (`` ` { | } ^ ``) reject `invalid_argument` because macOS
would rewrite them. See the
[protocol URL grammar](protocol.md#linking) for the full contract.
There are no incoming-link subscriptions, initial-URL, settings or intent methods.

## Native modules

```ts
import { NativeModules } from "@dekto/core";

const files = NativeModules.get("files"); // NativeModule | null
if (files !== null && files.version >= 1) {
  const text = await files.call("readText", "/tmp/a.txt");
  const remove = files.addListener("changed", (value) => {});
}
```

A native module is Rust code compiled into the app's own runner, which registers it with
`dekto_runner::main(Modules::new().with(module))`
([host.md](host.md#native-modules-host-interface-5)); package.json `"dekto".native`
names that runner's crate and the modules the bundle needs ([dev.md](dev.md)), and
[native-modules.md](native-modules.md) is the guide to writing them. The stock
runner has none, so there `get` is `null` for every name and `list()` is empty, as they are
on a runner older than host interface 5. An app that does not import `NativeModules` pays
nothing for it in its bundle.

- `NativeModules.list()` is the runner's registry, frozen, in registration order: one
  `{ name, version, functions }` per module, which a bundle cannot change.
- `NativeModules.get(name)` is the module registered as `name`, the same object on every
  call, or `null`. Its `name`, `version` and `functions` are the registry's.
- `module.call(functionName, ...args)` calls the function on the module's own thread and
  returns a Promise of its result; it never throws and never waits. The arguments go to the
  runner as one array, and the runner checks them, not JS. Each argument and the result is
  a `NativeValue`: `null`, a boolean, a finite number, a string, a `Uint8Array` (bytes), an
  array of them or a plain object of them, in key order. Calls to one module run one at a
  time, in the order they were made.
- `module.addListener(event, listener)` calls `listener` with the value of each later event
  of that name the module emits, after the listeners added before it, and returns a remover
  that is idempotent. Each call adds a separate subscription, even for the same function. A
  listener that throws is logged as an error and the app goes on; the others still hear
  the event. Event names are not checked: a name the module never emits is never heard. On a
  runner whose interface 5 predates module events, `addListener` subscribes nothing,
  never throws, and returns a remover that does nothing.

An event a module emits before its call returns reaches its listeners before that call's
Promise settles. Events and results travel in one queue per session, in the order the
module posted them; events emitted while no listener is subscribed are dropped.

A rejected call carries the code of every service's error
([Concurrency, rates and errors](#concurrency-rates-and-errors)): `no_module` when the
runner has no such module or function, `module_failed` when the module returned its own
error, with that error's code in `error.reason` (the `NativeModuleError` type) and its
message in `error.message`, and `module_crashed` when the module panicked in this call or
an earlier one (it takes no more calls); also `invalid_argument` for an argument that is
not a `NativeValue`, `too_large` for arguments or a result over the runner's caps
([host.md](host.md#native-modules-host-interface-5)), `busy`, `not_ready`, `reentrant`,
`stopped` and `token_exhausted`. A module function is native authority that every bundle
the app runs can call, including every update and every npm dependency in it: a module
treats its arguments as untrusted.

### Typed native modules

`NativeModules.get` is generic over the module's name. A declaration file in the app's
TypeScript program that augments the `NativeModuleTypes` interface of `"@dekto/core"` types each
module it names:

```ts
// src/native-modules.d.ts
export {};

declare module "@dekto/core" {
  interface NativeModuleTypes {
    ticker: {
      functions: {
        start: { args: []; result: null };
        running: { args: []; result: boolean };
      };
      events: { tick: number };
    };
  }
}
```

For a name the file declares, `get` returns a `TypedNativeModule` or `null`. Its `call`
takes only a declared function name, followed by that function's `args` tuple, and resolves
to its `result`. Its `addListener` takes only a declared event, and the listener receives
that event's payload type. So `tsc` reports a misspelled function or event, a wrong argument
type or count, and a result or payload used as the wrong type. Any other name, and a name
typed as `string` instead of a literal, gives the untyped `NativeModule`, so an app without
the file type-checks as before. `NativeModuleFor<Name>` is what `get` returns for `Name`.
Each member must fit `NativeModuleType`, with every function a `NativeFunctionType`; a
member that does not fit stays untyped. The file must be a module, as the `export {};` above
makes it: in a file with no top-level `import` or `export`, `declare module "@dekto/core"`
replaces the package's types instead of adding to them. Typing costs no bundle bytes,
because `get` returns the same object either way. The runner still checks every argument,
so a call the types allow but the module refuses rejects as described above.

`dekto dev` writes this file from the app's runner (`"dekto".native.types`, default
`src/native-modules.d.ts`; [dev.md](dev.md#module-types-on-start)), and the app's
tsconfig.json must include it. How a module declares its types, and how they map to
TypeScript, is in [native-modules.md](native-modules.md#typed-modules).

## Password and key fields

`secureTextEntry` on a single-line `TextInput` hides what the person types: a password, an
API key or any other secret. It is React Native's name for the browser's
`<input type="password">`. The value is a boolean state like any other, so a Show button
only changes it:

```tsx
import { useState } from "react";
import { Button, TextInput, View } from "@dekto/core";

function ApiKeyField({
  value,
  onChange,
}: {
  value: string;
  onChange: (text: string) => void;
}) {
  const [shown, setShown] = useState(false);
  return (
    <View style={{ flexDirection: "row", gap: 8 }}>
      <TextInput
        accessibilityLabel="API key"
        value={value}
        onChangeText={onChange}
        secureTextEntry={!shown}
        style={{ flex: 1 }}
      />
      <Button
        title={shown ? "Hide" : "Show"}
        onPress={() => setShown(!shown)}
      />
    </View>
  );
}
```

A click on the button leaves the focus in the field, and the text, the caret and the undo
history survive the change. The gallery's card 51, Password field
(`examples/gallery/src/cards/password.tsx`), is this field.

**What native does while the text is hidden.**

| Where                                     | What happens                                                                                                                                                         |
| ----------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| On screen                                 | One bullet per character, on a Mac the system's own for the field's font, so the length shows. The `placeholder` is shown as written                                 |
| Copy and Cut                              | Do nothing, from the keys and the Edit menu. Paste, Select All, Undo and Redo work                                                                                   |
| Option with an arrow, Backspace or Delete | Acts on one character, not a word, so no key shows where the words are                                                                                               |
| VoiceOver                                 | A secure text field with an empty value, so give it an `accessibilityLabel`                                                                                          |
| Other programs                            | While the field has focus in the front window, they cannot read the keys. Text expanders and some global shortcuts pause meanwhile, as for any native password field |
| Input sources                             | While it has focus only Roman ones are offered, as in AppKit's field                                                                                                 |

With `editable={false}` the last two do not apply, since nobody can type. While the text is
shown the field is a plain one in every way.

**Where it applies.** `secureTextEntry` beside `multiline` is a type error, and untyped code
that passes both gets a `TypeError` at render, never a field that shows the text.
`SearchField` and `ComboBox` do not have the prop: their types leave it out, and they ignore
it from untyped code, so their text shows.

**What the app must still do.** The prop hides the text on screen and on its way out of the
field. `onChangeText` gives the app the real text, and from there it is the app's:

- **Keep it somewhere safe.** This prop stores nothing, and Dekto has no Keychain API.
  [`Storage`](#storage) is a plain file in the person's Library folder, not encrypted: every
  program that runs as that person can read it, and an old value can stay in the file for a
  while after `removeItem`. Either keep the key in React state and ask again at the next
  launch, or keep it in the Keychain through a [native module](native-modules.md) of the
  app's own. Every bundle the app runs can call that module, its later updates and their npm
  packages too.
- **Send it carefully.** Put a key in a header such as `authorization`, not in a URL, which
  servers log.
- **Do not print it.** Dekto's own errors and warnings name the prop and never the text. Text
  the app puts in `console.log` or in an `Error` it throws shows in the terminal, and
  `dekto dev` shows a thrown error on its error screen too. `onKeyDown` on the field names
  each key as it is typed.
- **Clear it when it is done.** Set the state to `""` after a sign-in. That empties the field
  and its undo history; it does not erase the text from memory.

**What it does not do.**

| Not there                                                      | Instead                                                           |
| -------------------------------------------------------------- | ----------------------------------------------------------------- |
| Password AutoFill, a Keychain link, `textContentType`          | The person pastes from a password manager                         |
| Another mask character, or the last typed character left shown | Native offers neither                                             |
| A Caps Lock sign                                               | None                                                              |
| Erasing the text from memory                                   | JavaScript holds the text as well, so native could not promise it |

[PWD-1](decisions/PWD-1.md) has the reasons.

## Storage

```ts
import { useState } from "react";
import { AsyncStorage, Storage } from "@dekto/core";

const [count, setCount] = useState(() => Number(Storage.getItem("count") ?? 0));
// In the press handler:
setCount(count + 1);
Storage.setItem("count", String(count + 1));
const draft = await AsyncStorage.getItem("draft"); // string | null
```

Each app has one key-value store (needs host interface 7) that keeps strings, as React
Native's AsyncStorage and the browser's `localStorage` do; store anything else with
`JSON.stringify`. The runner keeps it for the whole process, so a `dekto dev` reload or
an update that replaces the session sees every write made before it. An app that
imports none of the three names pays nothing for them in its bundle.

`Storage` is synchronous. Each call has taken effect for every later call, in this
session and the next, when it returns:

- `getItem(key)` is the stored string, or `null`.
- `setItem(key, value)` stores `value` under `key`; `removeItem(key)` removes it (a
  missing key is no error); `clear()` removes every key of the app.
- `getAllKeys()` is every key, in code point order. There is no `length` or `key(index)`.
- `persistent` says whether changes reach the disk, asked anew at each read. It is
  `false` when the run has no app id, `HOME` cannot name a place for the store, another
  instance of the app holds it, or a newer Dekto wrote it; changes then last only as long as the process, nothing
  throws, and the runner prints one `[storage]` line saying why.

Unlike the services, `Storage` may be read during render: it emits no work and, on a
runner with storage, never throws for a well-formed key, so a `useState` initializer can start from a stored
value without a first frame that shows the default. Write from handlers and effects, as
with any side effect.

`AsyncStorage` has React Native's names and results over the same data: `getItem`,
`setItem`, `removeItem`, `getAllKeys`, `clear`, `multiGet(keys)` (each key with its
value or `null`, in the order asked), `multiSet(pairs)` (every pair or, when the call is
refused, none; a repeated key's last value wins) and `multiRemove(keys)`. Each is an
`async` function, so it never throws: every refusal rejects. Porting from React Native
changes one import line. `mergeItem`, `multiMerge`, `flushGetRequests` and the legacy
callback arguments are left out, so code that uses them fails to compile.
`useAsyncStorage(key)` returns `{ getItem(), setItem(value), removeItem() }` bound to
`key`; it holds no React state and calls nothing itself.

A call that returns, or an `AsyncStorage` Promise that resolves, has changed the store,
not yet the disk: the runner writes changes shortly after, and a clean quit writes
everything first, waiting at most 1 s. A crash loses at most the last moment of
changes, never part of one call. A disk write that fails later is retried and reported
on standard error, never to JS. `dekto dev` keeps a store of its own, apart from the
installed app's. [storage.md](storage.md) has where the store lives, its file format and
what survives a crash.

A refused call changes nothing. `Storage` throws, and `AsyncStorage` rejects with, an
`Error` (the `StorageError` type) whose own enumerable `code` is
([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `invalid_argument`: a key or value that is not a string or holds a lone surrogate,
  or a `multiSet` argument that is not an array of `[key, value]` arrays;
- `too_large`: a key over 1,024 UTF-8 bytes, over 8 MiB of keys and values in one
  call, or more than 65,536 keys in one call;
- `storage_full`: the call would take the store past 8 MiB (each entry's key and value
  bytes plus 64) or 65,536 keys;
- `reentrant` or `stopped`, host states a running app does not meet;
- `unavailable`: the runner is older than host interface 7, so it has no storage.

## Open and save dialogs

```tsx
import { useState } from "react";
import {
  type FileHandle,
  Files,
  TextInput,
  useDialogs,
  useMenuBar,
} from "@dekto/core";

function Editor() {
  const dialogs = useDialogs();
  const [text, setText] = useState("");
  const [file, setFile] = useState<FileHandle | null>(null);

  async function open() {
    const picked = await dialogs.open({ types: ["txt", "md"], writable: true });
    const first = picked?.[0];
    if (!first) return; // cancelled
    setText(await Files.readText(first.handle));
    setFile(first.handle);
  }

  async function save(saveAs: boolean) {
    let target = saveAs ? null : file;
    if (target === null) {
      const chosen = await dialogs.save({
        defaultName: "Untitled.txt",
        types: ["txt"],
      });
      if (!chosen) return;
      target = chosen.handle;
      setFile(target);
    }
    await Files.writeText(target, text);
  }

  useMenuBar({
    menus: [
      {
        label: "File",
        items: [
          { label: "Open…", shortcut: "cmd+o", onSelect: open },
          { label: "Save", shortcut: "cmd+s", onSelect: () => save(false) },
          {
            label: "Save As…",
            shortcut: "cmd+shift+s",
            onSelect: () => save(true),
          },
        ],
      },
      "edit",
      "window",
    ],
  });
  return <TextInput multiline value={text} onChangeText={setText} />;
}
```

`useDialogs()` returns the dialogs of the window the calling component renders in, and
`Dialogs` those of the main window (both need host interface 9). `open` shows the macOS
Open panel and `save` the Save panel, as a sheet on that window. A result is a handle and
a name, never a path, and the app reads and writes it with [Files](#files). An app that
imports none of `Dialogs`, `useDialogs` and `Files` pays nothing for them in its bundle.

The gallery's card 49, Files (`examples/gallery/src/cards/files.tsx`), opens a text file
and shows its first lines, opens several images and shows them by handle, saves a note
with Save As and again with Save again (reading each write back), lists a picked
folder's images, opens a second window whose panels sheet on it through `useDialogs`,
and shows `cancelled`, `busy` and every other code it gets. It asks for nothing until
you press a button.

| Call                                                     | What it does                                                                                                                                                                              |
| -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `open(options?): Promise<readonly PickedFile[] \| null>` | Shows the Open panel. Resolves what the person chose, in the panel's order (one entry unless `multiple`, at most 256), or `null` when they cancel (Cancel or Escape).                     |
| `save(options?): Promise<SaveTarget \| null>`            | Shows the Save panel. Resolves where to save, or `null` when they cancel. It writes nothing: the file changes only when the app writes the target with `Files.writeText` or `writeBytes`. |

`OpenOptions`, every field optional:

| Option        | Default | Meaning                                                                                                                              |
| ------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `files`       | `true`  | Files can be chosen. `files` and `folders` cannot both be false.                                                                     |
| `folders`     | `false` | Folders can be chosen; `Files.list` lists a chosen folder.                                                                           |
| `multiple`    | `false` | Several can be chosen at once.                                                                                                       |
| `types`       | `[]`    | File extensions that can be chosen, such as `["png", "jpg"]` ([below](#how-dialog-types-are-spelled)). Empty: any file.              |
| `message`     | none    | Text above the file list, at most 4,096 UTF-8 bytes.                                                                                 |
| `buttonLabel` | none    | The default button's label, such as `"Import"`: 1 to 256 bytes, no line break.                                                       |
| `writable`    | `false` | Also lets `Files.writeText` and `writeBytes` replace the chosen files, and the files of a chosen folder. The panel does not show it. |

`SaveOptions`, every field optional:

| Option                   | Meaning                                                                                                                                          |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `defaultName`            | The name filled in, such as `"Untitled.txt"`: 1 to 255 bytes, without `/` or NUL, not starting with `.`.                                         |
| `types`                  | Extensions the saved name may have. The panel adds the first to a name typed without one, and the person cannot choose another. Empty: any name. |
| `message`, `buttonLabel` | As for `open`.                                                                                                                                   |

A `PickedFile` is `{ handle, name, kind, path }`: `handle` is a `FileHandle`, `name` the
basename (invalid UTF-8 in it shows as U+FFFD), `kind` `"file"` or `"directory"`. A
`SaveTarget` is `{ handle, name, path }`. `path` is always `null` in this version: only
the native `reveal_picked_paths` grant fills it, and no runner sets it
([Native packager policy](#native-packager-policy)). An alias the person chooses opens its
target, as in Finder, and a document package chosen as a file stays a file.

The options object is read once, and a field whose value is `undefined` counts as absent.
An option the dialog does not take (a typo, a symbol or non-enumerable key, `multiple` on
`save`) rejects `invalid_argument` before anything is shown; so do options that are not an
object.

### How dialog types are spelled

`types` holds file extensions, not Uniform Type Identifiers: `"png"`, not `"public.png"`.
Each is 1 to 32 ASCII letters, digits, `_`, `+` and `-`, starting with a letter or a
digit, and matching ignores case; at most 64. A type written with its dot is refused with
the fix in its message: `Dialogs.open: write "png", not ".png"`. macOS maps an extension it
does not know, such as `"myformat"`, to a type of its own, which is expected to filter as
well: on screen, `types: ["dekto"]` lets only a `.dekto` file be chosen.

### Which window a dialog shows on

- `useDialogs()` inside a `<Window>` shows its panels on that window, and outside any
  `<Window>` on the main window, where it returns the `Dialogs` object itself. The object
  is the same for every component of a window and across renders, so it is safe in effect
  dependency lists.
- `Dialogs` shows its panels on the main window, wherever it is called, code outside
  components included.
- A `<Window>` has no native window before the commit that opens it, so its dialogs called
  from its first render reject `invalid_root` ("Dialogs: the window is not open yet; call
  from an event"). Call them from an event handler or an effect; the layout and passive
  effects of the window's content already find it open.
- A request reaches native only after every commit the app made before it.
- In a [menu-bar app](#menu-bar-apps) a panel on the hidden main window shows that window and
  brings the app to the front first.
- If the window closes while its panel is up, because the app unmounts the `<Window>` or
  quits, the panel ends and the call rejects `window_closed`. The person cannot close a
  window while its panel is up.
- A `dekto dev` reload or an applied update ends a panel that is up; the session that
  asked never gets an answer.

### One dialog at a time

- One `open` or `save` per session at a time, from the call until JS takes its result. A
  second call meanwhile rejects `busy`; there is no queue.
- An alert, the About box and a panel exclude each other: while an alert or About is up a
  dialog rejects `busy`, and while a panel is up an alert is refused `submission` and
  About does nothing.
- While a panel is up, the Edit menu items and Close Window are withdrawn in every window
  of the app.
- A `Sheet` or `Modal` does not block a panel: macOS draws the panel above the window's
  content.
- There is no rate limit: each panel waits for the person to dismiss it.

### Dialog errors

Every refusal is a rejection, never a synchronous throw, with an `Error` whose own
enumerable `code` is ([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `invalid_argument` (a `TypeError` when the facade refuses it): options that are not an
  object, an unknown option, a type written with its dot, `files` and `folders` both false,
  a value of the wrong type, or a character a field does not allow;
- `too_large`: a text over its limit above, more than 64 types, or a type over 32 bytes;
- `busy`: another dialog of this session, an alert or the About box is up;
- `invalid_root`: a `<Window>`'s dialogs before the window opened, or `Dialogs` with no
  startup window;
- `window_closed`: the window closed, or the app quit, while the panel was up, or the
  window was already closed;
- `permission_denied`: the native launcher turned the `file_dialogs` grant off;
- `unavailable`: the runner is older than host interface 9, the platform shows no panels
  (any but macOS), or macOS gave no panel or a choice the session cannot hold;
- `stopped`, `not_ready`, `reentrant`, `token_exhausted` and `submission`: host states a
  running app does not meet.

## Files

```ts
import { Files } from "@dekto/core";

const text = await Files.readText(picked.handle);
await Files.writeText(target.handle, text.toUpperCase());
const { entries, total } = await Files.list(folder.handle);
```

`Files` reads and replaces the files that handles name, and lists the folders they name
(needs host interface 9). A handle comes from `Dialogs.open`, `Dialogs.save`, a file drop
(`onFileDrop`'s `files[i].handle`) or `Files.list`. All of them have the type
`FileHandle`, which a plain number does not type-check as, and `Image source={{ dropped:
handle }}` shows any of them that can be read: a picked or listed image as well as a
dropped one.

| Call                                       | What it does                                                                                                                                    |
| ------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `readText(handle): Promise<string>`        | The whole file, decoded as strict UTF-8. Bytes that are not UTF-8 reject `invalid_utf8`; a byte order mark stays as U+FEFF; line ends are kept. |
| `readBytes(handle): Promise<Uint8Array>`   | The whole file's bytes.                                                                                                                         |
| `writeText(handle, text): Promise<void>`   | Replaces the whole file with `text` as UTF-8 ([writing](#writing-a-file)).                                                                      |
| `writeBytes(handle, bytes): Promise<void>` | Replaces the whole file with `bytes`, copied when the call is made, so a later change to the array does not reach the file.                     |
| `list(handle): Promise<FileListing>`       | One level of a folder ([listing](#listing-a-folder)).                                                                                           |

Each call runs on a worker thread of the runner, never on the JS or main thread, so
neither the window nor the app's JavaScript waits on the disk.

### Handles and rights

A handle carries the rights its origin gives:

| Where it came from       | Rights                                                 |
| ------------------------ | ------------------------------------------------------ |
| A dropped file           | read                                                   |
| `Dialogs.open`, a file   | read, and write when the request said `writable: true` |
| `Dialogs.open`, a folder | list                                                   |
| `Files.list`, a file     | read, and write when the folder was picked writable    |
| `Files.list`, a folder   | list; its own entries write when the first folder did  |
| `Dialogs.save`           | write, and read once a write to it succeeded           |

A call the handle's rights do not allow rejects `permission_denied`: reading a save target
before writing it, writing a dropped file or a pick made without `writable`, listing a save
target. Reading or writing a folder, or listing a file, rejects `not_a_file`; so does
listing a dropped folder, since a drop gives a read right only. An unknown handle, or one
that is gone, rejects `not_found`.

Handles last as long as the session that issued them. A `dekto dev` reload, an applied
update or the error screen's restart starts with none, and nothing carries over to the
next launch. A session holds at most 4,096 handles, shared by drops, picks, save targets
and listings; past that, the oldest groups go whole (one drop, one pick, one save target,
one listing), and their handles reject `not_found`. A handle number is never reused within
a session.

### Reading a file

A read takes the whole file, at most 16 MiB (16,777,216 bytes). A larger file rejects
`too_large` before anything is read, and so does one that grows past it during the read.
A handle that names a symlink reads the file it points to at the time of the call; a
folder, a FIFO, a socket or a device rejects `not_a_file`, and a file that is gone
`not_found`.

### Writing a file

A write replaces the whole file atomically: the bytes go to a hidden temporary beside it,
`.<name>.dekto-<16 hex digits>`, which is flushed to storage and renamed over the name, and
then the folder is flushed. Another program reading the file sees the old content or the
new, never a mix. A failed write leaves the old file as it was and removes the temporary.
If the app is killed mid-write, the temporary can stay beside the file; it is safe to
delete.

The replaced file keeps its permission bits (read, write and execute for owner, group and
others). It does not keep set-user-ID, set-group-ID or sticky bits, its owner (the file
becomes the app user's), extended attributes (Finder tags, quarantine) or ACLs. A hard
link to the old file keeps the old content. A new file gets the usual mode, 0o666 less the
umask.

The old file's own read-only flag does not stop a write: only the folder's permission
counts, as for any app that saves by renaming. A file whose name is longer than 231 bytes
gets a temporary whose name part is cut short so it fits the 255-byte name limit.

- A write never follows the file's own name. If a folder, a symlink, a FIFO, a socket or a
  device is at the name, the write rejects `not_a_file` before anything is written. That
  holds for a writable pick too: a picked symlink reads, but writing it rejects
  `not_a_file`.
- A write is at most 16 MiB; `writeText` counts the text's UTF-8 bytes, and text with a
  lone surrogate rejects `invalid_argument`.
- A write whose folder is gone rejects `not_found`. A file whose name is not valid UTF-8
  can be read but not written: it rejects `io_failed`.
- If flushing the folder fails after the rename, the write rejects `io_failed`, but the
  file already holds the new bytes, and a save target becomes readable anyway.
- At quit, a write still running gets at most 1 s; after that the process ends without it,
  the file keeps its old content and the temporary can stay.

### Listing a folder

`Files.list` resolves `{ entries, total }`, a `FileListing`. It is one level of the folder,
with no recursion: `entries` holds at most 1,024 (`PickedFile`s, each with a new handle),
those whose names come first in byte order (UTF-8 bytes, so `"B"` before `"a"` before
`"é"`, and `.hidden` first), in that order. `total` counts every regular file and folder
in it, so `total > entries.length` means the listing was cut.

- Hidden (dot) entries are included. Symlinks and special files (FIFOs, sockets, devices)
  are left out and not counted, even a symlink to a file inside the folder.
- A listed file reads and a listed folder lists, and both write when the picked folder was
  `writable: true`, at every level.
- A listing's handles are one group of the session's 4,096. Listing the same folder again
  makes new handles each time, and a listing can evict the oldest groups, the listed
  folder's own pick included: after a pick, the fourth listing of 1,024 entries evicts it,
  and listing it again rejects `not_found`.
- A picked symlink to a folder lists the folder it points to.
- A save target rejects `permission_denied`; a file, or a folder since replaced by a file
  or a special file, `not_a_file`; a folder that is gone `not_found`; an unreadable folder
  `io_failed (permission denied)`.

### File errors

Every `Files` method returns a Promise and never throws synchronously; each refusal
rejects with an `Error` whose own enumerable `code` is
([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `not_found`, `not_a_file`, `permission_denied`, `too_large` and `invalid_utf8`: above.
  `permission_denied` comes only from the handle's rights;
- `io_failed`: any other OS error, such as a disk that is full or a folder the app user
  cannot read. The message names the error's kind, for example `host API: io_failed (no
  storage space)`, never the path. It also covers a native answer that was lost;
- `busy`: 8 calls of this session are in flight (a call is in flight until JS takes its
  result);
- `invalid_argument`: a handle that is not a whole number from 1 to 2^32 - 1, text with a
  lone surrogate, or bytes that are not a `Uint8Array`;
- `unavailable`: the runner is older than host interface 9, or has no file access on this
  platform;
- `stopped`: the session stopped, was replaced, or the app is quitting;
- `not_ready`, `reentrant` and `token_exhausted`: host states a running app does not meet.

**Seen on screen.** The file work is tested against real files in temporary folders, and the
rights, limits and errors above with it. A pick reaches `Files` only through a real panel:
open and save panels on the main window and on a `<Window>`, a second panel refused as
`busy`, Cancel and Escape, the Replace question, a quit, a reload and an unmount with a
panel up have been run on screen in the gallery's Files card.

## Notifications

```tsx
import { useState } from "react";
import { Notifications, useNotificationResponse } from "@dekto/core";

function Inbox({ chats }: { chats: Chat[] }) {
  const [open, setOpen] = useState<string | null>(null);
  // In the root component, so clicks reach the app from its first commit on.
  useNotificationResponse(({ data }) => {
    if (data !== null && chats.some((chat) => chat.id === data)) setOpen(data);
  });
  // …
}

async function announce(message: Message) {
  let permission = await Notifications.getPermission();
  if (permission === "undetermined")
    permission = await Notifications.requestPermission();
  if (permission !== "granted") return; // "denied", or "unavailable" on a bare runner
  await Notifications.post({
    id: `chat-${message.chatId}`, // one notification per chat, replaced by the newest
    title: message.from,
    body: message.text,
    data: message.chatId,
    sound: true,
  });
}
```

`Notifications` posts macOS notifications for the whole app and hears the clicks on them
(needs host interface 9). Notifications belong to the app, not to a window: a call names
no window, and a click goes to whatever session runs when it comes. An app that imports
neither name pays nothing for them in its bundle.

The gallery's card 47, Notifications (`examples/gallery/src/cards/notifications.tsx`),
reads the permission without asking, asks for it with Request permission, posts with
Post, replaces one notification with each Post replace, and shows the last post's id,
the last click's id and data, and the last error code. Nothing is asked until you press
Request permission; a bare runner shows `unavailable`.

| Call                                                                 | What it does                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Notifications.getPermission(): Promise<NotificationPermission>`     | The permission, without a prompt. Where notifications cannot work it resolves `"unavailable"` instead of rejecting, so it is the feature check an app runs before it offers a "Notify me" switch. Other refusals (`rate_limited`, `busy`, …) reject.                                                                                                              |
| `Notifications.requestPermission(): Promise<NotificationPermission>` | Asks macOS for permission to show alerts and play sounds, and resolves the permission once the request is answered. macOS is expected to show its prompt only while the permission is `"undetermined"`. Rejects `unavailable` where notifications cannot work.                                                                                                    |
| `Notifications.post(content): Promise<string>`                       | Posts a notification and resolves its id once macOS accepted it. Never prompts: it rejects `not_allowed` unless the permission is `"granted"`.                                                                                                                                                                                                                    |
| `Notifications.addResponseListener(listener): { remove(): void }`    | Calls `listener({ id, data })` for each later click on one of this app's notifications, whichever session posted it, after the listeners added before it. Each call adds a separate subscription; `remove()` is idempotent. A listener that is not a function throws `invalid_argument` (a `TypeError`). On a runner without notifications it subscribes nothing. |
| `useNotificationResponse(handler)`                                   | The same while the component is mounted. The latest handler is called, so a new handler each render subscribes nothing new.                                                                                                                                                                                                                                       |

`NotificationPermission` is `"granted"` (provisional and ephemeral permission count as
granted), `"denied"` (refused, or turned off in System Settings), `"undetermined"`
(nobody has asked yet) or `"unavailable"`.

`NotificationContent` is `{ title, subtitle?, body?, id?, data?, sound? }`:

- `title` is required and not empty.
- Posting again with the same `id` asks macOS to replace the earlier notification.
  Without an `id`, native makes a new one (a UUID), so a new notification never replaces
  one left from an earlier run.
- `data` is one string that comes back with the click. Native keeps it in the
  notification's user info, so a click after a reload, an update or a relaunch still carries
  it. Apps that need structure use `JSON.stringify`.
- `sound: true` asks for the default notification sound.
- A field whose value is `undefined` is left out. Any other key, a typo, a symbol or a
  non-enumerable key included, rejects `invalid_argument` before anything is sent.
- Native checks every type, size and character: title and subtitle at most 1,024 UTF-8
  bytes, body and data at most 4,096, id 1 to 256. NUL is refused in every field; other C0
  controls are refused in the title, subtitle and id, and in the body except line feed
  and tab. Over a
  cap is `too_large`; any other rule is `invalid_argument`.

### Clicks

- A click changes no window. JS decides what to show, for example by opening a `<Window>`.
- The first `Notifications` call of the launch, or the first response listener (the
  hook's first mount included), installs the app's notification centre, which is what
  lets clicks reach the app. Until one of them runs, a click on a notification left from
  an earlier launch is lost. An app that cares adds its listener in its root component.
- The click that launched the app is not delivered: the app starts as it always does.
- Clicks follow the running session: a click on a notification posted before a
  `dekto dev` reload or an update apply reaches the session that runs now. Expect ids
  this session never posted; `data` is how the app recognises them.
- A listener that throws is reported (`console.error("Dekto Notifications listener
  failed", …)`), and the others still run.
- If installing fails for a reason other than `unavailable` (for example `not_ready`,
  when a listener is added at the bundle's top level before the first render), the
  facade reports it with `console.error("Dekto Notifications listen failed", …)` and the
  next listener added asks again.

### Where notifications work

macOS gives notifications only to a process inside a `.app` with a bundle identifier.
Outside one, touching the notification system would end the process, so Dekto checks
first and answers `unavailable` without touching it
([NTF-1](decisions/NTF-1.md)).

| How the app runs                                                | Notifications                                                                                                                                                                                                                                                                                                   |
| --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A bare runner: `dekto-runner bundle.js`, `pnpm gallery`, a test | `unavailable`, and the runner prints one `[notifications]` line on stderr, the first time a call is answered so ([host.md](host.md#notifications-host-interface-9))                                                                                                                                             |
| `dekto dev` with `"dekto".app`, on macOS                        | The runner runs as `<Name> Dev.app`, id `<app id>.dev`, so Dekto uses the notification centre, under a permission of its own apart from the packaged app's ([dev.md](dev.md#notifications-under-dekto-dev)). When the run quits, the runner asks macOS to remove every delivered notification of `<app id>.dev` |
| `dekto dev` without `"dekto".app`                               | `unavailable`, as a bare runner                                                                                                                                                                                                                                                                                 |
| A packaged app (`dekto package`), ad hoc or Developer ID signed | Inside `<Name>.app`, id `"dekto".app`, so Dekto uses the notification centre ([packaging.md](packaging.md#notifications))                                                                                                                                                                                       |
| An app's own runner (`"dekto".native`)                          | As the rows above, by how it was started                                                                                                                                                                                                                                                                        |
| Any platform but macOS                                          | `unavailable`                                                                                                                                                                                                                                                                                                   |

**Not verified.** Nobody has yet watched notifications on screen. Dekto's side is tested:
a real bare runner answers `unavailable` and goes on, and what a packaged app's runner
asks of macOS's notification centre is tested against a stand-in for it. What macOS does with those requests is expected, not checked: the
prompt, the banner with the app's name and icon, the sound, replacing a notification by
id, bringing the app forward on a click, and above all whether macOS lets an ad hoc
signed app, or the unsigned dev app, ask for permission and post. If macOS refuses one,
Dekto turns that into `requestPermission` rejecting `notification_failed`, or `post`
rejecting `not_allowed`.

### Limits and errors

Every `Notifications` method but `addResponseListener` returns a Promise and never
throws synchronously; each refusal rejects with a `NotificationError` (`code: HostApiErrorCode`)
([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `unavailable`: notifications cannot work here (above), the native policy turned them
  off, or the runner is older than host interface 9. `getPermission` resolves
  `"unavailable"` instead.
- `not_allowed`: a post while the permission is not `"granted"`, or macOS refused this
  app.
- `notification_failed`: macOS refused an allowed call for another reason, or native
  lost the call's answer. The error does not say which macOS error it was.
- `invalid_argument`, `too_large`: the content, above.
- `busy`: 8 calls of this session are in flight (a call is in flight until JS takes its
  answer), or too many answers wait for the main thread.
- `rate_limited`: posts take one token from a bucket of 10 that refills one every 3 s;
  `getPermission` and `requestPermission` share a bucket of 2 that refills 10 a second.
  Both buckets are the process's, so a reload or an update apply does not refill them.
- `not_ready`, `reentrant`, `stopped`, `token_exhausted`, `submission` and
  `window_closed`: host states a running app does not meet.

Nothing here stops the app, and an uncaught rejection is reported as any other is.

## Networking

```ts
const response = await fetch("https://api.example.com/items?page=1", {
  headers: { accept: "application/json" },
  signal: AbortSignal.timeout(10_000),
});
if (!response.ok) throw new Error(`HTTP ${response.status}`);
const items: unknown = await response.json();
```

`fetch`, `Headers`, `Request`, `Response`, `AbortController`, `AbortSignal`, `Event`,
`EventTarget`, `URL`, `URLSearchParams`, `TextEncoder` and `TextDecoder` are globals
(needs host interface 7), as in a browser, and `atob`, `btoa` and `DOMException` come
with the engine. `ReadableStream`, `WritableStream`, `TransformStream`, `TextDecoderStream`,
`TextEncoderStream`, `Blob`, `File` and `FormData` are globals too (needs host interface 10).
Nothing is imported and an app's bundle pays nothing for them, so a library that calls the
global `fetch` works unchanged. Each class's exact behaviour is in
[host.md](host.md#web-globals-host-interface-7). `fetch` needs no window and no first
render: a bundle may start requests at module top level. A status outside 200–299
resolves, as in a browser; only a failure rejects.

The gallery's card 44, Network (`examples/gallery/src/cards/network.tsx`), fetches a URL
you type. Fetch shows the status, header and byte counts and the body's start; Stream shows
the byte count and the latest text while the body arrives. Cancel stops either with an
`AbortController`. The card fetches nothing until you press a button.

### Streaming a reply

```ts
async function readReply(
  url: string,
  signal: AbortSignal,
  show: (text: string) => void,
): Promise<void> {
  const response = await fetch(url, { signal });
  if (!response.ok)
    throw new Error(`HTTP ${response.status}: ${await response.text()}`);
  if (response.body === null) return;
  const decoder = new TextDecoder();
  for await (const chunk of response.body)
    show(decoder.decode(chunk, { stream: true }));
  show(decoder.decode());
}
```

`fetch` resolves once the response's headers have arrived, and `response.body` gives the rest
as it comes (needs host interface 10). A chunk is a `Uint8Array` of whatever was there, so
where it ends means nothing: it can cut a character or a line in two. With `stream: true`
the decoder keeps a cut character for the next chunk.
`response.body.pipeThrough(new TextDecoderStream())` gives the same text.

To show the reply as it grows, keep the whole text so far in state and render it as the one
child of a `Text`. Dekto sends native only what was added at the end, so you need not split the
reply to save messages. A mark such as "▍" after the text belongs in a nested `Text` of its own:
in the same string it makes every update a whole text. In a `selectable` `Text`, what the person
selected stays selected while more arrives after it. Native lays the paragraph out again for each
piece, so for a very long reply one `Text` per paragraph is cheaper to draw.

**Server-Sent Events.** Many AI services send a reply as a `text/event-stream`. This gives
the data of each event:

```ts
async function* serverSentEvents(response: Response): AsyncGenerator<string> {
  const decoder = new TextDecoder();
  let rest = "";
  let data: string[] = [];
  for await (const chunk of response.body ?? []) {
    const lines = (rest + decoder.decode(chunk, { stream: true })).split("\n");
    rest = lines.pop() ?? "";
    for (const ended of lines) {
      const line = ended.endsWith("\r") ? ended.slice(0, -1) : ended;
      if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
      if (line !== "") continue;
      if (data.length > 0) yield data.join("\n");
      data = [];
    }
  }
}
```

It takes events cut anywhere, lines that end in LF or CRLF, and several `data:` lines in one
event, which it joins with a line break. It leaves out comments and the fields `event`, `id`
and `retry`, and an event that the body's end cuts off, as the standard says. It does not
reconnect. It does not take a lone CR as the end of a line, or a `data` line without a colon.

```ts
async function ask(
  question: string,
  signal: AbortSignal,
  show: (data: string) => void,
): Promise<void> {
  const response = await fetch("https://api.example.com/v1/chat", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ question, stream: true }),
    signal,
  });
  if (!response.ok)
    throw new Error(`HTTP ${response.status}: ${await response.text()}`);
  for await (const data of serverSentEvents(response)) {
    if (data === "[DONE]") break;
    show(data);
  }
}
```

A connection that breaks in the middle rejects the read with `code: "connect"`, as one that was
never made rejects `fetch`; a malformed response is `protocol` ([Errors](#errors)). The message
says which of the two it was, and so does where it failed: once `fetch` has resolved, the
connection had been made. `examples/chat` is a whole app around these two functions, with
Stop and Retry.

**With a client library.** `openai`, `@anthropic-ai/sdk` and `ai` (with `@ai-sdk/openai` and
`@ai-sdk/anthropic`) stream a reply, stop when you leave the loop or abort, and retry after a 429
or a lost connection, as they do in Node (run with versions 7.74, 1.21 and 7.1 against a local
server). `openai` and `@anthropic-ai/sdk` bundle as they are. `ai` brings `@vercel/oidc`, which needs
Node's modules and which an app does not need. Put one of your own in its place, with pnpm in
`pnpm-workspace.yaml`:

```yaml
overrides:
  "@vercel/oidc": link:./stubs/vercel-oidc
```

That directory has a `package.json` with `"name": "@vercel/oidc"`, a `version`, `"type": "module"` and
`"exports": "./index.js"`, and an `index.js`:

```js
// stubs/vercel-oidc/index.js
export const getContext = () => ({});
export const getVercelOidcToken = async () => {
  throw new Error("this app does not run on Vercel");
};
```

Give `ai` a provider's model, as `createOpenAI({ apiKey })("<model>")` makes one; a model's bare
name goes to Vercel's gateway. Anyone who has the app can read an API key in its bundle, so ask
for the [user's own](#password-and-key-fields) or send the requests through a server of yours.

**Stopping it.** Give `fetch` the signal of an `AbortController` and call `abort()` from your
Stop button: the read that waits rejects with `signal.reason` and the connection closes.
Leaving the loop early, as `break` does, closes it too, and so does `response.body.cancel()`.

- Do not use `AbortSignal.timeout(ms)` for a long reply. It covers the body as well, so a
  limit of ten seconds cuts off a reply that takes eleven to arrive. To bound only the wait
  for the headers, abort a controller from a timer and clear the timer once `fetch` has
  resolved.
- A failure after the headers rejects the read and not `fetch`, so put both in one `try`.

**Read or cancel every body.** A response counts as one of the 256 requests in flight until
its body has ended or was let go of.

- A response your code drops is cancelled at once if nothing looked at its `body`. Once
  something did, or cloned it before the body had arrived, that can wait for a garbage
  collection. Call `response.body?.cancel()` when you stop early outside a loop.
- `response.clone()` and `body.tee()` give two readers of one body. What one has read and the
  other has not stays in memory, without a limit of its own. Read both at about the same
  pace, or cancel the one you do not need, without waiting for it: that `cancel()` resolves
  only once both are cancelled or the body has ended. The request is cancelled once both are.
- If you only want `text()` or `json()`, look at `response.ok` and not at
  `response.body === null`. The first look at `body` loads the stream code, about 105 KB of
  JavaScript heap that such an app otherwise never pays for.

**Limits.** A streamed reply has no size limit and no deadline. It fails with `timeout` after
300 s in which no byte came from the server and your code took none. Before the headers have
arrived, 60 s of silence are enough ([Limits](#limits)).

**TypeScript.** `for await` over a stream needs `DOM.AsyncIterable` beside `DOM`. A
tsconfig.json without `lib` has both if its `target` is ES2018 or later. One with `lib` has
to name both, as in `"lib": ["ES2022", "DOM", "DOM.AsyncIterable"]`; without the second the
compiler says that `ReadableStream` "must have a '[Symbol.asyncIterator]()' method"
(TypeScript 5.9).

### Uploading a file

```ts
import { Dialogs, Files } from "@dekto/core";

async function upload(): Promise<void> {
  const [picked] = (await Dialogs.open({ types: ["pdf"] })) ?? [];
  if (picked === undefined) return;
  const bytes = await Files.readBytes(picked.handle);
  const form = new FormData();
  form.append("purpose", "assistants");
  const type = "application/pdf";
  form.append("file", new File([bytes], picked.name, { type }));
  const response = await fetch("https://api.example.com/v1/files", {
    method: "POST",
    body: form,
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
}
```

`Blob`, `File` and `FormData` are globals (needs host interface 10), as in a browser.

- **A form is sent as `multipart/form-data`.** Do not set `Content-Type` yourself: the header
  that `fetch` sets names the boundary between the parts, and a server cannot read the form
  without it.
- **A Blob is sent as its bytes**, with its `type` as the `Content-Type` if it has one.
- **A file from disk** is what `Files.readBytes` gives, for a handle from a dialog, a file drop
  or `Files.list` ([Files](#files)). Give `File` the name, because the handle has no bytes or
  name of its own, and the `type`, because Dekto does not guess it: without one, a form says
  `application/octet-stream`.
- **All of it is in memory.** A Blob holds its bytes in the JavaScript heap, not on disk, and
  a body is copied when the request is made. A body is at most 16 MiB
  ([Limits](#limits)), the parts' headers included. A larger one is a `too_large` error before
  anything is copied or sent. There is no upload progress.
- **A slice costs nothing.** `blob.slice()`, `new File([blob], name)` and `structuredClone(blob)`
  share the bytes of `blob`. A `new Blob` of several parts copies them all, so collect the parts
  in an array and make one Blob at the end, not one for each part.
- **A Blob in other places.** `response.blob()` gives one. `Files.writeBytes(target.handle, await
  blob.bytes())` writes one to disk. `Image` does not show one, and there is no
  `URL.createObjectURL` and no `FileReader`: use `blob.text()`, `blob.bytes()`,
  `blob.arrayBuffer()` or `blob.stream()`.

### Where requests may go

- `https://` to any host.
- `http://` only to this machine, written as `localhost`, an IPv4 address in 127.0.0.0/8
  (`127.1` reads as `127.0.0.1`) or `[::1]`, on any port. That covers a local dev server.
  A name that merely resolves to loopback does not count, nor do `localhost.` with a
  trailing dot, `[::ffff:127.0.0.1]` or `0.0.0.0`. Nothing goes over the network in
  clear text.
- Every other scheme (`file:`, `data:`, `blob:`, `ftp:`, `ws:`, custom ones) is
  refused.

A refused URL rejects with `code: "denied"` before anything connects. A URL with a user
name or password is a `TypeError` when the `Request` is made; credentials go in headers.
There is no allowlist and no setting that widens or narrows this. No port is refused.

### Redirects

With `redirect: "follow"`, the default, the runner follows 301, 302, 303, 307 and 308
when the response has a `Location`, at most 20 times; the 21st redirect fails `redirect`
and is never requested. 300, 304, 305, 306 and a redirect without `Location` resolve as
the response itself. Every target is checked against the rules above before it is
requested, so a `Location` with a user name or password is `denied`.

- A redirect never moves a request onto this machine from elsewhere: a target on this
  machine (`localhost` or a name under it, 127.0.0.0/8, `0.0.0.0` or `[::1]`, however
  spelled, over http or https, on any port) is `denied` unless the URL that redirected
  was on this machine too. A public name that resolves to loopback is not caught, since
  no name is resolved before the request.
- 301 and 302 after a POST, and 303 after anything but GET or HEAD, continue as a GET
  without a body, and `content-encoding`, `content-language`, `content-location` and
  `content-type` go with the body. 307 and 308 resend the method and body.
- A hop to another origin (scheme, host or port) drops `authorization`, `cookie` and
  `proxy-authorization` for the rest of the chain, even back on the first origin.
- More than one `Location`, or one that does not parse, is `protocol`; a target over
  32,768 bytes is `too_large`.
- `redirect: "error"` fails `redirect` on any redirect status. `redirect: "manual"`
  resolves with the redirect response itself (its status, `location` header,
  `redirected: false`), as Node and Deno do.

`response.url` is the final URL, without a fragment, and `response.redirected` says
whether a redirect was followed. The fragment is never sent.

### WebSocket

```ts
const socket = new WebSocket("wss://chat.example.com/room");
socket.binaryType = "arraybuffer";
socket.onopen = () => socket.send("hello");
socket.onmessage = (event) => {
  const data: string | ArrayBuffer = event.data;
  console.log(typeof data === "string" ? data : data.byteLength);
};
socket.onerror = (event) => {
  if ("code" in event) console.error(event.code);
};
socket.onclose = (event) => console.log(event.code, event.reason);
```

`WebSocket`, `MessageEvent` and `CloseEvent` are globals (needs host interface 10), as in a
browser. Use a WebSocket when both sides send at any time. For a reply that only comes in,
`fetch` is enough ([Streaming a reply](#streaming-a-reply)).

- **Where it may go.** `wss:` to any host, `ws:` only to this machine, by `fetch`'s rules
  ([Where requests may go](#where-requests-may-go)). `https:` and `http:` mean the same two.
- **Set `binaryType`.** A text message is a string. A binary one is a `Blob` until you set
  `"arraybuffer"`, as the standard says, and most code wants the buffer.
- **`send`** takes a string, an `ArrayBuffer`, a view or a `Blob`, and returns at once. Before
  the `open` event it throws an `InvalidStateError`. Once the socket closes it sends nothing
  and does not throw.
- **`close(code, reason)`** takes 1000 or 3000–4999 and a reason of at most 123 UTF-8 bytes, or
  nothing. What you sent before still goes out first. No `message` event follows.
- **Close what you open.** A socket stays open when no variable holds it any more.
- **Catch what a handler can throw**, such as `JSON.parse` on a message. An uncaught exception
  stops the app, as anywhere else.

The gallery's card 53, WebSocket (`examples/gallery/src/cards/web-socket.tsx`), connects to an
address you type, sends text and shows the last 20 messages and the close code. To have a server
for it, run `node examples/gallery/echo-server.mjs`.

**When it fails.** A URL or a subprotocol that is not valid throws a `SyntaxError` at once. Every
other failure is an `error` event and then a `close` event with code 1006, also when it never
connected. So react to `close`, and read the reason from `error`. Its `code` is one of these, and
its `message` says the same in words, without the URL or a header:

| Code                     | Meaning for a WebSocket                                                                                                                                                |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `connect`                | The host name did not resolve, the connection was refused, or it broke later without a close.                                                                          |
| `timeout`                | Connecting took too long, or the server fell silent or did not answer `close()` ([Limits of a WebSocket](#limits-of-a-websocket)).                                     |
| `tls`, `certificate`     | As for [`fetch`](#errors).                                                                                                                                             |
| `protocol`               | The server did not agree to a WebSocket, or broke its rules. A 401, a 404 and a redirect are this too: the app does not learn the status, and no redirect is followed. |
| `too_large`              | A received message is over 16 MiB, too much waits to be sent, or the headers are over their limit.                                                                     |
| `denied`                 | The URL is not allowed, or has a user name or password.                                                                                                                |
| `busy`                   | The session has its 16 sockets, or the app is quitting.                                                                                                                |
| `stopped`                | Your code called `close()` before the socket was open.                                                                                                                 |
| `crashed`, `unavailable` | The runner's client failed, or the runner has none.                                                                                                                    |

A `close` event with another code is the server's, with `wasClean` true. 1005 says that the
server gave none.

**Headers and subprotocols.** A browser cannot send a header with a WebSocket. In Dekto the second
argument can be an object with both:

```ts
function openRoom(token: string): WebSocket {
  const init = {
    protocols: ["chat.v2", "chat.v1"],
    headers: { authorization: `Bearer ${token}` },
  };
  // The DOM library knows only the standard's second argument, so this needs a cast.
  const socket = new WebSocket(
    "wss://chat.example.com/room",
    init as unknown as string[],
  );
  socket.binaryType = "arraybuffer";
  return socket;
}
```

- Both are optional, and a string or a list of subprotocols works as in a browser. A third
  argument, where React Native takes headers, is ignored.
- Headers follow `fetch`'s rules. `Host`, `Connection`, `Upgrade` and every `Sec-WebSocket-…`
  name are left out without an error. No `Origin` and no cookies are sent unless you set them.
- If you offer subprotocols, the server has to choose one of them, which is then
  `socket.protocol`. A server that names none, or sends its choice twice, fails the socket with
  `protocol`. A Bun server does the second if it sets `Sec-WebSocket-Protocol` in
  `server.upgrade`, because Bun adds its own.

**Reconnecting.** Dekto never reconnects by itself. This keeps a socket open, waits longer after
each failure and gives up after ten in a row:

```ts
const FIRST_DELAY = 1_000;
const LONGEST_DELAY = 30_000;
const MOST_FAILURES = 10;
/** A socket that was open for this long worked, so the count starts again. */
const WORKED_AFTER = 60_000;

function stayConnected(
  url: string,
  receive: (data: string | ArrayBuffer) => void,
  giveUp: () => void,
): () => void {
  let socket: WebSocket | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let failures = 0;
  let stopped = false;
  const connect = () => {
    let openedAt: number | undefined;
    socket = new WebSocket(url);
    socket.binaryType = "arraybuffer";
    socket.onopen = () => {
      openedAt = Date.now();
    };
    socket.onmessage = (event) => receive(event.data);
    socket.onclose = () => {
      if (stopped) return;
      if (openedAt !== undefined && Date.now() - openedAt > WORKED_AFTER)
        failures = 0;
      failures += 1;
      if (failures >= MOST_FAILURES) return giveUp();
      const delay = Math.min(FIRST_DELAY * 2 ** (failures - 1), LONGEST_DELAY);
      // Not all at the same moment after a server's restart.
      timer = setTimeout(connect, delay * (0.5 + Math.random() / 2));
    };
  };
  connect();
  return () => {
    stopped = true;
    clearTimeout(timer);
    socket?.close();
  };
}
```

It returns the function that ends it, so an effect can start it and clean it up:

```tsx
function Room(): ReactNode {
  const [latest, setLatest] = useState("");
  const [offline, setOffline] = useState(false);
  useEffect(
    () =>
      stayConnected(
        "wss://chat.example.com/room",
        (data) => {
          if (typeof data === "string") setLatest(data);
        },
        () => setOffline(true),
      ),
    [],
  );
  return <Text>{offline ? "Offline" : latest}</Text>;
}
```

- The count starts again only after a minute, not at `open`: a server that accepts and then
  closes at once would otherwise be called for ever.
- Stop at once when another try cannot help: for `denied`, or for a close code with which your
  server says that the login has ended.
- A new socket knows nothing of the old one. Ask the server for what you missed.

**A connection that dies.** You need no ping of your own. After 30 s without a byte from the
server Dekto sends a ping, and after 30 s more it fails the socket with `timeout`. A server that
is slowly taking a long message from you is not silent. An idle socket whose server answers stays
open.

**Sleep.** The time that the Mac sleeps does not count as silence. The other end may have given
the connection up meanwhile, so after a wake it can take the whole minute until the `close` event
comes. To know sooner, send a message that your server answers, and call `close()` when no answer
comes. The `close` event then follows after about 5 s.

**Sending a lot.** `bufferedAmount` is the bytes that still wait to be sent. More than 16 MiB of
them, or more than 262,144 messages, fail the socket with `too_large`, and what waited is not
sent. So wait before you send more:

```ts
async function sendAll(
  socket: WebSocket,
  chunks: Iterable<Uint8Array<ArrayBuffer>>,
): Promise<void> {
  for (const chunk of chunks) {
    // This leaves room for a chunk of 15 MiB.
    while (
      socket.readyState === WebSocket.OPEN &&
      socket.bufferedAmount > 1_048_576
    )
      await new Promise((resolve) => setTimeout(resolve, 20));
    if (socket.readyState !== WebSocket.OPEN)
      throw new Error("The socket closed before everything was sent");
    socket.send(chunk);
  }
}
```

**Receiving a lot.** No message is dropped. While your code is busy and 256 messages or 1 MiB wait
for it, Dekto reads no further and the server has to wait. Its pings go unanswered meanwhile, and
a server that expects an answer may close the connection.

**Reloads, updates and quit.** Each closes every socket and tells the server 1001, if that can be
sent at once. The old code sees no `close` event. A save that Fast Refresh applies closes none, so
open a socket in an effect, which cleans up, and not at the top of a module
([Code outside components](dev.md#code-outside-components)).

**Other differences from a browser.** There is no compression, so `extensions` is always `""`. A
relative URL is a `SyntaxError`, because an app has no page. `send` of a message over 16 MiB throws
and the socket goes on. A `MessageEvent` has no `source`, and its `ports` is empty.

**TypeScript.** The DOM library types the standard only: the object with `headers` needs the cast
above, and `"code" in event` is how to read the code of an `error` without one. With `@types/node`
and no DOM library, the object needs no cast.

### Limits of a WebSocket

| Limit                                                | Value                                                                | Past it                                                                  |
| ---------------------------------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| Sockets per session, connecting and closing ones too | 16                                                                   | `busy`                                                                   |
| One message to send                                  | 16 MiB                                                               | `send` throws a `TypeError` with `code: "too_large"`; the socket goes on |
| One received message                                 | 16 MiB                                                               | `too_large`                                                              |
| Waiting to be sent, per socket                       | 16 MiB and 262,144 messages                                          | `too_large`                                                              |
| Received and not yet taken by JavaScript, per socket | 256 messages or 1 MiB                                                | the server waits                                                         |
| Subprotocols                                         | 16 names, 1,024 bytes in all                                         | `SyntaxError`                                                            |
| Close reason                                         | 123 UTF-8 bytes                                                      | `SyntaxError`                                                            |
| URL                                                  | 32,768 UTF-8 bytes                                                   | `SyntaxError`                                                            |
| Headers                                              | 128, and 65,536 bytes of names and values                            | `too_large`                                                              |
| The server's answer                                  | 65,536 bytes and 128 headers                                         | `protocol`                                                               |
| Connecting                                           | 15 s each for the name lookup, the connection, TLS and the agreement | `timeout`                                                                |
| Silence of the server                                | 30 s, then a ping and 30 s more                                      | `timeout`                                                                |
| The server's answer to `close()`                     | 5 s after the last message went out                                  | `timeout`                                                                |

They are Rust constants in `dekto_core::socket` and `dekto_core::http`; the count of 262,144 is
`dekto-net`'s own.

### What differs from a browser

- **A response's body streams, a request's does not.** `response.body` is a `ReadableStream`
  of `Uint8Array` chunks ([Streaming a reply](#streaming-a-reply)), or `null` for a HEAD
  request and for status 204, 205 and 304. `text()`, `json()`, `arrayBuffer()` and `bytes()`
  wait for the rest. Native reads ahead of the app by at most 256 KiB once it streams. A
  request's `body` is always `null`, and a stream as a request body is a `TypeError`.
- **No byte streams.** `getReader({ mode: "byob" })` and a source with `type: "bytes"` are a
  `TypeError`. A stream cannot be transferred, and there is no `textStream()` and no
  `CompressionStream` or `DecompressionStream`.
- **No reading of a form.** `formData()` of a request or a response rejects with `code:
  "unsupported"`. `new FormData()` takes no arguments, since there are no HTML forms.
- **Blobs stay in memory.** There is no `URL.createObjectURL`, `FileReader` or `FileList`, and a
  Blob has no `textStream()`. `text()` takes at most 16 MiB.
- **An unknown object is no body.** One that is not a string, `URLSearchParams`, `Blob`,
  `FormData`, `ArrayBuffer` or view is a `TypeError`, never sent as `"[object Object]"`.
- **No cookie jar.** `Set-Cookie` headers are visible through
  `response.headers.getSetCookie()`; send a `Cookie` header yourself. `credentials`,
  `mode`, `cache` and the other browser options are accepted and ignored.
- **No origin.** There is no CORS, no preflight, no opaque response and no forbidden
  request header. The runner owns `accept-encoding`, `connection`, `content-length`,
  `expect`, `host`, `keep-alive`, `proxy-connection`, `te`, `trailer`,
  `transfer-encoding` and `upgrade`, and drops them if a request sets them.
- **`statusText` is always `""`.** The client does not keep the reason phrase.
- **gzip only.** Every request sends `accept-encoding: gzip`, and a response whose one
  `Content-Encoding` is `gzip` or `x-gzip` is inflated; `content-encoding` and
  `content-length` stay in its headers, as in a browser. Any other encoding (`br`,
  `deflate`, a list) arrives as the server sent it.
- **Default headers.** `user-agent` is `dekto/<version>`, the Dekto release the runner
  was built from (an app's own runner too), which says nothing about the app, the user or
  the machine, and `accept` is `*/*`; a request may set
  either. A POST or PUT without a body sends `content-length: 0`.
- **Header values** may not hold a control character other than tab; native refuses one
  (`invalid_argument`) where browsers refuse only NUL, CR and LF.
- **No proxy** (system or environment) and **HTTP/1.1 only**.
- **No `XMLHttpRequest` or `EventSource`**, so a library that needs one of them does not
  work. Server-Sent Events are read with `fetch`
  ([Streaming a reply](#streaming-a-reply)).

If your TypeScript configuration includes the DOM library, it types members Dekto does
not have: a request's `body` as a stream, `formData()`, the arguments of `new FormData()`,
`URL.createObjectURL`, `FileReader`. They fail at run time as above. It types `Blob`, `File` and
`FormData` as Dekto has them.

### Limits

| Limit                                                      | Value                                                                                  | Past it                      |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------- | ---------------------------- |
| URL                                                        | 32,768 UTF-8 bytes                                                                     | `too_large`                  |
| Method                                                     | 64 bytes                                                                               | `too_large`                  |
| Request headers                                            | 128, and 65,536 bytes of names and values                                              | `too_large`                  |
| Request body                                               | 16 MiB                                                                                 | `too_large`                  |
| Response head                                              | 65,536 bytes and 128 headers                                                           | `protocol`                   |
| Response body read whole, on the wire and after inflation  | 16 MiB; none for a body read through `response.body`                                   | `too_large`                  |
| Requests in flight per session                             | 256, each until its response's body has ended or was let go of                         | `busy`                       |
| Request bodies held per session                            | 32 MiB                                                                                 | `busy`                       |
| Arrived bodies JS has not taken, per session               | 32 MiB                                                                                 | `busy`; queued requests wait |
| Requests running at once, per process                      | 6, all hosts, and up to 32 bodies that wait for JavaScript; the rest queue in order    | they wait                    |
| Redirects                                                  | 20                                                                                     | `redirect`                   |
| Connect                                                    | 15 s per name lookup and per connect with its TLS handshake                            | `timeout`                    |
| Idle                                                       | 60 s between two reads or two writes                                                   | `timeout`                    |
| Deadline                                                   | 300 s from when a worker starts the request, redirects and the last body byte included | `timeout`                    |
| Silence while a body streams, instead of idle and deadline | 300 s in which no byte came from the server and the app took none                      | `timeout`                    |

The limits are Rust constants in `dekto_core::http`, and the six workers are
`dekto_net::MAX_WORKERS`. What fails after the headers rejects `text()` or the stream's
read, not `fetch`, with the same `TypeError` and `code`. Reading a body whole whose
`Content-Length` is over 16 MiB fails at once, and a gzip body fails once it inflates past
16 MiB, so a decompression bomb costs at most 16 MiB; a body whose compressed size is over
16 MiB fails too. The text of a `clone()` and of a `Response` made from a stream has the
same 16 MiB limit. A connection that ends before the body's `Content-Length` or last chunk
is `connect`, whether the server closed it or it was lost. A body that
streams may go on for as long as it likes. One that is still coming and that the app
neither reads nor drops is `timeout` at the 300 s deadline, or after 300 s of silence once
16 MiB of it wait. Before the head has arrived the deadline bounds each step by itself
(sending the request, receiving the head), so a server slow at several of them can hold a
request longer than 300 s. Time spent waiting for one of the six workers does not count
towards the deadline: for a bound on the whole call, pass `AbortSignal.timeout(ms)` as the
`signal`.

### Abort

With an aborted `signal`, `fetch` rejects with `signal.reason` and sends nothing. Aborting
a request in flight rejects its promise with `signal.reason` at once, inside `abort()`. The
signal covers the body too: until that has ended, aborting rejects a waiting `text()` or
read with `signal.reason` and fails every later one, so `AbortSignal.timeout(ms)` bounds
the whole call. Once the body has arrived, aborting changes nothing. A queued request then
never reaches the server; a running one has its connection closed, unless it is still
looking up the host name or connecting, which ends within the 15 s connect limit. A POST
the server already received may have had its effect: the app cannot learn the outcome.

### Certificates

HTTPS certificates are verified by macOS against the system's trust settings, so a root
the user or an administrator installed (an enterprise CA, a TLS-inspecting proxy's root)
is trusted. On a network that inspects TLS, a `certificate` error can come
from that inspection. Updates do not use these roots: an update source is checked against
Mozilla's roots and every package by its signature ([ota.md](ota.md)). macOS may fetch
revocation data while it verifies, outside the timeouts above; that holds up one of the
six workers, never the app's JavaScript or the window.

### Reloads, updates and quit

A `dekto dev` reload, an update or rollback that replaces the session, a window close and
a quit each cancel every request of the session that ends: queued ones never start and
running ones have their connections closed, even while its JavaScript is still running.
That session's code never sees them settle. The next session's requests start fresh. A
quit waits at most 200 ms for requests to stop.

### Errors

A request that fails rejects with a `TypeError` whose message is `"Network request
failed: "` and a reason (never a URL, header or body), as in React Native, and whose own
enumerable `code` is one of these:

| Code                                      | Meaning for `fetch`                                                                                                                          |
| ----------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `timeout`                                 | The connect, idle, deadline or silence limit passed.                                                                                         |
| `connect`                                 | The host name did not resolve, the connection was refused, or it ended before the whole response had arrived.                                |
| `tls`                                     | The TLS handshake failed for a reason other than the certificate, such as a server that does not speak TLS.                                  |
| `certificate`                             | The server's certificate did not verify.                                                                                                     |
| `protocol`                                | A malformed response: a bad status line or header, a status outside 100–599, a 101, a head over its limit, a corrupt body, a bad `Location`. |
| `redirect`                                | A redirect under `redirect: "error"`, or more than 20.                                                                                       |
| `too_large`                               | The URL, method, headers or a body is over its limit.                                                                                        |
| `denied`                                  | The URL, or a redirect target, is not allowed ([Where requests may go](#where-requests-may-go)).                                             |
| `busy`                                    | 256 requests in flight, 32 MiB of request bodies held, or 32 MiB of arrived bodies not taken, for the session; or the runner is quitting.    |
| `invalid_argument`                        | A request native refuses that the JS classes let through, such as a control character in a header value.                                     |
| `crashed`                                 | The runner's HTTP client lost the request.                                                                                                   |
| `unavailable`                             | The runner gave the engine no HTTP client.                                                                                                   |
| `stopped`, `reentrant`, `token_exhausted` | Host states a running app does not meet.                                                                                                     |

An argument the JS classes refuse rejects with a `TypeError` and no `code`, as in a
browser: a URL that does not parse ("Invalid URL"), a relative URL, a URL with
credentials, a GET or HEAD with a body, an unknown body type. Read the `code` only when it
is there.

### Libraries

Libraries that call the global `fetch`, read bodies with `text()` or `json()` and cancel
with `AbortController` (a REST client, a GraphQL client's plain queries) need nothing more,
nor do those that upload a `FormData`, such as the file uploads of the `openai` and
`@anthropic-ai/sdk` packages.
Features that read `response.body` as a stream (`@defer`, multipart subscriptions, download
progress) can read it; upload progress does not work. There is no `window`, so a library
that tells a browser from a server with `typeof window` takes its server path. TanStack
Query does, and then uses its server defaults for retries and for how long unused data is
kept: set `retry` and `gcTime` in the `QueryClient`'s `defaultOptions`.

## Secure random values

```ts
const id = crypto.randomUUID();
const key = crypto.getRandomValues(new Uint8Array(32));
```

`crypto` is a global (needs host interface 10), as in a browser, with these two functions.
The bytes come from the operating system. `getRandomValues` fills an integer typed array of at
most 65,536 bytes. There is no `crypto.subtle`, so there are no hashes, signatures or
encryption. The exact behaviour is in
[host.md](host.md#globals-that-load-on-first-use-host-interface-10).

## Copying data

```ts
const draft = structuredClone(saved);
const moved = structuredClone(buffer, { transfer: [buffer] });
```

`structuredClone` is a global (needs host interface 10), as in a browser. It copies plain data
of any depth, cycles included: primitives, arrays, plain objects, `Date`, `RegExp`, `Map`,
`Set`, `Error`, `ArrayBuffer` and its views, `Blob` and `File`. An instance of a class becomes a
plain object. An `ArrayBuffer` in `transfer` is moved without a copy and is detached here. A
function, a symbol, a Promise and any other host object (a `Response`, a `FormData`, a stream)
throw a `DOMException` named `DataCloneError`.

## Concurrency, rates and errors

Call services from handlers or effects, never during render; a `Storage` read is the
one exception ([Storage](#storage)). All four async facades turn ordinary synchronous
host admission throws into Promise rejections, and so do a native module's `call`,
every `AsyncStorage` function, every `Notifications`, `Dialogs` and `Files` method and
`fetch`. Catch errors and use their stable own
enumerable `code`, rather than matching message text. `isDektoError` tells such an error
from any other and types its `code` as every code in the table below:

```ts
import { isDektoError } from "@dekto/core";

try {
  show(await (await fetch(url)).text());
} catch (error) {
  if (isDektoError(error) && error.code === "connect") show("No connection.");
  else throw error;
}
```

It goes by the `code` alone, so an error of your own or of a library that uses one of these
codes passes too. `NotificationError` and `NativeModuleError` type the errors of their own
service more closely. The guard adds about 270 bytes (gzip) to an app that uses it and
nothing to one that does not.

Clipboard get/set share one outstanding slot; Linking query/open share another.
The slots are independent of each other and Alert. A slot includes completion waiting
for JS, so concurrent requests can reject `busy` even below rate limits. Await one
call before starting another in the same family; there is no hidden request queue.

Native-clock limits are 10 clipboard admissions/s with burst 2, 10 handler queries/s
with burst 2, and 1 open/s with burst 1. Opens also have a **60-admission session cap**,
including admitted requests whose OS execution fails. Busy, invalid and denied requests
consume no rate tokens; admitted failures do. A granted clipboard read consumes a
token even though the reader remains unavailable. Sequential awaits can still hit
`rate_limited`; JS timers cannot refill native buckets.

| Code                                                               | Meaning                                                                                                                                                                                              |
| ------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `invalid_argument`                                                 | Wrong type, malformed text/URL, or invalid facade argument.                                                                                                                                          |
| `too_large`                                                        | Text, URL, a request, a response or a file exceeds its limit.                                                                                                                                        |
| `invalid_utf8`                                                     | `Files.readText` read bytes that are not valid UTF-8.                                                                                                                                                |
| `busy`                                                             | The family's slot is taken; a native module's queue is full or has 256 calls in flight; 8 Notifications or `Files` calls are in flight; a dialog met a sheet; `fetch`: [Errors](#errors).            |
| `rate_limited`                                                     | Native rate bucket or the session open cap is exhausted.                                                                                                                                             |
| `not_ready`                                                        | The runtime has not acknowledged the protocol.                                                                                                                                                       |
| `invalid_root`                                                     | There is no sole matching startup window, or a `<Window>`'s dialogs were called before it opened.                                                                                                    |
| `reentrant`                                                        | Admission was attempted during another decode/admission.                                                                                                                                             |
| `stopped`                                                          | The runtime session has stopped.                                                                                                                                                                     |
| `window_closed`                                                    | The owning window closed while JS was still active, or while its dialog was up.                                                                                                                      |
| `unavailable`                                                      | Backend/feature is unsupported: clipboard reads after a grant, screen dimensions, Storage, dialogs or `Files` on a runner without them, notifications outside a `.app`, `fetch` with no HTTP client. |
| `permission_denied`                                                | Native policy denies explicit clipboard access or file dialogs, or a file handle lacks the right the call needs.                                                                                     |
| `submission`                                                       | The bounded native command queue refused submission.                                                                                                                                                 |
| `invalid_button`                                                   | Native answered an `Alert` with a button it does not have: a defect of Dekto.                                                                                                                        |
| `open_failed`                                                      | The OS refused URL opening.                                                                                                                                                                          |
| `token_exhausted`                                                  | Native request identities cannot advance safely in this session.                                                                                                                                     |
| `denied`                                                           | Native URL policy forbids the requested open, or the URL `fetch` asked for.                                                                                                                          |
| `no_module`                                                        | The runner has no native module of that name, or the module no function of that name.                                                                                                                |
| `module_failed`                                                    | The native module returned its own error; `error.reason` is the module's code.                                                                                                                       |
| `module_crashed`                                                   | The native module panicked in this call or an earlier one, or lost the call's reply.                                                                                                                 |
| `storage_full`                                                     | The call would take the app's key-value store past 8 MiB or 65,536 keys; none of it applied.                                                                                                         |
| `not_allowed`                                                      | A notification post while the person has not allowed notifications, or macOS refused this app.                                                                                                       |
| `notification_failed`                                              | macOS refused an allowed notification call for another reason, or native lost the call's reply.                                                                                                      |
| `not_found`                                                        | A file handle is unknown or evicted, or its file or folder is gone.                                                                                                                                  |
| `not_a_file`                                                       | A file call met a folder or special file to read or write, a symlink at a written name, or a file to list.                                                                                           |
| `io_failed`                                                        | Any other OS error during file access, or a lost native answer; the message names the error kind, never the path.                                                                                    |
| `timeout`, `connect`, `tls`, `certificate`, `protocol`, `redirect` | A `fetch` failed on the network ([Errors](#errors)).                                                                                                                                                 |
| `crashed`                                                          | The runner's HTTP client lost a `fetch` request.                                                                                                                                                     |
| `unsupported`                                                      | `formData()` on a `Request` or `Response`.                                                                                                                                                           |

Service completion runs in a later native task and can overtake queued node input.
Services emit no tree batch, revision or node event. Fatal shutdown may discard pending
results without running JS; a catch does not revive a stopped runtime.

An uncaught rejection of Clipboard, Linking, `Alert.show`, a native module's `call`,
`Notifications`, `Dialogs`, `Files` or `fetch` is reported with its message and stack and the app goes on. So is a throw inside a promise
callback (`.then`, an `async` function): it rejects that callback's promise. An exception that escapes a task
stops the app: one thrown from a timer, an immediate, `queueMicrotask` or the script
itself, for example by `Alert.alert` with invalid input or while another alert is open
(`busy`) in a `setTimeout`; `Alert.show` rejects in the same cases. So does an error a component throws while it renders that no
error boundary catches, in production as in development: React has unmounted the app's
tree, so the window is empty. Its window then keeps its last frame and says that the app
stopped because of an error; under `dekto dev` the error screen shows it instead. Every
other stop of the app's JavaScript says so the same way.

## Native packager policy

The native launcher controls `dekto_gpui::Options::host_api_policy`, a
`HostApiPolicy` of independent grants: `file_drops` (default true),
`reveal_dropped_paths` (false), `file_dialogs` (true), `reveal_picked_paths` (false),
`read_clipboard` (false), `write_clipboard` (true), `allow_https` (true), `allow_http`
(false), `allow_mailto` (false) and `notifications` (true). With `notifications` false,
every notification call answers as outside a `.app`, before the notification centre is
touched; it is on by default because the person's own macOS prompt gates every post.
With `file_dialogs` false, every open and save dialog rejects `permission_denied` before
any panel; `reveal_picked_paths` alone fills `path` in picks, save targets and listings.
The stock runner and `dekto_runner::main` use these defaults: no package.json or
launch.json key sets a grant yet. A launcher can deny writes and HTTPS too. A read grant does not enable
the unavailable reader. This is native configuration, never a commit prop or a JS
permission-setting API: an OTA bundle cannot grant itself authority. Development
bundles do not receive broader grants automatically.

For embedding and scheduling details see the [host contract](host.md) and
[protocol](protocol.md).
