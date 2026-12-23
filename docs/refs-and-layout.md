# Refs and layout

A `ref` on a component gives your code a handle on the element native drew for it. This
file says which components take one and what its methods do, how a `ScrollView` stays at its
end, and how to learn an element's size. The design and its reasons are in
[CTL-1](decisions/CTL-1.md). The gallery (`pnpm gallery`) has a card to try most of it on, "Refs,
scrolling and layout" ([`refs.tsx`](../examples/gallery/src/cards/refs.tsx)).

## Focus

```tsx
import { useRef, useState } from "react";
import { Button, TextInput, View, type ViewHandle } from "@dekto/core";

function Composer({ send }: { send: (text: string) => void }) {
  const field = useRef<ViewHandle>(null);
  const [draft, setDraft] = useState("");
  const submit = () => {
    send(draft);
    setDraft("");
    field.current?.focus();
  };
  return (
    <View style={{ flexDirection: "row" }}>
      <TextInput
        ref={field}
        autoFocus
        value={draft}
        onChangeText={setDraft}
        onSubmit={submit}
      />
      <Button title="Send" onPress={submit} />
    </View>
  );
}
```

### Which components take a ref

Each of these gives its ref a `ViewHandle`:

| Component                                   | The handle acts on                                              |
| ------------------------------------------- | --------------------------------------------------------------- |
| `View`, `Text`, `Image`                     | the element itself, which takes focus only if it is `focusable` |
| `Pressable`, `Button`, `Checkbox`, `Switch` | the pressable View                                              |
| `Picker`                                    | its button, not the open menu                                   |
| `SegmentedControl`                          | its segments, see below                                         |
| `TextInput`, `SearchField`, `ComboBox`      | the text field                                                  |
| `Slider`, `Stepper`, `DatePicker`           | the control                                                     |

