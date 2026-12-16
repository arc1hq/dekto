import { expect, test } from "vitest";
import { PROTOCOL_VERSION } from "./protocol.js";
import { eventSchema } from "./protocol.schema.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { MAX_LAYOUT_POINTS } from "./style.js";
import { isBatch } from "./validate.js";

// CTL-1's wire: what the golden fixtures `focus-request`, `scroll-request` and
// `layout-interests` cannot say, because JSON has no `undefined` and no non-finite number,
// and because Rust prints an integral float in another way than JavaScript.

const valid = (...ops: unknown[]) =>
  isBatch({ version: PROTOCOL_VERSION, ops });
const created = (tag: string, props: object) =>
  valid({ op: "create", id: 65536, kind: { [tag]: props } });
const image = { source: { request: 1, value: { bundle: "a.png" } } };

test("an undefined field of a focus or scroll request is malformed, not absent", () => {
  const focus = { op: "focus", id: 65536, focused: true };
  expect(valid(focus)).toBe(true);
  expect(valid({ ...focus, focused: undefined })).toBe(false);
  expect(valid({ ...focus, id: undefined })).toBe(false);
  for (const target of [{ index: 0 }, { offset: 8 }, { end: true }]) {
    const scroll = { op: "scroll_list", id: 65536, ...target };
    expect(valid({ ...scroll, animated: true })).toBe(true);
    expect(valid({ ...scroll, animated: undefined })).toBe(false);
  }
});

test.each([
  ["view", "stick_to_end", {}],
  ["view", "at_end_change", {}],
  ["view", "default_action", {}],
  ["view", "layout_change", {}],
  ["text", "layout_change", {}],
  ["text_input", "layout_change", {}],
  ["text_input", "frame", {}],
  ["image", "layout_change", image],
])("an undefined %s %s is malformed, not absent", (tag, prop, required) => {
  expect(created(tag, { ...required, [prop]: true })).toBe(true);
  expect(created(tag, { ...required, [prop]: undefined })).toBe(false);
  const patched = (patch: unknown) =>
    valid({ op: "patch", id: 65536, props: { [prop]: patch } });
  expect(patched({ set: true })).toBe(true);
  expect(patched({ set: undefined })).toBe(false);
  expect(patched(undefined)).toBe(false);
});

test.each([
  ["item_extent", {}],
  ["item_extent", { windowed: true }],
  ["estimated_item_extent", {}],
  ["estimated_item_extent", { windowed: true }],
])(
  "an undefined stick_to_end of a list with %s %j is malformed",
  (extent, windowed) => {
    const list = { axis: "vertical", [extent]: 40, ...windowed };
    expect(created("view", { list: { ...list, stick_to_end: false } })).toBe(
      true,
    );
    expect(
      created("view", { list: { ...list, stick_to_end: undefined } }),
    ).toBe(false);
  },
);

test("a layout_change takes its exact bounds and no number past them", () => {
  const event = {
    node: 65536,
    kind: "layout_change",
    x: 0,
    y: 0,
    width: 0,
    height: 0,
    priority: "continuous",
  };
  const takes = (field: string, value: unknown) =>
    eventSchema.safeParse({ ...event, [field]: value }).success;
  expect(eventSchema.safeParse(event).success).toBe(true);
  for (const field of ["x", "y", "width", "height"]) {
    expect(takes(field, MAX_LAYOUT_POINTS)).toBe(true);
    for (const value of [
      MAX_LAYOUT_POINTS + 2,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
      undefined,
    ])
      expect(takes(field, value), `${field} ${value}`).toBe(false);
  }
  for (const field of ["x", "y"]) {
    expect(takes(field, -MAX_LAYOUT_POINTS)).toBe(true);
    expect(takes(field, -MAX_LAYOUT_POINTS - 2)).toBe(false);
  }
  for (const field of ["width", "height"]) expect(takes(field, -1)).toBe(false);
});

test("an undefined at_end is malformed", () => {
  const event = {
    node: 65536,
    kind: "at_end_change",
    at_end: true,
    priority: "continuous",
  };
  expect(eventSchema.safeParse(event).success).toBe(true);
  expect(eventSchema.safeParse({ ...event, at_end: undefined }).success).toBe(
    false,
  );
});

test("the two events reach a live element, run no handler and raise nothing", async () => {
  // Handlers of other events, so that a kind falling into a neighbour's shows. The two
  // events' own are in scroll-and-layout.test.ts.
  const script = await compile(`import React from 'react';
import {createRoot, Text, View} from './src/index.ts';
const h = React.createElement;
globalThis.ran = [];
const handlers = Object.fromEntries(
  ['onPress', 'onFocus', 'onBlur', 'onKeyDown', 'onKeyUp', 'onListRange', 'onSplitChange', 'onContextMenu', 'onDismiss']
    .map((name) => [name, () => globalThis.ran.push(name)]));
globalThis.render = () => createRoot(0).render(h('View', handlers, h(Text, null, 'a')));`);
  const realm = createRealm(script);
  (realm.globals.render as () => void)();
  realm.drain();
  const op = realm.batches[0]?.ops.find(
    (candidate) => candidate.op === "create" && candidate.kind.view,
  );
  if (op?.op !== "create") throw new Error("the View was not created");
  const batches = realm.batches.length;
  realm.deliver({ node: op.id, kind: "focus", priority: "discrete" });
  realm.deliver({
    node: op.id,
    kind: "layout_change",
    x: 0,
    y: 8.5,
    width: 320,
    height: 48,
    priority: "continuous",
  });
  realm.deliver({
    node: op.id,
    kind: "at_end_change",
    at_end: false,
    priority: "continuous",
  });
  realm.drain();
  // The focus shows that the handlers are live.
  expect(realm.globals.ran).toEqual(["onFocus"]);
  expect(realm.errors).toEqual([]);
  expect(realm.batches).toHaveLength(batches);
});
