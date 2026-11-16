import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { nextSortDescriptors, type SortDescriptor } from "./table.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter in a bare realm: these are the batches native
// receives. Specs are plain data; the realm adds `renderCell`, which renders
// `key:item` (plus `*` when `marked` and the row is selected) as a TableText.
// `Sorting` owns the descriptors and sorts its data in the same state update.
const source = `import React, {createRef, useState} from 'react';
import {createRoot, Table, TableText} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const ref = createRef();
const log = [];
const reads = {renders: 0};
function columnsOf(specs, marked) {
  return specs.map((spec) => ({...spec, renderCell: (info) => {
    reads.renders++;
    return h(TableText, null, spec.key + ':' + info.item + (marked && info.selected ? '*' : ''));
  }}));
}
function props({columns, marked, ...spec}) {
  return {
    keyExtractor: (item) => String(item),
    accessibilityLabel: 'Files',
    onSortDescriptorsChange: (next, info) => log.push(['sort', next, info]),
    onColumnWidthsChange: (widths, info) => log.push(['widths', widths, info]),
    onSelectionChange: (selection) => log.push(['selection', [...selection.keys()]]),
    onRowAction: (info) => log.push(['action', info.item, info.index]),
    ref,
    ...spec,
    columns: columnsOf(columns, marked),
  };
}
function Sorting({initial, ...spec}) {
  const [descriptors, setDescriptors] = useState(initial);
  const primary = descriptors[0];
  const data = [...spec.data].sort((left, right) =>
    primary === undefined ? 0 : primary.ascending ? left - right : right - left);
  return h(Table, {...props(spec), data, sortDescriptors: descriptors,
    onSortDescriptorsChange: (next, info) => { log.push(['sort', next, info]); setDescriptors(next); }});
}
globalThis.api = {
  log, reads,
  render(spec) { root.render(h(Table, props(spec))); },
  sorting(spec) { root.render(h(Sorting, spec)); },
  raw(element) { root.render(element(h, {Table, TableText})); },
  clear() { root.render(null); },
  handle() { return ref.current; },
};`;

