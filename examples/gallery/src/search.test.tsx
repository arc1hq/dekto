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

test("Search card mounts, filters names, submits, and counts clears", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  expect(JSON.stringify(first)).toContain("35 · Search");
  const field = opsOf(first, "create").find(
    (op) => op.kind.text_input?.accessibility?.label === "Search names",
  );
  if (!field) throw new Error("Missing search field");
  runtime.event({
    node: field.id,
    kind: "change_text",
    priority: "discrete",
    text: "Ada",
    revision: 1,
    selection: { anchor: 3, head: 3 },
    composing: null,
    sync: false,
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("1 matches: Ada");
  runtime.event({ node: field.id, kind: "submit", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Submitted: Ada");
  const cancel = runtime.batches
    .flatMap((batch) => opsOf(batch, "create"))
    .find((op) => op.kind.view?.accessibility?.label === "Clear search");
  if (!cancel) throw new Error("Missing cancel button");
  runtime.event({ node: cancel.id, kind: "press", priority: "discrete" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("30 matches:");
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Clears: 1");
  expect(runtime.caught).toEqual([]);
});
