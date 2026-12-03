import { describe, expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle } from "./style.js";

// Per-side border widths, per-corner radii and dashed borders (v63). A side or corner
// key wins over `borderWidth` or `borderRadius` whatever the key order, as in React
// Native; Start and End are left-to-right aliases of Left and Right that win over them.
// Four equal values send a bare number, so styles without a per-side key keep their
// wire bytes.

describe("normalizeStyle", () => {
  test.each([
    ["borderTopWidth", { border_width: [2, 0, 0, 0] }],
    ["borderRightWidth", { border_width: [0, 2, 0, 0] }],
    ["borderBottomWidth", { border_width: [0, 0, 2, 0] }],
    ["borderLeftWidth", { border_width: [0, 0, 0, 2] }],
    ["borderStartWidth", { border_width: [0, 0, 0, 2] }],
    ["borderEndWidth", { border_width: [0, 2, 0, 0] }],
    ["borderTopLeftRadius", { border_radius: [2, 0, 0, 0] }],
    ["borderTopRightRadius", { border_radius: [0, 2, 0, 0] }],
    ["borderBottomRightRadius", { border_radius: [0, 0, 2, 0] }],
    ["borderBottomLeftRadius", { border_radius: [0, 0, 0, 2] }],
    ["borderTopStartRadius", { border_radius: [2, 0, 0, 0] }],
    ["borderTopEndRadius", { border_radius: [0, 2, 0, 0] }],
    ["borderBottomEndRadius", { border_radius: [0, 0, 2, 0] }],
    ["borderBottomStartRadius", { border_radius: [0, 0, 0, 2] }],
  ])("%s 2 alone sends %j on every decorated kind", (key, wire) => {
    for (const component of ["View", "Text", "TextInput", "Image"])
      expect(normalizeStyle({ [key]: 2 } as never, component)).toEqual(wire);
  });

  test("the family keys alone still send a bare number", () => {
    expect(normalizeStyle({ borderWidth: 1, borderRadius: 6 }, "View")).toEqual(
      { border_width: 1, border_radius: 6 },
    );
  });

  test("four equal values send a bare number", () => {
    expect(
      normalizeStyle(
        {
          borderTopWidth: 3,
          borderRightWidth: 3,
          borderBottomWidth: 3,
          borderLeftWidth: 3,
          borderTopLeftRadius: 0,
          borderTopRightRadius: 0,
          borderBottomRightRadius: 0,
          borderBottomLeftRadius: 0,
        },
        "View",
      ),
    ).toEqual({ border_width: 3, border_radius: 0 });
    expect(
      normalizeStyle({ borderWidth: 2, borderStartWidth: 2 }, "View"),
    ).toEqual({ border_width: 2 });
  });

  test("a side or corner beats the family key in either key order", () => {
    for (const style of [
      { borderWidth: 1, borderBottomWidth: 2 },
      { borderBottomWidth: 2, borderWidth: 1 },
    ])
      expect(normalizeStyle(style, "View")).toEqual({
        border_width: [1, 1, 2, 1],
      });
    for (const style of [
      {
        borderRadius: 8,
        borderBottomLeftRadius: 0,
        borderBottomRightRadius: 0,
      },
      {
        borderBottomLeftRadius: 0,
        borderBottomRightRadius: 0,
        borderRadius: 8,
      },
    ])
      expect(normalizeStyle(style, "View")).toEqual({
        border_radius: [8, 8, 0, 0],
      });
    // Precedence is by key, not by array order.
    expect(
      normalizeStyle([{ borderTopWidth: 4 }, { borderWidth: 1 }], "View"),
    ).toEqual({ border_width: [4, 1, 1, 1] });
  });

  test("Start and End win over Left and Right in either key order", () => {
    for (const style of [
      {
        borderLeftWidth: 1,
        borderStartWidth: 2,
        borderRightWidth: 3,
        borderEndWidth: 4,
      },
      {
        borderStartWidth: 2,
        borderLeftWidth: 1,
        borderEndWidth: 4,
        borderRightWidth: 3,
      },
    ])
      expect(normalizeStyle(style, "View")).toEqual({
        border_width: [0, 4, 0, 2],
      });
    for (const style of [
      {
        borderTopLeftRadius: 1,
        borderTopStartRadius: 5,
        borderTopRightRadius: 2,
        borderTopEndRadius: 6,
        borderBottomRightRadius: 3,
        borderBottomEndRadius: 7,
        borderBottomLeftRadius: 4,
        borderBottomStartRadius: 8,
      },
      {
        borderTopStartRadius: 5,
        borderTopLeftRadius: 1,
        borderTopEndRadius: 6,
        borderTopRightRadius: 2,
        borderBottomEndRadius: 7,
        borderBottomRightRadius: 3,
        borderBottomStartRadius: 8,
        borderBottomLeftRadius: 4,
      },
    ])
      expect(normalizeStyle(style, "View")).toEqual({
        border_radius: [5, 6, 7, 8],
      });
  });

  test("a later undefined unsets a side and the family key shows again", () => {
    expect(
      normalizeStyle(
        [
          { borderWidth: 1, borderTopWidth: 4 },
          { borderTopWidth: undefined } as never,
        ],
        "View",
      ),
    ).toEqual({ border_width: 1 });
  });

  test("borderStyle sends dashed, and solid when declared", () => {
    expect(normalizeStyle({ borderStyle: "dashed" }, "View")).toEqual({
      border_style: "dashed",
    });
    // A declared "solid" is sent: in an overlay it must override a dashed base.
    expect(normalizeStyle({ borderStyle: "solid" }, "Image")).toEqual({
      border_style: "solid",
    });
    expect(normalizeStyle({ borderWidth: 1 }, "View")).toEqual({
      border_width: 1,
    });
  });

  test.each([
    ["borderStyle", "dotted"],
    ["borderStyle", "double"],
    ["borderStyle", "none"],
    ["borderStyle", null],
    ["borderTopWidth", -1],
    ["borderEndWidth", "2"],
    ["borderBottomWidth", Number.NaN],
    ["borderLeftWidth", Number.POSITIVE_INFINITY],
    ["borderTopLeftRadius", -0.5],
    ["borderBottomEndRadius", null],
  ])("%s %j is refused as an invalid value", (key, value) => {
    expect(() => normalizeStyle({ [key]: value } as never, "View")).toThrow(
      new TypeError(`View style.${key}: invalid value ${String(value)}`),
    );
  });

  test.each([
    "borderTopColor",
    "borderStartColor",
    "borderBlockColor",
    "borderStartStartRadius",
    "borderEndEndRadius",
    "borderCurve",
  ])("%s stays an unsupported style key", (key) => {
    expect(() => normalizeStyle({ [key]: 1 } as never, "View")).toThrow(
      new TypeError(`View style.${key}: unsupported style key`),
    );
  });
});

