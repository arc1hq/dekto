import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { ServiceHost } from "../../../packages/tansy/src/host.js";
import {
  type Batch,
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

/** The production gallery's mount batches in a bare realm with `scheme`. */
function mount(scheme: "light" | "dark"): Batch[] {
  const batches: Batch[] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  const host: Pick<
    ServiceHost,
    | keyof import("../../../packages/tansy/src/host.js").Host
    | "getEnvironment"
    | "listenEnvironment"
  > = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: scheme,
        titlebar: { style: "standard", height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    getEnvironment: () => host.startup.environment,
    listenEnvironment() {},
    acknowledge() {},
    caught(error) {
      throw error;
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen() {},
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
    console: { log() {}, info() {}, warn() {}, debug() {}, error() {} },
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
  for (let count = 0; tasks.size; count++) {
    if (count > 1000) throw new Error("Task queue failed to settle");
    const entry = tasks.entries().next().value;
    if (!entry) throw new Error("Missing task");
    tasks.delete(entry[0]);
    entry[1]();
  }
  return batches;
}

/**
 * The first raw text under each Text that starts an unset colour chain (its parent is
 * not a Text and it declares no colour), and each TextInput without a colour. Since
 * v51 those follow the system label and text colours, near-white in Dark. Also each
 * nested span that carries the gallery's pinned black, which only chain roots take.
 */
function unsetInk(batches: Batch[]): string[] {
  const parents = new Map<number, number>();
  const texts = new Map<number, boolean>();
  const pinned = new Set<number>();
  const inputs = new Map<number, boolean>();
  const raws = new Map<number, string>();
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      if (op.op !== "create") continue;
      if (op.kind.text !== undefined) {
        texts.set(op.id, op.kind.text.style?.color !== undefined);
        if (op.kind.text.style?.color?.join() === "0,0,0,255")
          pinned.add(op.id);
      }
      if (op.kind.text_input !== undefined)
        inputs.set(op.id, op.kind.text_input.style?.color !== undefined);
      if (op.kind.raw !== undefined) raws.set(op.id, op.kind.raw);
    }
  const firstRaw = new Map<number, string>();
  for (const [raw, content] of raws) {
    for (let node = parents.get(raw); node !== undefined; ) {
      if (texts.has(node) && !firstRaw.has(node)) firstRaw.set(node, content);
      node = parents.get(node);
    }
  }
  const unset: string[] = [];
  for (const [node] of texts) {
    // The wrapper inks chain roots only: a nested span keeps inheriting its parent's
    // colour, so none of the gallery's spans carries the pinned black.
    const parent = parents.get(node);
    if (parent !== undefined && texts.has(parent) && pinned.has(node))
      unset.push(`nested pinned ${firstRaw.get(node) ?? "(empty)"}`);
  }
  for (const [node, colored] of texts) {
    const parent = parents.get(node);
    if (colored || (parent !== undefined && texts.has(parent))) continue;
    unset.push(`Text ${firstRaw.get(node) ?? "(empty)"}`);
  }
  for (const [node, colored] of inputs)
    if (!colored) unset.push(`TextInput ${node}`);
  return unset;
}

test("gallery text on its light page declares an ink in both appearances", () => {
  // DisclosureGroup's own mark sits on whatever the app draws and takes no style, so
  // it follows the label colour: on the gallery's light card it is near-white in Dark.
  const marks = ["Text ▾", "Text ▸"];
  for (const scheme of ["light", "dark"] as const)
    expect(unsetInk(mount(scheme))).toEqual(marks);
});
