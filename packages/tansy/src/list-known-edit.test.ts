import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { describe, expect, test } from "vitest";
import type { Host } from "./host.js";
import {
  arrayRowSource,
  diffRows,
  type ListSplice,
  type RowReader,
  type RowSource,
  recordKnownEdit,
} from "./list-diff.js";
import { RangeSelection, RowSpace } from "./list-selection.js";
import {
  type OutlineItem,
  type OutlineRow,
  OutlineSource,
} from "./outline-source.js";
import { type Batch, MAX_LIST_SPLICES, PROTOCOL_VERSION } from "./protocol.js";
import { enUSLocale } from "./locale.test-helper.js";

type Item = OutlineItem<number>;
const item = (key: string, children?: readonly Item[]): Item => ({
  key,
  value: 0,
  ...(children === undefined ? {} : { children }),
});

interface Reads {
  rows: number;
}

/** Forwards every read, counting row reads; the snapshot (and its provenance) is kept. */
function counted<T>(source: RowSource<T>, reads: Reads): RowSource<T> {
  const reader = (inner: RowReader): RowReader => ({
    keyAt(index) {
      reads.rows++;
      return inner.keyAt(index);
    },
    identityAt(index) {
      reads.rows++;
      return inner.identityAt(index);
    },
    identityScopeAt: (index) => inner.identityScopeAt?.(index),
  });
  return {
    ...reader(source),
    count: source.count,
    snapshot: source.snapshot,
    itemAt(index) {
      reads.rows++;
      return source.itemAt(index);
    },
    cursor: (start) => reader(source.cursor(start)),
  };
}

const foreignSnapshots = new WeakMap<object, object>();
/** The same rows behind an unrecorded snapshot: the general diff's reference. */
function foreign<T>(source: OutlineSource<T>): RowSource<OutlineRow<T>> {
  let snapshot = foreignSnapshots.get(source);
  if (snapshot === undefined) {
    snapshot = {};
    foreignSnapshots.set(source, snapshot);
  }
  return {
    count: source.count,
    snapshot,
    itemAt: (index) => source.itemAt(index),
    keyAt: (index) => source.keyAt(index),
    identityAt: (index) => source.identityAt(index),
    identityScopeAt: (index) => source.identityScopeAt(index),
    cursor: (start) => source.cursor(start),
  };
}

const keysOf = (source: RowSource<unknown>): string[] => {
  const reader = source.cursor(0);
  return Array.from({ length: source.count }, (_, index) =>
    reader.keyAt(index),
  );
};

/** Applies final-coordinate splices to old keys, taking inserted keys from `next`. */
function apply(
  previous: readonly string[],
  next: RowSource<unknown>,
  splices: readonly ListSplice[],
): string[] {
  const rows = [...previous];
  for (const { at, remove, insert } of splices)
    rows.splice(
      at,
      remove,
      ...Array.from({ length: insert }, (_, offset) => next.keyAt(at + offset)),
    );
  return rows;
}

function millionRoots(): Item[] {
  const roots = Array.from({ length: 999_999 }, (_, index) =>
    item(String(index)),
  );
  roots[500_000] = item("500000", [item("child-a"), item("child-b")]);
  return roots;
}

