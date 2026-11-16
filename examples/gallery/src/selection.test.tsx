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

function selectable(
  batch: Batch | undefined,
  mode: "single" | "multiple",
): number {
  const node = opsOf(batch, "create").find(
    (op) => op.kind.view?.list?.selection?.mode === mode,
  );
  if (!node) throw new Error(`Missing selectable list: ${mode}`);
  return node.id;
}

function snapshot(
  node: number,
  revision: number,
  start: number,
  count: number,
): Extract<Event, { kind: "selection_change" }> {
  return {
    node,
    kind: "selection_change",
    priority: "discrete",
    revision,
    rows_revision: 1,
    ranges: count ? [{ start, count }] : [],
    anchor: count ? start : null,
    cursor: count ? start + count - 1 : null,
    sync: false,
  };
}

test("Selection card declares a controlled section sidebar and 100k windowed uncontrolled mail", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  expect(runtime.caught).toEqual([]);
  expect(JSON.stringify(first)).toContain("34 · Selection");
  const folders = selectable(first, "single");
  const mail = selectable(first, "multiple");
  const created = opsOf(first, "create");
  expect(
    created.find((op) => op.id === folders)?.kind.view?.list?.selection,
  ).toEqual({ mode: "single" });
  expect(created.find((op) => op.id === mail)?.kind.view?.list).toMatchObject({
    windowed: true,
    selection: { mode: "multiple" },
  });
  expect(opsOf(first, "list_rows").find((op) => op.id === mail)).toMatchObject({
    count: 100_000,
    mounted: [{ start: 0, count: 10 }],
  });
  expect(
    opsOf(first, "set_list_selection").filter((op) => op.id === mail),
  ).toEqual([
    {
      op: "set_list_selection",
      id: mail,
      expected_revision: 0,
      ranges: [{ start: 0, count: 1 }],
      anchor: 0,
      cursor: 0,
    },
  ]);
  expect(
    opsOf(first, "set_list_selection").find((op) => op.id === folders),
  ).toMatchObject({ ranges: [{ start: 1, count: 1 }] });
  expect(JSON.stringify(first)).toContain("Mailboxes");
  expect(JSON.stringify(first)).toContain("Saved");
  // Native indices include the first section header; item keys do not.
  runtime.event(snapshot(folders, 1, 2, 1));
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Selected folder key: Sent",
  );
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([]);
  runtime.event({ ...snapshot(folders, 2, 0, 0), anchor: 2, cursor: 2 });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Selected folder key: none",
  );
  runtime.event(snapshot(mail, 1, 0, 100_000));
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Selected: 100000 · anchor: 0 · cursor: 99999",
  );
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([]);
  runtime.event(snapshot(mail, 2, 0, 0));
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Selected: 0 · anchor: none · cursor: none",
  );
  expect(runtime.caught).toEqual([]);
});

test("Selection mail uses native text overlays, opens mounted rows and ignores stale actions", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  const mail = selectable(first, "multiple");
  const row = opsOf(first, "append").find((op) => op.parent === mail)?.child;
  if (row === undefined) throw new Error("Missing first mail row");
  const raw = opsOf(first, "create").find(
    (op) => op.kind.raw === "Sender 0 · Update 1",
  );
  const textId = opsOf(first, "append").find(
    (op) => op.child === raw?.id,
  )?.parent;
  const text = opsOf(first, "create").find((op) => op.id === textId);
  expect(text?.kind.text?.selected_style).toEqual({
    color: [255, 255, 255, 255],
  });
  const subjectRaw = opsOf(first, "create").find(
    (op) => op.kind.raw === "Subject: Project mail 1",
  );
  const subjectId = opsOf(first, "append").find(
    (op) => op.child === subjectRaw?.id,
  )?.parent;
  expect(
    opsOf(first, "create").find((op) => op.id === subjectId)?.kind.text
      ?.selected_style,
  ).toEqual({ color: [255, 255, 255, 255] });
  const count = runtime.batches.length;
  runtime.event({
    node: mail,
    kind: "row_action",
    row,
    index: 1,
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(count);
  runtime.event({
    node: mail,
    kind: "row_action",
    row,
    index: 0,
    priority: "discrete",
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Last opened row: mail 1",
  );
  runtime.event({
    node: mail,
    kind: "list_range",
    priority: "continuous",
    revision: 1,
    start: 99990,
    end: 100000,
    focus: null,
    drag: null,
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Sender 99 · Update 100000",
  );
  expect(opsOf(runtime.batches.at(-1), "set_list_selection")).toEqual([]);
});

test("Busy JS button completes the shared two-second loop with a deterministic clock", () => {
  let milliseconds = 0;
  const runtime = realm(() => milliseconds++);
  const button = labelled(runtime.batches[0], "Busy JS 2 s");
  const before = milliseconds;
  runtime.event({ node: button, kind: "press", priority: "discrete" });
  expect(milliseconds - before).toBeGreaterThanOrEqual(2000);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "JS stalls completed: 1",
  );
});
