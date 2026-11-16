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
  type SplitPaneSnapshot,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import type { SplitViewHandle } from "./split-view.js";
import { enUSLocale } from "./locale.test-helper.js";

// Each pane holds one Text; `wrap` renders a pane through a user component, and the
// split sits in a View that `hidden` hides and `absent` empties. A pane's `nested`
// names the one pane of a SplitView rendered inside it.
const source = `import React, {createRef} from 'react';
import {createRoot, SplitView, Text, View} from './src/index.ts';
import {RuledSplitView} from './src/split-view.ts';
const root = createRoot(0);
const h = React.createElement;
const ref = createRef();
function Wrapped(props) { return h(React.Fragment, null, h(SplitView.Pane, props)); }
globalThis.api = {
  render({panes, wrap, hidden, absent, ...props}) {
    root.render(h(React.Profiler, {id: "split", onRender: () => globalThis.markCommit()}, h(View, {hidden: Boolean(hidden)}, absent ? null : h(SplitView, {...props, ref},
      panes.map(({key, nested, ...pane}) => h(wrap ? Wrapped : SplitView.Pane, {key: key ?? pane.id, ...pane},
        nested ? h(SplitView, null, h(SplitView.Pane, {id: nested}, h(Text, null, nested)))
          : h(Text, null, pane.id)))))));
  },
  raw(split, callback) {
    root.render(h('View', {split: split ? {} : undefined, onSplitChange: callback},
      h('View', {splitPane: {}, splitPaneHandle: {id: 'raw', collapsed: false, binding: null}, onSplitPaneCollapsedChange: callback})));
  },
  declared(split) { root.render(h('View', {split})); },
  ruled(props) {
    root.render(h(RuledSplitView, props, h(SplitView.Pane, {id: 'a'}), h(SplitView.Pane, {id: 'b'})));
  },
  handle() { return ref.current; },
};`;

