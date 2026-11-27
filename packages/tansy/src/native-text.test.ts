import { describe, expect, test } from "vitest";
import type { Batch } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Text an app shows that native could not take (trap-0 rows A1, A4, A5, A6, A14, A15, A16):
// each value either reaches native in a form it accepts (`shown`) or throws at render,
// where a boundary above it renders its fallback (`refused`). A refused batch would stop
// the session for good, so no case may produce one.
const source = `
import { Component, createElement as h, useState } from "react";
import {
  Button, ComboBox, List, Modal, Picker, RadioGroup, render, SearchField, SegmentedControl,
  Table, Tabs, Text, TextInput, ToolbarItem, View,
} from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
const column = (title) => [{ key: "c", title, renderCell: () => null }];
const show = {
  text: (value) => h(Text, null, value),
  label: (value) => h(View, { accessibilityLabel: value }),
  hint: (value) => h(View, { accessibilityHint: value }),
  tooltip: (value) => h(View, { tooltip: value }),
  valueText: (value) => h(View, { accessibilityValue: { text: value } }),
  button: (value) => h(Button, { title: value }),
  radio: (value) => h(RadioGroup, null, h(RadioGroup.Item, { value: "a", label: value })),
  segment: (value) => h(SegmentedControl, { values: [value] }),
  tab: (value) => h(Tabs, { items: [{ key: "a", title: value }] }),
  toolbar: (value) => h(ToolbarItem, { label: value }),
  column: (value) => h(Table, { data: ["r"], keyExtractor: String, columns: column(value), accessibilityLabel: "t" }),
  modal: (value) => h(Modal, { accessibilityLabel: value }),
  picker: (value) => h(Picker, { selectedValue: "a" }, h(Picker.Item, { value: "a", label: value })),
  listRow: (value) => h(List, { data: ["r"], keyExtractor: String, itemExtent: 20, renderItem: () => null, getItemAccessibility: () => ({ accessibilityLabel: value }) }),
  input: (value) => h(TextInput, { value }),
  inputDefault: (value) => h(TextInput, { defaultValue: value }),
  inputPlaceholder: (value) => h(TextInput, { placeholder: value }),
  multiline: (value) => h(TextInput, { multiline: true, value }),
  inputMaxLength: (value) => h(TextInput, { maxLength: value }),
  inputShort: (value) => h(TextInput, { value, maxLength: 3 }),
  inputShortDefault: (value) => h(TextInput, { defaultValue: value, maxLength: 3 }),
  searchShort: (value) => h(SearchField, { value, maxLength: 3 }),
  search: (value) => h(SearchField, { value }),
  combo: (value) => h(ComboBox, { items: ["a"], value }),
};
let set;
function App({ name, first }) {
  const [value, change] = useState(() => first);
  set = (next) => change(() => next);
  return h(View, null, h(Text, null, "sibling"), h(Boundary, null, value === undefined ? null : show[name](value)));
}
globalThis.api = {
  mount: (name, value) => render(h(App, { name, first: value })),
  set: (value) => set(value),
};`;
const bundles = {
  production: await compile(source, { production: true }),
  development: await compile(source),
};

interface Api {
  mount(name: string, value: unknown): void;
  set(value: unknown): void;
}

const LONE = "x\ud83d";
const ACCESSIBILITY = "a".repeat(4097);
const MULTIBYTE = "é".repeat(2049);
const OVER_TEXT = "a".repeat(1_048_577);

/** `name` shows `bad` (`good` before it in the update test). */
interface Trap {
  readonly name: string;
  readonly good: unknown;
  readonly bad: unknown;
  /** `refused`: a boundary catches it. `shown`: native gets a value it accepts. */
  readonly want: "refused" | "shown";
}

const spoken = ["label", "hint", "tooltip", "valueText", "button", "radio"]
  .concat(["segment", "tab", "toolbar", "column", "modal", "listRow"])
  .flatMap((name): Trap[] =>
    [ACCESSIBILITY, MULTIBYTE, LONE].map((bad) => ({
      name,
      good: "ok",
      bad,
      want: "shown",
    })),
  );
