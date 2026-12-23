# Looking like a Mac app

A Dekto app looks right in Light and in Dark, with the person's accent colour, if it says what
each thing _is_ and leaves the colours to native. This file is how to do that: which colours to
name, which buttons to use, what a field needs, and the few places where an app has to help. The
tables of names, props and keys are in [host-apis.md](host-apis.md#colours-for-light-and-dark),
and the reasons in [HUE-1](decisions/HUE-1.md).

Two examples show it. The chat (`pnpm chat`, [`examples/chat/src`](../examples/chat/src)) has no
theme file, and not one line of it asks whether the window is dark. Card 54 of the gallery
(`pnpm gallery`, [`looks.tsx`](../examples/gallery/src/cards/looks.tsx)) draws every colour name,
a pair and each look of a button.

## In short

| You want                        | Write                                                              |
| ------------------------------- | ------------------------------------------------------------------ |
| Ordinary text                   | No colour at all                                                   |
| Less important text             | `color: "secondaryLabel"`                                          |
| The window's background         | Nothing: the window fills itself                                   |
| A grey box, such as a bubble    | `backgroundColor: "fill"`                                          |
| A line between two parts        | `borderColor: "separator"`                                         |
| An error                        | `color: "destructive"`                                             |
| A colour macOS has no name for  | A pair: `{ light: "#f3f3f5", dark: "#28282a" }`                    |
| An ordinary button              | `<Button title="Cancel" onPress={close} />`                        |
| The main button of a sheet      | `<Button title="Rename" isDefault onPress={rename} />`             |
| A button that deletes something | `<Button title="Delete" destructive onPress={remove} />`           |
| A text field                    | `<TextInput value={name} onChangeText={setName} />`                |
| Text in a row of a list         | `selectedStyle={{ color: "selectedLabel" }}` beside its own colour |

## Colours

Write a style sheet once, outside your components. Names and pairs work in
`StyleSheet.create`, so there is no sheet for Light and another for Dark:

```tsx
import { StyleSheet, Text, View } from "@dekto/core";

const styles = StyleSheet.create({
  bubble: { backgroundColor: "fill", borderRadius: 12, padding: 8 },
  note: { color: "secondaryLabel", fontSize: 12 },
  notice: { backgroundColor: { light: "#fff4ce", dark: "#4a3d12" } },
});

function Message({ text, time }: { text: string; time: string }) {
  return (
    <View style={styles.bubble}>
      <Text>{text}</Text>
      <Text style={styles.note}>{time}</Text>
    </View>
  );
}
```

When the appearance changes, native swaps the colours in one pass. No component renders and
nothing is sent, so a long list changes as fast as an empty window, and it changes while JS is
busy.

- **Prefer a name to a pair.** A name also follows the accent colour and Increase Contrast; a
  pair only follows Light and Dark.
- **`"fill"`, `"secondaryLabel"` and `"separator"` are translucent.** They suit any background
  that is plain. Over text or a picture, what is behind shows through.
- **`useColorScheme()` is for what is not a colour**: another image, or a border that only one
  appearance has. It renders your component on a change, so it answers a moment later than a name.
- **`Appearance.setColorScheme()`** forces Light or Dark for the app, and names and pairs follow it.

## Buttons

Most buttons are plain. Give a window or a sheet at most one filled button, the one that does what
the window is for:

```tsx
<View style={{ flexDirection: "row", justifyContent: "flex-end", gap: 8 }}>
  <Button title="Cancel" onPress={close} />
  <Button title="Rename" isDefault disabled={name === ""} onPress={rename} />
</View>;
```

- **`isDefault` in a sheet, `variant="accent"` in a window.** Both look the same. `isDefault` also
  makes Return press the button from anywhere in the sheet
  ([what keeps Return](host-apis.md#return)). In a window with other things to press Return in, such
  as a list, use `variant="accent"` and let the field's `onSubmit` answer Return, as the chat does
  with Send.
- **Not both `isDefault` and `onSubmit` for one action.** With a default button in the sheet, its
  fields need no `onSubmit`.
- **Do not make a destructive button the default.** One Return too many would delete.
- **`color`** is for a brand. It follows nothing, and the white title has to be readable on it.

### A button that floats over text

A plain button's grey face is translucent, and an accent button turns the same grey while its
window is not the key one. So put something opaque right behind a button that floats over other
content: a View of the background it floats on, with the button's corner radius of 6.

```tsx
<View style={{ position: "absolute", right: 12, bottom: 12 }}>
  <View style={{ borderRadius: 6, backgroundColor: "windowBackground" }}>
    <Button title="Jump to latest" variant="accent" onPress={jump} />
  </View>
</View>;
```

## Text fields

A `TextInput` draws the Mac's frame by itself, and a single-line one the focus ring. Give it a
size or a place in the layout and nothing more:

```tsx
<TextInput autoFocus value={name} onChangeText={setName} />
<TextInput style={{ flex: 1, minWidth: 0 }} value={key} onChangeText={setKey} />
```

A background, border or corner radius in its `style` takes the whole frame off, and the app then
draws the field in both appearances itself ([which keys](host-apis.md#text-fields)).

## Focus

A click on a `Button`, `Checkbox`, `Switch`, `RadioGroup`, `SegmentedControl`, `Picker`,
disclosure header or toolbar item leaves the keyboard focus where it is, as on the Mac. So a
Show button beside a password field needs no call to `focus()`: the caret is still in the field.
The full list is in [refs-and-layout.md](refs-and-layout.md#what-a-click-focuses).

Move the focus from code when the button that was pressed goes away or becomes disabled. A person
who reached it with Tab would otherwise have no focus at all. The chat gives it to the message
field after Send, Stop and Retry: Retry disappears, and Send has nothing more to send.

## Menus and popovers

An open `Menu`, `Picker` list, `ComboBox` list, `Popover` and DatePicker calendar draw the
panel and the drop shadow of their AppKit counterparts in Light and in Dark, so they stand
out from the window under them without anything from you. The shadow is black in both, so it
needs no pair. To change it, set any of `shadowColor`, `shadowOffset`, `shadowOpacity` and
`shadowRadius` in the component's `style`: each replaces only its own part, and
`shadowOpacity: 0` takes the shadow away.

In Dark the panels follow macOS 27.2, where an open menu or popover is lighter than the
window (grey 55 over 30), not darker as on macOS 26.5. Text, fields, buttons and sliders
you put in a `Popover` read on it with their default colours. If you give the panel your
own `backgroundColor`, check that your text and fields still read on it in both
appearances. The pages for [Menu](gpui/components/menu.md#appearance),
[Popover](gpui/components/popover.md), [ComboBox](gpui/components/combobox.md) and
[DatePicker](gpui/components/date-picker.md) say which macOS each colour was measured on.

## Behind a sheet, and in a window that is not in front

On the Mac the controls of a window lose their accent colour while another window has the
keyboard, and also while a sheet is open over them. Dekto's controls do both by themselves. If you
draw a control of your own in a strong colour, give it an `inactiveStyle`: native applies it in a
window that is not key, and to everything behind an open `Sheet`, and takes it off again without
rendering your component.

```tsx
<View
  style={{ backgroundColor: "accent" }}
  inactiveStyle={{ backgroundColor: "fill" }}
/>;
```

What is in the sheet, and a menu opened from it, keeps its colours. A `Modal` changes nothing
behind it.

## Rows of a list

A selected row is drawn in the accent colour while its list has the focus. Dark or grey text on it
is hard to read, so give each Text in the row a `selectedStyle`:

```tsx
const styles = StyleSheet.create({
  date: { color: "secondaryLabel" },
  onSelection: { color: "selectedLabel" },
});

<List
  data={mails}
  keyExtractor={(mail) => mail.id}
  itemExtent={36}
  selectionMode="single"
  renderItem={({ item }) => (
    <View>
      <Text selectedStyle={styles.onSelection}>{item.sender}</Text>
      <Text style={styles.date} selectedStyle={styles.onSelection}>
        {item.date}
      </Text>
    </View>
  )}
/>;
```

Native applies it in the frame that draws the selection, and takes it off when the list loses the
focus and the row turns grey. A `TableText` and the titles of Dekto's `Button`s do this by
themselves ([more](host-apis.md#text-in-a-selected-row)).

## Check it

Look at the app in each of these before you ship it. None needs a restart.

1. Light and Dark, switched in System Settings while the app is open.
2. Another accent colour. Yellow is the hardest to read on.
3. Another app in front, so that your window is not the key one.
4. Increase Contrast, in the Accessibility settings.