async function compile(contents: string) {
  const compiled = await build({
    stdin: { contents, resolveDir: new URL("..", import.meta.url).pathname },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const script = await compile(source);

interface PaneSpec extends Record<string, unknown> {
  id: string;
}

interface Spec extends Record<string, unknown> {
  panes: PaneSpec[];
}

interface Api {
  render(spec: Spec): void;
  raw(split: boolean, callback: () => void): void;
  declared(split: Record<string, unknown>): void;
  ruled(props: Record<string, unknown>): void;
  handle(): SplitViewHandle | null;
}

function realm(scheme: "light" | "dark" | null = null) {
  const batches: Batch[] = [];
  const batchCommits: number[] = [];
  let commits = 0;
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: scheme,
        titlebar: { style: "standard" as const, height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    acknowledge() {},
    caught() {},
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
      batchCommits.push(commits);
    },
    listen(handlers) {
      receivers = handlers;
    },
  };
  let environment = host.startup.environment;
  let environmentListener: ((snapshot: typeof environment) => void) | undefined;
  const environmentHost = {
    ...host,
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
    __tansy: environmentHost,
    markCommit() {
      commits++;
    },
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
  function handle(): SplitViewHandle {
    const current = api.handle();
    if (!current) throw new Error("Missing SplitView handle");
    return current;
  }
  return {
    batches,
    batchCommits,
    raw(split: boolean, callback: () => void) {
      api.raw(split, callback);
      drain();
    },
    declared(split: Record<string, unknown>) {
      api.declared(split);
      drain();
    },
    ruled(props: Record<string, unknown>) {
      api.ruled(props);
      drain();
    },
    errors,
    warnings,
    render(spec: Spec) {
      api.render(spec);
      drain();
    },
    /** Runs `calls` against the ref in one task, then lets the commit happen. */
    command(calls: (handle: SplitViewHandle) => void) {
      calls(handle());
      drain();
    },
    scheme(next: "light" | "dark" | null) {
      environment = {
        ...environment,
        revision: environment.revision + 1,
        color_scheme: next,
      };
      environmentListener?.(environment);
      drain();
    },
    post(event: Event) {
      receivers?.event(event);
      drain();
    },
  };
}

type Runtime = ReturnType<typeof realm>;

/** Whether React reported an error of this class; classes differ across realms. */
function reported(runtime: Runtime, name: string): boolean {
  return runtime.errors.some((args) =>
    args.some(
      (value) =>
        typeof value === "object" &&
        value !== null &&
        Reflect.get(value, "name") === name,
    ),
  );
}

type Creation = { id: number; props: Props };

function createdViews(runtime: Runtime): Creation[] {
  const found: Creation[] = [];
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      if (op.op === "create" && "view" in op.kind)
        found.push({ id: op.id, props: op.kind.view });
  return found;
}

function splitNode(runtime: Runtime): Creation {
  const found = createdViews(runtime).find((node) => node.props.split);
  if (!found) throw new Error("Missing split View");
  return found;
}

/** Created pane Views in creation order (child order on mount). */
function paneNodes(runtime: Runtime): Creation[] {
  return createdViews(runtime).filter((node) => node.props.split_pane);
}

function paneId(runtime: Runtime, index: number): number {
  const found = paneNodes(runtime)[index];
  if (!found) throw new Error(`Missing pane ${index}`);
  return found.id;
}

function lastOps(runtime: Runtime): Op[] {
  return runtime.batches.at(-1)?.ops ?? [];
}

function snapshot(
  runtime: Runtime,
  panes: SplitPaneSnapshot[],
  active = false,
): Event {
  return {
    node: splitNode(runtime).id,
    kind: "split_change",
    panes,
    active,
    priority: "continuous",
  };
}

const twoPanes = (extra: Record<string, unknown> = {}): Spec => ({
  panes: [
    { id: "sidebar", defaultSize: 240, minSize: 180, maxSize: 400 },
    { id: "content", minSize: 320, ...extra },
  ],
});

test("mount emits canonical split and pane declarations in one batch", () => {
  const runtime = realm();
  runtime.render({
    direction: "column",
    dividerThickness: 2,
    dividerColor: "#ff000080",
    panes: [
      {
        id: "a",
        defaultSize: 240,
        minSize: 180,
        maxSize: 400,
        holdingPriority: 260,
        collapsible: true,
        defaultCollapsed: true,
      },
      { id: "b" },
      // Every value equal to the wire default is omitted, -0 included.
      {
        id: "c",
        minSize: -0,
        holdingPriority: 250,
        collapsible: false,
        defaultCollapsed: false,
      },
    ],
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(splitNode(runtime).props).toEqual({
    style: { overflow: "hidden" },
    split: {
      direction: "column",
      thickness: 2,
      divider_color: [255, 0, 0, 128],
    },
  });
  expect(paneNodes(runtime).map((node) => node.props)).toEqual([
    {
      style: { overflow: "hidden" },
      split_pane: {
        min: 180,
        max: 400,
        priority: 260,
        collapsible: true,
        default_size: 240,
        default_collapsed: true,
      },
    },
    { style: { overflow: "hidden" }, split_pane: {} },
    { style: { overflow: "hidden" }, split_pane: {} },
  ]);
  expect(runtime.batches[0]?.ops.some((op) => op.op === "set_split_pane")).toBe(
    false,
  );
});

test("a default split omits every wire default", () => {
  const runtime = realm("light");
  runtime.render({
    dividerThickness: 1,
    direction: "row",
    panes: [{ id: "a" }],
  });
  expect(splitNode(runtime).props.split).toEqual({});
});

test("the default divider colour follows the colour scheme", () => {
  const dark = realm("dark");
  dark.render({ panes: [{ id: "a" }] });
  expect(splitNode(dark).props.split).toEqual({
    divider_color: [255, 255, 255, 38],
  });
  const unknown = realm(null);
  unknown.render({ panes: [{ id: "a" }] });
  expect(splitNode(unknown).props.split).toEqual({});
  // A live scheme change patches the default colour; returning restores it.
  const live = realm("light");
  live.render({ panes: [{ id: "a" }] });
  live.scheme("dark");
  expect(lastOps(live)).toEqual([
    {
      op: "patch",
      id: splitNode(live).id,
      props: { split: { set: { divider_color: [255, 255, 255, 38] } } },
    },
  ]);
  live.scheme("light");
  expect(lastOps(live)).toEqual([
    { op: "patch", id: splitNode(live).id, props: { split: { set: {} } } },
  ]);
  // An explicit colour wins over the scheme.
  const explicit = realm("dark");
  explicit.render({ dividerColor: "#00000026", panes: [{ id: "a" }] });
  expect(splitNode(explicit).props.split).toEqual({});
});

test("drag and divider inset changes patch; their defaults compare equal", () => {
  const runtime = realm();
  runtime.declared({ drag: "last" });
  expect(splitNode(runtime).props.split).toEqual({ drag: "last" });
  runtime.declared({ drag: "last", divider_inset: 0 });
  expect(runtime.batches).toHaveLength(1);
  runtime.declared({ drag: "adjacent", divider_inset: 6 });
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { drag: "adjacent", divider_inset: 6 } } },
    },
  ]);
  runtime.declared({ divider_inset: 6 });
  expect(runtime.batches).toHaveLength(2);
  runtime.declared({ divider_inset: 6.5 });
  expect(runtime.batches).toHaveLength(3);
});

