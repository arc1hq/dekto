import { describe, expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle } from "./style.js";

// Logical edges are left-to-right aliases: Start is Left and End is Right. As in Yoga,
// a Start or End key wins over the Left or Right key of the same family whatever their
// order, and both win over the Horizontal key and the family key.

describe("normalizeStyle", () => {
  test.each([
    ["marginStart", 4, { margin: [0, 0, 0, 4] }],
    ["marginEnd", -4, { margin: [0, -4, 0, 0] }],
    ["marginStart", "auto", { margin: [0, 0, 0, "auto"] }],
    ["marginEnd", "auto", { margin: [0, "auto", 0, 0] }],
    ["paddingStart", 3, { padding: [0, 0, 0, 3] }],
    ["paddingEnd", 3, { padding: [0, 3, 0, 0] }],
    ["start", 5, { inset: ["auto", "auto", "auto", { points: 5 }] }],
    ["end", -5, { inset: ["auto", { points: -5 }, "auto", "auto"] }],
    ["start", "-10%", { inset: ["auto", "auto", "auto", { percent: -10 }] }],
    ["end", "auto", { inset: ["auto", "auto", "auto", "auto"] }],
  ])("%s %j alone sends %j", (key, value, wire) => {
    expect(normalizeStyle({ [key]: value }, "View")).toEqual(wire);
    expect(normalizeStyle({ [key]: value }, "Text")).toEqual(wire);
  });

  test("Start and End win over Left and Right in either key order", () => {
    for (const style of [
      { marginLeft: 1, marginStart: 2, marginRight: 3, marginEnd: 4 },
      { marginStart: 2, marginLeft: 1, marginEnd: 4, marginRight: 3 },
    ])
      expect(normalizeStyle(style, "View")).toEqual({ margin: [0, 4, 0, 2] });
    expect(normalizeStyle({ paddingEnd: 6, paddingRight: 1 }, "View")).toEqual({
      padding: [0, 6, 0, 0],
    });
    expect(normalizeStyle({ start: 7, left: 1, right: 2 }, "View")).toEqual({
      inset: ["auto", { points: 2 }, "auto", { points: 7 }],
    });
    expect(normalizeStyle({ right: 2, end: "20%" }, "View")).toEqual({
      inset: ["auto", { percent: 20 }, "auto", "auto"],
    });
  });

  test("they win over the Horizontal and family keys, and leave the other edges", () => {
    expect(
      normalizeStyle(
        { margin: 1, marginHorizontal: 2, marginStart: 3 },
        "View",
      ),
    ).toEqual({ margin: [1, 2, 1, 3] });
    expect(
      normalizeStyle({ padding: 1, paddingVertical: 2, paddingEnd: 9 }, "View"),
    ).toEqual({ padding: [2, 9, 2, 1] });
    expect(normalizeStyle({ inset: 4, end: 0 }, "View")).toEqual({
      inset: [{ points: 4 }, { points: 0 }, { points: 4 }, { points: 4 }],
    });
  });

  test("precedence is by key, not by array order", () => {
    expect(
      normalizeStyle([{ marginStart: 4 }, { marginLeft: 8 }], "View"),
    ).toEqual({ margin: [0, 0, 0, 4] });
    // A later undefined unsets the logical key and the physical one shows again.
    expect(
      normalizeStyle(
        [
          { marginStart: 4, marginLeft: 8 },
          { marginStart: undefined } as never,
        ],
        "View",
      ),
    ).toEqual({ margin: [0, 0, 0, 8] });
  });

  test.each([
    ["paddingStart", "auto"],
    ["paddingEnd", "auto"],
    ["paddingStart", -1],
    ["marginStart", "50%"],
    ["marginEnd", null],
    ["start", "abc"],
    ["end", null],
  ])("%s %j is refused with today's wording", (key, value) => {
    expect(() => normalizeStyle({ [key]: value }, "View")).toThrow(
      new TypeError(`View style.${key}: invalid value ${String(value)}`),
    );
  });
});

describe("overlays", () => {
  test("a logical overlay edge completes from the base", () => {
    expect(
      normalizeOverlay(
        { marginLeft: 2 },
        { marginStart: 6 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ margin: [0, 0, 0, 6] });
    expect(
      normalizeOverlay(
        { padding: 1 },
        { paddingEnd: 5 },
        "Text",
        "pressedStyle",
      ),
    ).toEqual({ padding: [1, 5, 1, 1] });
    expect(
      normalizeOverlay(
        { position: "absolute", top: 1 },
        { end: 3 },
        "View",
        "focusStyle",
      ),
    ).toEqual({ inset: [{ points: 1 }, { points: 3 }, "auto", "auto"] });
  });

  test("a base Start edge wins over an overlay's Left edge", () => {
    expect(
      normalizeOverlay(
        { marginStart: 4 },
        { marginLeft: 8 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ margin: [0, 0, 0, 4] });
  });
});

// Through the real reconciler and op emitter: a create and a patch.
const source = `
import { createElement as h, useState } from "react";
import { render, View } from "./src/index.ts";
let set;
function App({ first }) {
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  return h(View, { style: { width: 20, ...style } });
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Api {
  mount(first: unknown): void;
  set(next: unknown): void;
}

function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

describe("the reconciler", () => {
  test("logical keys reach the create and a patch as physical edges", () => {
    const realm = createRealm(bundle);
    const api = realm.globals.api as Api;
    api.mount({ marginStart: 4, paddingEnd: 2, position: "absolute", end: 1 });
    realm.drain();
    api.set({ marginLeft: 4, paddingRight: 2, position: "absolute", right: 1 });
    realm.drain();
    api.set({ marginEnd: 4 });
    realm.drain();
    expect(realm.errors).toEqual([]);
    const style = {
      width: { points: 20 },
      margin: [0, 0, 0, 4],
      padding: [0, 2, 0, 0],
      position: "absolute",
      inset: ["auto", { points: 1 }, "auto", "auto"],
    };
    expect(ops(realm.batches)).toEqual([
      { op: "create", id: 65536, kind: { view: { style } } },
      { op: "append", parent: 0, child: 65536 },
      {
        op: "patch",
        id: 65536,
        props: {
          style: { set: { width: { points: 20 }, margin: [0, 4, 0, 0] } },
        },
      },
    ]);
  });
});
