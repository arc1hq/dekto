import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import {
  type Batch,
  type Disclosure,
  type Event,
  type Op,
  type OutlineRow,
  PROTOCOL_VERSION,
  type SelectionRange,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter in a bare realm: these are the batches native
// receives. OutlineSource reads that only the general List diff makes (identities)
// are counted, so a test can prove a toggle took the recorded known edit.
const source = `import React, {useState} from 'react';
import {createRoot, OutlineList, Text} from './src/index.ts';
import {OutlineSource} from './src/outline-source.ts';
const root = createRoot(0);
const h = React.createElement;
const log = [];
const reads = {identity: 0, renders: 0};
const identityAt = OutlineSource.prototype.identityAt;
OutlineSource.prototype.identityAt = function (index) {
  reads.identity++;
  return identityAt.call(this, index);
};
const cursor = OutlineSource.prototype.cursor;
OutlineSource.prototype.cursor = function (start, work) {
  const inner = cursor.call(this, start, work);
  return {...inner, identityAt(index) { reads.identity++; return inner.identityAt(index); }};
};
const label = (info) => info.key + ':' + info.level + (info.expandable ? (info.expanded ? '-' : '+') : '');
const renderItem = (info) => { reads.renders++; return h(Text, null, label(info)); };
const markItem = (info) => h(Text, null, label(info) + (info.selected ? '*' : ''));
const base = (props) => ({
  itemExtent: 20,
  accessibilityLabel: 'Files',
  renderItem,
  onSelectionChange: (selection) => log.push(['selection', [...selection.keys()], selection.cursor]),
  onRowAction: (info) => log.push(['action', info.key, info.item]),
  ...props,
});
function Controlled({initial, accept, ...props}) {
  const [keys, setKeys] = useState(initial);
  return h(OutlineList, base({...props, expandedKeys: keys,
    onExpandedKeysChange: (next, change) => {
      log.push(['expanded', [...next].sort(), change]);
      if (accept(next, change)) setKeys(next);
    }}));
}
globalThis.api = {
  log, reads,
  outline(props) {
    root.render(h(OutlineList, base({
      onExpandedKeysChange: (next, change) => log.push(['expanded', [...next].sort(), change]),
      ...props})));
  },
  marked(props) { root.render(h(OutlineList, base({renderItem: markItem, ...props}))); },
  controlled(props) { root.render(h(Controlled, props)); },
  host(props) { root.render(h(props.type, props.props)); },
  // The outline renders first, then its sibling suspends: React abandons the mount.
  suspended({gate, ...props}) {
    root.render(h(React.Suspense, {fallback: null},
      h(OutlineList, base(props)), h(Suspender, {gate})));
  },
};
function Suspender({gate}) {
  if (gate.pending) throw gate.promise;
  return null;
}`;

async function bundle(production: boolean): Promise<string> {
  const compiled = await build({
    stdin: {
      contents: source,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    define: hostDefines(production),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text;
  if (!code) throw new Error("Missing outline test bundle");
  return code;
}
const productionScript = await bundle(true);
const developmentScript = await bundle(false);

type Props = Record<string, unknown>;
type Log = (readonly unknown[])[];
interface Api {
  log: Log;
  reads: { identity: number; renders: number };
  outline(props: Props): void;
  marked(props: Props): void;
  controlled(props: Props): void;
  host(props: Props): void;
  suspended(props: Props): void;
}

const LIST = 65536;

interface Item {
  key: string;
  value: number;
  children?: Item[];
}

let values = 0;
const item = (key: string, children?: Item[]): Item => ({
  key,
  value: values++,
  ...(children === undefined ? {} : { children }),
});

// Visible when collapsed: a, b, c. a holds a1 (holding a1x) and a2; b holds b1.
const ITEMS: Item[] = [
  item("a", [item("a1", [item("a1x")]), item("a2")]),
  item("b", [item("b1")]),
  item("c"),
];

function realm(script = productionScript) {
  const batches: Batch[] = [];
  const caught: unknown[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let rowsRevision = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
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
      caught.push(error);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
      for (const op of batch.ops)
        if (op.op === "list_rows" && op.id === LIST) rowsRevision = op.revision;
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  const schedule = (callback: () => void) => {
    tasks.set(++timer, callback);
    return timer;
  };
  const cancel = (id: number) => tasks.delete(id);
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    __tansy: host,
    console: {
      log() {},
      info() {},
      warn(...args: unknown[]) {
        warnings.push(args);
      },
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(script, createContext(globals));
  const api = globals.api as Api;
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  const post = (event: Event) => {
    receivers?.event(event);
    drain();
  };
  return {
    api,
    batches,
    caught,
    post,
    errors,
    warnings,
    drain,
    get rowsRevision() {
      return rowsRevision;
    },
    render(kind: Exclude<keyof Api, "log" | "reads">, props: Props) {
      api[kind](props);
      drain();
    },
    /** Posts a disclosure intent against the last committed row space by default. */
    disclose(
      action: Disclosure["action"],
      index: number,
      options: { recursive?: boolean; revision?: number } = {},
    ) {
      post({
        node: LIST,
        kind: "disclosure",
        priority: "discrete",
        rows_revision: options.revision ?? rowsRevision,
        index,
        action,
        recursive: options.recursive ?? false,
        input: "keyboard",
      });
    },
    /** Posts a native selection snapshot of the list. */
    snapshot(
      revision: number,
      ranges: SelectionRange[],
      options: { sync?: boolean; cursor?: number | null } = {},
    ) {
      const cursor = options.cursor ?? ranges[0]?.start ?? null;
      post({
        node: LIST,
        kind: "selection_change",
        priority: "discrete",
        revision,
        rows_revision: rowsRevision,
        ranges,
        anchor: cursor,
        cursor,
        sync: options.sync ?? false,
      });
    },
    range(start: number, end: number) {
      post({
        node: LIST,
        kind: "list_range",
        priority: "continuous",
        revision: rowsRevision,
        start,
        end,
        focus: null,
        drag: null,
      });
    },
  };
}

function opsOf<K extends Op["op"]>(
  batch: Batch | undefined,
  kind: K,
): Extract<Op, { op: K }>[] {
  return (batch?.ops ?? []).filter(
    (op): op is Extract<Op, { op: K }> => op.op === kind,
  );
}

/** Row declarations created in a batch, in creation order. */
function createdRows(batch: Batch | undefined): OutlineRow[] {
  return opsOf(batch, "create").flatMap((op) =>
    "view" in op.kind && op.kind.view.outline_row
      ? [op.kind.view.outline_row]
      : [],
  );
}

/** Texts created in a batch: each row's `key:level` label, in creation order. */
function texts(batch: Batch | undefined): string[] {
  return opsOf(batch, "create").flatMap((op) =>
    "raw" in op.kind ? [op.kind.raw] : [],
  );
}

const visible = (keys: string[]) => keys.length;

test("mounts one windowed selectable outline list with a declaration per row", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a"] });
  expect(runtime.batches).toHaveLength(1);
  const mount = runtime.batches[0];
  expect(mount?.ops[0]).toEqual({
    op: "create",
    id: LIST,
    kind: {
      view: {
        focusable: true,
        accessibility: { label: "Files" },
        list: {
          axis: "vertical",
          item_extent: 20,
          windowed: true,
          selection: { mode: "single" },
          outline: true,
        },
      },
    },
  });
  expect(createdRows(mount)).toEqual([
    { level: 1, expandable: true, expanded: true },
    { level: 2, expandable: true, expanded: false },
    { level: 2, expandable: false, expanded: false },
    { level: 1, expandable: true, expanded: false },
    { level: 1, expandable: false, expanded: false },
  ]);
  expect(texts(mount)).toEqual(["a:1-", "a1:2+", "a2:2", "b:1+", "c:1"]);
  expect(opsOf(mount, "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 1,
      count: visible(["a", "a1", "a2", "b", "c"]),
      mounted: [{ start: 0, count: 5 }],
      splices: [{ at: 0, remove: 0, insert: 5 }],
    },
  ]);
  expect(runtime.caught).toEqual([]);
});

test("Right expands a collapsed branch in one batch through the known edit", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS });
  const reads = runtime.api.reads.identity;
  runtime.disclose("right", 1);
  expect(runtime.batches).toHaveLength(2);
  const expand = runtime.batches[1];
  expect(opsOf(expand, "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 2,
      count: 4,
      mounted: [{ start: 0, count: 4 }],
      splices: [{ at: 2, remove: 0, insert: 1 }],
    },
  ]);
  expect(createdRows(expand)).toEqual([
    { level: 2, expandable: false, expanded: false },
  ]);
  expect(texts(expand)).toEqual(["b1:2"]);
  // The toggled row's declaration changes in the same batch.
  expect(
    opsOf(expand, "patch").flatMap((op) =>
      op.props.outline_row ? [op.props.outline_row] : [],
    ),
  ).toEqual([{ set: { level: 1, expandable: true, expanded: true } }]);
  expect(opsOf(expand, "set_list_selection")).toEqual([]);
  // Zero identity reads: the commit used the recorded splice, not the general diff.
  expect(runtime.api.reads.identity).toBe(reads);
  expect(runtime.api.log).toEqual([
    ["expanded", ["b"], { key: "b", expanded: true, recursive: false }],
  ]);
});

