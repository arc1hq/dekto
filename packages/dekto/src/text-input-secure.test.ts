import { inspect } from "node:util";
import { expect, test } from "vitest";
import { opsOf } from "./batch-ops.test-helper.js";
import type { Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// `secureTextEntry` through the real reconciler and emitter, with schema-checked batches.
// What native does with the wire field `secure` is tested in Rust (PWD-1).
const script = await compile(`import React, {useState} from 'react';
import {ComboBox, SearchField, TextInput, createRoot} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const kinds = {TextInput, SearchField, ComboBox};
function Controlled({initial, record, ...props}) {
  const [value, setValue] = useState(initial);
  return h(TextInput, {...props, value, onChangeText(text) { record(text); setValue(text); }});
}
function Failing() { throw new Error('the app failed'); }
globalThis.api = {
  show(kind, props) { root.render(h(kinds[kind], props)); },
  controlled(props) { root.render(h(Controlled, props)); },
  failing(props) { root.render(h(Failing, props)); },
};`);

type Kind = "TextInput" | "SearchField" | "ComboBox";
type Props = Readonly<Record<string, unknown>>;

interface Api {
  show(kind: Kind, props: Props): void;
  controlled(props: Props): void;
  failing(props: Props): void;
}

function realm() {
  // SearchField and ComboBox read the colour scheme.
  const realm = createRealm(script, { environmentService: true });
  const api = realm.globals.api as Api;
  return {
    realm,
    batches: realm.batches,
    caught: realm.caught,
    /** Renders `kind` with `props`, which nothing type-checks. */
    show(props: Props, kind: Kind = "TextInput") {
      api.show(kind, props);
      realm.drain();
    },
    controlled(props: Props) {
      api.controlled(props);
      realm.drain();
    },
    failing(props: Props) {
      api.failing(props);
      realm.drain();
    },
    /** Posts the native edit that leaves `text`, with the caret after its first character. */
    type(text: string, revision: number) {
      realm.event({
        node: field(realm.batches).id,
        kind: "change_text",
        priority: "discrete",
        text,
        revision,
        selection: { anchor: 1, head: 1 },
        composing: null,
        sync: false,
      });
    },
  };
}

type Session = ReturnType<typeof realm>;

/** The one input `batches` create. */
function field(batches: Session["batches"]) {
  const [input, ...rest] = batches
    .flatMap((batch) => opsOf(batch, "create"))
    .flatMap(({ id, kind }) =>
      kind.text_input ? [{ id, declared: kind.text_input }] : [],
    );
  if (input === undefined || rest.length > 0)
    throw new Error("expected exactly one input");
  return input;
}

/** The ops of each batch after the mount. */
function updates({ batches }: Session): Op[][] {
  return batches.slice(1).map((batch) => batch.ops);
}

test.each([
  ["true", true, true],
  ['the untyped "yes"', "yes", true],
  ["the untyped 1", 1, true],
  ["false", false, undefined],
  ["undefined", undefined, undefined],
  ["the untyped null", null, undefined],
  ["the untyped 0", 0, undefined],
] as const)(
  "secureTextEntry %s hides the text by its truth",
  (_, value, secure) => {
    const session = realm();
    session.show({ defaultValue: "hunter2", secureTextEntry: value });
    expect(field(session.batches).declared).toEqual({
      focusable: true,
      frame: true,
      default_value: "hunter2",
      ...(secure === undefined ? {} : { secure }),
    });
    expect(session.caught).toEqual([]);
  },
);

test("a toggle of an uncontrolled field is one patch, so native keeps its text, caret and undo history", () => {
  const session = realm();
  const heard: string[] = [];
  const props = {
    defaultValue: "initial",
    onChangeText: (text: string) => heard.push(text),
  };
  session.show({ ...props, secureTextEntry: true });
  const { id } = field(session.batches);
  session.type("hunter2", 1);
  session.show({ ...props, secureTextEntry: false });
  session.show({ ...props, secureTextEntry: true });
  session.show({ ...props, secureTextEntry: "yes" });
  session.type("hunter22", 2);
  // Removing the prop shows the text, as `false` does.
  session.show(props);
  expect(updates(session)).toEqual([
    [{ op: "patch", id, props: { secure: { set: false } } }],
    [{ op: "patch", id, props: { secure: { set: true } } }],
    [{ op: "patch", id, props: { secure: { set: false } } }],
  ]);
  expect(heard).toEqual(["hunter2", "hunter22"]);
  expect(session.caught).toEqual([]);
});

test("a toggle of a controlled field requests no text or caret, and the app hears the real text", () => {
  const session = realm();
  const heard: string[] = [];
  const props = { initial: "", record: (text: string) => heard.push(text) };
  session.controlled({ ...props, secureTextEntry: true });
  const { id, declared } = field(session.batches);
  expect(declared).toMatchObject({ value: "", secure: true });
  session.type("hunter2", 1);
  session.controlled({ ...props, secureTextEntry: false });
  session.type("hunter22", 2);
  session.controlled({ ...props, secureTextEntry: true });
  expect(updates(session)).toEqual([
    [{ op: "patch", id, props: { secure: { set: false } } }],
    [{ op: "patch", id, props: { secure: { set: true } } }],
  ]);
  expect(heard).toEqual(["hunter2", "hunter22"]);
  expect(session.caught).toEqual([]);
});

test.each([true, "yes"])(
  "secureTextEntry %j beside multiline throws before any batch",
  (secureTextEntry) => {
    const session = realm();
    session.show({ multiline: true, secureTextEntry });
    expect(session.batches).toEqual([]);
    expect(session.caught.map(String)).toEqual([
      "TypeError: TextInput secureTextEntry cannot be multiline",
    ]);
  },
);

test("a mounted password field that turns multiline throws and never shows its text", () => {
  const session = realm();
  session.show({ defaultValue: "hunter2", secureTextEntry: true });
  const { id } = field(session.batches);
  session.show({
    defaultValue: "hunter2",
    secureTextEntry: true,
    multiline: true,
  });
  expect(session.caught.map(String)).toEqual([
    "TypeError: TextInput secureTextEntry cannot be multiline",
  ]);
  // React unmounts the failed root.
  expect(updates(session)).toEqual([
    [
      { op: "remove", parent: 0, child: id },
      { op: "destroy", id },
    ],
  ]);
});

test("a multiline field may say secureTextEntry false", () => {
  const session = realm();
  session.show({ multiline: true, secureTextEntry: false });
  expect(field(session.batches).declared).toEqual({
    focusable: true,
    frame: true,
    multiline: { enter: "newline", min_lines: 1 },
  });
  expect(session.caught).toEqual([]);
});

test.each([
  ["TextInput", { secure: true }],
  // Native refuses each of these with `input_mode`, which stops the session.
  ["TextInput", { secure: true, multiline: true }],
  ["ComboBox", { secure: true, items: [] }],
  ["ComboBox", { secureTextEntry: true, items: [] }],
  ["SearchField", { secure: true }],
  ["SearchField", { secureTextEntry: true }],
] as const)("%s drops the untyped %j", (kind, props) => {
  const session = realm();
  session.show(props, kind);
  expect(field(session.batches).declared).not.toHaveProperty("secure");
  expect(session.caught).toEqual([]);
});

const SECRET = "hunter2-correct-horse";
/** A PIN that untyped code passes as a number. */
const PIN = 86_753_099;
const HIDDEN = { secureTextEntry: true } as const;
/** SECRET over and over, past the most one string may hold (MAX_TEXT_BYTES). */
const LONG = SECRET.repeat(60_000);

// Each message the package gives for a field that holds SECRET, and a part of it.
test.each<[message: string, run: (session: Session) => void]>([
  [
    "secureTextEntry cannot be multiline",
    (session) => session.show({ ...HIDDEN, multiline: true, value: SECRET }),
  ],
  [
    "TextInput value must be a string",
    (session) => session.show({ ...HIDDEN, value: { text: SECRET } }),
  ],
  [
    "TextInput value must be a string",
    (session) => session.show({ ...HIDDEN, value: PIN }),
  ],
  [
    "TextInput defaultValue must be a string",
    (session) => session.show({ ...HIDDEN, defaultValue: [SECRET] }),
  ],
  [
    "TextInput value exceeds",
    (session) => session.show({ ...HIDDEN, value: LONG }),
  ],
  [
    "TextInput defaultValue exceeds",
    (session) => session.show({ ...HIDDEN, defaultValue: LONG }),
  ],
  [
    "editable must be a boolean",
    (session) => session.show({ ...HIDDEN, value: SECRET, editable: "no" }),
  ],
  [
    "TextInput maxLength must be an integer",
    (session) => session.show({ ...HIDDEN, value: SECRET, maxLength: -1 }),
  ],
  [
    "cannot contain raw text",
    (session) =>
      session.show({ ...HIDDEN, value: SECRET, children: "a child" }),
  ],
  [
    "invalid value nope",
    (session) =>
      session.show({ ...HIDDEN, value: SECRET, style: { color: "nope" } }),
  ],
  [
    "Unknown accessibilityRole",
    (session) =>
      session.show({ ...HIDDEN, value: SECRET, accessibilityRole: "nope" }),
  ],
  [
    "defaultValue is ignored",
    (session) =>
      session.show({ ...HIDDEN, value: SECRET, defaultValue: SECRET }),
  ],
  [
    "switching between value and defaultValue",
    (session) => {
      session.show({ ...HIDDEN, value: SECRET });
      session.show({ ...HIDDEN, defaultValue: SECRET });
    },
  ],
  [
    "autoFocus do nothing",
    (session) =>
      session.show({
        ...HIDDEN,
        value: SECRET,
        focusable: false,
        autoFocus: true,
      }),
  ],
  [
    "Dekto event handler failed",
    (session) => {
      session.show({
        ...HIDDEN,
        onChangeText() {
          throw new Error("the app failed");
        },
      });
      session.type(SECRET, 1);
    },
  ],
  ["the app failed", (session) => session.failing({ value: SECRET })],
  [
    "native refuses a TextInput's text",
    (session) => {
      session.show({ ...HIDDEN, value: SECRET });
      const { id } = field(session.batches);
      session.realm.fatal({
        kind: "apply",
        error: { level: "op", op: 0, reason: { code: "input_text", id } },
      });
    },
  ],
])("the message %j never prints the field's text", (message, run) => {
  const session = realm();
  run(session);
  const { errors, warnings, caught, uncaught } = session.realm;
  const told = inspect([errors, warnings, caught, uncaught], {
    depth: null,
    maxArrayLength: null,
    maxStringLength: null,
    showHidden: true,
  });
  expect(told).toContain(message);
  expect(told).not.toContain(SECRET);
  expect(told).not.toContain(String(PIN));
});
