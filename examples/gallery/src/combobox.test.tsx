import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import type { Host } from "../../../packages/tansy/src/host.js";
import { enUSLocale } from "../../../packages/tansy/src/locale.test-helper.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
} from "../../../packages/tansy/src/protocol.js";
import { batchSchema } from "../../../packages/tansy/src/protocol.schema.js";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";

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

const NONE = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

function creates(runtime: ReturnType<typeof realm>) {
  return runtime.batches.flatMap((batch) => opsOf(batch, "create"));
}

function field(runtime: ReturnType<typeof realm>, label: string): number {
  const found = creates(runtime).find(
    (op) => op.kind.text_input?.accessibility?.label === label,
  );
  if (!found) throw new Error(`Missing ${label} field`);
  return found.id;
}

/** The popup list created in the latest batch. */
function popupList(runtime: ReturnType<typeof realm>) {
  const list = opsOf(runtime.batches.at(-1), "create").find(
    (op) => op.kind.view?.list?.selection !== undefined,
  );
  if (!list) throw new Error("Missing popup list");
  return list;
}

function typed(node: number, text: string, revision: number): Event {
  return {
    node,
    kind: "change_text",
    priority: "discrete",
    text,
    revision,
    selection: { anchor: text.length, head: text.length },
    composing: null,
    sync: false,
  };
}

test("ComboBox card: Down opens the fruit popup and a click commits", () => {
  const runtime = realm();
  expect(JSON.stringify(runtime.batches[0])).toContain("41 · ComboBox");
  const fruit = field(runtime, "Fruit");
  runtime.event({ node: fruit, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  runtime.event({
    node: fruit,
    kind: "key_down",
    priority: "discrete",
    key: "down",
    modifiers: NONE,
    repeat: false,
  });
  expect(runtime.batches).toHaveLength(before + 1);
  const list = popupList(runtime);
  expect(list.kind.view?.focusable).toBeUndefined();
  const rows = opsOf(runtime.batches.at(-1), "append").filter(
    (op) => op.parent === list.id,
  );
  expect(rows).toHaveLength(10);
  const row = rows[1];
  if (!row) throw new Error("Missing row");
  runtime.event({
    node: list.id,
    kind: "row_action",
    priority: "discrete",
    row: row.child,
    index: 1,
  });
  expect(runtime.batches).toHaveLength(before + 2);
  const commit = runtime.batches.at(-1);
  expect(opsOf(commit, "set_input_state")).toEqual([
    {
      op: "set_input_state",
      id: fruit,
      expected_revision: 0,
      text: "Apricot",
      selection: { anchor: 0, head: 7 },
    },
  ]);
  expect(opsOf(commit, "destroy")).toHaveLength(1);
  expect(JSON.stringify(commit)).toContain("Fruit: selected Apricot");
  expect(runtime.caught).toEqual([]);
});

test("ComboBox card: the 1,000-entry catalogue filters in one batch per keystroke", () => {
  const runtime = realm();
  const catalogue = field(runtime, "Catalogue");
  runtime.event({ node: catalogue, kind: "focus", priority: "discrete" });
  let revision = 0;
  const added: number[] = [];
  for (const text of ["r", "re", "red", "red ", "red b"]) {
    const before = runtime.batches.length;
    runtime.event(typed(catalogue, text, ++revision));
    added.push(runtime.batches.length - before);
  }
  // "red " matches the same 40 entries as "red": nothing changes, nothing is sent.
  expect(added).toEqual([1, 1, 1, 0, 1]);
  // The first edit opened the popup (openOnType) with a windowed list of the
  // matches, capped at 200 of the 1,000 entries.
  const opened = runtime.batches.at(-4);
  const list = opsOf(opened, "create").find(
    (op) => op.kind.view?.list?.windowed === true,
  );
  if (!list) throw new Error("Missing windowed popup list");
  expect(opsOf(opened, "list_rows")[0]?.count).toBe(200);
  // An empty query already shows the first 200, so the count text is unchanged.
  expect(JSON.stringify(runtime.batches[0])).toContain(
    "Catalogue: 200 matches",
  );
  // "red b": Red badge, banner, basket, beacon, bell, bottle, bucket, button.
  const last = runtime.batches.at(-1);
  expect(opsOf(last, "list_rows").at(-1)?.count).toBe(8);
  expect(JSON.stringify(last)).toContain("Catalogue: 8 matches");
  expect(runtime.caught).toEqual([]);
});

test("ComboBox card: the completes-off field keeps typed text and commits its own status", () => {
  const runtime = realm();
  const plain = field(runtime, "Fruit, no completion");
  expect(plain).not.toBe(field(runtime, "Fruit"));
  runtime.event({ node: plain, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  // "B" stays "B": no completion request, and the popup stays closed.
  runtime.event(typed(plain, "B", 1));
  expect(runtime.batches).toHaveLength(before);
  runtime.event({ node: plain, kind: "submit", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "No completion: submitted B",
  );
  // The completing field next to it completes the same keystroke.
  const fruit = field(runtime, "Fruit");
  runtime.event({ node: fruit, kind: "focus", priority: "discrete" });
  runtime.event(typed(fruit, "B", 1));
  expect(opsOf(runtime.batches.at(-1), "set_input_state")).toMatchObject([
    { id: fruit, text: "Banana" },
  ]);
  expect(runtime.caught).toEqual([]);
});