test("Right on an expanded branch selects its first child without new rows", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a"] });
  runtime.disclose("right", 0);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 0,
      ranges: [{ start: 1, count: 1 }],
      anchor: 1,
      cursor: 1,
    },
  ]);
  // Native's reply answers user input, so the application hears it once.
  runtime.snapshot(1, [{ start: 1, count: 1 }], { sync: true });
  expect(runtime.api.log).toEqual([["selection", ["a1"], "a1"]]);
  // A later unrelated reply is not mistaken for that answer.
  runtime.snapshot(2, [{ start: 1, count: 1 }], { sync: true });
  expect(runtime.api.log).toHaveLength(1);
  // The intent was requested once: a later render does not repeat it.
  runtime.snapshot(3, [{ start: 3, count: 1 }]);
  runtime.render("outline", {
    items: ITEMS,
    defaultExpandedKeys: ["a"],
    style: { gap: 1 },
  });
  expect(
    runtime.batches.flatMap((batch) => opsOf(batch, "set_list_selection")),
  ).toHaveLength(1);
});

test("leaf Right, root Left and repeated explicit states emit nothing", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a"] });
  runtime.disclose("right", 2); // a2 is a leaf
  runtime.disclose("left", 0, {}); // a is expanded: collapses (checked below)
  const collapsed = runtime.batches.length;
  runtime.disclose("left", 0); // root a, now collapsed: no parent
  runtime.disclose("collapse", 0); // already collapsed
  runtime.disclose("right", 2); // c is a leaf
  runtime.disclose("left", 2, { recursive: true }); // leaf: no subtree
  expect(runtime.batches).toHaveLength(collapsed);
  runtime.disclose("expand", 0);
  const expanded = runtime.batches.length;
  runtime.disclose("expand", 0);
  expect(runtime.batches).toHaveLength(expanded);
  expect(runtime.api.log).toEqual([
    ["expanded", [], { key: "a", expanded: false, recursive: false }],
    ["expanded", ["a"], { key: "a", expanded: true, recursive: false }],
  ]);
});