const traps: Trap[] = [
  ...spoken,
  { name: "picker", good: "ok", bad: LONE, want: "shown" },
  { name: "text", good: "ok", bad: LONE, want: "shown" },
  { name: "text", good: "ok", bad: "a".repeat(1_048_576), want: "shown" },
  { name: "text", good: "ok", bad: OVER_TEXT, want: "refused" },
  // 524,289 units, under the cheap bound's reach, and 1,048,578 bytes.
  { name: "text", good: "ok", bad: "é".repeat(524_289), want: "refused" },
  ...["input", "inputDefault", "inputPlaceholder", "search", "combo"].flatMap(
    (name): Trap[] => [
      { name, good: "ok", bad: "two\nlines", want: "shown" },
      { name, good: "ok", bad: "a\r\nb\rc\u2028d\u2029", want: "shown" },
      { name, good: "ok", bad: LONE, want: "shown" },
      { name, good: "ok", bad: OVER_TEXT, want: "refused" },
      // 1,048,578 bytes as written, 524,289 spaces as native stores it.
      { name, good: "ok", bad: "\r\n".repeat(524_289), want: "shown" },
    ],
  ),
  { name: "multiline", good: "ok", bad: LONE, want: "shown" },
  { name: "multiline", good: "ok", bad: OVER_TEXT, want: "refused" },
  ...[0, 1_048_576].map(
    (bad): Trap => ({ name: "inputMaxLength", good: 3, bad, want: "shown" }),
  ),
  // `maxLength` bounds what the user adds; text the app sets may be longer (A4).
  ...["inputShort", "inputShortDefault", "searchShort"].flatMap(
    (name): Trap[] =>
      ["abcd", "a\u{1F600}b"].map((bad) => ({
        name,
        good: "abc",
        bad,
        want: "shown",
      })),
  ),
  ...[
    Number.POSITIVE_INFINITY,
    1.5,
    -1,
    Number.NaN,
    1_048_577,
    Number.MAX_SAFE_INTEGER,
    "3",
  ].map(
    (bad): Trap => ({ name: "inputMaxLength", good: 3, bad, want: "refused" }),
  ),
];

/** What native checks at apply and the batch schema cannot: the rules these traps break. */
function applyFailures(batches: readonly Batch[]): string[] {
  const failures: string[] = [];
  const inputs = new Map<number, { multiline: boolean }>();
  for (const { ops } of batches) {
    for (const op of ops) {
      const texts: (string | undefined)[] = [];
      let id = -1;
      if (op.op === "create") {
        id = op.id;
        if ("text_input" in op.kind) {
          const input = op.kind.text_input;
          inputs.set(id, { multiline: input.multiline !== undefined });
          texts.push(input.value, input.default_value, input.placeholder);
        }
      } else if (op.op === "patch") {
        id = op.id;
        const { placeholder } = op.props;
        if (typeof placeholder === "object") texts.push(placeholder.set);
      } else if (op.op === "set_input_state") {
        id = op.id;
        texts.push(op.text);
      }
      const breaks = inputs.get(id)?.multiline
        ? /[\r\u2028\u2029]/
        : /[\r\n\u2028\u2029]/;
      if (texts.some((text) => text !== undefined && breaks.test(text)))
        failures.push(`${id}: line separator`);
    }
  }
  return failures;
}

const short = (value: unknown) =>
  typeof value === "number"
    ? String(value)
    : JSON.stringify(value).slice(0, 24);

/** Shows `values` in turn and returns what native was sent and what it would refuse. */
function play(
  flavour: "production" | "development",
  name: string,
  values: readonly unknown[],
) {
  const realm = createRealm(bundles[flavour], { environmentService: true });
  const api = realm.globals.api as Api;
  api.mount(name, values[0]);
  realm.drain();
  for (const value of values.slice(1)) {
    api.set(value);
    realm.drain();
  }
  const sent = JSON.stringify(realm.batches);
  return {
    sent,
    caught: realm.caught.map(String),
    refused: [
      // A commit the host refuses stops the session and says so.
      ...realm.errors
        .map((entry) => String(entry[0]))
        .filter((text) => /commit failed/.test(text)),
      ...applyFailures(realm.batches),
      // A lone surrogate is not a string native can decode, whatever the schema says.
      ...(/\\ud[89a-f][0-9a-f]{2}/i.test(sent) ? ["lone surrogate"] : []),
    ],
  };
}