`ScrollView` has a handle that moves its content ([Scrolling](#scrolling)). `List`,
`SectionList`, `Table` and `SplitView` have handles of their own, with other methods.

A `SegmentedControl` has one handle for all its segments. `focus()` leaves focus on the
segment that has it. If none does, it goes where Tab would: to the selected segment, or to
the first enabled one when the selected segment is disabled or there is no selection.
`blur()` takes focus from whichever segment has it, and `isFocused()` is true while any of
them does. A `focus()` in the same handler as a change of `selectedIndex` still uses the old
selection. Call it in an effect if it must follow the new one.

A ref can be an object, or a callback that may return a cleanup function. A component keeps
one handle while it is mounted, so `ref.current` does not change between renders.

### `focus()`, `blur()` and `isFocused()`

`focus()` asks native to move focus to the element. The request goes to native with the next
React commit, after that commit's other changes. So `setDraft("")` and `focus()` in one
handler reach native together, in either order, and an element that the same handler shows or
enables can take the focus. If nothing else changed, the call makes a commit of its own.

Native ignores the request if the element cannot take focus when the commit arrives: it is
disabled or not `focusable`, it or a parent is hidden, or an open modal or sheet covers it. No
error reports this. `onFocus`, where the component has it, tells you that focus arrived. In
development, `focus()` on an element that is disabled or not `focusable` logs a warning once.

`focus()` never raises a window or makes it key. In another window it changes which element
has focus there.

`blur()` drops focus if this element has it, and otherwise does nothing. A click on
something that takes the focus, such as a plain `Pressable`, moves it there before `onPress`
runs, so a `blur()` in that handler finds nothing to do. A `Button` leaves the focus where it is
([what a click focuses](#what-a-click-focuses)).

`isFocused()` repeats the last focus or blur event native sent for the element. Native has not
answered yet on the line after `focus()`, so it is still `false` there.

After the component unmounts, a handle you kept does nothing and `isFocused()` is `false`.

### What a click focuses

A click on a `TextInput`, a `Slider`, a `Stepper`, a plain `Pressable` or anything
`focusable` gives it the focus. A click on one of these leaves the focus where it is, as a
click on a Mac button does: `Button`, `Checkbox`, `Switch`, `RadioGroup`, `SegmentedControl`,
the tabs of `Tabs`, the button of a `Picker`, the header of a `DisclosureGroup` and the items
of a `Toolbar`. The caret stays in the field, and the next key goes there. Tab and `focus()` still reach them.

So a field's `onBlur` does not fire when the next click is on one of them. **An app that
saves on `onBlur` must also save in the button's `onPress`:**

```tsx
<TextInput value={name} onChangeText={setName} onBlur={save} onSubmit={save} />
<Button title="Done" onPress={() => { save(); close(); }} />
```

A button of your own does the same with `focusable="keyboard"`, which `View`, `Text` and
`Pressable` take. The click does not go on to a focusable parent either, so a button in a
focusable row does not focus the row. VoiceOver's press still focuses the button it presses.

### `autoFocus`

`View`, `Text`, `Pressable`, `TextInput`, `SearchField` and `ComboBox` take `autoFocus`. It
focuses the element when it mounts. In a `Modal`, `Sheet` or `Window` that opens with the
element inside, it replaces the first focusable element, and only one focus event fires.
Prefer it to `focus()` in an effect, which arrives one commit later, after the first focusable
element has already had focus.

Dekto reads `autoFocus` once. Changing it later does nothing, and neither does showing an
element that mounted hidden. If several mount in one window, the last one wins.

### Two things to avoid

- **Do not call `focus()` inside `startTransition`.** The request then waits for the
  transition's commit. If the transition suspends, the request stays queued and goes out with
  whatever commit comes next, which may be much later. Call it outside.
- **Do not put `autoFocus` in a List row.** A row that scrolls out of view and back mounts
  again, and takes focus again each time.

## Scrolling

A `ref` on a `ScrollView` holds a `ScrollViewHandle`:

| Method                          | What it does                                                         |
| ------------------------------- | -------------------------------------------------------------------- |
| `scrollTo({x?, y?, animated?})` | moves the content to a distance in points from its start             |
| `scrollToEnd({animated?})`      | moves to the end of the content, the content of this commit included |

A `ScrollView` scrolls one axis, so `scrollTo` reads `y`, or `x` when the `ScrollView` is
`horizontal` at the time of the call, and ignores the other. Without a value for that axis
nothing moves. A value past the end stops at the end, and a negative one counts as 0. A value
that is not a finite number throws a `TypeError`.

`animated` is `false` by default, unlike in React Native. An animated scroll takes a quarter
of a second and runs in Rust. It jumps when Reduce Motion is on, and the person's own
scrolling stops it where it is.

A request goes to native as `focus()` does: with the next commit, after that commit's other
changes. So `setMessages(…)`, `scrollToEnd()` and `focus()` in one handler reach native
together, and the view lands on the new end. Of several requests for one `ScrollView` only the
last is sent. If the commit also focuses something inside the `ScrollView`, the scroll
request decides where the content stops. After the `ScrollView` unmounts, a handle you kept
does nothing.

There is no `onScroll`. Native scrolls without waiting for JavaScript, and the next section
covers what a chat needs.

A `List` and a `SectionList` have their own handle, with `scrollToIndex`, `scrollToOffset` and
`scrollToEnd`. It sends its requests the same way and cannot animate them: `animated: true`
throws a `TypeError`.

### Staying at the end

`stickToEnd` keeps a `ScrollView`, a `List` or a `SectionList` at its end while its content
grows or its own size changes. The frame that draws the new content already shows the end, also
while JavaScript is busy. "View" below means any of the three.

- The view opens at its end.
- Scrolling towards the start, by any amount, stops it. Content that arrives while the person
  reads earlier messages does not move what they see.
- Scrolling back to within a point of the end resumes it, and so does `scrollToEnd()`.
  `scrollTo()`, and a list's `scrollToIndex()` and `scrollToOffset()`, resume it if they land
  there and stop it if they do not.
- If you add the prop later, it starts only when the view is at its end at that moment.

`onAtEndChange(atEnd)` is called with `false` when the view leaves its end and with `true` when
it is back, once per crossing. It works with or without `stickToEnd`. A view that opens at its
end sends nothing, so start your state at `true`:

```tsx
import { useRef, useState } from "react";
import {
  Button,
  ScrollView,
  type ScrollViewHandle,
  Text,
  View,
} from "@dekto/core";

interface Message {
  readonly id: string;
  readonly text: string;
}

function Transcript({ messages }: { messages: readonly Message[] }) {
  const view = useRef<ScrollViewHandle>(null);
  const [atEnd, setAtEnd] = useState(true);
  return (
    <View style={{ flex: 1 }}>
      <ScrollView
        ref={view}
        stickToEnd
        onAtEndChange={setAtEnd}
        style={{ flex: 1 }}
      >
        {messages.map((message) => (
          <Text key={message.id}>{message.text}</Text>
        ))}
      </ScrollView>
      {atEnd ? null : (
        <Button
          title="Jump to latest"
          onPress={() => view.current?.scrollToEnd({ animated: true })}
        />
      )}
    </View>
  );
}
```

A selection in a `selectable` `Text` stays while that text grows at its end. A change before the
end of the selection clears it.

### A long transcript

A `ScrollView` mounts every message. A `windowed` `List` mounts only the ones near the viewport,
so opening a conversation of 400 messages costs the same as opening one of 40:

```tsx
import { useRef, useState } from "react";
import { Button, List, type ListHandle, Text, View } from "@dekto/core";

interface Message {
  readonly id: string;
  readonly text: string;
}

function Transcript({ messages }: { messages: readonly Message[] }) {
  const list = useRef<ListHandle>(null);
  const [atEnd, setAtEnd] = useState(true);
  return (
    <View style={{ flex: 1 }}>
      <List
        ref={list}
        windowed
        stickToEnd
        onAtEndChange={setAtEnd}
        style={{ flex: 1 }}
        data={messages}
        keyExtractor={(message) => message.id}
        estimatedItemExtent={80}
        renderItem={({ item }) => <Text>{item.text}</Text>}
      />
      {atEnd ? null : (
        <Button
          title="Jump to latest"
          onPress={() => list.current?.scrollToEnd()}
        />
      )}
    </View>
  );
}
```

- It opens at its end and mounts its last `initialNumToRender` rows first. With
  `initialScrollIndex` it opens at that row instead, and follows its end only if that row
  leaves it there.
- `estimatedItemExtent` is a guess at a row's height and may be far off. Native measures the rows
  at the end before it places them, so the end is exact in the first frame.
- If JavaScript is too busy to mount a new last row, the list still goes to the end, where an
  empty row stands until the real one is mounted.
- Earlier messages you add above do not move what the person reads. In a `ScrollView` they move
  it down by the height you added.
- A message that scrolls far out of view is unmounted, and a text selection in it is lost.
- A `List` has no `contentContainerStyle`. Put the space around messages into the rows.

`examples/chat/src/transcript.tsx` is this in a whole app.

## Layout events

`View`, `Text`, `Image`, `TextInput`, `Pressable` and `ScrollView` take `onLayout`. It receives
the element's frame in React Native's shape:

```tsx
<View
  onLayout={({ nativeEvent: { layout } }) => {
    setWide(layout.width >= 600);
  }}
/>;
```

`layout` has `x`, `y`, `width` and `height` in points. They describe the element's border box
relative to its parent's, rounded to device pixels. A `ScrollView` reports its viewport, not its
content. Inside a `List`, the parent of what you render is the row's wrapper, so the row's place
in the list is not reported.

- It is called once when the element is first laid out, and again only when the frame changed.
  Scrolling a parent does not change it.
- If JavaScript is slow you get the newest frame, not each one in between.
- While the window is resized or a split is dragged, it can be called once per drawn frame.
- A window reports at most 1,024 elements per drawn frame. After a change that moves more than
  that, the rest follow in the next frames.
  While a style transition changes the layout, it waits for the transition's last frame.
- A hidden element reports nothing. Once it is shown, it reports if its frame is not the last
  one you were told.
- It is never called on a `Text` inside a `Text`, which has no box of its own. Development logs a
  warning. Put it on the outer `Text`.

### Do not size elements with it

The answer always comes late. Native draws the first frame, then calls `onLayout`, and what you
change in it shows at least one frame after that. An element whose size comes from `onLayout`
is therefore seen at the wrong size first.

- For sizes, use flex, percentages, `minWidth` and `maxWidth`. Native resolves them in the same
  frame.
- Use `onLayout` for decisions that styles cannot make, such as the number of columns. Start from
  a good guess, for example from `useWindowDimensions()`.
- If the handler changes the element's own size, native calls it again. A handler whose answer
  never settles keeps the app busy, though the window goes on responding.

There is no `measure()`. Its answer could be out of date when it arrives. To place something beside
an element, use `Menu` or `Popover`, which native anchors.
