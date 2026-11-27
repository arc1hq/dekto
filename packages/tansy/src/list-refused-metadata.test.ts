import { describe, expect, test } from "vitest";
import type { Batch, ListRowMetadata } from "./protocol.js";
import {
  compile,
  createRealm,
  listMetadataRejections,
  listRowsRejections,
} from "./realm.test-helper.js";

// A List with row metadata whose own update is refused in the commit that removes
// rows. React removes the rows before the List's update throws, so the list patch
// that moves its metadata inside the new count never goes out; core refuses the batch
// unless JS drops the entries native holds past that count.
const source = `
import { Component, createElement as h, useState } from "react";
import { List, render, SectionList, Text, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: null };
  static getDerivedStateFromError(error) { return { failed: String(error) } }
  render() {
    return this.state.failed === null ? this.props.children : h(Text, null, "fallback " + this.state.failed);
  }
}
// Catches without changing what it shows.
class Keeper extends Component {
  componentDidCatch() {}
  render() { return this.props.children }
}
const row = ({ item }) => h(Text, null, item);
const header = ({ section }) => h(Text, null, "header " + section.key);
function show(value) {
  const common = { keyExtractor: String, itemExtent: 20, renderItem: row, accessibilityLabel: value.label, ...value.extra };
  if (value.sections)
    return h(SectionList, {
      ...common,
      sections: value.sections.map((data, index) => ({ key: "s" + index, data })),
      renderSectionHeader: header,
    });
  return h(List, { ...common, data: value.data, ...(value.sticky ? { stickyHeaderIndices: value.sticky } : {}) });
}
const boundaries = { fallback: Boundary, keeper: Keeper };
let set;
function App({ boundary, first }) {
  const [value, change] = useState(() => first);
  set = (next) => change(() => next);
  const list = show(value);
  const Around = boundaries[boundary];
  return h(View, null, h(Text, null, "sibling"), Around ? h(Around, null, list) : list);
}
globalThis.api = {
  mount: (boundary, value) => render(h(App, { boundary, first: value })),
  set: (value) => set(value),
};`;

const bundles = {
  production: await compile(source, { production: true }),
  development: await compile(source),
};

type Flavour = keyof typeof bundles;

interface Value {
  readonly data?: readonly string[];
  readonly sections?: readonly (readonly string[])[];
  readonly sticky?: readonly number[];
  readonly label: unknown;
  readonly extra?: Readonly<Record<string, unknown>>;
}

interface Api {
  mount(boundary: string, value: Value): void;
  set(value: Value): void;
}

/** The IDs of the Views created with a list config, in creation order. */
function listIds(batches: readonly Batch[]): number[] {
  return batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) =>
      op.op === "create" && "view" in op.kind && op.kind.view.list
        ? [op.id]
        : [],
    );
}

/** The ID of the first View created with a list config. */
function listId(batches: readonly Batch[]): number | undefined {
  return listIds(batches)[0];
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

/** The row metadata native holds for `list` after every batch applied. */
function heldMetadata(
  batches: readonly Batch[],
  list: number | undefined,
): readonly ListRowMetadata[] {
  let held: readonly ListRowMetadata[] = [];
  for (const op of batches.flatMap((batch) => batch.ops))
    if (op.op === "create" && op.id === list && "view" in op.kind)
      held = op.kind.view.list?.row_metadata ?? [];
    else if (op.op === "patch" && op.id === list && op.props.list) {
      if (op.props.list === "reset") held = [];
      else if (op.props.list !== "keep")
        held = op.props.list.set.row_metadata ?? [];
    }
  return held;
}

/** The list patches sent after the mount. */
function laterListPatches(batches: readonly Batch[]) {
  return batches
    .slice(1)
    .flatMap(({ ops }) => ops)
    .filter((op) => op.op === "patch" && op.props.list !== undefined);
}

/** Mounts `values[0]` under `boundary`, then shows each later value in turn. */
function play(flavour: Flavour, boundary: string, values: readonly Value[]) {
  const realm = createRealm(bundles[flavour], { environmentService: true });
  const api = realm.globals.api as Api;
  const [first, ...rest] = values;
  if (!first) throw new Error("no value");
  api.mount(boundary, first);
  realm.drain();
  for (const value of rest) {
    api.set(value);
    realm.drain();
  }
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
      ...listMetadataRejections(realm.batches),
    ],
    fallback: sent
      .flatMap((op) =>
        op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
      )
      .find((text) => text.startsWith("fallback ")),
    listAttached: list !== undefined && parent.has(list),
    rootChildren: [...parent.values()].filter((id) => id === 0).length,
    held: heldMetadata(realm.batches, list).map((entry) => entry.index),
    destroyed: sent.flatMap((op) => (op.op === "destroy" ? [op.id] : [])),
  };
}

