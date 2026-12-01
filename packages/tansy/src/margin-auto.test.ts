import { describe, expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { marginSchema, styleSchema } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { normalizeOverlay, normalizeStyle } from "./style.js";

// `"auto"` margin edges (v60): every margin key takes "auto", the shorthands resolve it
// by specificity into one wire tuple, an overlay completes it from the base, and the
// wire carries it as the string "auto" beside bare point numbers.

describe("normalizeStyle", () => {
  test.each([
    ["marginTop", ["auto", 0, 0, 0]],
    ["marginRight", [0, "auto", 0, 0]],
    ["marginBottom", [0, 0, "auto", 0]],
    ["marginLeft", [0, 0, 0, "auto"]],
    ["marginHorizontal", [0, "auto", 0, "auto"]],
    ["marginVertical", ["auto", 0, "auto", 0]],
    ["margin", ["auto", "auto", "auto", "auto"]],
  ])("%s: auto sends %j", (key, margin) => {
    expect(normalizeStyle({ [key]: "auto" }, "View")).toEqual({ margin });
  });

  test("auto and points resolve by specificity, the side over its axis over margin", () => {
    expect(
      normalizeStyle(
        { margin: "auto", marginHorizontal: 4, marginLeft: "auto" },
        "View",
      ),
    ).toEqual({ margin: ["auto", 4, "auto", "auto"] });
    expect(
      normalizeStyle(
        { margin: 8, marginVertical: "auto", marginTop: -2 },
        "Text",
      ),
    ).toEqual({ margin: [-2, 8, "auto", 8] });
    // A later array entry overrides an earlier one, auto or not.
    expect(
      normalizeStyle([{ marginLeft: "auto" }, { marginLeft: 3 }], "View"),
    ).toEqual({ margin: [0, 0, 0, 3] });
  });

  test("an overlay that sets one edge keeps the base's auto edges", () => {
    const base = { marginLeft: "auto" as const, width: 40 };
    expect(
      normalizeOverlay(base, { marginTop: 4 }, "View", "hoverStyle"),
    ).toEqual({ margin: [4, 0, 0, "auto"] });
    expect(
      normalizeOverlay(
        { margin: 2 },
        { marginHorizontal: "auto" },
        "View",
        "pressedStyle",
      ),
    ).toEqual({ margin: [2, "auto", 2, "auto"] });
  });

  test.each([
    ["marginLeft", "50%"],
    ["marginLeft", "Auto"],
    ["marginLeft", " auto"],
    ["margin", "auto "],
    ["marginHorizontal", null],
    ["paddingTop", "auto"],
    ["padding", "auto"],
    ["paddingHorizontal", "auto"],
  ])("%s %j is refused with today's wording", (key, value) => {
    expect(() => normalizeStyle({ [key]: value }, "View")).toThrow(
      `View style.${key}: invalid value ${String(value)}`,
    );
  });
});

describe("the wire schema", () => {
  test("a margin edge is finite signed points or the string auto", () => {
    for (const margin of [
      ["auto", 0, 0, "auto"],
      [0, "auto", -1, 2],
      ["auto", "auto", "auto", "auto"],
      [-16777216, 16777216, 0.25, -0.5],
    ]) {
      expect(marginSchema.safeParse(margin).success, String(margin)).toBe(true);
      expect(styleSchema.safeParse({ margin }).success).toBe(true);
    }
    for (const margin of [
      ["Auto", 0, 0, 0],
      ["50%", 0, 0, 0],
      [{ percent: 5 }, 0, 0, 0],
      [{ points: 5 }, 0, 0, 0],
      [true, 0, 0, 0],
      [null, 0, 0, 0],
      ["auto", 0, 0],
      ["auto", 0, 0, 0, 0],
      [16777218, 0, 0, 0],
      "auto",
    ]) {
      expect(marginSchema.safeParse(margin).success, String(margin)).toBe(
        false,
      );
      expect(styleSchema.safeParse({ margin }).success).toBe(false);
    }
    // Padding keeps its numeric edges.
    expect(styleSchema.safeParse({ padding: ["auto", 0, 0, 0] }).success).toBe(
      false,
    );
  });
});

// Through the real reconciler and op emitter: a create, a patch from points to auto and
// back, a hover overlay over an auto base edge, and a refused value thrown at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
let set;
function App({ first }) {
  const [margins, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, { style: { flexDirection: "row", width: 300 } },
    h(View, { style: { width: 20, height: 20, ...margins }, hoverStyle: { marginTop: 4 } })));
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

function play(first: unknown, ...next: unknown[]) {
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

/** The message of what the realm reported; its errors come from another realm. */
function message(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}

const sized = { width: { points: 20 }, height: { points: 20 } };

describe("the reconciler", () => {
  test("a create declares auto edges in the style and completes the hover overlay", () => {
    const realm = play({ marginLeft: "auto" });
    expect(realm.errors).toEqual([]);
    const created = ops(realm.batches).flatMap((op): unknown[] =>
      op.op === "create" && "view" in op.kind
        ? [{ style: op.kind.view.style, hover: op.kind.view.hover_style }]
        : [],
    );
    expect(created).toContainEqual({
      style: { ...sized, margin: [0, 0, 0, "auto"] },
      hover: { margin: [4, 0, 0, "auto"] },
    });
  });

  test("points to auto and back each send one style patch", () => {
    const realm = play(
      { marginLeft: 8 },
      { marginLeft: "auto" },
      { marginLeft: "auto" },
      { marginLeft: 8 },
    );
    expect(realm.errors).toEqual([]);
    // The repeated auto render sends nothing.
    const patches = ops(realm.batches).flatMap((op) =>
      op.op === "patch"
        ? [{ style: op.props.style, hover: op.props.hover_style }]
        : [],
    );
    const patch = (margin: unknown[]) => ({
      style: { set: { ...sized, margin } },
      hover: { set: { margin: [4, ...margin.slice(1)] } },
    });
    expect(patches).toEqual([patch([0, 0, 0, "auto"]), patch([0, 0, 0, 8])]);
  });

  test.each([
    ["marginLeft", "50%"],
    ["marginLeft", "AUTO"],
    ["paddingLeft", "auto"],
  ])(
    "%s %s throws at render, so only the boundary's fallback is sent",
    (key, value) => {
      const realm = play({ [key]: value });
      expect(JSON.stringify(realm.batches)).toContain("fallback");
      expect(realm.errors.flat().map(message)).toContain(
        `View style.${key}: invalid value ${String(value)}`,
      );
    },
  );
});