describe("known edits", () => {
  test("a 1M-row outline toggle diffs in O(splices) without reading rows", () => {
    const source = OutlineSource.from(millionRoots());
    const expanded = source.expand("500000");
    const reads = { rows: 0 };
    const opened = diffRows(
      counted(source, reads),
      counted(expanded.source, reads),
    );
    expect(opened).toEqual([{ at: 500_001, remove: 0, insert: 2 }]);
    expect(expanded.splice).toEqual({
      index: 500_001,
      removed: 0,
      inserted: 2,
    });
    const collapsed = expanded.source.collapse("500000");
    const closed = diffRows(
      counted(expanded.source, reads),
      counted(collapsed.source, reads),
    );
    expect(closed).toEqual([{ at: 500_001, remove: 2, insert: 0 }]);
    expect(reads.rows).toBe(0);
    // The general diff reads every unrelated row on both sides of the toggle.
    const general = { rows: 0 };
    expect(
      diffRows(
        counted(foreign(source), general),
        counted(foreign(expanded.source), general),
      ),
    ).toEqual(opened);
    expect(general.rows).toBeGreaterThan(1_000_000);
    console.info("known-edit 1M toggle row reads", {
      known: reads.rows,
      general: general.rows,
    });
  });

  test("returned splices are a copy of the recorded edit", () => {
    const source = OutlineSource.from([item("a", [item("b")])]);
    const expanded = source.expand("a").source;
    const first = diffRows(source, expanded);
    first.length = 0;
    const reads = { rows: 0 };
    expect(diffRows(counted(source, reads), counted(expanded, reads))).toEqual([
      { at: 1, remove: 0, insert: 1 },
    ]);
    expect(reads.rows).toBe(0);
  });

  test("foreign, non-ancestor, skipped and reversed snapshots fall back to the general diff", () => {
    const items = [
      item("a", [item("a1", [item("a11")]), item("a2")]),
      item("b", [item("b1")]),
      item("c"),
    ];
    const root = OutlineSource.from(items);
    const first = root.expand("a").source;
    const chained = first.expand("a1").source;
    const sibling = root.expand("b").source;
    const pairs: [OutlineSource<number>, OutlineSource<number>][] = [
      [root, chained],
      [chained, root],
      [first, root],
      [first, sibling],
      [sibling, first],
    ];
    for (const [previous, next] of pairs) {
      const reads = { rows: 0 };
      const splices = diffRows(counted(previous, reads), counted(next, reads));
      expect(splices).toEqual(diffRows(foreign(previous), foreign(next)));
      expect(apply(keysOf(previous), next, splices)).toEqual(keysOf(next));
      // Only the general diff reads rows; the known path reads none.
      expect(reads.rows).toBeGreaterThan(0);
    }
    // A foreign previous snapshot with the same rows is not the recorded ancestor.
    const reads = { rows: 0 };
    expect(diffRows(counted(foreign(root), reads), first)).toEqual([
      { at: 1, remove: 0, insert: 2 },
    ]);
    expect(reads.rows).toBeGreaterThan(0);
  });

  test("a recorded edit whose counts disagree with the snapshots falls back", () => {
    const previous = ["a", "b", "c"];
    const next = ["a", "x", "b", "c"];
    recordKnownEdit(previous, next, [{ at: 0, remove: 3, insert: 0 }]);
    const keyOf = (key: string) => key;
    expect(
      diffRows(arrayRowSource(previous, keyOf), arrayRowSource(next, keyOf)),
    ).toEqual([{ at: 1, remove: 0, insert: 1 }]);
    recordKnownEdit(previous, next, [{ at: 0, remove: 3, insert: 4 }]);
    // A consistent record is trusted as is: only private sources may write one.
    expect(
      diffRows(arrayRowSource(previous, keyOf), arrayRowSource(next, keyOf)),
    ).toEqual([{ at: 0, remove: 3, insert: 4 }]);
  });

  test("recursive expansion of an open branch keeps visible rows as the general diff does", () => {
    const items = [
      item("r", [
        item("x", [item("x1"), item("x2", [item("x21")])]),
        item("y"),
        item("z", [item("z1")]),
      ]),
      item("tail"),
    ];
    const open = OutlineSource.from(items, ["r"]);
    const edit = open.expand("r", { recursive: true });
    expect(edit.splice).toEqual({ index: 1, removed: 3, inserted: 7 });
    const reads = { rows: 0 };
    const splices = diffRows(counted(open, reads), counted(edit.source, reads));
    expect(reads.rows).toBe(0);
    expect(splices).toEqual([
      { at: 2, remove: 0, insert: 3 },
      { at: 7, remove: 0, insert: 1 },
    ]);
    expect(splices).toEqual(diffRows(foreign(open), foreign(edit.source)));
    expect(apply(keysOf(open), edit.source, splices)).toEqual(
      keysOf(edit.source),
    );
  });

  test("a recursive expansion needing more hunks than the protocol allows is one replacement", () => {
    const branches = Array.from({ length: MAX_LIST_SPLICES + 1 }, (_, index) =>
      item(`b${index}`, [item(`b${index}-child`)]),
    );
    const open = OutlineSource.from([item("r", branches)], ["r"]);
    const edit = open.expand("r", { recursive: true });
    const splices = diffRows(open, edit.source);
    expect(splices).toEqual([
      {
        at: 1,
        remove: MAX_LIST_SPLICES + 1,
        insert: 2 * (MAX_LIST_SPLICES + 1),
      },
    ]);
    expect(apply(keysOf(open), edit.source, splices)).toEqual(
      keysOf(edit.source),
    );
    const fewer = OutlineSource.from(
      [item("r", branches.slice(0, MAX_LIST_SPLICES))],
      ["r"],
    );
    expect(
      diffRows(fewer, fewer.expand("r", { recursive: true }).source),
    ).toHaveLength(MAX_LIST_SPLICES);
  });

  test("an expansion-only recursive collapse emits no splice", () => {
    const items = [item("a", [item("b", [item("c")])])];
    const source = OutlineSource.from(items, ["b"]);
    const edit = source.collapse("a", { recursive: true });
    expect(edit.splice).toEqual({ index: 1, removed: 0, inserted: 0 });
    const reads = { rows: 0 };
    expect(
      diffRows(counted(source, reads), counted(edit.source, reads)),
    ).toEqual([]);
    expect(reads.rows).toBe(0);
  });
});

