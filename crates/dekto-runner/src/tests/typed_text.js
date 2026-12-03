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
function Field({ change = (text) => text, show, start = "", ...props }) {
  const [text, setText] = useState(start);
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

function Search({ change = (text) => text.slice(0, 3), ...props }) {
  const [text, setText] = useState("");
  return h(SearchField, {
    ...props,
    value: text,
    onChangeText: (next) => setText(change(next)),
  });
}

/** The first key lowers the limit; the app's own text then outgrows it. */
function Lowered() {
  const [text, setText] = useState("");
  const [limit, setLimit] = useState(10);
  return h(TextInput, {
    value: text,
    maxLength: limit,
    onChangeText: (next) => {
      setLimit(3);
      setText(`${next}!`);
    },
  });
}

const upper = (text) => text.toUpperCase();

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
  // The app's text outgrows the limit the user types under (`maxLength` bounds only
  // what the user adds): thousands separators, and an uppercase ß that is two units.
  digits: () =>
    h(Field, {
      maxLength: 4,
      change: (text) =>
        text.replace(/\D/g, "").replace(/(\d)(?=(\d{3})+$)/g, "$1,"),
    }),
  upper: () => h(Field, { maxLength: 4, change: upper }),
  upper_search: () => h(Search, { maxLength: 4, change: upper }),
  // Mounted over the limit.
  lowered: () => h(Field, { start: "abcd", maxLength: 2 }),
  lowered_later: () => h(Lowered),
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