describe.each(["production", "development"] as const)("%s", (flavour) => {
  const controls = [
    ...new Map(traps.map((trap) => [trap.name, trap])).values(),
  ];
  test.each(controls)("control: $name shows $good", ({ name, good }) => {
    const { sent, refused } = play(flavour, name, [undefined, good]);
    expect(refused).toEqual([]);
    expect(sent).not.toContain("fallback");
  });

  describe.each(["mount", "update"] as const)("on %s", (moment) => {
    test.each(
      traps
        .filter(
          // A later defaultValue is ignored.
          (trap) => !(trap.name === "inputDefault" && moment === "update"),
        )
        .map((trap) => ({ ...trap, title: `${trap.name} ${short(trap.bad)}` })),
    )("$title is $want", ({ name, good, bad, want }) => {
      const first = moment === "update" ? good : undefined;
      const { sent, refused } = play(flavour, name, [first, bad]);
      expect(refused).toEqual([]);
      expect(sent.includes("fallback")).toBe(want === "refused");
    });
  });
});

test.each([
  ["text", OVER_TEXT, "TypeError: Text exceeds 1048576 UTF-8 bytes"],
  [
    "input",
    OVER_TEXT,
    "TypeError: TextInput value exceeds 1048576 UTF-8 bytes",
  ],
  [
    "inputPlaceholder",
    OVER_TEXT,
    "TypeError: TextInput placeholder exceeds 1048576 UTF-8 bytes",
  ],
  [
    "inputDefault",
    OVER_TEXT,
    "TypeError: TextInput defaultValue exceeds 1048576 UTF-8 bytes",
  ],
  [
    "inputMaxLength",
    Number.POSITIVE_INFINITY,
    "TypeError: TextInput maxLength must be an integer from 0 to 1048576",
  ],
])("a refused %s names the limit", (name, bad, message) => {
  expect(play("development", name, [bad]).caught).toEqual([message]);
});

test.each(["inputShort", "inputShortDefault", "searchShort"])(
  "%s: text longer than maxLength reaches native as the app set it",
  (name) => {
    const { sent, refused, caught } = play("production", name, ["abcd"]);
    expect(refused).toEqual([]);
    expect(caught).toEqual([]);
    expect(sent).toContain('"max_length_utf16":3');
    expect(sent).toContain('"abcd"');
  },
);

test.each(["production", "development"] as const)(
  "%s: a later defaultValue over 1 MiB is ignored, as native ignores it",
  (flavour) => {
    const { sent, refused, caught } = play(flavour, "inputDefault", [
      "ok",
      OVER_TEXT,
    ]);
    expect(refused).toEqual([]);
    expect(caught).toEqual([]);
    expect(sent).not.toContain("fallback");
  },
);

test("an announcement over 4,096 bytes after a keyboard move reaches native", async () => {
  const realm = createRealm(
    await compile(`
import { createElement as h, useState } from "react";
import { List, render, Text } from "./src/index.ts";
function App() {
  const [data, setData] = useState(["a", "b"]);
  return h(List, { data, keyExtractor: String, itemExtent: 20, renderItem: ({ item }) => h(Text, null, item),
    getReorderAnnouncement: () => "x".repeat(4097),
    onReorder: ({ from, to }) => { const next = [...data]; next.splice(to, 0, ...next.splice(from, 1)); setData(next); } });
}
render(h(App));`),
    { environmentService: true },
  );
  realm.drain();
  const creates = realm.batches[0]?.ops.flatMap((op) =>
    op.op === "create" && "view" in op.kind ? [op.id] : [],
  );
  const [list, row] = creates ?? [];
  if (list === undefined || row === undefined) throw new Error("no list");
  realm.event({
    kind: "reorder",
    node: list,
    row,
    from: 0,
    to: 1,
    input: "keyboard",
    priority: "discrete",
  });
  expect(realm.errors.map((entry) => String(entry[0]).slice(0, 60))).toEqual(
    [],
  );
  expect(JSON.stringify(realm.batches)).toContain(`"${"x".repeat(4096)}"`);
});