const REFUSED = "fallback TypeError: accessibilityLabel must be a string";
const STICKY_RANGE =
  "fallback TypeError: stickyHeaderIndices must be sorted, unique and in range";
const many = (count: number) =>
  Array.from({ length: count }, (_, index) => `k${index}`);
const selectable = { selectionMode: "single" };
const windowed = { windowed: true };

/**
 * A refused update whose rows shrink below metadata native holds. `development`
 * names the fallback development shows when it refuses the new render's sticky
 * index at render instead; undefined when that render is valid there.
 */
const shrinks: readonly (readonly [
  string,
  Value,
  Value,
  string | undefined,
])[] = [
  [
    "a List with sticky [2] that shrinks to 2 items",
    { data: ["a", "b", "c"], sticky: [2], label: "ok" },
    { data: ["a", "b"], sticky: [2], label: {} },
    STICKY_RANGE,
  ],
  [
    "a selectable List with sticky [2] that shrinks to 2 items",
    { data: ["a", "b", "c"], sticky: [2], label: "ok", extra: selectable },
    { data: ["a", "b"], sticky: [2], label: {}, extra: selectable },
    STICKY_RANGE,
  ],
  [
    "a List whose sticky [2] becomes [1] as it shrinks to 2 items",
    { data: ["a", "b", "c"], sticky: [2], label: "ok" },
    { data: ["a", "b"], sticky: [1], label: {} },
    undefined,
  ],
  [
    "a selectable List whose sticky [2] becomes [1] as it shrinks to 2 items",
    { data: ["a", "b", "c"], sticky: [2], label: "ok", extra: selectable },
    { data: ["a", "b"], sticky: [1], label: {}, extra: selectable },
    undefined,
  ],
  [
    "a SectionList whose second section's header goes with it",
    { sections: [["a", "b"], ["c"]], label: "ok" },
    { sections: [["a", "b"]], label: {} },
    undefined,
  ],
  [
    "a selectable SectionList whose second section's header goes with it",
    { sections: [["a", "b"], ["c"]], label: "ok", extra: selectable },
    { sections: [["a", "b"]], label: {}, extra: selectable },
    undefined,
  ],
  [
    "a windowed List with sticky [30] whose mounted rows shrink to 5",
    { data: many(200), sticky: [30], label: "ok", extra: windowed },
    { data: many(5), sticky: [30], label: {}, extra: windowed },
    STICKY_RANGE,
  ],
  [
    "a windowed List whose sticky [30] becomes [1] as its mounted rows shrink to 5",
    { data: many(200), sticky: [30], label: "ok", extra: windowed },
    { data: many(5), sticky: [1], label: {}, extra: windowed },
    undefined,
  ],
  [
    "a windowed SectionList whose second section's header goes with it",
    { sections: [["a", "b"], ["c"]], label: "ok", extra: windowed },
    { sections: [["a", "b"]], label: {}, extra: windowed },
    undefined,
  ],
];