test("the package-internal ruled split declares only non-default rules", () => {
  const runtime = realm();
  runtime.ruled({ drag: "last", dividerInset: 6 });
  expect(splitNode(runtime).props.split).toEqual({
    drag: "last",
    divider_inset: 6,
  });
  const plain = realm();
  plain.ruled({ drag: "adjacent", dividerInset: 0 });
  expect(splitNode(plain).props.split).toEqual({});
  const invalid = realm();
  invalid.ruled({ drag: "last", dividerInset: -1 });
  expect(invalid.batches).toEqual([]);
  expect(reported(invalid, "RangeError")).toBe(true);
});

test("equal props and changed initial state send nothing after mount", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  runtime.render(twoPanes());
  expect(runtime.batches).toHaveLength(1);
  runtime.render({
    panes: [
      {
        id: "sidebar",
        defaultSize: 300,
        defaultCollapsed: true,
        minSize: 180,
        maxSize: 400,
      },
      { id: "content", minSize: 320, defaultSize: 10 },
    ],
  });
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("a changed declaration patches only that declaration, keeping initial state", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  runtime.render({
    ...twoPanes(),
    direction: "column",
    panes: [
      { id: "sidebar", defaultSize: 999, minSize: 100, maxSize: 400 },
      { id: "content", minSize: 320 },
    ],
  });
  expect(runtime.batches).toHaveLength(2);
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: paneId(runtime, 0),
      props: {
        split_pane: { set: { min: 100, max: 400, default_size: 240 } },
      },
    },
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { direction: "column" } } },
    },
  ]);
});

test("the split subscribes only when a handler is present", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  expect(splitNode(runtime).props.split).toEqual({});
  runtime.render({ ...twoPanes(), onPanesChange: () => {} });
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { split_change: true } } },
    },
  ]);
  runtime.render(twoPanes({ onCollapsedChange: () => {} }));
  expect(runtime.batches).toHaveLength(4);
  runtime.render(twoPanes());
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: {} } },
    },
  ]);
});

