import { expect, test } from "vitest";
import { opsOf } from "./batch-ops.test-helper.js";
import type { Batch } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Which TextInput asks native for the Mac's text-field frame (HUE-1), through the real
// reconciler and emitter. What native draws for the wire field `frame` is tested in Rust.
const script = await compile(`import React from 'react';
import {StyleSheet, TextInput, createRoot} from './src/index.ts';
const root = createRoot(0);
const sheet = StyleSheet.create({box: {borderWidth: 1}, text: {fontSize: 15}});
globalThis.api = {
  sheet,
  show(props) { root.render(React.createElement(TextInput, props)); },
};`);

type Props = Readonly<Record<string, unknown>>;

interface Api {
  readonly sheet: Readonly<Record<"box" | "text", object>>;
  show(props: Props): void;
}

function realm() {
  const realm = createRealm(script);
  const api = realm.globals.api as Api;
  return {
    realm,
    sheet: api.sheet,
    /** Renders the input and returns the batch the commit sent, if any. */
    show(props: Props) {
      const before = realm.batches.length;
      api.show(props);
      realm.drain();
      expect(realm.caught).toEqual([]);
      const sent = realm.batches.slice(before);
      expect(sent.length).toBeLessThanOrEqual(1);
      return sent[0];
    },
  };
}

/** What the one input `batch` creates says about the frame. */
function frameOf(batch: Batch | undefined) {
  const inputs = opsOf(batch, "create").flatMap((op) =>
    "text_input" in op.kind ? [op.kind.text_input] : [],
  );
  expect(inputs).toHaveLength(1);
  return inputs[0]?.frame;
}

test.each([
  ["no style", undefined],
  ["an empty style", {}],
  ["layout alone", { width: 200, margin: 4, flex: 1 }],
  ["its own metrics", { fontSize: 15, lineHeight: 20, padding: 8 }],
  ["a text colour", { color: "#f00", opacity: 0.5 }],
  ["a border style alone", { borderStyle: "dashed" }],
  ["unset keys", { borderWidth: undefined, backgroundColor: undefined }],
  [
    "a later style that unsets",
    [{ borderWidth: 1 }, { borderWidth: undefined }],
  ],
  ["styles that are off", [false, null, undefined]],
])("a TextInput with %s has the frame", (_, style) => {
  const { show } = realm();
  expect(frameOf(show(style === undefined ? {} : { style }))).toBe(true);
  expect(frameOf(realm().show({ style, multiline: true }))).toBe(true);
});

// Zero and transparent are an own box too: they are how an app asks for a bare field.
test.each([
  { backgroundColor: "#fff" },
  { backgroundColor: "transparent" },
  { backgroundColor: "fill" },
  { backgroundColor: { light: "#fff", dark: "#000" } },
  { borderWidth: 1 },
  { borderWidth: 0 },
  { borderTopWidth: 0 },
  { borderBottomWidth: 1 },
  { borderStartWidth: 1 },
  { borderColor: "separator" },
  { borderColor: "transparent" },
  { borderRadius: 4 },
  { borderRadius: 0 },
  { borderTopLeftRadius: 0 },
])("a TextInput with the own box %j has no frame", (style) => {
  expect(frameOf(realm().show({ style }))).toBeUndefined();
  expect(frameOf(realm().show({ style: [{ width: 90 }, [style]] }))).toBe(
    undefined,
  );
});

test("a style sheet's own box counts, and its other keys do not", () => {
  const first = realm();
  expect(frameOf(first.show({ style: first.sheet.box }))).toBeUndefined();
  const second = realm();
  expect(frameOf(second.show({ style: second.sheet.text }))).toBe(true);
});

test("an overlay's box leaves the frame, which only the style's own box takes off", () => {
  const box = { backgroundColor: "#fff", borderWidth: 2, borderRadius: 0 };
  expect(
    frameOf(
      realm().show({
        focusStyle: box,
        hoverStyle: box,
        pressedStyle: box,
        inactiveStyle: box,
      }),
    ),
  ).toBe(true);
});

test("the frame leaves and returns with the own box, in the patch of the style", () => {
  const { show } = realm();
  expect(frameOf(show({ style: { width: 90 } }))).toBe(true);
  const patches = (props: Props) =>
    opsOf(show(props), "patch").map((op) => op.props);
  expect(patches({ style: { width: 90, borderWidth: 0 } })).toEqual([
    {
      style: { set: { width: { points: 90 }, border_width: 0 } },
      frame: { set: false },
    },
  ]);
  // Still an own box, and then still none: the answer did not change.
  expect(patches({ style: { width: 90, borderRadius: 3 } })).toEqual([
    { style: { set: { width: { points: 90 }, border_radius: 3 } } },
  ]);
  expect(patches({ style: { width: 80 } })).toEqual([
    { style: { set: { width: { points: 80 } } }, frame: { set: true } },
  ]);
  expect(patches({})).toEqual([{ style: "reset" }]);
});

test("a stray frame prop decides nothing", () => {
  expect(
    frameOf(realm().show({ frame: true, style: { borderWidth: 0 } })),
  ).toBeUndefined();
  expect(frameOf(realm().show({ frame: false }))).toBe(true);
});
