# Refs and layout

A `ref` on a component gives your code a handle on the element native drew for it. This
file says which components take one and what its methods do. The design and its reasons are
in [CTL-1](decisions/CTL-1.md).

## Focus

```tsx
import { useRef, useState } from "react";
import { Button, TextInput, View, type ViewHandle } from "dekto";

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

`List`, `SectionList`, `Table` and `SplitView` have handles of their own, with other
methods.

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

`blur()` drops focus if this element has it, and otherwise does nothing.

`isFocused()` repeats the last focus or blur event native sent for the element. Native has not
answered yet on the line after `focus()`, so it is still `false` there.

After the component unmounts, a handle you kept does nothing and `isFocused()` is `false`.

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