test("onPanesChange receives panes keyed by id and skips foreign nodes", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.render({
    ...twoPanes({ nested: "inner" }),
    onPanesChange: (panes: unknown, info: unknown) =>
      calls.push(JSON.parse(JSON.stringify([panes, info]))),
  });
  const text = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "text" in op.kind,
  );
  if (text?.op !== "create") throw new Error("Missing pane text");
  runtime.post(
    snapshot(
      runtime,
      [
        { node: paneId(runtime, 0), size: 250, collapsed: false },
        { node: paneId(runtime, 1), size: 549, collapsed: true },
        // Unknown, the split itself, a grandchild Text and a nested split's pane:
        // none is a pane of this split.
        { node: 2 ** 40, size: 1, collapsed: false },
        { node: splitNode(runtime).id, size: 1, collapsed: false },
        { node: text.id, size: 1, collapsed: false },
        { node: paneId(runtime, 2), size: 1, collapsed: false },
      ],
      true,
    ),
  );
  expect(calls).toEqual([
    [
      {
        sidebar: { size: 250, collapsed: false },
        content: { size: 549, collapsed: true },
      },
      { active: true },
    ],
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a pane id such as __proto__ is an own key of the panes record", () => {
  const runtime = realm();
  const keys: string[][] = [];
  runtime.render({
    panes: [{ id: "__proto__" }],
    onPanesChange: (panes: object) => keys.push(Object.keys(panes)),
  });
  runtime.post(
    snapshot(runtime, [
      { node: paneId(runtime, 0), size: 5, collapsed: false },
    ]),
  );
  expect(keys).toEqual([["__proto__"]]);
});

test("onCollapsedChange runs only for an observed change, before onPanesChange", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const spec = (): Spec => ({
    onPanesChange: () => calls.push("panes"),
    panes: [
      {
        id: "sidebar",
        defaultSize: 240,
        onCollapsedChange: (next: boolean) => calls.push(["sidebar", next]),
      },
      {
        id: "content",
        onCollapsedChange: (next: boolean) => calls.push(["content", next]),
      },
    ],
  });
  runtime.render(spec());
  const panes = (sidebar: boolean, content: boolean): SplitPaneSnapshot[] => [
    { node: paneId(runtime, 0), size: 240, collapsed: sidebar },
    { node: paneId(runtime, 1), size: 500, collapsed: content },
  ];
  runtime.post(snapshot(runtime, panes(false, false)));
  expect(calls).toEqual(["panes"]);
  runtime.post(snapshot(runtime, panes(true, false)));
  expect(calls).toEqual(["panes", ["sidebar", true], "panes"]);
  runtime.post(snapshot(runtime, panes(true, false)));
  runtime.post(snapshot(runtime, panes(false, true)));
  expect(calls.slice(4)).toEqual([
    ["sidebar", false],
    ["content", true],
    "panes",
  ]);
  expect(runtime.batches).toHaveLength(1);
});

test("a throwing callback does not starve the others of a snapshot", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.render({
    onPanesChange: () => calls.push("panes"),
    panes: [
      {
        id: "a",
        onCollapsedChange: () => {
          throw new Error("first failed");
        },
      },
      { id: "b", onCollapsedChange: (next: boolean) => calls.push(next) },
    ],
  });
  let thrown: unknown;
  try {
    runtime.post(
      snapshot(runtime, [
        { node: paneId(runtime, 0), size: 1, collapsed: true },
        { node: paneId(runtime, 1), size: 1, collapsed: true },
      ]),
    );
  } catch (error) {
    thrown = error;
  }
  expect(calls).toEqual([true, "panes"]);
  expect(String(thrown ?? runtime.errors.flat().join(" "))).toContain(
    "first failed",
  );
});

test("a Pane's onCollapsedChange alone subscribes the split", () => {
  const runtime = realm();
  const calls: boolean[] = [];
  runtime.render({
    panes: [
      { id: "a", onCollapsedChange: (next: boolean) => calls.push(next) },
    ],
  });
  expect(splitNode(runtime).props.split).toEqual({});
  expect(runtime.batches).toHaveLength(2);
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { split_change: true } } },
    },
  ]);
  runtime.post(
    snapshot(runtime, [{ node: paneId(runtime, 0), size: 0, collapsed: true }]),
  );
  expect(calls).toEqual([true]);
});

