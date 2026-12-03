import { describe, expect, test } from "vitest";
import type { Batch } from "./protocol.js";
import {
  compile,
  createRealm,
  listRowsRejections,
} from "./realm.test-helper.js";

// A List whose own update is refused in the commit that also changes its rows. React
// places, removes and moves the rows before the List's update throws, so that batch
// carries child edits for the list; core applies it only with the `list_rows` that
// matches them. Then the boundary shows its fallback, or the root unmounts.
const source = `
import { Component, createElement as h, useState } from "react";
import { List, render, Text, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: null };
  static getDerivedStateFromError(error) { return { failed: String(error) } }
  render() {
    return this.state.failed === null ? this.props.children : h(Text, null, "fallback " + this.state.failed);
  }
}
const kinds = {
  selectable: { selectionMode: "single" },
  multiple: { selectionMode: "multiple" },
  plain: {},
  windowed: { windowed: true },
  "windowed selectable": { windowed: true, selectionMode: "single" },
  "windowed sticky": { windowed: true, stickyHeaderIndices: [30] },
};
const row = ({ item }) => h(Text, null, item);
let set;
function App({ kind, boundary, first }) {
  const [value, change] = useState(() => first);
  set = (next) => change(() => next);
  const list = h(List, {
    data: value.data,
    keyExtractor: String,
    itemExtent: 20,
    renderItem: row,
    accessibilityLabel: value.label,
    ...kinds[value.kind ?? kind],
  });
  return h(View, null, h(Text, null, "sibling"), boundary ? h(Boundary, null, list) : list);
}
globalThis.api = {
  mount: (kind, boundary, value) => render(h(App, { kind, boundary, first: value })),
  set: (value) => set(value),
};`;

const bundles = {
  production: await compile(source, { production: true }),
  development: await compile(source),
};

interface Value {
  readonly data: readonly string[];
  readonly label: unknown;
  /** The kind this value shows, when it is not the mounted one. */
  readonly kind?: string;
}

interface Api {
  mount(kind: string, boundary: boolean, value: Value): void;
  set(value: Value): void;
}

/** The ID of the first View created with a list config. */
function listId(batches: readonly Batch[]): number | undefined {
  for (const op of batches.flatMap((batch) => batch.ops))
    if (op.op === "create" && "view" in op.kind && op.kind.view.list)
      return op.id;
  return undefined;
}

/** Each node's parent after every batch applied. */
function parents(batches: readonly Batch[]): Map<number, number> {
  const parent = new Map<number, number>();
  for (const op of batches.flatMap((batch) => batch.ops))
    if (op.op === "append" || op.op === "insert")
      parent.set(op.child, op.parent);
    else if (op.op === "remove") parent.delete(op.child);
  return parent;
}

/** Mounts `kind` showing `first`, then shows `next`. */
function play(
  flavour: keyof typeof bundles,
  kind: string,
  boundary: boolean,
  first: Value,
  next: Value,
) {
  const realm = createRealm(bundles[flavour], { environmentService: true });
  const api = realm.globals.api as Api;
  api.mount(kind, boundary, first);
  realm.drain();
  api.set(next);
  realm.drain();
  const sent = realm.batches.flatMap(({ ops }) => ops);
  const list = listId(realm.batches);
  const parent = parents(realm.batches);
  return {
    batches: realm.batches,
    rejected: [
      ...realm.errors
        .map((entry) => String(entry[0]))
        .filter((text) => /commit failed|rejected/.test(text)),
      ...listRowsRejections(realm.batches),
    ],
    fallback: sent
      .flatMap((op) =>
        op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
      )
      .find((text) => text.startsWith("fallback ")),
    listAttached: list !== undefined && parent.has(list),
    rootChildren: [...parent.values()].filter((id) => id === 0).length,
  };
}

const edits = {
  grows: [
    ["a", "b"],
    ["a", "b", "c"],
  ],
  shrinks: [
    ["a", "b", "c"],
    ["a", "b"],
  ],
  reorders: [
    ["a", "b", "c"],
    ["c", "a", "b"],
  ],
  "keeps its rows": [
    ["a", "b"],
    ["a", "b"],
  ],
} as const;
const kinds = [
  "selectable",
  "multiple",
  "plain",
  "windowed",
  "windowed selectable",
] as const;
const REFUSED = "fallback TypeError: accessibilityLabel must be a string";

