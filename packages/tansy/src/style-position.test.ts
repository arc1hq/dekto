import { expect, test } from "vitest";
import type { Host } from "./host.js";
import { createEmitter } from "./op-emitter.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema, styleSchema } from "./protocol.schema.js";
import { link, makeElement, type RootNode } from "./shadow-tree.js";
import {
  normalizeOverlay,
  normalizeStyle,
  StyleSheet,
  type ViewStyle,
} from "./style.js";
import { stylesEqual } from "./style-equality.js";
import { enUSLocale } from "./locale.test-helper.js";

function harness() {
  const batches: Batch[] = [];
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    acknowledge() {},
    caught() {},
    listen() {},
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(batch);
    },
  };
  const emitter = createEmitter(
    host,
    (error) => {
      throw error;
    },
    () => false,
  );
  const root: RootNode = { type: "Root", id: 0, first: null, last: null };
  return { batches, emitter, root };
}

test("the inset shorthand fills every edge and per-edge keys override it, in any key order", () => {
  expect(
    normalizeStyle(
      { left: "-10%", inset: 4, position: "absolute", bottom: "auto" },
      "View",
    ),
  ).toEqual({
    position: "absolute",
    inset: [{ points: 4 }, { points: 4 }, "auto", { percent: -10 }],
  });
  expect(normalizeStyle({ top: 0 }, "Text")).toEqual({
    inset: [{ points: 0 }, "auto", "auto", "auto"],
  });
  expect(normalizeStyle({ inset: "auto" }, "View")).toEqual({
    inset: ["auto", "auto", "auto", "auto"],
  });
  expect(
    normalizeStyle(
      { right: -3, bottom: "12.5%", position: "relative" },
      "View",
    ),
  ).toEqual({
    position: "relative",
    inset: ["auto", { points: -3 }, { percent: 12.5 }, "auto"],
  });
  // Arrays merge first; a later edge wins over an earlier shorthand.
  expect(normalizeStyle([{ inset: 1 }, { top: "auto" }], "View")).toEqual({
    inset: ["auto", { points: 1 }, { points: 1 }, { points: 1 }],
  });
  // Position alone sends no inset; inset alone sends no position.
  expect(normalizeStyle({ position: "absolute" }, "View")).toEqual({
    position: "absolute",
  });
});

test.each([
  ["50%", { percent: 50 }],
  ["-50%", { percent: -50 }],
  [".5%", { percent: 0.5 }],
  ["-0.25%", { percent: -0.25 }],
  ["16777216%", { percent: 16777216 }],
  ["-16777216%", { percent: -16777216 }],
  [16777216, { points: 16777216 }],
  [-16777216, { points: -16777216 }],
  [-0.5, { points: -0.5 }],
  ["auto", "auto"],
])("offset %s normalizes to %j and passes the wire schema", (value, wire) => {
  const style = normalizeStyle({ top: value } as ViewStyle, "View");
  expect(style.inset?.[0]).toEqual(wire);
  expect(styleSchema.safeParse(style).success).toBe(true);
});

const invalid: [string, unknown][] = [
  ["top", 16777217],
  ["right", -16777217],
  ["bottom", "16777217%"],
  ["left", "-16777217%"],
  ["inset", Number.NaN],
  ["inset", Number.POSITIVE_INFINITY],
  ["top", Number.NEGATIVE_INFINITY],
  ["top", "NaN%"],
  ["top", "--5%"],
  ["top", "-%"],
  ["top", "%"],
  // "+5%" and "1e3%" are valid signed percentages; these near misses are not.
  ["top", "+-5%"],
  ["top", "1e%"],
  ["top", "5 %"],
  ["top", "5"],
  ["top", "-auto"],
  ["top", null],
  ["top", undefined],
  ["inset", true],
  ["inset", [0, 0, 0, 0]],
  ["position", "fixed"],
  ["position", "Absolute"],
  ["position", null],
  ["position", 1],
];
test.each(invalid)(
  "invalid %s=%s names the component, key and value",
  (key, value) => {
    expect(() => normalizeStyle({ [key]: value } as ViewStyle, "View")).toThrow(
      `View style.${key}: invalid value ${String(value)}`,
    );
  },
);