async function compile(production: boolean) {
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
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const developmentScript = await compile(false);
const productionScript = await compile(true);

type Spec = Record<string, unknown>;
type Log = (readonly unknown[])[];

interface Handle {
  setColumnWidth(key: string, width: number): void;
  scrollToIndex(params: { index: number }): void;
}

type Factory = (
  type: unknown,
  props: Spec | null,
  ...children: unknown[]
) => unknown;

interface Components {
  Table: unknown;
  TableText: unknown;
}

interface Api {
  log: Log;
  reads: { renders: number };
  render(spec: Spec): void;
  sorting(spec: Spec): void;
  raw(element: (h: Factory, components: Components) => unknown): void;
  clear(): void;
  handle(): Handle | null;
}

function realm(
  scheme: "light" | "dark" | null = "light",
  script = developmentScript,
) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let environment: Host["startup"]["environment"] = {
    root: 0,
    revision: 0,
    color_scheme: scheme,
    titlebar: { style: "standard" as const, height: 0, leading: 0 },
    locale: enUSLocale,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
  };
  let environmentListener: ((snapshot: typeof environment) => void) | undefined;
  const host = {
    startup: { environment, version: PROTOCOL_VERSION, roots: [0] },
    acknowledge() {},
    caught() {},
    commit(batch: Batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen(handlers: Parameters<Host["listen"]>[0]) {
      receivers = handlers;
    },
    getEnvironment: () => environment,
    listenEnvironment(listener: (snapshot: typeof environment) => void) {
      environmentListener = listener;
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
  /** Runs every queued task: one render becomes at most one committed batch. */
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  return {
    api,
    batches,
    errors,
    warnings,
    log: api.log,
    render(spec: Spec) {
      api.render(spec);
      drain();
    },
    sorting(spec: Spec) {
      api.sorting(spec);
      drain();
    },
    raw(element: (h: Factory, components: Components) => unknown) {
      api.raw(element);
      drain();
    },
    clear() {
      api.clear();
      drain();
    },
    command(calls: (handle: Handle) => void) {
      const handle = api.handle();
      if (!handle) throw new Error("Missing Table handle");
      calls(handle);
      drain();
    },
    post(event: Event) {
      receivers?.event(event);
      drain();
    },
    scheme(next: "light" | "dark") {
      environment = {
        ...environment,
        revision: environment.revision + 1,
        color_scheme: next,
      };
      environmentListener?.(environment);
      drain();
    },
  };
}

type Runtime = ReturnType<typeof realm>;

type Creation = { id: number; parent: number | null; props: Props };

/** Every created View with its parent (from append and insert ops). */
function views(runtime: Runtime): Creation[] {
  const parents = new Map<number, number>();
  const found: Creation[] = [];
  for (const batch of runtime.batches)
    for (const op of batch.ops) {
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      if (op.op === "create" && "view" in op.kind)
        found.push({ id: op.id, parent: null, props: op.kind.view });
    }
  return found.map((view) => ({
    ...view,
    parent: parents.get(view.id) ?? null,
  }));
}

function opsOf<K extends Op["op"]>(
  batch: Batch | undefined,
  kind: K,
): Extract<Op, { op: K }>[] {
  return (batch?.ops ?? []).filter(
    (op): op is Extract<Op, { op: K }> => op.op === kind,
  );
}

function only(runtime: Runtime, predicate: (view: Creation) => boolean) {
  const found = views(runtime).filter(predicate);
  if (found.length !== 1)
    throw new Error(`Expected one view, found ${found.length}`);
  return found[0] as Creation;
}

const tableNode = (runtime: Runtime) =>
  only(runtime, (view) => view.props.table !== undefined);
const headerNode = (runtime: Runtime) =>
  only(runtime, (view) => view.props.split !== undefined);
const bodyNode = (runtime: Runtime) =>
  only(runtime, (view) => view.props.list !== undefined);

/** The 1 pt rule between header and body. */
const ruleNode = (runtime: Runtime) =>
  only(
    runtime,
    (view) =>
      view.parent === tableNode(runtime).id &&
      view.props.split === undefined &&
      view.props.list === undefined,
  );

/** Live pane Views in creation order. */
function paneNodes(runtime: Runtime): Creation[] {
  return views(runtime).filter((view) => view.props.split_pane !== undefined);
}

/** The header cell View (the pressable) of the pane created at `index`. */
function headerCell(runtime: Runtime, index: number): Creation {
  const pane = paneNodes(runtime)[index];
  if (!pane) throw new Error(`Missing pane ${index}`);
  return only(runtime, (view) => view.parent === pane.id);
}

/** Cell declarations created in a batch, in creation order. */
function cells(batch: Batch | undefined): (number | undefined)[] {
  return opsOf(batch, "create").flatMap((op) =>
    "view" in op.kind && op.kind.view.table_cell
      ? [op.kind.view.table_cell.column]
      : [],
  );
}

/** Raw texts created in a batch, in creation order. */
function texts(batch: Batch | undefined): string[] {
  return opsOf(batch, "create").flatMap((op) =>
    "raw" in op.kind ? [op.kind.raw] : [],
  );
}

function press(runtime: Runtime, node: number) {
  runtime.post({ node, kind: "press", priority: "discrete" });
}

const NAME = { key: "name", title: "Name", sortable: true };
const SIZE = {
  key: "size",
  title: "Size",
  align: "end",
  width: 80,
  sortable: true,
};
const KIND = { key: "kind", title: "Kind", align: "center" };
const DATE = { key: "date", title: "Date", sortable: { ascending: false } };

const files = (extra: Spec = {}): Spec => ({
  data: [3, 1, 2],
  columns: [NAME, SIZE, KIND, DATE],
  sortDescriptors: [],
  ...extra,
});

test("mount emits the container, header, rule and body in one batch", () => {
  const runtime = realm();
  runtime.render(files({ windowed: false }));
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const table = tableNode(runtime);
  // The Table paints AppKit's controlBackgroundColor and keeps no side padding,
  // so the rule and the body's scroller reach its edges (TB-8).
  expect(table.props).toEqual({
    style: {
      direction: "column",
      overflow: "hidden",
      padding: [0, 0, 0, 0],
      background: [255, 255, 255, 255],
    },
    table: {},
  });
  // Header, rule and body are the table's only children, in that order.
  const children = views(runtime).filter((view) => view.parent === table.id);
  expect(children.map((view) => view.id)).toEqual([
    headerNode(runtime).id,
    expect.any(Number),
    bodyNode(runtime).id,
  ]);
  expect(children[1]?.props).toEqual({
    style: {
      height: { points: 1 },
      shrink: 0,
      background: [0, 0, 0, 25],
    },
  });
  // Light divider colour, thickness 1 (the wire default), the widths subscription,
  // and AppKit's column drag (trading with the last column) and 6-point inset.
  // 27 points above the 1-point rule: AppKit's 28-point header counts the rule.
  expect(headerNode(runtime).props).toEqual({
    style: {
      overflow: "hidden",
      shrink: 0,
      padding: [0, 10, 0, 10],
      height: { points: 27 },
    },
    split: {
      divider_color: [0, 0, 0, 25],
      split_change: true,
      drag: "last",
      divider_inset: 6,
    },
  });
  expect(bodyNode(runtime).props).toEqual({
    style: {
      grow: 1,
      shrink: 1,
      basis: { points: 0 },
      min_height: { points: 0 },
      padding: [5, 10, 0, 10],
    },
    accessibility: { label: "Files" },
    list: { axis: "vertical", item_extent: 24 },
  });
  // Rows carry no style: native measures cells from the row's padding box.
  const rows = views(runtime).filter(
    (view) => view.parent === bodyNode(runtime).id,
  );
  expect(rows.map((row) => row.props)).toEqual([{}, {}, {}]);
  expect(texts(runtime.batches[0]).slice(-12)).toEqual(
    [3, 1, 2].flatMap((item) =>
      ["name", "size", "kind", "date"].map((key) => `${key}:${item}`),
    ),
  );
});

test("each column is one keyed pane and its cells name the pane ordinal", () => {
  const runtime = realm();
  runtime.render(files());
  expect(paneNodes(runtime).map((pane) => pane.props.split_pane)).toEqual([
    { min: 10, default_size: 100 },
    { min: 10, default_size: 80 },
    { min: 10, default_size: 100 },
    // The last column absorbs container resizes first, as AppKit's lastColumnOnly.
    { min: 10, priority: 249, default_size: 100 },
  ]);
  expect(paneNodes(runtime).map((pane) => pane.parent)).toEqual(
    Array(4).fill(headerNode(runtime).id),
  );
  expect(cells(runtime.batches[0])).toEqual([
    0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3,
  ]);
  // Cell padding, centring and clipping are JS's; geometry is native's.
  const cell = views(runtime).find(
    (view) => view.props.table_cell?.column === 1,
  );
  expect(cell?.props).toEqual({
    style: {
      overflow: "hidden",
      justify: "center",
      align: "end",
      padding: [0, 8, 0, 8],
    },
    table_cell: { column: 1 },
  });
  for (const view of views(runtime).filter((each) => each.props.table_cell))
    for (const owned of [
      "position",
      "inset",
      "width",
      "min_width",
      "max_width",
      "margin",
      "grow",
      "shrink",
      "basis",
      "height",
    ])
      expect(view.props.style ?? {}).not.toHaveProperty(owned);
  // Uniform resizing gives every column the same holding priority.
  runtime.render(files({ columnResizing: "uniform" }));
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "patch",
      id: paneNodes(runtime)[3]?.id,
      props: { split_pane: { set: { min: 10, default_size: 100 } } },
    },
  ]);
});