describe.each(["production", "development"] as const)("%s", (flavour) => {
  describe.each(shrinks)("%s", (_, before, after, development) => {
    const expected =
      flavour === "development" && development !== undefined
        ? development
        : REFUSED;

    test("in the commit its update is refused shows the boundary's fallback", () => {
      const result = play(flavour, "fallback", [before, after]);
      expect(result.rejected).toEqual([]);
      expect(result.fallback).toBe(expected);
      expect(result.listAttached).toBe(false);
    });

    test("in the commit its update is refused, without a boundary, unmounts the root", () => {
      const result = play(flavour, "none", [before, after]);
      expect(result.rejected).toEqual([]);
      expect(result.rootChildren).toBe(0);
    });

    test("with a valid update is applied", () => {
      const result = play(flavour, "fallback", [
        before,
        { ...after, label: "ok", ...(after.sticky ? { sticky: [1] } : {}) },
      ]);
      expect(result.rejected).toEqual([]);
      expect(result.fallback).toBeUndefined();
      expect(result.listAttached).toBe(true);
    });
  });

  // Native's metadata is still inside its rows, so the refused commit sends no list patch.
  test.each<readonly [string, Value, Value]>([
    [
      "keeps its children",
      { data: ["a", "b", "c"], sticky: [2], label: "ok" },
      { data: ["a", "b", "c"], sticky: [1], label: {} },
    ],
    [
      "shrinks with sticky [0]",
      { data: ["a", "b", "c"], sticky: [0], label: "ok" },
      { data: ["a", "b"], sticky: [0], label: {} },
    ],
    [
      "grows",
      { data: ["a", "b", "c"], sticky: [2], label: "ok", extra: selectable },
      { data: ["a", "b", "c", "d"], sticky: [3], label: {}, extra: selectable },
    ],
    [
      "shrinks its rows past the mounted ones",
      { data: many(200), sticky: [30], label: "ok", extra: windowed },
      { data: many(100), sticky: [30], label: {}, extra: windowed },
    ],
    [
      // Native counts a windowed list's logical rows, not its fewer mounted children.
      "edits its mounted rows and stays past sticky [150]",
      { data: many(200), sticky: [150], label: "ok", extra: windowed },
      { data: many(161).slice(1), sticky: [150], label: {}, extra: windowed },
    ],
    [
      "removes a section after its metadata",
      { sections: [["a", "b"], ["c"]], label: "ok" },
      { sections: [["a", "b", "c"]], label: {} },
    ],
  ])(
    "a refused List with row metadata that %s sends no list patch",
    (_, before, after) => {
      const result = play(flavour, "fallback", [before, after]);
      expect(result.rejected).toEqual([]);
      expect(result.fallback).toBe(REFUSED);
      expect(laterListPatches(result.batches)).toEqual([]);
    },
  );

  test("an applied shrink sends the new metadata", () => {
    const result = play(flavour, "fallback", [
      { data: ["a", "b", "c"], sticky: [2], label: "ok" },
      { data: ["a", "b"], sticky: [1], label: "ok" },
    ]);
    expect(result.rejected).toEqual([]);
    expect(result.held).toEqual([1]);
  });
});

describe.each(["production", "development"] as const)("%s", (flavour) => {
  // React deletes the children of a class boundary that catches, even one that only
  // logs, so no list outlives its refused update and nothing diffs against the
  // smaller table native holds; the next valid render mounts a new list.
  test.each<readonly [string, Value, Value]>([
    [
      "a List",
      { data: ["a", "b", "c"], sticky: [2], label: "ok" },
      { data: ["a", "b"], sticky: [1], label: {} },
    ],
    [
      "a selectable List",
      { data: ["a", "b", "c"], sticky: [2], label: "ok", extra: selectable },
      { data: ["a", "b"], sticky: [1], label: {}, extra: selectable },
    ],
    [
      "a windowed List",
      { data: many(200), sticky: [30], label: "ok", extra: windowed },
      { data: many(5), sticky: [1], label: {}, extra: windowed },
    ],
  ])(
    "%s under a boundary that only logs is replaced after a refused shrink",
    (_, before, after) => {
      const result = play(flavour, "keeper", [
        before,
        after,
        { ...before, label: "again" },
      ]);
      expect(result.rejected).toEqual([]);
      const [refused, next, ...more] = listIds(result.batches);
      expect(more).toEqual([]);
      expect(result.destroyed).toContain(refused);
      expect(
        heldMetadata(result.batches, next).map((entry) => entry.index),
      ).toEqual(before.sticky);
      expect(next !== undefined && parents(result.batches).has(next)).toBe(
        true,
      );
    },
  );
});

describe("the realm's list metadata check", () => {
  test.each<readonly [string, Value, Value]>([
    [
      "a list's children",
      { data: ["a", "b", "c"], sticky: [2], label: "ok" },
      { data: ["a", "b"], sticky: [1], label: "ok" },
    ],
    [
      "a windowed list's logical count",
      { data: many(200), sticky: [30], label: "ok", extra: windowed },
      { data: many(5), sticky: [1], label: "ok", extra: windowed },
    ],
  ])("refuses metadata past %s, as core does", (_, before, after) => {
    const result = play("production", "fallback", [before, after]);
    const last = result.batches.at(-1);
    if (!last) throw new Error("no batch");
    const stripped = {
      ...last,
      ops: last.ops.filter(
        (op) => !(op.op === "patch" && op.props.list !== undefined),
      ),
    };
    expect(stripped.ops.length).toBeLessThan(last.ops.length);
    expect(
      listMetadataRejections([...result.batches.slice(0, -1), stripped]),
    ).toEqual([
      `batch ${result.batches.length - 1}: invalid list metadata at ${listId(result.batches)}`,
    ]);
  });
});