test("overlays complete inset from the base and send position alone", () => {
  const base = { inset: 2, position: "absolute" as const };
  expect(normalizeOverlay(base, { top: 10 }, "View", "hoverStyle")).toEqual({
    inset: [{ points: 10 }, { points: 2 }, { points: 2 }, { points: 2 }],
  });
  expect(normalizeOverlay({}, { left: "-5%" }, "View", "pressedStyle")).toEqual(
    { inset: ["auto", "auto", "auto", { percent: -5 }] },
  );
  expect(
    normalizeOverlay(base, { position: "relative" }, "View", "focusStyle"),
  ).toEqual({ position: "relative" });
  // A registered overlay's cached normalization is never mutated by completion.
  const styles = StyleSheet.create({ nudge: { bottom: 1 } });
  normalizeOverlay(base, styles.nudge, "View", "hoverStyle");
  expect(normalizeStyle(styles.nudge, "View")).toEqual({
    inset: ["auto", "auto", { points: 1 }, "auto"],
  });
  expect(() =>
    normalizeOverlay(base, JSON.parse('{"top":"x%"}'), "View", "hoverStyle"),
  ).toThrow("View hoverStyle.top: invalid value x%");
});

test("equal inset styles compare equal and emit nothing; a changed edge patches the whole tuple", () => {
  expect(
    stylesEqual(
      normalizeStyle({ inset: 1, left: "-5%" }, "View"),
      normalizeStyle({ top: 1, right: 1, bottom: 1, left: "-5%" }, "View"),
    ),
  ).toBe(true);
  expect(
    stylesEqual(
      normalizeStyle({ inset: 1 }, "View"),
      normalizeStyle({ inset: "1%" }, "View"),
    ),
  ).toBe(false);
  const { emitter, root, batches } = harness();
  const view = makeElement("View", {
    style: { position: "absolute", inset: 0 },
  });
  emitter.place(root, view);
  emitter.flush();
  expect(batches[0]?.ops[0]).toEqual({
    op: "create",
    id: 65536,
    kind: {
      view: {
        style: {
          position: "absolute",
          inset: [{ points: 0 }, { points: 0 }, { points: 0 }, { points: 0 }],
        },
      },
    },
  });
  emitter.update(view, "View", view.props, {
    style: { top: 0, right: 0, bottom: 0, left: 0, position: "absolute" },
  });
  emitter.flush();
  expect(batches).toHaveLength(1);
  emitter.update(view, "View", view.props, {
    style: { position: "absolute", inset: 0, left: "-50%" },
  });
  emitter.flush();
  expect(batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: 65536,
      props: {
        style: {
          set: {
            position: "absolute",
            inset: [
              { points: 0 },
              { points: 0 },
              { points: 0 },
              { percent: -50 },
            ],
          },
        },
      },
    },
  ]);
});

test("an invalid offset throws at instance creation and on update, before anything is sent", () => {
  const { emitter, root, batches } = harness();
  // Render-phase instance creation normalizes, so the bad node never reaches commit.
  expect(() => makeElement("View", { style: { left: -16777217 } })).toThrow(
    "View style.left: invalid value -16777217",
  );
  const parent = makeElement("View", {});
  const child = makeElement("View", { style: { inset: 1 } });
  link(parent, child);
  emitter.place(root, parent);
  emitter.flush();
  expect(batches).toHaveLength(1);
  expect(() =>
    emitter.update(child, "View", child.props, {
      // Untyped JS: the Offset type already rejects this at compile time.
      style: JSON.parse('{"inset":1,"top":"--1%"}'),
    }),
  ).toThrow("View style.top: invalid value --1%");
  emitter.flush();
  expect(batches).toHaveLength(1);
});