test("Left collapses an expanded branch, otherwise selects the parent", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a", "a1"] });
  // a, a1, a1x, a2, b, c
  runtime.disclose("left", 2); // a1x: leaf, selects a1
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 0,
      ranges: [{ start: 1, count: 1 }],
      anchor: 1,
      cursor: 1,
    },
  ]);
  runtime.snapshot(1, [{ start: 1, count: 1 }], { sync: true });
  runtime.disclose("left", 1); // a1 is expanded: collapses
  const collapse = runtime.batches.at(-1);
  expect(opsOf(collapse, "list_rows")[0]?.splices).toEqual([
    { at: 2, remove: 1, insert: 0 },
  ]);
  expect(opsOf(collapse, "set_list_selection")).toEqual([]);
  runtime.disclose("left", 1); // a1 is collapsed: selects a
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 1,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  // Ordinary collapse retained a1's own expansion.
  expect(runtime.api.log.filter((entry) => entry[0] === "expanded")).toEqual([
    ["expanded", ["a"], { key: "a1", expanded: false, recursive: false }],
  ]);
});

test("recursive commands change one subtree with one callback and one batch", () => {
  const runtime = realm();
  const deep = [
    item("r", [
      item("r1", [item("r1a", [item("r1ax")])]),
      item("r2", [item("r2a")]),
    ]),
    item("s"),
  ];
  runtime.render("outline", { items: deep });
  runtime.disclose("right", 0, { recursive: true });
  expect(runtime.batches).toHaveLength(2);
  expect(texts(runtime.batches[1])).toEqual([
    "r1:2-",
    "r1a:3-",
    "r1ax:4",
    "r2:2-",
    "r2a:3",
  ]);
  expect(opsOf(runtime.batches[1], "list_rows")[0]?.splices).toEqual([
    { at: 1, remove: 0, insert: 5 },
  ]);
  // Recursive Left on an expanded child collapses its subtree, never navigates.
  runtime.disclose("left", 1, { recursive: true });
  expect(runtime.batches).toHaveLength(3);
  expect(opsOf(runtime.batches[2], "list_rows")[0]?.splices).toEqual([
    { at: 2, remove: 2, insert: 0 },
  ]);
  expect(opsOf(runtime.batches[2], "set_list_selection")).toEqual([]);
  // The recursive collapse cleared r1a's expansion: reopening r1 shows it closed.
  runtime.disclose("right", 1);
  expect(texts(runtime.batches[3])).toEqual(["r1a:3+"]);
  // Recursive Left on a collapsed branch that retains hidden expansion clears it
  // with one callback and no batch: no row changed.
  runtime.disclose("collapse", 0);
  const before = runtime.batches.length;
  runtime.disclose("left", 0, { recursive: true });
  expect(runtime.batches).toHaveLength(before);
  expect(runtime.api.log.map((entry) => entry[2])).toEqual([
    { key: "r", expanded: true, recursive: true },
    { key: "r1", expanded: false, recursive: true },
    { key: "r1", expanded: true, recursive: false },
    { key: "r", expanded: false, recursive: false },
    { key: "r", expanded: false, recursive: true },
  ]);
  expect(runtime.api.log.at(-1)?.[1]).toEqual([]);
  runtime.disclose("right", 0);
  expect(texts(runtime.batches.at(-1))).toEqual(["r1:2+", "r2:2+"]);
});