describe("selection key lookup", () => {
  test("a 1M-row outline resolves selection keys through rankOf, never a key map", () => {
    const source = OutlineSource.from(millionRoots(), ["500000"]);
    let keyReads = 0;
    const space = new RowSpace(
      source.count,
      undefined,
      (index) => {
        keyReads++;
        return source.keyAt(index);
      },
      {},
      (key) => source.rankOf(key),
    );
    expect(space.rowOf("999998")).toBe(1_000_000);
    expect(space.rowOf("child-b")).toBe(500_002);
    expect(space.rowOf("missing")).toBeUndefined();
    const selection = new RangeSelection(
      {},
      space,
      1,
      [{ start: 500_001, count: 2 }],
      null,
      null,
    );
    expect(selection.has("child-a")).toBe(true);
    expect(selection.has("500000")).toBe(false);
    expect(space.resolveKeys(["child-b", "7"])).toEqual({
      ranges: [
        { start: 7, count: 1 },
        { start: 500_002, count: 1 },
      ],
      anchor: 7,
      cursor: 7,
    });
    // Development builds read each found key once to check the lookup.
    expect(keyReads).toBeLessThanOrEqual(8);
    const unindexed = new RowSpace(source.count, undefined, (index) => {
      keyReads++;
      return source.keyAt(index);
    });
    expect(unindexed.rowOf("child-b")).toBe(500_002);
    expect(keyReads).toBeGreaterThan(1_000_000);
  });

  test("rankOf skips non-item rows and a disagreeing lookup is a development error", () => {
    const keys = ["h", "a", "b"];
    const space = new RowSpace(
      3,
      [{ index: 0, kind: "header" }],
      (index) => keys[index] ?? "",
      {},
      (key) => {
        const row = keys.indexOf(key);
        return row < 0 ? undefined : row;
      },
    );
    expect(space.rowOf("h")).toBeUndefined();
    expect(space.findKeys(["a", "h", "q"])).toEqual(new Map([["a", 1]]));
    const wrong = new RowSpace(
      2,
      undefined,
      (index) => keys[index] ?? "",
      {},
      () => 0,
    );
    expect(() => wrong.rowOf("a")).toThrow(/disagrees/);
  });
});