describe("overlays", () => {
  test("an overlay side completes the widths from the base", () => {
    expect(
      normalizeOverlay(
        { borderWidth: 1 },
        { borderBottomWidth: 2 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ border_width: [1, 1, 2, 1] });
    expect(
      normalizeOverlay(
        { borderRadius: 6, borderColor: "#000" },
        { borderTopEndRadius: 0 },
        "TextInput",
        "focusStyle",
      ),
    ).toEqual({ border_radius: [6, 0, 6, 6] });
  });

  test("an overlay family key keeps the base's sides, which win over it", () => {
    expect(
      normalizeOverlay(
        { borderTopWidth: 3 },
        { borderWidth: 2 },
        "View",
        "pressedStyle",
      ),
    ).toEqual({ border_width: [3, 2, 2, 2] });
    // Four equal after completion: a bare number, the bytes an overlay sent before.
    expect(
      normalizeOverlay(
        { borderWidth: 1 },
        { borderWidth: 2 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ border_width: 2 });
  });

  test("a solid overlay overrides a dashed base", () => {
    expect(
      normalizeOverlay(
        { borderStyle: "dashed", borderWidth: 1 },
        { borderStyle: "solid" },
        "View",
        "dropStyle",
      ),
    ).toEqual({ border_style: "solid" });
  });

  test("an overlay that sets no border key sends none", () => {
    expect(
      normalizeOverlay(
        { borderBottomWidth: 2 },
        { opacity: 0.5 },
        "View",
        "hoverStyle",
      ),
    ).toEqual({ opacity: 0.5 });
  });
});

// Through the real reconciler and op emitter: the create declarations of a View with a
// bottom-only border, top-only rounding and a dashed hover overlay, a Text box and a
// TextInput with a bottom border; then the patches a change sends.
const source = `
import { createElement as h, useState } from "react";
import { render, Text, TextInput, View } from "./src/index.ts";
let set;
function App({ first }) {
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  return h(View, { style: style.view, hoverStyle: { borderBottomWidth: 2, borderStyle: "dashed" } },
    h(Text, { style: style.text }, "Title"),
    h(TextInput, { style: style.input, defaultValue: "a" }));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Declared {
  view?: unknown;
  text?: unknown;
  input?: unknown;
}

interface Api {
  mount(first: Declared): void;
  set(next: Declared): void;
}

function ops(batches: readonly Batch[]): Op[] {
  return batches.flatMap((batch) => batch.ops);
}

const first: Declared = {
  view: {
    borderWidth: 1,
    borderColor: "#c0c0c0",
    borderTopLeftRadius: 8,
    borderTopRightRadius: 8,
  },
  text: { borderBottomWidth: 1, borderColor: "#000" },
  input: { borderBottomWidth: 1, borderColor: "#888", borderStartWidth: 0 },
};

test("per-side keys reach the creates and the patches", () => {
  const realm = createRealm(bundle);
  const api = realm.globals.api as Api;
  api.mount(first);
  realm.drain();
  // Equal sides go back to a bare number; a dashed base style patches alone.
  api.set({
    ...first,
    view: { borderWidth: 1, borderColor: "#c0c0c0", borderRadius: 8 },
    text: { borderBottomWidth: 1, borderColor: "#000", borderStyle: "dashed" },
  });
  realm.drain();
  expect(realm.errors).toEqual([]);
  const created = ops(realm.batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("view" in op.kind)
      return [{ view: op.kind.view.style, hover: op.kind.view.hover_style }];
    if ("text" in op.kind) return [{ text: op.kind.text.style }];
    if ("text_input" in op.kind) return [{ input: op.kind.text_input.style }];
    return [];
  });
  expect(created).toEqual([
    {
      view: {
        border_width: 1,
        border_color: [192, 192, 192, 255],
        border_radius: [8, 8, 0, 0],
      },
      // The overlay completes from the base: [1, 1, 2, 1].
      hover: { border_width: [1, 1, 2, 1], border_style: "dashed" },
    },
    { text: { border_width: [0, 0, 1, 0], border_color: [0, 0, 0, 255] } },
    {
      input: { border_width: [0, 0, 1, 0], border_color: [136, 136, 136, 255] },
    },
  ]);
  // The Text commits its patch before its parent View.
  const patches = ops(realm.batches).filter((op) => op.op === "patch");
  expect(patches).toEqual([
    {
      op: "patch",
      id: 65537,
      props: {
        style: {
          set: {
            border_width: [0, 0, 1, 0],
            border_color: [0, 0, 0, 255],
            border_style: "dashed",
          },
        },
      },
    },
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: {
            border_width: 1,
            border_color: [192, 192, 192, 255],
            border_radius: 8,
          },
        },
      },
    },
  ]);
  expectGolden("per-side-borders", realm.batches);
});