test("stale or out-of-range intents are ignored before any item is read", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS });
  const stale = runtime.rowsRevision;
  runtime.disclose("expand", 0);
  expect(runtime.batches).toHaveLength(2);
  // Index 1 named b in the old row space; it now names a1, which must not open.
  runtime.disclose("expand", 1, { revision: stale });
  runtime.disclose("expand", 99);
  runtime.disclose("expand", 5);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.api.log).toHaveLength(1);
  // Nothing threw: an out-of-range index never reached the source.
  expect(runtime.errors).toEqual([]);
});

test("a controlled list asks, reflects accepted keys and emits nothing on refusal", () => {
  const runtime = realm();
  let accept = false;
  runtime.render("controlled", {
    items: ITEMS,
    initial: new Set(["b"]),
    accept: () => accept,
  });
  expect(texts(runtime.batches[0])).toEqual(["a:1+", "b:1-", "b1:2", "c:1"]);
  const renders = runtime.api.reads.renders;
  runtime.disclose("right", 0);
  expect(runtime.batches).toHaveLength(1);
  // A refusal does not even re-render rows.
  expect(runtime.api.reads.renders).toBe(renders);
  expect(runtime.api.log).toEqual([
    ["expanded", ["a", "b"], { key: "a", expanded: true, recursive: false }],
  ]);
  accept = true;
  const reads = runtime.api.reads.identity;
  runtime.disclose("right", 0);
  expect(runtime.batches).toHaveLength(2);
  expect(opsOf(runtime.batches[1], "list_rows")[0]?.splices).toEqual([
    { at: 1, remove: 0, insert: 2 },
  ]);
  // The set it accepted carries its source: still the known edit.
  expect(runtime.api.reads.identity).toBe(reads);
  // Any other set is reflected too, rebuilt from the items.
  runtime.render("controlled", {
    items: ITEMS,
    initial: new Set(["b"]),
    accept: () => accept,
    key: "remount",
  });
  const remount = runtime.batches.at(-1);
  expect(texts(remount)).toEqual(["a:1+", "b:1-", "b1:2", "c:1"]);
});

test("collapsing the branch holding the cursor selects that branch in the same batch", () => {
  for (const mode of ["single", "multiple"] as const) {
    const runtime = realm();
    runtime.render("outline", {
      items: ITEMS,
      defaultExpandedKeys: ["a", "a1"],
      selectionMode: mode,
    });
    // a, a1, a1x, a2, b, c: native selects a1x (and c in multiple mode).
    const ranges =
      mode === "multiple"
        ? [
            { start: 2, count: 1 },
            { start: 5, count: 1 },
          ]
        : [{ start: 2, count: 1 }];
    runtime.snapshot(1, ranges, { cursor: 2 });
    runtime.api.log.length = 0;
    runtime.disclose("collapse", 0);
    const batch = runtime.batches.at(-1);
    expect(opsOf(batch, "list_rows")[0]?.splices).toEqual([
      { at: 1, remove: 3, insert: 0 },
    ]);
    // Rows now: a, b, c. Survivors stay; the cursor moves to the collapsed item.
    expect(opsOf(batch, "set_list_selection")).toEqual([
      {
        op: "set_list_selection",
        id: LIST,
        expected_revision: 1,
        ranges:
          mode === "multiple"
            ? [
                { start: 0, count: 1 },
                { start: 2, count: 1 },
              ]
            : [{ start: 0, count: 1 }],
        anchor: 0,
        cursor: 0,
      },
    ]);
    // Exactly one batch per commit: rows, declarations and selection together.
    expect(opsOf(batch, "patch").some((op) => op.props.outline_row)).toBe(true);
  }
});

