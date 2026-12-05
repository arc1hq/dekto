import { expect, test } from "vitest";
import {
  boundarySource,
  mountAndSet,
  reportedMessage,
} from "./app-source.test-helper.js";
import { ops } from "./batch-ops.test-helper.js";
import { compile } from "./realm.test-helper.js";

// `rowGap`, `columnGap` and `alignContent` through the real reconciler and op emitter:
// the create declarations of a View, a Text and an overlay, the patch a change sends,
// the reset a removal sends, and values the wire refuses, thrown at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, View } from "./src/index.ts";
${boundarySource()}
let set;
function App({ first }) {
  const [lines, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, { style: { width: 300 } },
    h(View, {
      style: { flexWrap: "wrap", height: 120, gap: 4, ...lines },
      hoverStyle: { rowGap: 12, alignContent: "space-evenly" },
    }),
    h(Text, { style: { rowGap: 1, columnGap: 2, alignContent: "center" } }, "label")));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

const base = { flex_wrap: "wrap", height: { points: 120 }, gap: 4 };

test("the line keys reach the create declarations of a View, a Text and an overlay", () => {
  const realm = mountAndSet(bundle, {
    rowGap: 8,
    columnGap: 0,
    alignContent: "flex-end",
  });
  expect(realm.errors).toEqual([]);
  const created = ops(realm.batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("view" in op.kind)
      return [
        { style: op.kind.view.style, hover: op.kind.view.hover_style ?? null },
      ];
    if ("text" in op.kind) return [{ text: op.kind.text.style }];
    return [];
  });
  expect(created).toEqual([
    { style: { width: { points: 300 } }, hover: null },
    {
      style: { ...base, row_gap: 8, column_gap: 0, align_content: "end" },
      hover: { row_gap: 12, align_content: "space_evenly" },
    },
    { text: { row_gap: 1, column_gap: 2, align_content: "center" } },
  ]);
});

test("a change sends one style patch, and removing a key resets its field", () => {
  const realm = mountAndSet(
    bundle,
    { rowGap: 8, alignContent: "stretch" },
    { rowGap: 8, columnGap: 6, alignContent: "space-between" },
    { columnGap: 6 },
    {},
  );
  expect(realm.errors).toEqual([]);
  const patches = realm.batches.slice(-3).map((batch) => batch.ops);
  const patch = (set: object) => [
    { op: "patch", id: expect.any(Number), props: { style: { set } } },
  ];
  expect(patches).toEqual([
    patch({
      ...base,
      row_gap: 8,
      column_gap: 6,
      align_content: "space_between",
    }),
    patch({ ...base, column_gap: 6 }),
    patch(base),
  ]);
});

test.each([
  ["rowGap", -1],
  ["rowGap", "4"],
  ["columnGap", Number.NaN],
  ["columnGap", 2 ** 24 + 2],
  ["alignContent", "start"],
  ["alignContent", "normal"],
  ["alignContent", null],
])(
  "%s %s throws at render, so only the boundary's fallback is sent",
  (key, value) => {
    const realm = mountAndSet(bundle, { [key]: value });
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(JSON.stringify(realm.batches)).not.toContain("flex_wrap");
    expect(realm.errors.flat().map(reportedMessage)).toContain(
      `View style.${key}: invalid value ${String(value)}`,
    );
  },
);
