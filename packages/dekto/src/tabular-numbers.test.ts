import { expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle } from "./style.js";

// `fontVariant` (v62) through the real reconciler and op emitter: the create
// declarations of a tabular paragraph, a nested span back to proportional digits, a
// hover overlay and a TextInput; the patch a change sends; and the refusals thrown at
// render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, TextInput, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
let set;
function App({ first }) {
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, null,
    h(Text, { style: style.text, hoverStyle: { fontVariant: [] } },
      "1,101 ", h(Text, { style: { fontVariant: ["proportional-nums"] } }, "1,101"),
      h(Text, null, " 1,101")),
    h(TextInput, { style: style.input, defaultValue: "1,101" }),
    style.view ? h(View, { style: style.view }) : null));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Declared {
  text?: unknown;
  input?: unknown;
  view?: unknown;
}

interface Api {
  mount(first: Declared): void;
  set(next: Declared): void;
}

function play(first: Declared, ...next: Declared[]) {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount(first);
  realm.drain();
  for (const value of next) {
    api.set(value);
    realm.drain();
  }
  return realm;
}

function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

/**
 * The style each created Text and TextInput declared, in creation order; `null` where
 * it declared none, since an empty style is not sent.
 */
function created(batches: readonly Batch[]): unknown[] {
  return ops(batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("text" in op.kind)
      return [
        {
          text: op.kind.text.style ?? null,
          hover: op.kind.text.hover_style ?? null,
        },
      ];
    if ("text_input" in op.kind) return [{ input: op.kind.text_input.style }];
    return [];
  });
}

const tabular: Declared = {
  text: { fontVariant: ["tabular-nums"] },
  input: { fontVariant: ["tabular-nums"] },
};

test("fontVariant reaches the create declarations of Text, its spans, its overlay and TextInput", () => {
  const realm = play(tabular);
  expect(realm.errors).toEqual([]);
  expect(created(realm.batches)).toEqual([
    // The overlay's empty list is a declaration: it sends proportional, overriding the
    // base style's tabular while hovered.
    {
      text: { font_numeric_spacing: "tabular" },
      hover: { font_numeric_spacing: "proportional" },
    },
    { text: { font_numeric_spacing: "proportional" }, hover: null },
    // A span that declares nothing sends nothing: native inherits tabular.
    { text: null, hover: null },
    { input: { font_numeric_spacing: "tabular" } },
  ]);
  expectGolden("tabular-numbers", realm.batches);
});

test("an undeclared fontVariant sends nothing, and a change to it sends one style patch", () => {
  const realm = play({}, tabular, tabular, {
    ...tabular,
    text: { fontVariant: ["proportional-nums"] },
  });
  expect(realm.errors).toEqual([]);
  expect(realm.batches).toHaveLength(3);
  expect(created(realm.batches).slice(0, 1)).toEqual([
    { text: null, hover: { font_numeric_spacing: "proportional" } },
  ]);
  expect(realm.batches[1]?.ops).toHaveLength(2);
  expect(realm.batches.at(-1)?.ops).toEqual([
    {
      op: "patch",
      id: expect.any(Number),
      props: { style: { set: { font_numeric_spacing: "proportional" } } },
    },
  ]);
});

/** The message of what the realm reported; its errors come from another realm. */
function message(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}

test.each<[string, Declared, string]>([
  [
    "small caps",
    { text: { fontVariant: ["small-caps"] } },
    "Text style.fontVariant: invalid value small-caps",
  ],
  [
    "both spacings at once",
    { text: { fontVariant: ["tabular-nums", "proportional-nums"] } },
    "Text style.fontVariant: invalid value tabular-nums,proportional-nums",
  ],
  [
    "a string, not a list",
    { input: { fontVariant: "tabular-nums" } },
    "TextInput style.fontVariant: invalid value tabular-nums",
  ],
  [
    "a tabular View",
    { view: { fontVariant: ["tabular-nums"] } },
    "View style.fontVariant: unsupported on View",
  ],
])(
  "%s throws at render, so only the boundary's fallback is sent",
  (_, declared, error) => {
    const realm = play(declared);
    const sent = JSON.stringify(realm.batches);
    expect(sent).not.toContain("font_numeric_spacing");
    expect(sent).toContain("fallback");
    expect(realm.errors.flat().map(message)).toContain(error);
  },
);

test("fontVariant takes only the two numeric spacings, each alone or repeated", () => {
  for (const [value, spacing] of [
    [["tabular-nums"], "tabular"],
    [["tabular-nums", "tabular-nums"], "tabular"],
    [["proportional-nums"], "proportional"],
    [[], "proportional"],
  ] as const)
    for (const component of ["Text", "TextInput"])
      expect(normalizeStyle({ fontVariant: value }, component)).toEqual({
        font_numeric_spacing: spacing,
      });
  for (const value of [
    ["oldstyle-nums"],
    ["lining-nums"],
    ["stylistic-one"],
    ["tabular-nums", "small-caps"],
    ["proportional-nums", "tabular-nums"],
    ["Tabular-nums"],
    [1],
    [null],
    "tabular-nums",
    "",
    null,
    1,
    { 0: "tabular-nums", length: 1 },
  ])
    expect(() =>
      normalizeStyle({ fontVariant: value } as never, "Text"),
    ).toThrow(
      new TypeError(`Text style.fontVariant: invalid value ${String(value)}`),
    );
  // An undefined value is the key absent (the types reject it, apps may not).
  expect(normalizeStyle({ fontVariant: undefined } as never, "Text")).toEqual(
    {},
  );
});

test("every overlay may set fontVariant, on Text and on TextInput", () => {
  for (const prop of [
    "hoverStyle",
    "pressedStyle",
    "focusStyle",
    "inactiveStyle",
  ] as const)
    for (const component of ["Text", "TextInput"])
      expect(
        normalizeOverlay(
          { fontVariant: ["proportional-nums"] },
          { fontVariant: ["tabular-nums"] },
          component,
          prop,
        ),
      ).toEqual({ font_numeric_spacing: "tabular" });
  expect(() =>
    normalizeOverlay(
      {},
      { fontVariant: ["tabular-nums"] },
      "View",
      "hoverStyle",
    ),
  ).toThrow(new TypeError("View hoverStyle.fontVariant: unsupported on View"));
});