test("collapsing a branch that does not hold the cursor leaves selection to native", () => {
  const runtime = realm();
  runtime.render("outline", {
    items: ITEMS,
    defaultExpandedKeys: ["a", "b"],
    selectionMode: "multiple",
  });
  // a, a1, a2, b, b1, c: a2 selected, cursor on c.
  runtime.snapshot(
    1,
    [
      { start: 2, count: 1 },
      { start: 5, count: 1 },
    ],
    { cursor: 5 },
  );
  runtime.disclose("collapse", 0);
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([]);
});

test("a controlled collapse that removes the cursor also selects the branch", () => {
  const runtime = realm();
  runtime.render("controlled", {
    items: ITEMS,
    initial: new Set(["a"]),
    accept: () => true,
  });
  runtime.snapshot(1, [{ start: 2, count: 1 }]);
  runtime.disclose("left", 0);
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([
    {
      op: "set_list_selection",
      id: LIST,
      expected_revision: 1,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  // A later render with the same keys does not request it again.
  const before = runtime.batches.length;
  runtime.snapshot(2, [{ start: 0, count: 1 }], { sync: true });
  runtime.render("controlled", {
    items: ITEMS,
    initial: new Set(["a"]),
    accept: () => true,
    style: { gap: 1 },
  });
  expect(
    runtime.batches
      .slice(before)
      .flatMap((batch) => opsOf(batch, "set_list_selection")),
  ).toEqual([]);
});

test("a 1,000,000-item outline mounts only its window and toggles with one splice", () => {
  const runtime = realm();
  const roots = Array.from({ length: 999_999 }, (_, index) => ({
    key: String(index),
    value: index,
  })) as Item[];
  roots[3] = item("3", [item("3a"), item("3b")]);
  runtime.render("outline", { items: roots });
  const mount = runtime.batches[0];
  expect(createdRows(mount)).toHaveLength(10);
  expect(opsOf(mount, "list_rows")[0]?.count).toBe(999_999);
  const reads = runtime.api.reads.identity;
  const renders = runtime.api.reads.renders;
  runtime.disclose("right", 3);
  const toggle = runtime.batches[1];
  expect(opsOf(toggle, "list_rows")).toEqual([
    {
      op: "list_rows",
      id: LIST,
      revision: 2,
      count: 1_000_001,
      // List's window grows over rows inserted inside it.
      mounted: [{ start: 0, count: 12 }],
      splices: [{ at: 4, remove: 0, insert: 2 }],
    },
  ]);
  expect(runtime.api.reads.identity).toBe(reads);
  // Only the mounted window re-renders.
  expect(runtime.api.reads.renders - renders).toBeLessThanOrEqual(12);
});

test("renderItem gets the item, structure and a lazy selected flag", () => {
  const runtime = realm();
  runtime.render("marked", { items: ITEMS });
  runtime.snapshot(1, [{ start: 1, count: 1 }]);
  expect(texts(runtime.batches[0])).toEqual(["a:1+", "b:1+", "c:1"]);
  expect(opsOf(runtime.batches[1], "text")).toEqual([
    { op: "text", id: expect.any(Number), text: "b:1+*" },
  ]);
  // A double-click reports the item value and key, not a visible index.
  const wrappers = opsOf(runtime.batches[0], "create").filter(
    (op) => "view" in op.kind && op.kind.view.outline_row !== undefined,
  );
  const row = wrappers[1]?.id ?? 0;
  runtime.post({
    node: LIST,
    kind: "row_action",
    priority: "discrete",
    row,
    index: 1,
  });
  expect(runtime.api.log.at(-1)).toEqual(["action", "b", ITEMS[1]?.value]);
});

test("all-children mode declares rows and handles intents the same way", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, windowed: false });
  expect(runtime.batches[0]?.ops[0]).toMatchObject({
    kind: { view: { list: { outline: true } } },
  });
  const created = opsOf(runtime.batches[0], "create")[0];
  const list =
    created && "view" in created.kind ? created.kind.view.list : undefined;
  expect(list).toBeDefined();
  expect(list).not.toHaveProperty("windowed");
  const stale = runtime.rowsRevision;
  runtime.disclose("right", 0);
  expect(opsOf(runtime.batches[1], "list_rows")[0]?.splices).toEqual([
    { at: 1, remove: 0, insert: 2 },
  ]);
  runtime.disclose("right", 1, { revision: stale });
  expect(runtime.batches).toHaveLength(2);
});

