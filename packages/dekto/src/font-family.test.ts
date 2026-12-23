import { expect, test } from "vitest";
import {
  boundarySource,
  mountAndSet,
  mountAndSetIn,
  reportedMessage,
} from "./app-source.test-helper.js";
import { ops } from "./batch-ops.test-helper.js";
import { type Batch, MAX_FONT_FAMILY_BYTES } from "./protocol.js";
import { fontFamily, genericFontFamily } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";

// `fontFamily` through the real reconciler and op emitter: the create declarations, a
// nested span, a TextInput, an overlay, the patch a change sends, a family the session
// declares in `startup.fonts`, and a value that is neither refused at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, TextInput, View } from "./src/index.ts";
${boundarySource()}
let set;
function App({ first }) {
  const [family, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, null,
    h(Text, { style: { fontFamily: family }, hoverStyle: { fontFamily: "system" } },
      "a ", h(Text, null, "span")),
    h(TextInput, { style: { fontFamily: family }, defaultValue: "x" })));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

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

test("fontFamily reaches the create declarations of Text, its overlay and TextInput", () => {
  const realm = mountAndSet(bundle, "monospace");
  expect(realm.errors).toEqual([]);
  expect(created(realm.batches)).toEqual([
    { text: { font_family: "monospace" }, hover: { font_family: "system" } },
    // The nested span declares nothing: native inherits the family span by span.
    { text: undefined, hover: null },
    { input: { font_family: "monospace" } },
  ]);
});

test("a fontFamily change sends one style patch per node, in one batch", () => {
  const realm = mountAndSet(bundle, "monospace", "system");
  expect(realm.errors).toEqual([]);
  const last = realm.batches.at(-1);
  expect(last?.ops.map((op) => op.op)).toEqual(["patch", "patch"]);
  for (const op of last?.ops ?? [])
    expect(op.op === "patch" && op.props.style).toEqual({
      set: { font_family: "system" },
    });
});

/** What a development build adds to a refused family: the names it would take. */
const takes = (families: string) =>
  `; it takes "system", "monospace" or a family in assets/fonts${families}`;

test.each(["Menlo", "Monospace", "serif", 1, null])(
  "fontFamily %s throws at render, so only the boundary's fallback is sent",
  (family) => {
    const realm = mountAndSet(bundle, family);
    expect(JSON.stringify(realm.batches)).not.toContain("font_family");
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(realm.errors.flat().map(reportedMessage)).toContain(
      `Text style.fontFamily: invalid value ${String(family)}${takes(", which has none")}`,
    );
  },
);

test("a refused family's stack goes on to the app's element that named it", () => {
  // React's own stack holds only React and Dekto: the element is made after App returned.
  const realm = mountAndSet(bundle, "Georgai");
  // The realm's errors are of its own Error, so they are found by their message.
  const [stack] = realm.errors
    .flat()
    .filter((value) => reportedMessage(value).includes("Georgai"))
    .map((value) => String(Reflect.get(Object(value), "stack")));
  expect(stack).toMatch(/\n\s*at App \(/);
  // React's line for the host element itself, which names no place, is left out.
  expect(stack).not.toMatch(/\n\s*at Text(?: \(<anonymous>\))?\n/);
});

test("a production build refuses a family without the list", async () => {
  const production = await compile(source, { production: true });
  const realm = mountAndSetIn(
    createRealm(production, { fonts: ["Inter"] }),
    "Georgai",
  );
  expect(JSON.stringify(realm.batches)).not.toContain("font_family");
  expect(realm.errors.flat().map(reportedMessage)).toContain(
    "Text style.fontFamily: invalid value Georgai",
  );
});

test("a family the session declares reaches Text, its overlay and TextInput", () => {
  const realm = mountAndSetIn(
    createRealm(bundle, { fonts: ["Inter", "Lora"] }),
    "Inter",
    "Lora",
  );
  expect(realm.errors).toEqual([]);
  expect(created(realm.batches)).toEqual([
    { text: { font_family: "Inter" }, hover: { font_family: "system" } },
    { text: undefined, hover: null },
    { input: { font_family: "Inter" } },
  ]);
  for (const op of realm.batches.at(-1)?.ops ?? [])
    expect(op.op === "patch" && op.props.style).toEqual({
      set: { font_family: "Lora" },
    });
});

test.each([
  ["Roboto", ["Inter", "Lora"]],
  ["inter", ["Inter", "Lora"]],
  ["Inter", []],
])(
  "fontFamily %s throws at render in a session declaring %j",
  (family, fonts) => {
    const realm = mountAndSetIn(createRealm(bundle, { fonts }), family);
    expect(JSON.stringify(realm.batches)).not.toContain("font_family");
    expect(realm.errors.flat().map(reportedMessage)).toContain(
      `Text style.fontFamily: invalid value ${family}${takes(fonts.length === 0 ? ", which has none" : `: ${fonts.join(", ")}`)}`,
    );
  },
);

// The wire schema, apart from any session.
test("font families are exactly the two generic names", () => {
  for (const family of ["system", "monospace"]) {
    const decoded = genericFontFamily.parse(JSON.parse(JSON.stringify(family)));
    expect(JSON.stringify(decoded)).toBe(JSON.stringify(family));
  }
  for (const family of ["Monospace", "Menlo", "", null, 0]) {
    expect(genericFontFamily.safeParse(family).success).toBe(false);
  }
});

// Membership in the session's declared families is a decode check (v67); the schema
// checks only the grammar, as Rust's serde shim does.
test("a font family is a generic spelling or a family name by its grammar", () => {
  for (const family of ["system", "monospace", "Inter", "EB-Garamond_2"]) {
    expect(fontFamily.parse(family)).toBe(family);
  }
  for (const family of [
    "Monospace",
    "SYSTEM",
    "Inter Display",
    "1Inter",
    "_Inter",
    "Ïnter",
    "A".repeat(MAX_FONT_FAMILY_BYTES + 1),
    "",
    null,
    0,
  ]) {
    expect(fontFamily.safeParse(family).success).toBe(false);
  }
});
