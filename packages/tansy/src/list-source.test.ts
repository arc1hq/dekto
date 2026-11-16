import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "./host.js";
import { arrayRowSource, diffRows, mapWindow } from "./list-diff.js";
import { sectionRowSource } from "./list-row-source.test-helper.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { enUSLocale } from "./locale.test-helper.js";

interface Row {
  key: number;
}
const keyOf = (row: Row): string => String(row.key);

function partition<T>(rows: readonly T[], size: number): T[][] {
  const sections: T[][] = [[]];
  for (let start = 0; start < rows.length; start += size)
    sections.push(rows.slice(start, start + size), []);
  return sections;
}

for (const recreated of [false, true]) {
  test(`large sectioned diff streams ${recreated ? "key" : "identity"} edges`, () => {
    const previous = Array.from({ length: 100_000 }, (_, key) => ({ key }));
    const next = [
      { key: -1 },
      ...previous.map((row) => (recreated ? { ...row } : row)),
    ];
    const before = sectionRowSource(partition(previous, 17), keyOf);
    const after = sectionRowSource(partition(next, 29), keyOf);
    expect(diffRows(before.source, after.source)).toEqual([
      { at: 0, remove: 0, insert: 1 },
    ]);
    for (const { counters } of [before, after]) {
      expect(counters.randomReads).toBeLessThanOrEqual(1);
      expect(counters.searches).toBeLessThanOrEqual(6);
      expect(counters.streamedReads).toBeLessThanOrEqual(4 * next.length + 10);
    }
  });
}