test("uncontrolled expansion forgets deleted items; invalid input and modes are errors", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a", "b"] });
  // b loses its children: its retained expansion is dropped, not an error.
  const next = [ITEMS[0], item("b"), item("c")];
  runtime.render("outline", { items: next, defaultExpandedKeys: ["a", "b"] });
  expect(runtime.caught).toEqual([]);
  const update = runtime.batches.at(-1);
  expect(opsOf(update, "text").map((op) => op.text)).toEqual(["b:1"]);
  expect(opsOf(update, "list_rows")[0]?.count).toBe(5);
  for (const [props, message] of [
    [
      { items: ITEMS, defaultExpandedKeys: "a" },
      /defaultExpandedKeys must be an iterable object/,
    ],
    [
      { items: ITEMS, expandedKeys: new Set(), defaultExpandedKeys: [] },
      /expandedKeys or defaultExpandedKeys, not both/,
    ],
    [
      { items: ITEMS, accessibilityLabel: undefined },
      /requires accessibilityLabel/,
    ],
    [
      { items: [item("x"), { key: "x", value: 0 }] },
      /Duplicate outline key: x/,
    ],
  ] as const) {
    const failing = realm();
    failing.render("outline", props);
    expect(failing.batches).toEqual([]);
    expect(String(failing.caught[0])).toMatch(message);
  }
  const switching = realm();
  switching.render("outline", { items: ITEMS });
  switching.render("outline", { items: ITEMS, expandedKeys: new Set() });
  expect(String(switching.caught[0])).toMatch(
    /expansion mode is fixed at mount/,
  );
  const windowing = realm();
  windowing.render("outline", { items: ITEMS });
  windowing.render("outline", { items: ITEMS, windowed: false });
  expect(String(windowing.caught[0])).toMatch(/windowed is fixed at mount/);
});

const IGNORED = /OutlineList: expanded key "(.+)" names no item with children/;

/** The keys named by development warnings, in order. */
function ignoredKeys(runtime: ReturnType<typeof realm>): string[] {
  return runtime.warnings.map(
    (args) => IGNORED.exec(String(args[0]))?.[1] ?? "",
  );
}

test("default keys naming deleted or childless items are ignored, not thrown", () => {
  const runtime = realm(developmentScript);
  runtime.render("outline", {
    items: ITEMS,
    defaultExpandedKeys: new Set(["zz", "c", "a"]),
  });
  expect(runtime.caught).toEqual([]);
  expect(texts(runtime.batches[0])).toEqual([
    "a:1-",
    "a1:2+",
    "a2:2",
    "b:1+",
    "c:1",
  ]);
  expect(ignoredKeys(runtime)).toEqual(["zz", "c"]);
  // Later uncontrolled staleness comes from deleted items, which is not reported.
  runtime.render("outline", {
    items: [item("a"), ITEMS[1], ITEMS[2]],
    defaultExpandedKeys: new Set(["zz", "c", "a"]),
  });
  expect(runtime.caught).toEqual([]);
  expect(opsOf(runtime.batches.at(-1), "list_rows")[0]?.count).toBe(3);
  expect(ignoredKeys(runtime)).toEqual(["zz", "c"]);
});

