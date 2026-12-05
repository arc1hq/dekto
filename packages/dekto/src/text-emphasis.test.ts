import { expect, test } from "vitest";
import {
  boundarySource,
  mountAndSet,
  reportedMessage,
} from "./app-source.test-helper.js";
import { ops } from "./batch-ops.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch } from "./protocol.js";
import { compile } from "./realm.test-helper.js";

// `fontStyle` and the text decoration keys (v61) through the real reconciler and op
// emitter: the create declarations of a paragraph, a nested span that cancels its
// parent's line, a hover overlay and a TextInput; the patch a change sends; and the
// refusals thrown at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, TextInput, View } from "./src/index.ts";
${boundarySource()}
let set;
function App({ first }) {
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, null,
    h(Text, { style: style.text, hoverStyle: { textDecorationLine: "underline" } },
      "a ", h(Text, { style: { textDecorationLine: "none" } }, "plain"),
      h(Text, { style: { fontStyle: "normal" } }, " upright")),
    h(TextInput, { style: style.input, defaultValue: "x" }),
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

/** The style each created Text and TextInput declared, in creation order. */
function created(batches: readonly Batch[]): unknown[] {
  return ops(batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("text" in op.kind)
      return [
        { text: op.kind.text.style, hover: op.kind.text.hover_style ?? null },
      ];
    if ("text_input" in op.kind) return [{ input: op.kind.text_input.style }];
    return [];
  });
}

const emphasised: Declared = {
  text: {
    fontStyle: "italic",
    textDecorationLine: "underline line-through",
    textDecorationColor: "#0000ff",
    textDecorationStyle: "solid",
  },
  input: { fontStyle: "italic" },
};

test("the four keys reach the create declarations of Text, its spans, its overlay and TextInput", () => {
  const realm = mountAndSet<Declared>(bundle, emphasised);
  expect(realm.errors).toEqual([]);
  expect(created(realm.batches)).toEqual([
    {
      // textDecorationStyle "solid" is GPUI's only style, so nothing is sent for it.
      text: {
        font_style: "italic",
        text_decoration_line: "underline_line_through",
        text_decoration_color: [0, 0, 255, 255],
      },
      hover: { text_decoration_line: "underline" },
    },
    // The nested spans declare only what they change: native inherits the rest.
    { text: { text_decoration_line: "none" }, hover: null },
    { text: { font_style: "normal" }, hover: null },
    { input: { font_style: "italic" } },
  ]);
  expectGolden("text-emphasis", realm.batches);
});

test("a change of line sends one style patch, and the same style again sends nothing", () => {
  const realm = mountAndSet(
    bundle,
    emphasised,
    { ...emphasised, text: { textDecorationLine: "line-through" } },
    { ...emphasised, text: { textDecorationLine: "line-through" } },
  );
  expect(realm.errors).toEqual([]);
  expect(realm.batches).toHaveLength(2);
  const last = realm.batches.at(-1);
  expect(last?.ops).toEqual([
    {
      op: "patch",
      id: expect.any(Number),
      props: { style: { set: { text_decoration_line: "line_through" } } },
    },
  ]);
});

test.each<[string, Declared, string]>([
  [
    "an oblique face",
    { text: { fontStyle: "oblique" } },
    "Text style.fontStyle: invalid value oblique",
  ],
  [
    "the wire spelling of a line",
    { text: { textDecorationLine: "line_through" } },
    "Text style.textDecorationLine: invalid value line_through",
  ],
  [
    "a dashed line",
    { text: { textDecorationStyle: "dashed" } },
    "Text style.textDecorationStyle: invalid value dashed",
  ],
  [
    "a decorated input",
    { input: { textDecorationLine: "underline" } },
    "TextInput style.textDecorationLine: unsupported on TextInput",
  ],
  [
    "an italic View",
    { view: { fontStyle: "italic" } },
    "View style.fontStyle: unsupported on View",
  ],
])(
  "%s throws at render, so only the boundary's fallback is sent",
  (_, declared, error) => {
    const realm = mountAndSet<Declared>(bundle, declared);
    const sent = JSON.stringify(realm.batches);
    expect(sent).not.toContain("font_style");
    expect(sent).not.toContain("text_decoration");
    expect(sent).toContain("fallback");
    expect(realm.errors.flat().map(reportedMessage)).toContain(error);
  },
);