// Bundle the real renderer into independent realms so native IDs and scheduling match.
async function runtime(sectioned: boolean, windowed: boolean) {
  const result = await build({
    stdin: {
      resolveDir: new URL(".", import.meta.url).pathname,
      contents: `
        import {createElement as h} from 'react';
        import {createRoot, Text} from './index.ts';
        import {List, IndexedList} from './list.ts';
        import {sectionRowSource} from './list-row-source.test-helper.ts';
        const root = createRoot(0);
        globalThis.api = {
          show(sections, keyPrefix = "") {
            const keyExtractor = row => keyPrefix + row.key;
            const props = {windowed: ${windowed}, initialNumToRender: 5, itemExtent: 20,
              keyExtractor, renderItem: ({item, index}) => h(Text, null, item.key + ':' + index)};
            const adapted = sectionRowSource(sections, keyExtractor);
            this.counters = adapted.counters;
            root.render(${sectioned} ? h(IndexedList, {...props, source: adapted.source}) :
              h(List, {...props, data: sections.flat()}));
          }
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
  if (!code) throw new Error("Missing test bundle");
  const batches: string[] = [];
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
      batches.push(JSON.stringify(batch));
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
  const globals = {
    __tansy: host,
    console,
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: (id: number) => tasks.delete(id),
    setImmediate: schedule,
    clearImmediate: (id: number) => tasks.delete(id),
    queueMicrotask: schedule,
  };
  const context = runInNewContext(`${code}; globalThis`, globals) as {
    api: {
      show(sections: readonly (readonly Row[])[], keyPrefix?: string): void;
      counters: { randomReads: number };
    };
  };
  function drain() {
    let count = 0;
    while (tasks.size) {
      if (++count > 1000) throw new Error("Unsettled scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing scheduled task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  return {
    batches,
    get revision() {
      return revision;
    },
    api: context.api,
    drain,
    request(start: number, end: number, focus: number | null) {
      receivers?.event({
        node: 65536,
        kind: "list_range",
        priority: "continuous",
        revision,
        start,
        end,
        drag: null,
        focus,
      });
      drain();
    },
  };
}

for (const windowed of [false, true]) {
  test(`seeded section edits emit byte-identical ${windowed ? "windowed" : "mounted"} batches`, async () => {
    const flat = await runtime(false, windowed);
    const sectioned = await runtime(true, windowed);
    let state = 0x9ec9;
    const random = (limit: number): number => {
      state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
      return state % limit;
    };
    let rows: Row[] = Array.from({ length: 30 }, (_, key) => ({ key }));
    let nextKey = rows.length;
    for (let step = 0; step < 100; step++) {
      const next = [...rows];
      const position = random(next.length + 1);
      switch (random(5)) {
        case 0:
          next.splice(position, 0, { key: nextKey++ });
          break;
        case 1:
          next.splice(position, 2);
          break;
        case 2:
          next.reverse();
          break;
        case 3:
          if (position < next.length) next[position] = { key: nextKey++ };
          break;
        default:
          for (let index = 0; index < next.length; index++)
            next[index] = { ...next[index] } as Row;
      }
      const sections = partition(next, random(7) + 1);
      const before = diffRows(
        arrayRowSource(rows, keyOf),
        arrayRowSource(next, keyOf),
      );
      const after = diffRows(
        sectionRowSource(partition(rows, 3), keyOf).source,
        sectionRowSource(sections, keyOf).source,
      );
      expect(after).toEqual(before);
      const window = {
        start: 0,
        end: Math.min(5, rows.length),
        focus: rows.length ? rows.length - 1 : null,
      };
      expect(mapWindow(window, after)).toEqual(mapWindow(window, before));
      for (const instance of [flat, sectioned]) {
        instance.api.show(sections);
        instance.drain();
      }
      expect(sectioned.batches).toEqual(flat.batches);
      if (windowed) {
        const start = random(next.length + 1);
        for (const instance of [flat, sectioned])
          instance.request(
            start,
            Math.min(start + 4, next.length),
            next.length ? randomFocus(next.length, step) : null,
          );
        expect(sectioned.batches).toEqual(flat.batches);
      }
      rows = next;
    }
  });
}

function randomFocus(count: number, step: number): number {
  return (step * 17) % count;
}

test("1M-row windowed source reads only the reservoir and distant focus pin", async () => {
  const instance = await runtime(true, true);
  const rows = Array.from({ length: 1_000_000 }, (_, key) => ({ key }));
  instance.api.show(partition(rows, 100));
  instance.drain();
  expect(instance.api.counters.randomReads).toBe(10);
  instance.request(900_000, 900_008, 1);
  expect(instance.api.counters.randomReads).toBe(10 + 18);
  expect(instance.batches).toHaveLength(2);
});

test("section cursors tolerate empty sections and preserve undefined item identity", () => {
  const before = sectionRowSource(
    [[], [undefined, "b"], [], []],
    (item, index) => `${index}:${item}`,
  );
  const after = sectionRowSource(
    [[], [], [undefined], [], ["b"], []],
    (item, index) => `${index}:${item}`,
  );
  expect(diffRows(before.source, after.source)).toEqual([]);
  expect(
    diffRows(
      sectionRowSource([[], []], String).source,
      sectionRowSource([], String).source,
    ),
  ).toEqual([]);
});

test("sectioned bounded middle uses random access only for the LIS middle", () => {
  const previous = Array.from({ length: 100_000 }, (_, key) => ({ key }));
  const next = [...previous];
  next.splice(50_000, 100, ...previous.slice(50_000, 50_100).reverse());
  const before = sectionRowSource(partition(previous, 19), keyOf);
  const after = sectionRowSource(partition(next, 23), keyOf);
  expect(diffRows(before.source, after.source)).toEqual(
    diffRows(arrayRowSource(previous, keyOf), arrayRowSource(next, keyOf)),
  );
  for (const { counters } of [before, after]) {
    expect(counters.randomReads).toBeLessThanOrEqual(100);
    expect(counters.searches).toBeLessThanOrEqual(106);
  }
});

test("array List diffs both snapshots with the current keyExtractor", async () => {
  const instance = await runtime(false, true);
  instance.api.show([[{ key: 1 }, { key: 2 }]]);
  instance.drain();
  expect(instance.revision).toBe(1);
  instance.api.show([[{ key: 1 }, { key: 2 }]], "changed:");
  instance.drain();
  expect(instance.revision).toBe(1);
  expect(instance.batches).toHaveLength(2);
});