test("collapsed sends one command on change and none when native already agrees", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const render = (collapsed: boolean) =>
    runtime.render({
      panes: [
        {
          id: "sidebar",
          collapsible: true,
          collapsed,
          onCollapsedChange: (next: boolean) => calls.push(next),
        },
        { id: "content" },
      ],
    });
  render(false);
  expect(paneNodes(runtime)[0]?.props.split_pane).toEqual({
    collapsible: true,
  });
  render(false);
  expect(runtime.batches).toHaveLength(2);
  render(true);
  expect(lastOps(runtime)).toEqual([
    { op: "set_split_pane", id: paneId(runtime, 0), collapsed: true },
  ]);
  // Native's answer agrees with the command: not a change, no callback.
  runtime.post(
    snapshot(runtime, [
      { node: paneId(runtime, 0), size: 240, collapsed: true },
      { node: paneId(runtime, 1), size: 500, collapsed: false },
    ]),
  );
  expect(calls).toEqual([]);
  // The user expands the pane; the app ignores it, so the prop stays true.
  runtime.post(
    snapshot(runtime, [
      { node: paneId(runtime, 0), size: 240, collapsed: false },
      { node: paneId(runtime, 1), size: 500, collapsed: false },
    ]),
  );
  expect(calls).toEqual([false]);
  render(true);
  expect(runtime.batches).toHaveLength(3);
  // The app follows native: the prop changes to what native reported, so no op.
  render(false);
  expect(runtime.batches).toHaveLength(3);
  render(true);
  expect(runtime.batches).toHaveLength(4);
  expect(runtime.errors).toEqual([]);
});

test("defaultCollapsed or an initial collapsed seeds native once", () => {
  const runtime = realm();
  runtime.render({ panes: [{ id: "a", collapsed: true }] });
  expect(paneNodes(runtime)[0]?.props.split_pane).toEqual({
    default_collapsed: true,
  });
  // Unchanged from the seeded state: nothing to command.
  runtime.render({ panes: [{ id: "a", collapsed: true }] });
  expect(runtime.batches).toHaveLength(1);
  const both = realm();
  both.render({
    panes: [{ id: "a", collapsed: true, defaultCollapsed: true }],
  });
  expect(both.batches).toEqual([]);
  expect(reported(both, "TypeError")).toBe(true);
});

test("ref commands merge into one request per pane per commit", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  runtime.command((handle) => {
    handle.setPaneSize("sidebar", 300);
    handle.setPaneCollapsed("sidebar", true);
    handle.setPaneSize("sidebar", 320);
    handle.togglePane("content");
  });
  expect(runtime.batches).toHaveLength(2);
  expect(lastOps(runtime)).toEqual([
    {
      op: "set_split_pane",
      id: paneId(runtime, 0),
      size: 320,
      collapsed: true,
    },
    { op: "set_split_pane", id: paneId(runtime, 1), collapsed: true },
  ]);
  // Toggles read the last commanded state, including one still pending.
  runtime.command((handle) => {
    handle.togglePane("sidebar");
    handle.togglePane("content");
    handle.togglePane("content");
  });
  expect(lastOps(runtime)).toEqual([
    { op: "set_split_pane", id: paneId(runtime, 0), collapsed: false },
    { op: "set_split_pane", id: paneId(runtime, 1), collapsed: true },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a ref command and a collapsed change in one commit send one request", () => {
  const runtime = realm();
  const spec = (collapsed: boolean): Spec => ({
    panes: [{ id: "a", collapsed }],
  });
  runtime.render(spec(false));
  runtime.command((handle) => {
    handle.setPaneSize("a", 120);
    runtime.render(spec(true));
  });
  expect(runtime.batches).toHaveLength(2);
  expect(lastOps(runtime)).toEqual([
    {
      op: "set_split_pane",
      id: paneId(runtime, 0),
      size: 120,
      collapsed: true,
    },
  ]);
});

test("a ref command for an unknown id warns and sends nothing", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  runtime.command((handle) => {
    handle.setPaneSize("missing", 10);
    handle.togglePane("missing");
  });
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.warnings).toEqual([
    ['SplitView: no mounted pane has id "missing"'],
    ['SplitView: no mounted pane has id "missing"'],
  ]);
  expect(() =>
    runtime.command((handle) => handle.setPaneSize("a", -1)),
  ).toThrow("SplitView pane size must be from 0 to 16777216 points");
  expect(() =>
    runtime.command((handle) => handle.setPaneSize("a", Number.NaN)),
  ).toThrow("SplitView pane size must be a finite number");
  expect(() =>
    runtime.command((handle) =>
      handle.setPaneCollapsed("a", "yes" as unknown as boolean),
    ),
  ).toThrow("SplitView pane collapsed must be boolean");
});