test("header cells are unfocusable buttons; only the primary column is emphasized", () => {
  const runtime = realm();
  runtime.render(
    files({
      sortDescriptors: [
        { column: "date", ascending: false },
        { column: "name", ascending: true },
      ],
    }),
  );
  const name = headerCell(runtime, 0);
  const date = headerCell(runtime, 3);
  expect(name.props).toEqual({
    style: {
      grow: 1,
      direction: "row",
      align: "center",
      gap: 4,
      padding: [0, 8, 0, 8],
    },
    pressed_style: { background: [0, 0, 0, 13] },
    accessibility: { role: "button", label: "Name" },
    press: true,
  });
  expect(date.props.accessibility).toEqual({
    role: "button",
    label: "Date",
    hint: "Sorted descending",
  });
  // A non-sortable column is inert: no press and no pressed background.
  expect(headerCell(runtime, 2).props).toEqual({
    style: {
      grow: 1,
      direction: "row",
      align: "center",
      gap: 4,
      padding: [0, 8, 0, 8],
    },
    accessibility: { role: "button", label: "Kind" },
  });
  // No header is a Tab stop and none has a hover style (AppKit draws none).
  for (const index of [0, 1, 2, 3]) {
    expect(headerCell(runtime, index).props.focusable).toBeUndefined();
    expect(headerCell(runtime, index).props.hover_style).toBeUndefined();
  }
  const titles = opsOf(runtime.batches[0], "create").flatMap((op) =>
    "text" in op.kind && op.kind.text.style?.font_size === 11
      ? [op.kind.text.style]
      : [],
  );
  expect(titles.map((style) => style.font_weight ?? "regular")).toEqual([
    "regular",
    "regular",
    "regular",
    "semibold",
  ]);
  expect(titles.map((style) => style.text_align)).toEqual([
    "start",
    "end",
    "center",
    "start",
  ]);
  expect(
    texts(runtime.batches[0]).filter((text) => text === "▲" || text === "▼"),
  ).toEqual(["▼"]);
});

test("the sort rule flips the primary column and promotes others with their last direction", () => {
  const columns = new Set(["name", "size", "date"]);
  const next = (current: SortDescriptor[], column: string, prototype = true) =>
    nextSortDescriptors(current, columns, column, prototype);
  expect(next([], "name")).toEqual([{ column: "name", ascending: true }]);
  // The prototype direction applies only to a column with no descriptor.
  expect(next([], "date", false)).toEqual([
    { column: "date", ascending: false },
  ]);
  expect(next([{ column: "name", ascending: true }], "name")).toEqual([
    { column: "name", ascending: false },
  ]);
  expect(
    next(
      [
        { column: "name", ascending: false },
        { column: "size", ascending: true },
      ],
      "name",
    ),
  ).toEqual([
    { column: "name", ascending: true },
    { column: "size", ascending: true },
  ]);
  // Promotion keeps the last direction instead of flipping or using the prototype.
  expect(
    next(
      [
        { column: "size", ascending: true },
        { column: "name", ascending: false },
      ],
      "name",
    ),
  ).toEqual([
    { column: "name", ascending: false },
    { column: "size", ascending: true },
  ]);
  expect(next([{ column: "name", ascending: true }], "date", false)).toEqual([
    { column: "date", ascending: false },
    { column: "name", ascending: true },
  ]);
  // One descriptor per column, none for removed columns, never more than columns.
  const crowded = next(
    [
      { column: "name", ascending: true },
      { column: "gone", ascending: true },
      { column: "name", ascending: false },
      { column: "size", ascending: false },
      { column: "date", ascending: true },
    ],
    "size",
  );
  expect(crowded).toEqual([
    { column: "size", ascending: false },
    { column: "name", ascending: true },
    { column: "date", ascending: true },
  ]);
  expect(crowded.length).toBeLessThanOrEqual(columns.size);
});