describe.each(["production", "development"] as const)("%s", (flavour) => {
  describe.each(kinds)("a %s List", (kind) => {
    describe.each(Object.entries(edits))("that %s", (_, [before, after]) => {
      test("with a valid update is applied", () => {
        const result = play(
          flavour,
          kind,
          true,
          { data: before, label: "ok" },
          { data: after, label: "ok" },
        );
        expect(result.rejected).toEqual([]);
        expect(result.fallback).toBeUndefined();
        expect(result.listAttached).toBe(true);
      });

      test("in the commit its update is refused shows the boundary's fallback", () => {
        const result = play(
          flavour,
          kind,
          true,
          { data: before, label: "ok" },
          { data: after, label: {} },
        );
        expect(result.rejected).toEqual([]);
        expect(result.fallback).toBe(REFUSED);
        expect(result.listAttached).toBe(false);
      });

      test("in the commit its update is refused, without a boundary, unmounts the root", () => {
        const result = play(
          flavour,
          kind,
          false,
          { data: before, label: "ok" },
          { data: after, label: {} },
        );
        expect(result.rejected).toEqual([]);
        expect(result.rootChildren).toBe(0);
      });
    });
  });
});

describe.each(["production", "development"] as const)("%s", (flavour) => {
  // The refused update changes the list's selection as well: native keeps the list it
  // had, so the rows it needs are those of the mode it is still in.
  test.each([
    ["stops being selectable", "selectable", "plain"],
    ["becomes selectable", "plain", "selectable"],
    ["changes its selection mode", "selectable", "multiple"],
  ])(
    "a List that %s and edits its rows in the commit its update is refused shows the boundary's fallback",
    (_, from, to) => {
      for (const [before, after] of Object.values(edits)) {
        const result = play(
          flavour,
          from,
          true,
          { data: before, label: "ok" },
          { data: after, label: {}, kind: to },
        );
        expect(result.rejected).toEqual([]);
        expect(result.fallback).toBe(REFUSED);
      }
    },
  );
});

describe.each(["production", "development"] as const)("%s", (flavour) => {
  const many = (count: number) =>
    Array.from({ length: count }, (_, index) => `k${index}`);
  // Native keeps the rows it has when no child changed: the refused commit sends none.
  test.each<readonly [string, readonly string[], readonly string[]]>([
    ["selectable", ["a", "b"], ["a", "b"]],
    ["windowed", ["a", "b"], ["a", "b"]],
    // Rows past the mounted reservoir change, its children do not.
    ["windowed", many(200), many(201)],
    ["windowed", many(200), many(150)],
    // A new count under the old sticky index would break native's metadata rule.
    // Development refuses that index at render instead; production drops it.
    ...(flavour === "production"
      ? [["windowed sticky", many(200), many(20)] as const]
      : []),
  ])(
    "a refused %s List whose children stay sends no rows",
    (kind, before, after) => {
      const result = play(
        flavour,
        kind,
        true,
        { data: before, label: "ok" },
        { data: after, label: {} },
      );
      expect(result.rejected).toEqual([]);
      expect(result.fallback).toBe(REFUSED);
      // The refused commit, if it sent anything, and the fallback's.
      const later = result.batches.slice(1).flatMap(({ ops }) => ops);
      expect(later.filter((op) => op.op === "list_rows")).toEqual([]);
    },
  );
});

describe("the realm's list rows check", () => {
  test("refuses a selectable list's child edit without list_rows, as core does", () => {
    const result = play(
      "production",
      "selectable",
      true,
      { data: ["a", "b"], label: "ok" },
      { data: ["a", "b", "c"], label: "ok" },
    );
    const last = result.batches.at(-1);
    if (!last) throw new Error("no batch");
    expect(last.ops.some((op) => op.op === "list_rows")).toBe(true);
    const stripped = {
      ...last,
      ops: last.ops.filter((op) => op.op !== "list_rows"),
    };
    const list = listId(result.batches);
    expect(
      listRowsRejections([...result.batches.slice(0, -1), stripped]),
    ).toEqual([
      `batch ${result.batches.length - 1}: invalid list rows at ${list}`,
    ]);
  });

  test("refuses mounted runs that do not count a windowed list's children", () => {
    const result = play(
      "production",
      "windowed",
      true,
      { data: ["a", "b", "c"], label: "ok" },
      { data: ["a", "b"], label: "ok" },
    );
    const last = result.batches.at(-1);
    if (!last) throw new Error("no batch");
    const stripped = {
      ...last,
      ops: last.ops.filter((op) => op.op !== "list_rows"),
    };
    expect(
      listRowsRejections([...result.batches.slice(0, -1), stripped]),
    ).toHaveLength(1);
  });
});
