import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "../../../packages/tansy/src/host.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
} from "../../../packages/tansy/src/protocol.js";
import { batchSchema } from "../../../packages/tansy/src/protocol.schema.js";
import { enUSLocale } from "../../../packages/tansy/src/locale.test-helper.js";

const compiled = await build({
  entryPoints: [new URL("./index.tsx", import.meta.url).pathname],
  bundle: true,
  write: false,
  format: "iife",
  platform: "neutral",
  target: "es2023",
  jsx: "automatic",
  define: hostDefines(true),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing gallery bundle");

function realm(now: () => number = () => 0) {
  const batches: Batch[] = [];
  const caught: unknown[] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  const host: Host = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: null,
        titlebar: { style: "standard", height: 0, leading: 0 },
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
    __tansy: {
      ...host,
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
    },
    console: { log() {}, info() {}, warn() {}, debug() {}, error() {} },
    performance: { now },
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
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  drain();
  return {
    batches,
    caught,
    event(event: Event) {
      receivers?.event(event);
      drain();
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

function labelled(batch: Batch | undefined, label: string): number {
  const node = opsOf(batch, "create").find(
    (op) => op.kind.view?.accessibility?.label === label,
  );
  if (!node) throw new Error(`Missing gallery node: ${label}`);
  return node.id;
}

/** Ids in the subtree of the card titled `title` (its View holds the title Text). */
function cardSubtree(batch: Batch | undefined, title: string): Set<number> {
  const children = new Map<number, number[]>();
  const parents = new Map<number, number>();
  for (const op of batch?.ops ?? [])
    if (op.op === "append" || op.op === "insert") {
      children.set(op.parent, [...(children.get(op.parent) ?? []), op.child]);
      parents.set(op.child, op.parent);
    }
  const raw = opsOf(batch, "create").find((op) => op.kind.raw === title);
  const card = parents.get(parents.get(raw?.id ?? -1) ?? -1);
  if (card === undefined) throw new Error(`Missing gallery card: ${title}`);
  const ids = new Set<number>();
  const visit = (id: number) => {
    ids.add(id);
    for (const child of children.get(id) ?? []) visit(child);
  };
  visit(card);
  return ids;
}

test("SplitView card mounts nested splits and toggles the sidebar in one batch", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  expect(runtime.caught).toEqual([]);
  expect(JSON.stringify(first)).toContain("36 · SplitView");
  // Card 36's own splits: other cards (the Table header) use splits too.
  const card = cardSubtree(first, "36 · SplitView");
  const splits = opsOf(first, "create").filter(
    (op) => op.kind.view?.split && card.has(op.id),
  );
  expect(splits).toHaveLength(2);
  expect(splits.map((op) => op.kind.view?.split)).toEqual([
    { split_change: true },
    { direction: "column", split_change: true },
  ]);
  const sidebar = opsOf(first, "create").find(
    (op) => op.kind.view?.split_pane?.collapsible,
  );
  if (!sidebar) throw new Error("Missing sidebar");
  expect(sidebar.kind.view?.split_pane).toMatchObject({
    min: 60,
    max: 140,
    default_size: 90,
  });
  const before = runtime.batches.length;
  runtime.event({
    node: labelled(first, "Toggle sidebar"),
    kind: "press",
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "set_split_pane", id: sidebar.id, collapsed: true },
  ]);
  const outer = splits.find(
    (op) => op.kind.view?.split?.direction !== "column",
  );
  if (!outer) throw new Error("Missing horizontal split");
  // Command echoes skip onCollapsedChange, so the full snapshot updates status too.
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: true }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Sidebar collapsed: true",
  );
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: false }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("sidebar: 90 pt");
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: true }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Sidebar collapsed: true",
  );
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "sidebar: 90 pt (collapsed)",
  );
  expect(runtime.caught).toEqual([]);
});
