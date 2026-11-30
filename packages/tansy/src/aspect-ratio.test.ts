import { expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// `aspectRatio` through the real reconciler and op emitter: the create declarations
// of a View, an Image, a Text and its overlay, the patch a change sends, and values
// outside 2^-24..=2^24 (React Native's "16 / 9" string among them) refused at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { Image, render, Text, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
let set;
function App({ first }) {
  const [ratio, change] = useState(first);
  set = (next) => change(() => next);
  return h(Boundary, null, h(View, { style: { width: 300 } },
    h(View, {
      style: { width: "100%", aspectRatio: ratio },
      pressedStyle: { aspectRatio: 1 },
    }),
    h(Image, { source: { bundle: "a.png" }, style: { width: 120, aspectRatio: 4 / 3 } }),
    h(Text, { style: { aspectRatio: 2 } }, "label")));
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

test("aspectRatio reaches the create declarations of every kind and the overlay", () => {
  const realm = play(16 / 9);
  expect(realm.errors).toEqual([]);
  const created = ops(realm.batches).flatMap((op): unknown[] => {
    if (op.op !== "create") return [];
    if ("view" in op.kind)
      return [
        {
          style: op.kind.view.style,
          pressed: op.kind.view.pressed_style ?? null,
        },
      ];
    if ("image" in op.kind) return [{ image: op.kind.image.style }];
    if ("text" in op.kind) return [{ text: op.kind.text.style }];
    return [];
  });
  expect(created).toEqual([
    { style: { width: { points: 300 } }, pressed: null },
    {
      style: { width: { percent: 100 }, aspect_ratio: 16 / 9 },
      pressed: { aspect_ratio: 1 },
    },
    { image: { width: { points: 120 }, aspect_ratio: 4 / 3 } },
    { text: { aspect_ratio: 2 } },
  ]);
});

test("a changed ratio sends one style patch, and removing it resets the field", () => {
  const realm = play(16 / 9, 0.5, undefined);
  expect(realm.errors).toEqual([]);
  const patches = realm.batches.slice(-2).map((batch) => batch.ops);
  expect(patches).toEqual([
    [
      {
        op: "patch",
        id: expect.any(Number),
        props: {
          style: { set: { width: { percent: 100 }, aspect_ratio: 0.5 } },
        },
      },
    ],
    [
      {
        op: "patch",
        id: expect.any(Number),
        props: { style: { set: { width: { percent: 100 } } } },
      },
    ],
  ]);
});

test.each([
  0,
  -1,
  2 ** -25,
  2 ** 24 + 2,
  Number.NaN,
  Number.POSITIVE_INFINITY,
  null,
  "16 / 9",
  "1.5",
])(
  "aspectRatio %s throws at render, so only the boundary's fallback is sent",
  (value) => {
    const realm = play(value);
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(JSON.stringify(realm.batches)).not.toContain("aspect_ratio");
    expect(realm.errors.flat().map(message)).toContain(
      `View style.aspectRatio: invalid value ${String(value)}`,
    );
  },
);
