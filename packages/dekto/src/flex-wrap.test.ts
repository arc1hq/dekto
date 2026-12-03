import { expect, test } from "vitest";
import type { Batch, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// `flexWrap` and `alignSelf` through the real reconciler and op emitter: the create
// declarations of a View, its child and its overlay, the patch a change sends, the
// Text and TextInput refusal, and values outside the names refused at render.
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
  const [style, change] = useState(first);
  set = (next) => change(() => next);
  const kind = style.kind ?? "view";
  const own = { flexWrap: style.wrap, alignSelf: style.align };
  return h(Boundary, null, h(View, { style: { flexDirection: "row", flexWrap: "wrap" } },
    kind === "text" ? h(Text, { style: own }, "label")
    : kind === "input" ? h(TextInput, { style: own, defaultValue: "x" })
    : h(View, { style: own, hoverStyle: { flexWrap: "nowrap", alignSelf: "stretch" } })));
}
globalThis.api = {
  mount: (first) => render(h(App, { first })),
  set: (next) => set(next),
};`;
const bundle = await compile(source);

interface Declared {
  kind?: "view" | "text" | "input";
  wrap?: unknown;
  align?: unknown;
}

interface Api {
  mount(first: Declared): void;
  set(next: Declared): void;
}

function play(first: Declared, ...next: Declared[]) {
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

/** The style and hover style of each created View, in creation order. */
function views(batches: readonly Batch[]): unknown[] {
  return ops(batches).flatMap((op): unknown[] =>
    op.op === "create" && "view" in op.kind
      ? [{ style: op.kind.view.style, hover: op.kind.view.hover_style ?? null }]
      : [],
  );
}

/** The message of what the realm reported; its errors come from another realm. */
function message(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}

test("flexWrap and alignSelf reach the create declarations and the overlay", () => {
  const realm = play({ wrap: "nowrap", align: "flex-end" });
  expect(realm.errors).toEqual([]);
  expect(views(realm.batches)).toEqual([
    { style: { direction: "row", flex_wrap: "wrap" }, hover: null },
    {
      style: { flex_wrap: "no_wrap", align_self: "end" },
      hover: { flex_wrap: "no_wrap", align_self: "stretch" },
    },
  ]);
});

test("a change sends one style patch with only the wire fields", () => {
  const realm = play(
    { wrap: "nowrap", align: "flex-end" },
    { wrap: "wrap", align: "auto" },
  );
  expect(realm.errors).toEqual([]);
  const last = realm.batches.at(-1);
  expect(last?.ops).toHaveLength(1);
  const [patch] = last?.ops ?? [];
  expect(patch?.op === "patch" && patch.props.style).toEqual({
    set: { flex_wrap: "wrap", align_self: "auto" },
  });
});

test("Text and TextInput take alignSelf", () => {
  for (const kind of ["text", "input"] as const) {
    const realm = play({ kind, align: "center" });
    expect(realm.errors).toEqual([]);
    expect(JSON.stringify(realm.batches)).toContain('"align_self":"center"');
  }
});

test.each([
  ["text", "Text"],
  ["input", "TextInput"],
] as const)(
  "flexWrap on %s throws at render, unsupported on %s",
  (kind, name) => {
    const realm = play({ kind, wrap: "wrap" });
    expect(JSON.stringify(realm.batches)).not.toContain("flex_wrap");
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(realm.errors.flat().map(message)).toContain(
      `${name} style.flexWrap: unsupported on ${name}`,
    );
  },
);

test.each([
  ["wrap", "wrap-reverse"],
  ["wrap", "no_wrap"],
  ["wrap", 1],
  ["align", "baseline"],
  ["align", "start"],
  ["align", null],
] as const)(
  "%s %s throws at render, so only the boundary's fallback is sent",
  (key, value) => {
    const realm = play({ [key]: value });
    const name = key === "wrap" ? "flexWrap" : "alignSelf";
    expect(JSON.stringify(realm.batches)).toContain("fallback");
    expect(JSON.stringify(realm.batches)).not.toContain(
      key === "wrap" ? "no_wrap" : "align_self",
    );
    expect(realm.errors.flat().map(message)).toContain(
      `View style.${name}: invalid value ${String(value)}`,
    );
  },
);