test("controlled keys naming deleted or childless items are ignored and expand again later", () => {
  for (const script of [productionScript, developmentScript]) {
    const runtime = realm(script);
    const keys = new Set(["zz", "c", "b"]);
    const props = { initial: keys, accept: () => true };
    runtime.render("controlled", { ...props, items: ITEMS });
    expect(runtime.caught).toEqual([]);
    expect(texts(runtime.batches[0])).toEqual(["a:1+", "b:1-", "b1:2", "c:1"]);
    // b loses its children while its key stays: shown collapsed, no error.
    const childless = [ITEMS[0], item("b"), ITEMS[2]];
    runtime.render("controlled", { ...props, items: childless });
    expect(runtime.caught).toEqual([]);
    expect(opsOf(runtime.batches.at(-1), "list_rows")[0]?.count).toBe(3);
    // b is deleted outright, then comes back with children: the same key expands it.
    runtime.render("controlled", { ...props, items: [ITEMS[0], ITEMS[2]] });
    expect(runtime.caught).toEqual([]);
    expect(opsOf(runtime.batches.at(-1), "list_rows")[0]?.count).toBe(2);
    runtime.render("controlled", { ...props, items: ITEMS });
    expect(runtime.caught).toEqual([]);
    const restored = runtime.batches.at(-1);
    expect(texts(restored)).toEqual(["b:1-", "b1:2"]);
    expect(opsOf(restored, "list_rows")[0]?.count).toBe(4);
  }
});

test("development warns once per ignored key, at most 32 keys; production never", () => {
  const unknown = (from: number, count: number) =>
    Array.from({ length: count }, (_, offset) => `zz${from + offset}`);
  const development = realm(developmentScript);
  const production = realm(productionScript);
  for (const runtime of [development, production]) {
    const keys = new Set(["c", ...unknown(0, 3)]);
    const props = { initial: keys, accept: () => true };
    runtime.render("controlled", { ...props, items: ITEMS });
    // A new items array rebuilds with the same stale keys: no repeated warning.
    runtime.render("controlled", { ...props, items: ITEMS.slice() });
    expect(runtime.caught).toEqual([]);
  }
  expect(ignoredKeys(development)).toEqual(["c", "zz0", "zz1", "zz2"]);
  expect(production.warnings).toEqual([]);
  // A huge stale set: recording stops at the cap, with one final notice.
  const capped = realm(developmentScript);
  capped.render("controlled", {
    items: ITEMS,
    initial: new Set(unknown(0, 40)),
    accept: () => true,
  });
  expect(ignoredKeys(capped)).toEqual(unknown(0, 32));
  expect(String(capped.warnings.at(-1)?.[0])).toMatch(
    /further ignored keys are not reported/,
  );
  capped.render("controlled", {
    items: ITEMS.slice(),
    initial: new Set(unknown(0, 40)),
    accept: () => true,
  });
  expect(capped.warnings).toHaveLength(32);
});

test("production OutlineList bundles carry no ignored-key warning code", async () => {
  const minified = async (mode: string) => {
    const result = await build({
      stdin: {
        contents: 'export { OutlineList } from "./outline-list.ts";',
        resolveDir: new URL(".", import.meta.url).pathname,
      },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      external: ["react", "react-reconciler"],
      define: { "process.env.NODE_ENV": JSON.stringify(mode) },
      minify: true,
    });
    return result.outputFiles[0]?.text ?? "";
  };
  expect(await minified("production")).not.toContain("names no item");
  expect(await minified("development")).toContain("names no item");
});

test("one-shot default keys survive an abandoned mount render", async () => {
  const runtime = realm();
  let resolve = () => {};
  const gate = {
    pending: true,
    promise: new Promise<void>((done) => {
      resolve = done;
    }),
  };
  function* defaults() {
    yield "a";
  }
  runtime.render("suspended", {
    items: ITEMS,
    defaultExpandedKeys: defaults(),
    gate,
  });
  // The fallback committed; the outline's mount was thrown away.
  expect(createdRows(runtime.batches.at(-1))).toEqual([]);
  gate.pending = false;
  resolve();
  await gate.promise;
  runtime.drain();
  expect(runtime.caught).toEqual([]);
  expect(texts(runtime.batches.at(-1))).toEqual([
    "a:1-",
    "a1:2+",
    "a2:2",
    "b:1+",
    "c:1",
  ]);
});

test("the keys passed to onExpandedKeysChange are a lazy read-only set", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS, defaultExpandedKeys: ["a"] });
  runtime.disclose("right", 0, { recursive: true });
  const [, keys] = runtime.api.log[0] as [string, string[]];
  expect(keys).toEqual(["a", "a1"]);
});

