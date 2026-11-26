// What an app makes of text the user types (trap-0). `globalThis.typedText` names the
// scenario. The column's first child is a probe: pressing it logs "probe", so the Rust
// test knows JS has handled every event native posted before that press.
import { createElement as h, useState } from "react";
import {
  Button,
  ComboBox,
  Pressable,
  render,
  SearchField,
  Text,
  TextInput,
  View,
} from "./src/index.ts";

/** A controlled field, what the app makes of each edit, and what else it shows of it. */
function Field({ change = (text) => text, show, ...props }) {
  const [text, setText] = useState("");
  return h(
    View,
    null,
    h(TextInput, {
      ...props,
      value: text,
      onChangeText: (next) => setText(change(next)),
    }),
    show?.(text),
  );
}

function Search() {
  const [text, setText] = useState("");
  return h(SearchField, {
    value: text,
    onChangeText: (next) => setText(next.slice(0, 3)),
  });
}

const scenarios = {
  // Controls: a plain echo takes anything native delivers.
  echo: () => h(Field),
  echo_max: () => h(Field, { maxLength: 4 }),
  echo_text: () => h(Field, { show: (text) => h(Text, null, text) }),
  // Cut to a length in UTF-16 units, through an emoji.
  slice: () => h(Field, { change: (text) => text.slice(0, 3) }),
  slice_search: () => h(Search),
  // The first character as an avatar.
  initial: () => h(Field, { show: (text) => h(Text, null, text[0] ?? "") }),
  initial_button: () =>
    h(Field, { show: (text) => h(Button, { title: text[0] ?? "" }) }),
  // A break in a single-line field.
  unescape: () => h(Field, { change: (text) => text.replace("\\n", "\n") }),
  // A mirror with a smaller limit than the field's.
  label: () =>
    h(Field, {
      show: (text) => h(View, { accessibilityLabel: text.repeat(1500) }),
    }),
  // An item with a line break, completed into the field.
  combo: () => h(ComboBox, { items: ["abc\ndef"], completes: true }),
  combo_crlf: () => h(ComboBox, { items: ["abc\r\ndef"], completes: true }),
};

render(
  h(
    View,
    null,
    h(Pressable, { onPress: () => console.log("probe") }),
    scenarios[globalThis.typedText](),
  ),
);