test("a command for a pane removed in the same commit is dropped", () => {
  const runtime = realm();
  runtime.render(twoPanes());
  const removed = paneId(runtime, 1);
  runtime.command((handle) => {
    handle.setPaneSize("content", 10);
    runtime.render({
      panes: [{ id: "sidebar", defaultSize: 240, minSize: 180, maxSize: 400 }],
    });
  });
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: splitNode(runtime).id, child: removed },
    { op: "destroy", id: removed },
  ]);
});

test("a snapshot reaches a hidden split; one for a destroyed split is dropped", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const spec = (extra: Record<string, unknown>): Spec => ({
    ...twoPanes({ onCollapsedChange: () => calls.push("collapse") }),
    onPanesChange: () => calls.push("panes"),
    ...extra,
  });
  runtime.render(spec({}));
  const event = (collapsed: boolean) =>
    snapshot(runtime, [
      { node: paneId(runtime, 0), size: 1, collapsed: false },
      { node: paneId(runtime, 1), size: 1, collapsed },
    ]);
  runtime.render(spec({ hidden: true }));
  runtime.post(event(true));
  expect(calls).toEqual(["collapse", "panes"]);
  const stale = event(false);
  runtime.render(spec({ absent: true }));
  runtime.post(stale);
  expect(calls).toEqual(["collapse", "panes"]);
  expect(runtime.errors).toEqual([]);
});

test("development warnings name duplicate ids and ignored sizing styles", () => {
  const duplicate = realm();
  // React keys stay unique; only the pane ids collide.
  duplicate.render({
    panes: [
      { id: "a", key: "1" },
      { id: "a", key: "2" },
    ],
  });
  expect(duplicate.warnings).toEqual([['SplitView: duplicate pane id "a"']]);
  const row = realm();
  row.render({
    panes: [
      { id: "a", style: [{ height: 10, padding: 2 }, { width: 100 }] },
      { id: "b", style: { flex: 1 } },
    ],
  });
  expect(row.warnings).toEqual([
    [
      'SplitView.Pane "a": native sizing ignores style width; use defaultSize, minSize and maxSize',
    ],
    [
      'SplitView.Pane "b": native sizing ignores style flex; use defaultSize, minSize and maxSize',
    ],
  ]);
  const column = realm();
  column.render({
    direction: "column",
    panes: [{ id: "a", style: { width: 100, minHeight: 5 } }],
  });
  expect(column.warnings).toEqual([
    [
      'SplitView.Pane "a": native sizing ignores style minHeight; use defaultSize, minSize and maxSize',
    ],
  ]);
});

test("interest added and removed patches exactly once in the next commit", () => {
  const runtime = realm();
  runtime.render({ wrap: true, panes: [{ id: "a" }] });
  runtime.render({ wrap: true, panes: [{ id: "a", onCollapsedChange() {} }] });
  expect(runtime.batchCommits).toEqual([0, 2]);
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { split_change: true } } },
    },
  ]);
  runtime.render({ wrap: true, panes: [{ id: "a", onCollapsedChange() {} }] });
  expect(runtime.batches).toHaveLength(2);
  runtime.render({ wrap: true, panes: [{ id: "a" }] });
  expect(runtime.batchCommits).toEqual([0, 2, 5]);
  expect(lastOps(runtime)).toEqual([
    { op: "patch", id: splitNode(runtime).id, props: { split: { set: {} } } },
  ]);
});