test("header presses report the next descriptors and change nothing until passed back", () => {
  const runtime = realm();
  runtime.render(
    files({ sortDescriptors: [{ column: "name", ascending: true }] }),
  );
  press(runtime, headerCell(runtime, 0).id);
  press(runtime, headerCell(runtime, 1).id);
  press(runtime, headerCell(runtime, 3).id);
  // The non-sortable column is inert even if native posts a press for it.
  press(runtime, headerCell(runtime, 2).id);
  expect(runtime.log).toEqual([
    ["sort", [{ column: "name", ascending: false }], { column: "name" }],
    [
      "sort",
      [
        { column: "size", ascending: true },
        { column: "name", ascending: true },
      ],
      { column: "size" },
    ],
    [
      "sort",
      [
        { column: "date", ascending: false },
        { column: "name", ascending: true },
      ],
      { column: "date" },
    ],
  ]);
  expect(runtime.batches).toHaveLength(1);
  // Without sortDescriptors every header is inert and shows no indicator.
  const uncontrolled = realm();
  uncontrolled.render(files({ sortDescriptors: undefined }));
  for (const index of [0, 1, 2, 3])
    expect(headerCell(uncontrolled, index).props.press).toBeUndefined();
  expect(texts(uncontrolled.batches[0])).not.toContain("▲");
});

test("an accepted sort moves the emphasis, the indicator and the rows in one batch", () => {
  const runtime = realm();
  runtime.sorting({
    ...files({ windowed: false }),
    initial: [{ column: "name", ascending: true }],
  });
  expect(
    texts(runtime.batches[0]).filter((text) => text.startsWith("name:")),
  ).toEqual(["name:1", "name:2", "name:3"]);
  press(runtime, headerCell(runtime, 0).id);
  expect(runtime.batches).toHaveLength(2);
  const batch = runtime.batches[1];
  // The indicator flips in place; the rows move under the same list.
  expect(opsOf(batch, "text")).toEqual([
    { op: "text", id: expect.any(Number), text: "▼" },
  ]);
  expect(opsOf(batch, "create")).toEqual([]);
  const moved = opsOf(batch, "append");
  expect(moved.length).toBeGreaterThan(0);
  expect(new Set(moved.map((op) => op.parent))).toEqual(
    new Set([bodyNode(runtime).id]),
  );
  press(runtime, headerCell(runtime, 1).id);
  expect(runtime.batches).toHaveLength(3);
  const promoted = runtime.batches[2];
  // Name loses semibold and the indicator; Size gains both, in the same batch.
  const weights = opsOf(promoted, "patch").flatMap((op) => {
    const style = op.props.style;
    return style && typeof style === "object" && "set" in style
      ? [style.set.font_weight ?? "regular"]
      : [];
  });
  expect(weights.sort()).toEqual(["regular", "semibold"]);
  expect(texts(promoted)).toEqual(["▲"]);
  expect(opsOf(promoted, "destroy")).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("widths seed from defaultColumnWidths, report by key and accept commands", () => {
  const runtime = realm();
  runtime.render(
    files({
      columns: [
        NAME,
        SIZE,
        { ...KIND, width: 60, resizable: false, minWidth: 5 },
        { ...DATE, minWidth: 40, maxWidth: 300 },
      ],
      defaultColumnWidths: { name: 240, kind: 90, other: 7 },
    }),
  );
  expect(paneNodes(runtime).map((pane) => pane.props.split_pane)).toEqual([
    { min: 10, default_size: 240 },
    { min: 10, default_size: 80 },
    // A fixed column ignores persisted widths and its own range.
    { min: 60, max: 60, default_size: 60 },
    { min: 40, max: 300, priority: 249, default_size: 100 },
  ]);
  const [name, size, kind, date] = paneNodes(runtime).map((pane) => pane.id);
  runtime.post({
    node: headerNode(runtime).id,
    kind: "split_change",
    priority: "continuous",
    active: true,
    panes: [
      { node: name ?? 0, size: 250, collapsed: false },
      { node: size ?? 0, size: 70, collapsed: false },
      { node: kind ?? 0, size: 60, collapsed: false },
      { node: date ?? 0, size: 100, collapsed: false },
    ],
  });
  expect(runtime.log).toEqual([
    ["widths", { name: 250, size: 70, kind: 60, date: 100 }, { active: true }],
  ]);
  // Reports change nothing natively; a command is exactly one request.
  expect(runtime.batches).toHaveLength(1);
  runtime.command((handle) => handle.setColumnWidth("size", 120));
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "set_split_pane", id: size, size: 120 },
  ]);
  // Later persisted widths are not read: native owns the live widths.
  runtime.render(files({ defaultColumnWidths: { name: 10 } }));
  expect(opsOf(runtime.batches.at(-1), "set_split_pane")).toEqual([]);
  expect(() =>
    runtime.command((handle) => handle.setColumnWidth("size", -1)),
  ).toThrow(/column width must be a finite number/);
});

test("without onColumnWidthsChange the header does not subscribe", () => {
  const runtime = realm();
  runtime.api.render({ ...files(), onColumnWidthsChange: undefined });
  runtime.post({ node: 0, kind: "press", priority: "discrete" });
  expect(headerNode(runtime).props.split).toEqual({
    divider_color: [0, 0, 0, 25],
    drag: "last",
    divider_inset: 6,
  });
});