// An app that keeps what native reports cut in UTF-16 units: the cut leaves half an
// emoji, which the field holds as U+FFFD.
const typing = await compile(`
import { createElement as h, useState } from "react";
import { ComboBox, render, Text, TextInput, View } from "./src/index.ts";
globalThis.reported = [];
let relabel;
function App({ combo }) {
  const [text, setText] = useState("");
  const [label, setLabel] = useState("a");
  relabel = setLabel;
  const onChangeText = (next) => {
    globalThis.reported.push(next);
    setText(next.slice(0, 3));
  };
  globalThis.state = text;
  return h(View, null,
    combo
      ? h(ComboBox, { items: ["abc\\r\\ndef"], completes: true, onChangeText: (next) => globalThis.reported.push(next) })
      : h(TextInput, { value: text, onChangeText }),
    h(Text, null, label));
}
globalThis.api = {
  mount: (combo) => render(h(App, { combo })),
  relabel: (next) => relabel(next),
};`);

function typingRealm(combo: boolean) {
  const realm = createRealm(typing, { environmentService: true });
  const api = realm.globals.api as {
    mount(combo: boolean): void;
    relabel(label: string): void;
  };
  api.mount(combo);
  realm.drain();
  const input = realm.batches
    .flatMap((batch) => batch.ops)
    .find((op) => op.op === "create" && "text_input" in op.kind);
  if (input?.op !== "create") throw new Error("no input");
  const snapshot = (text: string, revision: number, sync: boolean) =>
    realm.event({
      node: input.id,
      kind: "change_text",
      priority: "discrete",
      text,
      revision,
      selection: { anchor: text.length, head: text.length },
      composing: null,
      sync,
    });
  return { realm, api, id: input.id, snapshot };
}

test("a controlled echo cut through an emoji settles on U+FFFD", () => {
  const { realm, api, id, snapshot } = typingRealm(false);
  const before = realm.batches.length;
  snapshot("ab\u{1F600}", 1, false);
  // One request for the change: the app's "ab\ud83d" as native can hold it.
  expect(realm.batches.slice(before).map((batch) => batch.ops)).toEqual([
    [
      {
        op: "set_input_state",
        id,
        expected_revision: 1,
        text: "ab\ufffd",
        selection: { anchor: 3, head: 3 },
      },
    ],
  ]);
  // Native's answer is no edit, and the repaired value equals it: nothing more,
  // on the ack or on a later render.
  snapshot("ab\ufffd", 2, true);
  api.relabel("b");
  realm.drain();
  expect(realm.batches.slice(before + 1).flatMap((batch) => batch.ops)).toEqual(
    [{ op: "text", id: expect.any(Number), text: "b" }],
  );
  // The app saw the user's text, and its state differs from the field only by the
  // repair: a lone high surrogate where the field holds U+FFFD.
  expect(realm.globals.reported).toEqual(["ab\u{1F600}"]);
  expect(realm.globals.state).toBe("ab\ud83d");
  // The next edit reports the field's text, which the cut keeps whole.
  snapshot("ab\ufffdc", 3, false);
  expect(realm.globals.reported).toEqual(["ab\u{1F600}", "ab\ufffdc"]);
  expect(realm.globals.state).toBe("ab\ufffd");
  expect(realm.errors).toEqual([]);
});

test("a CRLF item completes as one space, with a selection that fits", () => {
  const { realm, id, snapshot } = typingRealm(true);
  const before = realm.batches.length;
  snapshot("a", 1, false);
  const requests = realm.batches
    .slice(before)
    .flatMap((batch) => batch.ops)
    .filter((op) => op.op === "set_input_state");
  expect(requests).toEqual([
    {
      op: "set_input_state",
      id,
      expected_revision: 1,
      text: "abc def",
      selection: { anchor: 1, head: 7 },
    },
  ]);
  expect(realm.globals.reported).toEqual(["abc def"]);
  expect(realm.errors).toEqual([]);
});