test("conditional pane removal retains other interest and unsubscribes after the last observer", () => {
  const runtime = realm();
  const observer = () => {};
  runtime.render({
    wrap: true,
    panes: [
      { id: "a", onCollapsedChange: observer },
      { id: "b", onCollapsedChange: observer },
    ],
  });
  expect(runtime.batchCommits).toEqual([0, 1]);
  runtime.render({
    wrap: true,
    panes: [{ id: "b", onCollapsedChange: observer }],
  });
  expect(lastOps(runtime).some((op) => op.op === "patch")).toBe(false);
  runtime.render({ wrap: true, panes: [] });
  expect(runtime.batchCommits).toEqual([0, 1, 2, 3, 4]);
  expect(lastOps(runtime)).toEqual([
    { op: "patch", id: splitNode(runtime).id, props: { split: { set: {} } } },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("stale split snapshots are ignored after the declaration is reset", () => {
  const runtime = realm();
  let calls = 0;
  const callback = () => {
    calls++;
  };
  runtime.raw(true, callback);
  const event = snapshot(runtime, [
    { node: paneId(runtime, 0), size: 120, collapsed: true },
  ]);
  runtime.raw(false, callback);
  runtime.post(event);
  expect(calls).toBe(0);
});

test("wrapped and fragment panes register interest, receive snapshots and unsubscribe", () => {
  const runtime = realm();
  const calls: boolean[] = [];
  runtime.render({
    wrap: true,
    panes: [
      { id: "a", onCollapsedChange: (next: boolean) => calls.push(next) },
    ],
  });
  expect(splitNode(runtime).props.split).toEqual({});
  expect(runtime.batches).toHaveLength(2);
  expect(lastOps(runtime)).toEqual([
    {
      op: "patch",
      id: splitNode(runtime).id,
      props: { split: { set: { split_change: true } } },
    },
  ]);
  runtime.post(
    snapshot(runtime, [
      { node: paneId(runtime, 0), size: 120, collapsed: true },
    ]),
  );
  expect(calls).toEqual([true]);
  runtime.render({ wrap: true, panes: [{ id: "a" }] });
  expect(runtime.batches).toHaveLength(3);
  expect(lastOps(runtime)).toEqual([
    { op: "patch", id: splitNode(runtime).id, props: { split: { set: {} } } },
  ]);
  runtime.render({ wrap: true, panes: [] });
  expect(runtime.warnings).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("invalid props throw before anything reaches the wire", () => {
  for (const [spec, error] of [
    [{ direction: "diagonal", panes: [] }, "TypeError"],
    [{ dividerThickness: 64.5, panes: [] }, "RangeError"],
    [{ dividerColor: "red", panes: [] }, "TypeError"],
    [{ panes: [{ id: "" }] }, "TypeError"],
    [{ panes: [{ id: "a", minSize: 10, maxSize: 5 }] }, "RangeError"],
    [{ panes: [{ id: "a", holdingPriority: 1000 }] }, "RangeError"],
    [{ panes: [{ id: "a", holdingPriority: 2.5 }] }, "RangeError"],
    [{ panes: [{ id: "a", defaultSize: 2 ** 24 + 1 }] }, "RangeError"],
    [{ panes: [{ id: "a", minSize: Number.NaN }] }, "TypeError"],
    [{ panes: [{ id: "a", collapsible: "yes" }] }, "TypeError"],
  ] as const) {
    const runtime = realm();
    runtime.render(spec as unknown as Spec);
    expect(runtime.batches).toEqual([]);
    expect(reported(runtime, error)).toBe(true);
  }
});

test("golden split-view", () => {
  const runtime = realm();
  const spec = (collapsed: boolean, minimum: number): Spec => ({
    onPanesChange: () => {},
    panes: [
      {
        id: "sidebar",
        defaultSize: 240,
        minSize: minimum,
        maxSize: 400,
        holdingPriority: 260,
        collapsible: true,
        collapsed,
      },
      { id: "content", minSize: 320 },
    ],
  });
  runtime.render(spec(false, 180));
  runtime.command((handle) => {
    handle.setPaneSize("content", 500);
    handle.setPaneCollapsed("content", false);
  });
  runtime.render(spec(true, 180));
  runtime.render(spec(true, 180));
  runtime.render(spec(true, 160));
  expect(runtime.batches).toHaveLength(4);
  expect(runtime.errors).toEqual([]);
  const golden = {
    scenario: "split-view",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/split-view.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});