test("outline_row is View-only and patches set and reset", () => {
  const runtime = realm();
  const declaration = { level: 1, expandable: false, expanded: false };
  runtime.render("host", { type: "View", props: { outlineRow: declaration } });
  expect(runtime.batches[0]?.ops[0]).toEqual({
    op: "create",
    id: LIST,
    kind: { view: { outline_row: declaration } },
  });
  runtime.render("host", {
    type: "View",
    props: { outlineRow: { ...declaration } },
  });
  expect(runtime.batches).toHaveLength(1);
  runtime.render("host", { type: "View", props: {} });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: LIST, props: { outline_row: "reset" } },
  ]);
  // Adding or removing the outline flag is a list config change.
  const list = {
    axis: "vertical",
    item_extent: 20,
    selection: { mode: "single" },
  };
  runtime.render("host", { type: "View", props: { list } });
  runtime.render("host", {
    type: "View",
    props: { list: { ...list, outline: true } },
  });
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "patch",
      id: LIST,
      props: { list: { set: { ...list, outline: true } } },
    },
  ]);
  runtime.render("host", { type: "View", props: { list } });
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "patch", id: LIST, props: { list: { set: list } } },
  ]);
  const text = realm();
  text.render("host", { type: "Text", props: { outlineRow: declaration } });
  expect(String(text.caught[0])).toMatch(/Text cannot be an outline row/);
});

function goldenScenario(runtime: ReturnType<typeof realm>) {
  runtime.render("outline", {
    items: ITEMS,
    defaultSelection: ["a1x"],
    defaultExpandedKeys: ["a", "a1"],
  });
  runtime.snapshot(1, [{ start: 2, count: 1 }], { sync: true });
  runtime.disclose("right", 4); // expands b
  runtime.disclose("left", 0); // collapses a, which held the cursor
}

test("the development build emits the same batches without errors", async () => {
  const production = realm();
  goldenScenario(production);
  const development = realm(developmentScript);
  goldenScenario(development);
  expect(development.caught).toEqual([]);
  expect(development.batches).toEqual(production.batches);
});

test("golden: outline-list mount, expand and collapse", () => {
  const runtime = realm();
  goldenScenario(runtime);
  expect(runtime.batches).toHaveLength(3);
  const golden = {
    scenario: "outline-list",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/outline-list.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});

test("100k descendant collapse remaps selection in one bounded commit", () => {
  const runtime = realm();
  const children = Array.from({ length: 100_000 }, (_, index) =>
    item(`child-${index}`),
  );
  runtime.render("outline", {
    items: [item("branch", children), item("survivor")],
    defaultExpandedKeys: ["branch"],
    selectionMode: "multiple",
  });
  runtime.snapshot(1, [{ start: 1, count: 100_001 }], { cursor: 50_000 });
  const reads = runtime.api.reads.identity;
  runtime.disclose("collapse", 0);
  expect(runtime.batches).toHaveLength(2);
  const batch = runtime.batches[1];
  expect(opsOf(batch, "list_rows")[0]?.splices).toEqual([
    { at: 1, remove: 100_000, insert: 0 },
  ]);
  expect(opsOf(batch, "set_list_selection")[0]).toMatchObject({
    ranges: [{ start: 0, count: 2 }],
    anchor: 0,
    cursor: 0,
  });
  expect(runtime.api.reads.identity).toBe(reads);
  expect(createdRows(batch).length).toBeLessThanOrEqual(10);
});

test("100k outline range replies keep the reservoir bounded across distant requests", () => {
  const runtime = realm();
  runtime.render("outline", {
    items: Array.from({ length: 100_000 }, (_, index) => item(String(index))),
  });
  for (const start of [50_000, 99_488, 0, 75_000]) {
    const renders = runtime.api.reads.renders;
    const identities = runtime.api.reads.identity;
    runtime.range(start, start + 512);
    const rows = opsOf(runtime.batches.at(-1), "list_rows")[0];
    expect(rows?.mounted.length).toBeLessThanOrEqual(16);
    expect(
      rows?.mounted.reduce((total, run) => total + run.count, 0),
    ).toBeLessThanOrEqual(512);
    expect(runtime.api.reads.renders - renders).toBeLessThanOrEqual(512);
    expect(runtime.api.reads.identity).toBe(identities);
  }
});

test("a queued intent for a deleted item cannot expand its replacement at the old index", () => {
  const runtime = realm();
  runtime.render("outline", { items: ITEMS });
  const revision = runtime.rowsRevision;
  runtime.render("outline", { items: [ITEMS[1], ITEMS[2]] });
  const batches = runtime.batches.length;
  const callbacks = runtime.api.log.length;
  runtime.disclose("expand", 0, { revision });
  expect(runtime.batches).toHaveLength(batches);
  expect(runtime.api.log).toHaveLength(callbacks);
  expect(runtime.errors).toEqual([]);
});