test("reordering, adding and removing columns keeps panes by key in one batch", () => {
  const runtime = realm();
  runtime.render(files({ windowed: false }));
  const before = new Map(
    paneNodes(runtime).map((pane, index) => [
      ["name", "size", "kind", "date"][index],
      pane.id,
    ]),
  );
  runtime.render(files({ windowed: false, columns: [DATE, NAME, SIZE, KIND] }));
  expect(runtime.batches).toHaveLength(2);
  const reorder = runtime.batches[1];
  // No pane is created or destroyed: native widths stay with their pane nodes.
  expect(opsOf(reorder, "create")).toEqual([]);
  expect(opsOf(reorder, "destroy")).toEqual([]);
  expect(opsOf(reorder, "set_split_pane")).toEqual([]);
  const patches = opsOf(reorder, "patch");
  // The holding priority follows the last column.
  const priorities = patches.filter((op) => op.props.split_pane);
  expect(priorities).toHaveLength(2);
  expect(priorities).toEqual(
    expect.arrayContaining([
      {
        op: "patch",
        id: before.get("kind"),
        props: {
          split_pane: { set: { min: 10, priority: 249, default_size: 100 } },
        },
      },
      {
        op: "patch",
        id: before.get("date"),
        props: { split_pane: { set: { min: 10, default_size: 100 } } },
      },
    ]),
  );
  // Every mounted cell is re-bound to its column's new ordinal.
  expect(patches.filter((op) => op.props.table_cell)).toHaveLength(12);
  // A column key that names an Object.prototype member has no persisted width.
  runtime.render(
    files({
      windowed: false,
      columns: [NAME, { key: "toString", title: "Tags" }, KIND],
      defaultColumnWidths: {},
    }),
  );
  expect(runtime.batches).toHaveLength(3);
  const edit = runtime.batches[2];
  const created = opsOf(edit, "create").flatMap((op) =>
    "view" in op.kind && op.kind.view.split_pane
      ? [op.kind.view.split_pane]
      : [],
  );
  expect(created).toEqual([{ min: 10, default_size: 100 }]);
  expect(opsOf(edit, "destroy").map((op) => op.id)).toEqual(
    expect.arrayContaining([before.get("size"), before.get("date")]),
  );
  expect(cells(edit)).toEqual([1, 1, 1]);
  // A later snapshot maps the surviving panes by key.
  const tags = views(runtime).find(
    (view) =>
      view.props.split_pane &&
      !([...before.values()] as number[]).includes(view.id),
  );
  runtime.post({
    node: headerNode(runtime).id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [
      { node: before.get("name") ?? 0, size: 120, collapsed: false },
      { node: tags?.id ?? 0, size: 90, collapsed: false },
      { node: before.get("kind") ?? 0, size: 110, collapsed: false },
    ],
  });
  const widths: unknown[] = [
    "widths",
    { name: 120, toString: 90, kind: 110 },
    { active: false },
  ];
  expect(runtime.log.at(-1)).toEqual(widths);
  expect(runtime.errors).toEqual([]);
});

test("selection props, row actions and the alternating declaration pass through", () => {
  const runtime = realm();
  runtime.render(
    files({
      windowed: false,
      alternatingRowBackgrounds: true,
      selectionMode: "multiple",
      defaultSelection: ["1"],
      allowsEmptySelection: false,
      marked: true,
    }),
  );
  expect(tableNode(runtime).props.table).toEqual({ alternating: true });
  expect(bodyNode(runtime).props.list?.selection).toEqual({
    mode: "multiple",
    allow_empty: false,
  });
  expect(bodyNode(runtime).props.focusable).toBe(true);
  expect(opsOf(runtime.batches[0], "set_list_selection")).toHaveLength(1);
  runtime.post({
    node: bodyNode(runtime).id,
    kind: "selection_change",
    priority: "discrete",
    revision: 1,
    rows_revision: 1,
    ranges: [{ start: 0, count: 1 }],
    anchor: 0,
    cursor: 0,
    sync: false,
  });
  expect(runtime.log).toContainEqual(["selection", ["3"]]);
  // Cells that read `selected` re-render with the row.
  expect(texts(runtime.batches.at(-1))).toEqual([]);
  const marked = runtime.batches.length;
  expect(opsOf(runtime.batches.at(-1), "text").map((op) => op.text)).toEqual([
    "name:3*",
    "size:3*",
    "kind:3*",
    "date:3*",
  ]);
  // A double-click reaches onRowAction with the item and its index.
  const rows = views(runtime).filter(
    (view) => view.parent === bodyNode(runtime).id,
  );
  runtime.post({
    node: bodyNode(runtime).id,
    kind: "row_action",
    row: rows[1]?.id ?? 0,
    index: 1,
    priority: "discrete",
  });
  expect(runtime.log.at(-1)).toEqual(["action", 1, 1]);
  expect(runtime.batches).toHaveLength(marked);
  // Cells that never read `selected` do not re-render on a selection change.
  const quiet = realm();
  quiet.render(files({ windowed: false, selectionMode: "single" }));
  const renders = quiet.api.reads.renders;
  quiet.post({
    node: bodyNode(quiet).id,
    kind: "selection_change",
    priority: "discrete",
    revision: 1,
    rows_revision: 1,
    ranges: [{ start: 1, count: 1 }],
    anchor: 1,
    cursor: 1,
    sync: false,
  });
  expect(quiet.log).toContainEqual(["selection", ["1"]]);
  expect(quiet.api.reads.renders).toBe(renders);
  expect(quiet.batches).toHaveLength(1);
});

