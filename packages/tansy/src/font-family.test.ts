import { expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// `fontFamily` through the real reconciler and op emitter: the create declarations, a
// nested span, a TextInput, an overlay, the patch a change sends, and a value outside
// the two names refused at render.
const source = `
import { Component, createElement as h, useState } from "react";
import { render, Text, TextInput, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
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
  const realm = play("monospace");
  expect(realm.errors).toEqual([]);
  expect(created(realm.batches)).toEqual([
    { text: { font_family: "monospace" }, hover: { font_family: "system" } },
    // The nested span declares nothing: native inherits the family span by span.
    { text: undefined, hover: null },
    { input: { font_family: "monospace" } },
  ]);
});

test("a fontFamily change sends one style patch per node, in one batch", () => {
  const realm = play("monospace", "system");
  expect(realm.errors).toEqual([]);
  const last = realm.batches.at(-1);
  expect(last?.ops.map((op) => op.op)).toEqual(["patch", "patch"]);
  for (const op of last?.ops ?? [])
    expect(op.op === "patch" && op.props.style).toEqual({
      set: { font_family: "system" },
    });
});

/** The message of what the realm reported; its errors come from another realm. */
function message(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}

test.each(["Menlo", "Monospace", "serif", 1, null])(
  "fontFamily %s throws at render, so only the boundary's fallback is sent",
  (family) => {
    const realm = play(family);
    expect(JSON.stringify(realm.batches)).not.toContain("font_family");
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(realm.errors.flat().map(message)).toContain(
      `Text style.fontFamily: invalid value ${String(family)}`,
    );
  },
);
