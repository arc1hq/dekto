import { runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "./host.js";
import { type Batch, type ListRun, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// Windowed List order edits (a sort, a reload, a filter) that empty part of the
// mounted window: the edit's own batch mounts the rows native shows next.

const compiled = await build({
  stdin: {
    resolveDir: new URL(".", import.meta.url).pathname,
    contents: `
      import {createElement as h} from 'react';
      import {createRoot, List, Text} from './index.ts';
      const root = createRoot(0);
      const keyExtractor = item => item;
      const renderItem = ({item}) => h(Text, null, item);
      globalThis.api = {
        list(data, options) {
          root.render(h(List, {data, keyExtractor, renderItem, itemExtent: 20,
            windowed: true, ...options}));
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
const code = compiled.outputFiles[0]?.text;
if (!code) throw new Error("Missing List reorder test bundle");

const LIST = 65536;

interface Request {
  start: number;
  end: number;
  focus?: number | null;
  drag?: number | null;
  revision?: number;
}

/** A production bundle on a fake host that tracks which row each node renders. */
function runtime() {
  const batches: Batch[] = [];
  const tasks = new Map<number, () => void>();
  let nextTask = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let revision = 0;
  // Raw text of every live node's first raw descendant: its row label.
  const labels = new Map<number, string>();
  const parents = new Map<number, number>();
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
    caught(error) {
      throw error;
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
      for (const op of batch.ops) {
        if (op.op === "list_rows") revision = op.revision;
        if (op.op === "create" && "raw" in op.kind)
          labels.set(op.id, op.kind.raw);
        if (op.op === "append" || op.op === "insert") {
          parents.set(op.child, op.parent);
          const label = labels.get(op.child);
          let ancestor = op.parent;
          while (label !== undefined && ancestor !== LIST) {
            if (!labels.has(ancestor)) labels.set(ancestor, label);
            const next = parents.get(ancestor);
            if (next === undefined) break;
            ancestor = next;
          }
        }
      }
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
  }) as { api: { list(data: readonly string[], options: object): void } };
  function drain() {
    let count = 0;
    while (tasks.size) {
      if (++count > 1000) throw new Error("Unsettled List scheduler");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  return {
    batches,
    get revision() {
      return revision;
    },
    list(data: readonly string[], options: object = {}) {
      context.api.list(data, options);
      drain();
    },
    /** Posts a native request naming the committed revision unless told otherwise. */
    request({ start, end, focus = null, drag = null, ...rest }: Request) {
      receivers?.event({
        node: LIST,
        kind: "list_range",
        priority: "continuous",
        revision: rest.revision ?? revision,
        start,
        end,
        focus,
        drag,
      });
      drain();
    },
    /** Row labels the batch creates and destroys, in op order. */
    rows(batch: Batch | undefined) {
      const ops = batch?.ops ?? [];
      const created = ops.flatMap((op) =>
        op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
      );
      const destroyed = ops.flatMap((op) =>
        op.op === "destroy" ? [labels.get(op.id) ?? `#${op.id}`] : [],
      );
      return { created, destroyed };
    },
  };
}

function rowsOp(batch: Batch | undefined) {
  const op = batch?.ops.find((entry) => entry.op === "list_rows");
  if (op?.op !== "list_rows") throw new Error("Missing list_rows");
  return op;
}

const label = (index: number) => `r${String(index).padStart(6, "0")}`;
const labels = (count: number) =>
  Array.from({ length: count }, (_, at) => label(at));
const range = (data: readonly string[], start: number, end: number) =>
  data.slice(start, end);

/** Mounts `data` and answers one request for `window`, as native would. */
function mounted(
  data: readonly string[],
  window: Request,
  options: object = {},
) {
  const app = runtime();
  app.list(data, options);
  app.request(window);
  if (window.focus == null && window.drag == null)
    expect(rowsOp(app.batches.at(-1)).mounted).toEqual(
      expectedRuns(window.start, window.end),
    );
  return app;
}

const expectedRuns = (start: number, end: number): ListRun[] =>
  end > start ? [{ start, count: end - start }] : [];

test("a 100k reverse sort mounts the rows native shows in the sort's own batch", () => {
  const data = labels(100_000);
  const app = mounted(data, { start: 500, end: 540 });
  const before = app.batches.length;
  const sorted = [...data].reverse();
  app.list(sorted);
  expect(app.batches).toHaveLength(before + 1);
  const batch = app.batches.at(-1);
  // Every row moved, so the diff is one replacement and no row survives; native's
  // anchor restore keeps its offset, and this same batch mounts rows 500..540.
  expect(rowsOp(batch)).toEqual({
    op: "list_rows",
    id: LIST,
    revision: 2,
    count: 100_000,
    mounted: [{ start: 500, count: 40 }],
    splices: [{ at: 0, remove: 100_000, insert: 100_000 }],
  });
  const { created, destroyed } = app.rows(batch);
  expect(created).toEqual(range(sorted, 500, 540));
  expect([...destroyed].sort()).toEqual(range(data, 500, 540));
  // A request for the new revision mounts as before; one for the old is ignored.
  app.request({ start: 500, end: 540, revision: 1 });
  expect(app.batches).toHaveLength(before + 1);
  app.request({ start: 490, end: 540 });
  expect(app.batches).toHaveLength(before + 2);
  expect(rowsOp(app.batches.at(-1)).mounted).toEqual([
    { start: 490, count: 50 },
  ]);
  expect(app.rows(app.batches.at(-1)).created).toEqual(range(sorted, 490, 500));
});

test("a sort that keeps the first row keeps the window's indices", () => {
  const data = labels(100_000);
  const app = mounted(data, { start: 500, end: 540 });
  const sorted = [label(0), ...data.slice(1).reverse()];
  app.list(sorted);
  // Row 0 survives before the replaced run, so native keeps the offset and the
  // viewport still shows indices 500..540, now other rows.
  const batch = app.batches.at(-1);
  expect(rowsOp(batch)).toMatchObject({
    revision: 2,
    mounted: [{ start: 500, count: 40 }],
    splices: [{ at: 1, remove: 99_999, insert: 99_999 }],
  });
  expect(app.rows(batch).created).toEqual(range(sorted, 500, 540));
});

test("a sort at the top mounts the first sorted rows at once, as a Table header press needs", () => {
  const data = labels(100_000);
  const app = runtime();
  app.list(data, { initialNumToRender: 30 });
  const before = app.batches.length;
  const sorted = [...data].reverse();
  app.list(sorted, { initialNumToRender: 30 });
  expect(app.batches).toHaveLength(before + 1);
  expect(rowsOp(app.batches.at(-1)).mounted).toEqual([{ start: 0, count: 30 }]);
  expect(app.rows(app.batches.at(-1)).created).toEqual(range(sorted, 0, 30));
});

test("a partial reorder keeps surviving window rows and mounts only the rest", () => {
  const data = labels(1000);
  const app = mounted(data, { start: 500, end: 540 });
  // Rows 520..540 move to the end; 500..520 stay where they were.
  const next = [
    ...data.slice(0, 520),
    ...data.slice(540),
    ...data.slice(520, 540),
  ];
  app.list(next);
  const batch = app.batches.at(-1);
  expect(rowsOp(batch)).toMatchObject({
    revision: 2,
    mounted: [{ start: 500, count: 40 }],
    splices: [
      { at: 520, remove: 20, insert: 0 },
      { at: 980, remove: 0, insert: 20 },
    ],
  });
  const { created, destroyed } = app.rows(batch);
  expect(created).toEqual(range(next, 520, 540));
  expect([...destroyed].sort()).toEqual(range(data, 520, 540));
});

test("a removed run at the window start follows the survivor native keeps still", () => {
  const data = labels(1000);
  const app = mounted(data, { start: 500, end: 540 });
  // Rows 500..520 leave. Native keeps old row 520 at its screen start, 20 rows
  // below the old edge, so the viewport starts 20 rows above its new index 500.
  const next = [...data.slice(0, 500), ...data.slice(520)];
  app.list(next);
  const batch = app.batches.at(-1);
  expect(rowsOp(batch).mounted).toEqual([{ start: 480, count: 40 }]);
  const { created, destroyed } = app.rows(batch);
  expect(created).toEqual(range(next, 480, 500));
  expect([...destroyed].sort()).toEqual(range(data, 500, 520));
});

test("a reload with all-new keys, a growing replacement and a filter refill the window", () => {
  const data = labels(1000);
  const reloaded = mounted(data, { start: 500, end: 540 });
  const fresh = data.map((key) => `n${key}`);
  reloaded.list(fresh);
  expect(rowsOp(reloaded.batches.at(-1)).mounted).toEqual([
    { start: 500, count: 40 },
  ]);
  expect(reloaded.rows(reloaded.batches.at(-1)).created).toEqual(
    range(fresh, 500, 540),
  );

  // 100 new rows replace 500..540: native keeps old row 540 (now 600) still, 40
  // rows below the old edge, so the viewport starts at 560.
  const grown = mounted(data, { start: 500, end: 540 });
  const larger = [
    ...data.slice(0, 500),
    ...Array.from({ length: 100 }, (_, index) => `g${index}`),
    ...data.slice(540),
  ];
  grown.list(larger);
  expect(rowsOp(grown.batches.at(-1))).toMatchObject({
    count: 1060,
    mounted: [{ start: 560, count: 40 }],
  });
  expect(grown.rows(grown.batches.at(-1)).created).toEqual(
    range(larger, 560, 600),
  );

  // Keeping every fourth row is 250 small removals: the window follows its
  // survivors (row 500 is now 125) and starts where native's fallback for removed
  // row 501 (three rows above survivor 504, now 126) would put the edge.
  const quartered = mounted(data, { start: 500, end: 540 });
  const kept = data.filter((_, index) => index % 4 === 0);
  quartered.list(kept);
  expect(rowsOp(quartered.batches.at(-1))).toMatchObject({
    count: 250,
    mounted: [{ start: 123, count: 40 }],
  });
  expect(quartered.rows(quartered.batches.at(-1)).created).toEqual([
    ...range(kept, 123, 125),
    ...range(kept, 135, 163),
  ]);

  // Keeping only the first 300 rows leaves fewer than the window's start: it keeps
  // its length and clamps to the end, where native's clamped offset shows.
  const filtered = mounted(data, { start: 500, end: 540 });
  const prefix = data.slice(0, 300);
  filtered.list(prefix);
  expect(rowsOp(filtered.batches.at(-1))).toMatchObject({
    count: 300,
    mounted: [{ start: 260, count: 40 }],
  });
  expect(filtered.rows(filtered.batches.at(-1)).created).toEqual(
    range(prefix, 260, 300),
  );
});

test("edits that keep the window populated commit exactly the mapped window", () => {
  const data = labels(1000);
  const cases: [string, string[], ListRun[]][] = [
    ["insert above", ["x", ...data], [{ start: 501, count: 40 }]],
    ["remove below", data.slice(0, 900), [{ start: 500, count: 40 }]],
    ["append", [...data, "x"], [{ start: 500, count: 40 }]],
    [
      "move inside",
      [
        ...data.slice(0, 510),
        data[530] ?? "",
        ...data.slice(510, 530),
        ...data.slice(531),
      ],
      [{ start: 500, count: 40 }],
    ],
  ];
  for (const [name, next, runs] of cases) {
    const app = mounted(data, { start: 500, end: 540 });
    app.list(next);
    expect(rowsOp(app.batches.at(-1)).mounted, name).toEqual(runs);
    expect(app.rows(app.batches.at(-1)).created, name).toEqual([]);
  }
});

test("focus and drag pins survive a sort of the rows around them", () => {
  const data = labels(1000);
  const app = mounted(data, { start: 500, end: 540, focus: 10, drag: 900 });
  expect(rowsOp(app.batches.at(-1)).mounted).toEqual([
    { start: 10, count: 1 },
    { start: 500, count: 40 },
    { start: 900, count: 1 },
  ]);
  // Reversing 400..600 keeps old row 400 and removes 401..600 around the window;
  // old row 600 survives after them unshifted, so the window keeps its indices
  // (mapWindow alone would empty it) and both pinned rows stay mounted.
  const next = [
    ...data.slice(0, 400),
    ...data.slice(400, 600).reverse(),
    ...data.slice(600),
  ];
  app.list(next);
  const batch = app.batches.at(-1);
  expect(rowsOp(batch)).toMatchObject({
    revision: 2,
    mounted: [
      { start: 10, count: 1 },
      { start: 500, count: 40 },
      { start: 900, count: 1 },
    ],
    splices: [
      { at: 400, remove: 0, insert: 199 },
      { at: 600, remove: 199, insert: 0 },
    ],
  });
  const { created, destroyed } = app.rows(batch);
  expect(created).toEqual(range(next, 500, 540));
  expect(created).not.toContain(label(10));
  expect(created).not.toContain(label(900));
  expect(destroyed).not.toContain(label(10));
  expect(destroyed).not.toContain(label(900));
  // The committed window, pins included, is what native's next request compares
  // against: the same request sends nothing and a stale one is ignored.
  const settled = app.batches.length;
  app.request({ start: 500, end: 540, focus: 10, drag: 900 });
  app.request({ start: 0, end: 40, focus: 10, drag: 900, revision: 1 });
  expect(app.batches).toHaveLength(settled);
  app.request({ start: 500, end: 540, focus: 10, drag: null });
  expect(app.batches).toHaveLength(settled + 1);
  expect(rowsOp(app.batches.at(-1)).mounted).toEqual([
    { start: 10, count: 1 },
    { start: 500, count: 40 },
  ]);
});