test("TableText is one truncating 13 pt line with white selected text", () => {
  const runtime = realm();
  runtime.render(files({ windowed: false }));
  const text = opsOf(runtime.batches[0], "create").find(
    (op) => "text" in op.kind && op.kind.text.style?.font_size === 13,
  );
  // AppKit's labelColor in Light: black at 85%, measured RGB 39 over white.
  expect(text?.kind).toEqual({
    text: {
      style: { font_size: 13, min_width: { points: 0 }, color: [0, 0, 0, 216] },
      selected_style: { color: [255, 255, 255, 255] },
      number_of_lines: 1,
    },
  });
});

/** The colours of every 13 pt cell text created or patched so far, by node. */
function cellInks(runtime: Runtime): Map<number, unknown> {
  const inks = new Map<number, unknown>();
  for (const batch of runtime.batches)
    for (const op of batch.ops) {
      if (
        op.op === "create" &&
        "text" in op.kind &&
        op.kind.text.style?.font_size === 13
      )
        inks.set(op.id, op.kind.text.style.color);
      const style = op.op === "patch" ? op.props.style : undefined;
      if (
        op.op === "patch" &&
        inks.has(op.id) &&
        style &&
        typeof style === "object" &&
        "set" in style
      )
        inks.set(op.id, style.set.color);
    }
  return inks;
}

test("Dark appearance gives the table its own background and cells light ink", () => {
  const dark = realm("dark");
  dark.render(files({ windowed: false }));
  // controlBackgroundColor measured RGB 30 under the native Dark header and rows.
  expect(tableNode(dark).props.style?.background).toEqual([30, 30, 30, 255]);
  // labelColor: white at 85%, measured RGB 221 over RGB 30.
  const inks = [...cellInks(dark).values()];
  expect(inks).toHaveLength(12);
  for (const ink of inks) expect(ink).toEqual([255, 255, 255, 216]);
  // A live change re-inks every cell and repaints the background in one batch.
  const light = realm("light");
  light.render(files({ windowed: false }));
  light.scheme("dark");
  expect(light.batches).toHaveLength(2);
  expect(opsOf(light.batches[1], "create")).toEqual([]);
  expect([...cellInks(light).values()]).toEqual(
    Array(12).fill([255, 255, 255, 216]),
  );
  expect(opsOf(light.batches[1], "patch")).toContainEqual({
    op: "patch",
    id: tableNode(light).id,
    props: {
      style: {
        set: {
          direction: "column",
          overflow: "hidden",
          padding: [0, 0, 0, 0],
          background: [30, 30, 30, 255],
        },
      },
    },
  });
  light.scheme("light");
  expect([...cellInks(light).values()]).toEqual(Array(12).fill([0, 0, 0, 216]));
});

test("the app's own cell colour and table background win over the defaults", () => {
  const runtime = realm("dark");
  runtime.raw((h, { Table, TableText }) =>
    h(Table, {
      data: [1],
      keyExtractor: String,
      accessibilityLabel: "Files",
      style: { backgroundColor: "#102030" },
      columns: [
        {
          key: "name",
          title: "Name",
          renderCell: () =>
            h(TableText, { style: { color: "#ff0000" } }, "red"),
        },
      ],
    }),
  );
  expect(runtime.errors).toEqual([]);
  expect(tableNode(runtime).props.style?.background).toEqual([16, 32, 48, 255]);
  expect([...cellInks(runtime).values()]).toEqual([[255, 0, 0, 255]]);
});