// The real reconciler and List in an independent realm, so both sides of the
// comparison own their registry and native IDs exactly as an app bundle would.
async function realm(windowed: boolean) {
  const result = await build({
    stdin: {
      resolveDir: new URL(".", import.meta.url).pathname,
      contents: `
        import {createElement as h} from 'react';
        import {createRoot, Text} from './index.ts';
        import {IndexedList} from './list.ts';
        import {OutlineSource} from './outline-source.ts';
        const root = createRoot(0);
        const snapshots = new WeakMap();
        const reads = {identity: 0, keys: 0};
        const reader = (inner) => ({
          keyAt(index) { reads.keys++; return inner.keyAt(index); },
          identityAt(index) { reads.identity++; return inner.identityAt(index); },
          identityScopeAt: (index) => inner.identityScopeAt(index),
        });
        // Bridged keeps the snapshot and rankOf; foreign hides both, as any other source.
        const wrap = (source, bridged) => {
          let snapshot = snapshots.get(source);
          if (!snapshot) snapshots.set(source, snapshot = {});
          return {
            ...reader(source),
            count: source.count,
            snapshot: bridged ? source.snapshot : snapshot,
            itemAt: (index) => source.itemAt(index),
            cursor: (start) => reader(source.cursor(start)),
            ...(bridged ? {rankOf: (key) => source.rankOf(key)} : {}),
          };
        };
        let source;
        globalThis.api = {
          reads,
          init(items, expanded) { source = OutlineSource.from(items, expanded); },
          toggle(key, open, recursive) {
            const edit = open ? source.expand(key, {recursive}) : source.collapse(key, {recursive});
            source = edit.source;
            return edit.splice !== null && edit.splice.removed + edit.splice.inserted > 0;
          },
          isExpanded: (key) => source.isExpanded(key),
          visibleKey: (random) => source.count === 0 ? undefined : source.keyAt(random % source.count),
          show(bridged, selection) {
            root.render(h(IndexedList, {windowed: ${windowed}, initialNumToRender: 6, itemExtent: 20,
              selectionMode: 'multiple', selection,
              renderItem: ({item, index}) => h(Text, null, item.key + ':' + item.level + ':' + item.expanded + ':' + index),
              source: wrap(source, bridged)}));
          },
        };
      `,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "node",
    define: { "process.env.NODE_ENV": '"production"' },
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing known-edit test bundle");
  const batches: Batch[] = [];
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let revision = 0;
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
    commit(batch: Batch) {
      batches.push(batch);
      for (const op of batch.ops)
        if (op.op === "list_rows") revision = op.revision;
    },
    caught(error) {
      throw error;
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  const schedule = (callback: () => void) => {
    tasks.set(++nextTask, callback);
    return nextTask;
  };
  const context = runInNewContext(`${code}; globalThis`, {
    __tansy: host,
    console,
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  }) as {
    api: {
      reads: { identity: number; keys: number };
      init(items: readonly Item[], expanded: readonly string[]): void;
      toggle(key: string, open: boolean, recursive: boolean): boolean;
      visibleKey(random: number): string | undefined;
      isExpanded(key: string): boolean;
      show(bridged: boolean, selection: readonly string[]): void;
    };
  };
  const drain = () => {
    let count = 0;
    while (tasks.size) {
      if (++count > 1000) throw new Error("Unsettled scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing scheduled task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  };
  return {
    api: context.api,
    batches,
    drain,
    request(start: number, end: number) {
      receivers?.event({
        node: 65536,
        kind: "list_range",
        priority: "continuous",
        revision,
        start,
        end,
        drag: null,
        focus: null,
      });
      drain();
    },
  };
}

function randomTree(random: (limit: number) => number): Item[] {
  let next = 0;
  const level = (depth: number): Item[] =>
    Array.from({ length: random(4) + (depth === 0 ? 6 : 1) }, () => {
      const key = `k${next++}`;
      return depth < 4 && random(3) !== 0
        ? item(key, level(depth + 1))
        : item(key);
    });
  return level(0);
}

for (const windowed of [false, true]) {
  test(`seeded toggles commit ${windowed ? "windowed" : "mounted"} batches identical to the general diff`, async () => {
    const bridged = await realm(windowed);
    const general = await realm(windowed);
    let state = windowed ? 0x51ed : 0x0b1e;
    const random = (limit: number): number => {
      state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
      // High bits: an LCG's low bits cycle with tiny periods.
      return Math.floor((state / 2 ** 32) * limit);
    };
    const items = randomTree(random);
    const all: string[] = [];
    const stack = [...items];
    while (stack.length > 0) {
      const entry = stack.pop() as Item;
      all.push(entry.key);
      stack.push(...(entry.children ?? []));
    }
    // Mostly visible rows, so most toggles change rows; any key may be hidden or a leaf.
    const pick = () =>
      (random(4) === 0 ? undefined : bridged.api.visibleKey(random(1 << 20))) ??
      (all[random(all.length)] as string);
    for (const instance of [bridged, general]) {
      instance.api.init(items, []);
      instance.api.show(instance === bridged, []);
      instance.drain();
    }
    let knownSteps = 0;
    let fallbackSteps = 0;
    let selection: string[] = [];
    for (let step = 0; step < 500; step++) {
      // A chained pair of edits skips an intermediate snapshot and must fall back.
      const chained = random(4) === 0;
      const before = bridged.api.reads.identity;
      const generalBefore = general.api.reads.identity;
      let changes = 0;
      for (let edit = 0; edit < (chained ? 2 : 1); edit++) {
        const key = pick();
        // Mostly the opposite of the current state, so most edits change rows.
        const open =
          random(4) === 0 ? random(2) === 0 : !bridged.api.isExpanded(key);
        const recursive = random(4) === 0;
        if (bridged.api.toggle(key, open, recursive)) changes++;
        general.api.toggle(key, open, recursive);
      }
      if (random(6) === 0) selection = Array.from({ length: random(3) }, pick);
      for (const instance of [bridged, general]) {
        instance.api.show(instance === bridged, selection);
        instance.drain();
      }
      // The identity scan is the general diff: a direct edit never runs it, while a
      // chain of two row edits skips a snapshot and must.
      if (changes === 1 && !chained) {
        knownSteps++;
        expect(bridged.api.reads.identity).toBe(before);
        expect(general.api.reads.identity).toBeGreaterThan(generalBefore);
      }
      if (changes === 2) {
        fallbackSteps++;
        expect(bridged.api.reads.identity).toBeGreaterThan(before);
      }
      if (windowed) {
        const start = random(40);
        const end = start + random(8);
        for (const instance of [bridged, general]) instance.request(start, end);
      }
      expect(JSON.stringify(bridged.batches)).toBe(
        JSON.stringify(general.batches),
      );
    }
    expect(knownSteps).toBeGreaterThan(60);
    expect(fallbackSteps).toBeGreaterThan(10);
    console.info("known-edit seeded steps", { knownSteps, fallbackSteps });
  });
}

test("a 1M-row selectable windowed outline commits a toggle with bounded row reads", async () => {
  const instance = await realm(true);
  instance.api.init(millionRoots(), []);
  instance.api.show(true, ["999998"]);
  instance.drain();
  const { reads } = instance.api;
  const initial = { ...reads };
  instance.api.toggle("500000", true, false);
  instance.api.show(true, ["999998"]);
  instance.drain();
  const last = instance.batches.at(-1);
  const rows = last?.ops.find((op) => op.op === "list_rows");
  expect(rows?.op === "list_rows" && rows.splices).toEqual([
    { at: 500_001, remove: 0, insert: 2 },
  ]);
  expect(reads.identity - initial.identity).toBe(0);
  expect(reads.keys - initial.keys).toBeLessThanOrEqual(32);
  console.info("known-edit 1M List toggle reads", {
    identity: reads.identity - initial.identity,
    keys: reads.keys - initial.keys,
  });
});