test("one batch per commit and none for an unchanged render", () => {
  const runtime = realm();
  runtime.render(files());
  runtime.render(files());
  runtime.render(files({ data: [3, 1, 2] }));
  expect(runtime.batches).toHaveLength(1);
  runtime.render(
    files({
      data: [3, 1, 2, 4],
      alternatingRowBackgrounds: true,
      headerHeight: 22,
    }),
  );
  expect(runtime.batches).toHaveLength(2);
  expect(
    opsOf(runtime.batches[1], "patch").map((op) => Object.keys(op.props)),
  ).toEqual(expect.arrayContaining([["table"], ["style"]]));
  // Clearing removes the whole table in one batch.
  runtime.clear();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("the inset style: equal 10-point gutters on header and body, edge-to-edge rule and scroller, a scrolled 5-point top", () => {
  const runtime = realm();
  // App padding cannot move the rule or the scroller in from the table's
  // edges; its top and bottom still apply.
  runtime.render(
    files({
      alternatingRowBackgrounds: true,
      style: { height: 200, padding: 4, paddingHorizontal: 30, paddingLeft: 2 },
    }),
  );
  expect(runtime.errors).toEqual([]);
  expect(tableNode(runtime).props.style).toEqual({
    direction: "column",
    overflow: "hidden",
    background: [255, 255, 255, 255],
    height: { points: 200 },
    padding: [4, 0, 4, 0],
  });
  // Header and body carry equal 10-point gutters, so cells align natively
  // (TB-2), while the body's viewport, and its scroller, spans the table (TB-8).
  // Stripes and the selection fill follow the padded row boxes (TB-4).
  expect(headerNode(runtime).props.style?.padding).toEqual([0, 10, 0, 10]);
  expect(headerNode(runtime).props.style).not.toHaveProperty("margin");
  expect(bodyNode(runtime).props.style).not.toHaveProperty("margin");
  // The top inset is list padding, which native lays out as scrolled content
  // ahead of row 0 (protocol: content length is start padding plus the rows).
  expect(bodyNode(runtime).props.style?.padding).toEqual([5, 10, 0, 10]);
  // With no container side padding the rule spans the table without a margin.
  expect(ruleNode(runtime).props.style).not.toHaveProperty("margin");
  // No spacer row: the first child is row 0, so stripe parity starts there.
  const rows = views(runtime).filter(
    (view) => view.parent === bodyNode(runtime).id,
  );
  expect(rows.map((row) => row.props)).toEqual([{}, {}, {}]);
  expect(texts(runtime.batches[0]).slice(-12, -8)).toEqual([
    "name:3",
    "size:3",
    "kind:3",
    "date:3",
  ]);
  expect(tableNode(runtime).props.table).toEqual({ alternating: true });
});

test("headerHeight counts the 1-point rule: the split is one point shorter", () => {
  for (const [headerHeight, split] of [
    [undefined, 27],
    [22, 21],
    [40.5, 39.5],
    [1, 0],
    // Below one point only the rule remains; the split never goes negative.
    [0.5, 0],
  ] as const) {
    const runtime = realm();
    runtime.render(files(headerHeight === undefined ? {} : { headerHeight }));
    expect(runtime.errors).toEqual([]);
    expect(
      headerNode(runtime).props.style?.height,
      String(headerHeight),
    ).toEqual({ points: split });
    expect(ruleNode(runtime).props.style?.height).toEqual({ points: 1 });
  }
});

test("headerHeight 0 keeps the header split but drops its rule", () => {
  const runtime = realm();
  runtime.render(files({ headerHeight: 0 }));
  expect(headerNode(runtime).props.style).toEqual({
    overflow: "hidden",
    shrink: 0,
    padding: [0, 10, 0, 10],
    height: { points: 0 },
  });
  expect(
    views(runtime).filter((view) => view.parent === tableNode(runtime).id),
  ).toHaveLength(2);
  runtime.render(files());
  expect(runtime.batches).toHaveLength(2);
  expect(opsOf(runtime.batches[1], "insert")).toEqual([
    {
      op: "insert",
      parent: tableNode(runtime).id,
      child: expect.any(Number),
      before: bodyNode(runtime).id,
    },
  ]);
});

test("dark appearance picks the dark separator, rule, title and pressed colours", () => {
  const runtime = realm("dark");
  runtime.render(
    files({ sortDescriptors: [{ column: "name", ascending: true }] }),
  );
  expect(headerNode(runtime).props.split?.divider_color).toEqual([
    255, 255, 255, 41,
  ]);
  expect(ruleNode(runtime).props.style?.background).toEqual([
    255, 255, 255, 29,
  ]);
  expect(headerCell(runtime, 0).props.pressed_style).toEqual({
    background: [255, 255, 255, 20],
  });
  // A live change patches the colours in one batch and creates nothing.
  const light = realm("light");
  light.render(
    files({ sortDescriptors: [{ column: "name", ascending: true }] }),
  );
  light.scheme("dark");
  expect(light.batches).toHaveLength(2);
  expect(opsOf(light.batches[1], "create")).toEqual([]);
  expect(opsOf(light.batches[1], "patch")).toContainEqual({
    op: "patch",
    id: headerNode(light).id,
    props: {
      split: {
        set: {
          divider_color: [255, 255, 255, 41],
          split_change: true,
          drag: "last",
          divider_inset: 6,
        },
      },
    },
  });
  expect(opsOf(light.batches[1], "patch")).toContainEqual({
    op: "patch",
    id: ruleNode(light).id,
    props: {
      style: {
        set: {
          height: { points: 1 },
          shrink: 0,
          background: [255, 255, 255, 29],
        },
      },
    },
  });
  light.scheme("light");
  expect(opsOf(light.batches[2], "patch")).toContainEqual({
    op: "patch",
    id: headerNode(light).id,
    props: {
      split: {
        set: {
          divider_color: [0, 0, 0, 25],
          split_change: true,
          drag: "last",
          divider_inset: 6,
        },
      },
    },
  });
});

test("the ref scrolls the body and the production build emits the same batches", () => {
  const development = realm();
  const production = realm("light", productionScript);
  for (const runtime of [development, production]) {
    runtime.render(files());
    runtime.command((handle) => handle.scrollToIndex({ index: 2 }));
    expect(opsOf(runtime.batches.at(-1), "scroll_list")).toHaveLength(1);
  }
  expect(production.batches).toEqual(development.batches);
});

test("invalid tables throw a TypeError before anything is emitted", () => {
  const invalid: [Spec, RegExp][] = [
    [{ accessibilityLabel: undefined }, /accessibilityLabel/],
    [{ columns: [NAME, { ...SIZE, key: "name" }] }, /duplicated/],
    [{ columns: [{ ...NAME, key: "" }] }, /nonempty/],
    [
      {
        columns: Array.from({ length: 257 }, (_, index) => ({
          key: `c${index}`,
          title: "",
        })),
      },
      /at most 256/,
    ],
    [
      { columns: [{ ...NAME, width: Number.NaN }] },
      /width must be a finite number/,
    ],
    [{ columns: [{ ...NAME, width: -1 }] }, /width must be a finite number/],
    [
      { columns: [{ ...NAME, minWidth: 50, maxWidth: 40 }] },
      /maxWidth must be at least minWidth/,
    ],
    [
      { defaultColumnWidths: { name: Number.POSITIVE_INFINITY } },
      /defaultColumnWidths/,
    ],
    [{ columns: [{ ...NAME, sortable: "yes" }] }, /sortable/],
    [{ columns: [{ ...NAME, align: "left" }] }, /align/],
    [{ sortDescriptors: [{ column: "name" }] }, /sortDescriptors/],
    [{ columnResizing: "first" }, /columnResizing/],
    [{ headerHeight: -2 }, /headerHeight/],
    [
      { selectionMode: "single", selection: [], defaultSelection: [] },
      /not both/,
    ],
  ];
  for (const [extra, message] of invalid) {
    const runtime = realm();
    runtime.render(files(extra));
    expect(runtime.batches).toEqual([]);
    const thrown = runtime.errors
      .flat()
      .find(
        (value): value is Error =>
          typeof value === "object" &&
          value !== null &&
          Reflect.get(value, "name") === "TypeError",
      );
    expect(thrown?.message, String(message)).toMatch(message);
  }
  // windowed is fixed at mount.
  const runtime = realm();
  runtime.render(files());
  runtime.render(files({ windowed: false }));
  expect(
    runtime.errors
      .flat()
      .some(
        (value) =>
          typeof value === "object" &&
          value !== null &&
          /fixed at mount/.test(String(Reflect.get(value, "message"))),
      ),
  ).toBe(true);
});

function goldenScenario(runtime: Runtime) {
  runtime.sorting({
    ...files({
      windowed: false,
      alternatingRowBackgrounds: true,
      selectionMode: "multiple",
    }),
    initial: [{ column: "name", ascending: true }],
  });
  press(runtime, headerCell(runtime, 0).id);
  press(runtime, headerCell(runtime, 1).id);
  runtime.command((handle) => handle.setColumnWidth("date", 160));
}

function golden(name: string, runtime: Runtime, from: number, to?: number) {
  const contents = {
    scenario: name,
    roots: [0],
    batches: runtime.batches.slice(from, to),
  };
  const path = new URL(
    `../../../fixtures/reconciler/${name}.json`,
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(contents, null, 2)}\n`);
  expect(contents).toEqual(JSON.parse(readFileSync(path, "utf8")));
}

test("golden: table-mount and table-sort-resize", () => {
  const runtime = realm();
  goldenScenario(runtime);
  expect(runtime.batches).toHaveLength(4);
  golden("table-mount", runtime, 0, 1);
  // A session file must start from an empty tree, so it repeats the mount.
  golden("table-sort-resize", runtime, 0);
  expect(runtime.errors).toEqual([]);
});

test("Table adds at most 2,100 B gzip and leaves 0 B when unused", async () => {
  const { gzipSync } = await import("node:zlib");
  async function bundle(contents: string, strip: boolean) {
    const result = await build({
      stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      metafile: true,
      define: hostDefines(true),
      plugins: [
        ...hostPlugins(),
        {
          name: "omit-table",
          setup(builder) {
            if (!strip) return;
            builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
              const { readFile } = await import("node:fs/promises");
              const source = await readFile(args.path, "utf8");
              return {
                contents: source.replace(
                  /export \{[^}]*\} from "\.\/table\.js";\n/g,
                  "",
                ),
                loader: "ts",
              };
            });
          },
        },
      ],
    });
    const code = result.outputFiles[0]?.text;
    if (!code) throw new Error("Missing production bundle");
    return { code, inputs: Object.keys(result.metafile.inputs) };
  }
  const full = await bundle("export * from './index.ts'", false);
  const baseline = await bundle("export * from './index.ts'", true);
  const added = gzipSync(full.code).length - gzipSync(baseline.code).length;
  console.log(
    `Table public entry gzip: full=${gzipSync(full.code).length}, without=${gzipSync(baseline.code).length}, added=${added}`,
  );
  // 2,000 B design budget plus the AppKit inset style the Table owns (TB-7b, ~90 B).
  expect(added).toBeLessThanOrEqual(2100);
  expect(full.code).toContain("columnResizing must be");
  expect(baseline.code).not.toContain("columnResizing must be");
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await bundle(unusedEntry, false);
  expect(unused.code).not.toContain("columnResizing must be");
  // Side-effect free package: not even a React import wrapper remains.
  expect(unused.code).toBe((await bundle(unusedEntry, true)).code);
  // Table's own runtime graph is React plus package files.
  const own = await bundle(
    "export { Table, TableText } from './table.ts'",
    false,
  );
  const outside = own.inputs.filter(
    (input) =>
      input !== "<stdin>" &&
      !input.startsWith("packages/tansy/src/") &&
      !/node_modules\/\.pnpm\/(react|scheduler)@/.test(input),
  );
  console.log(`Table runtime inputs: ${own.inputs.join(", ")}`);
  expect(outside).toEqual([]);
  expect(own.inputs.some((input) => input.includes("react-reconciler"))).toBe(
    false,
  );
});
