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
  type StepperNodeProps,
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
  minify: true,
  define: hostDefines(true),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing gallery bundle");

/** The production gallery in a bare realm whose clock advances on every read. */
function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let clock = 0;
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
      errors.push([error]);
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
    console: {
      log() {},
      info() {},
      warn() {},
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    // A deterministic clock: each read is 1 s later, so the stall loop ends.
    performance: { now: () => (clock += 1_000) },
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
    errors,
    event(event: Event) {
      receivers?.event(event);
      drain();
    },
    clockReads: () => clock / 1_000,
  };
}

type Runtime = ReturnType<typeof realm>;

function creates(runtime: Runtime) {
  return runtime.batches.flatMap((batch) =>
    batch.ops.filter(
      (op): op is Extract<Op, { op: "create" }> => op.op === "create",
    ),
  );
}

/** The created stepper named `label`, with its declaration. */
function stepper(
  runtime: Runtime,
  label: string,
): { id: number; props: StepperNodeProps } {
  const matches = creates(runtime).filter(
    (op) => op.kind.stepper?.accessibility?.label === label,
  );
  const [op, ...rest] = matches;
  if (!op?.kind.stepper || rest.length)
    throw new Error(`expected one stepper: ${label}`);
  return { id: op.id, props: op.kind.stepper };
}

/** The raw text node created with `text`. */
function raw(runtime: Runtime, text: string): number {
  const op = creates(runtime).find((create) => create.kind.raw === text);
  if (!op) throw new Error(`Missing text: ${text}`);
  return op.id;
}

/** Parents and ordered children after every batch so far. */
function shape(runtime: Runtime) {
  const parent = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const op of runtime.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "append" || op.op === "insert") {
      const siblings = children.get(op.parent) ?? [];
      const at = op.op === "insert" ? siblings.indexOf(op.before) : -1;
      siblings.splice(at < 0 ? siblings.length : at, 0, op.child);
      children.set(op.parent, siblings);
      parent.set(op.child, op.parent);
    } else if (op.op === "remove") {
      const siblings = children.get(op.parent) ?? [];
      siblings.splice(siblings.indexOf(op.child), 1);
      parent.delete(op.child);
    }
  }
  return { parent, children };
}

function labelledInput(runtime: Runtime, label: string): number {
  const op = creates(runtime).find(
    (create) => create.kind.text_input?.accessibility?.label === label,
  );
  if (!op) throw new Error(`Missing input: ${label}`);
  return op.id;
}

function step(runtime: Runtime, node: number, value: number, revision: number) {
  runtime.event({
    node,
    kind: "value_change",
    value,
    revision,
    sync: false,
    priority: "discrete",
  });
}

test("card 39 mounts four steppers with their declarations and readouts", () => {
  const runtime = realm();
  raw(runtime, "39 · Stepper");
  expect(stepper(runtime, "Copies").props).toMatchObject({
    min: 1,
    max: 99,
    step: 1,
    value: 1,
    wraps: false,
    autorepeat: true,
    disabled: false,
    value_change: true,
    focusable: true,
  });
  expect(stepper(runtime, "Minutes").props).toMatchObject({
    min: 0,
    max: 59,
    value: 30,
    wraps: true,
  });
  expect(stepper(runtime, "Disabled").props).toMatchObject({
    default_value: 5,
    disabled: true,
    focusable: false,
    value_change: false,
  });
  const uncontrolled = stepper(runtime, "Uncontrolled, steps of 5").props;
  expect(uncontrolled).toMatchObject({
    default_value: 10,
    step: 5,
    max: 100,
    value_change: true,
  });
  expect(uncontrolled).not.toHaveProperty("value");
  // Arrows-only: the app declares no size, so the native leaf keeps its own.
  for (const label of ["Copies", "Minutes", "Disabled"])
    expect(stepper(runtime, label).props).not.toHaveProperty("style");
  raw(runtime, "Copies: 1");
  raw(runtime, "no change yet");
  expect(runtime.errors).toEqual([]);
});

test("an accepted native step updates its readout in one batch with no request", () => {
  const runtime = realm();
  const copies = stepper(runtime, "Copies").id;
  const readout = raw(runtime, "Copies: 1");
  const before = runtime.batches.length;
  step(runtime, copies, 2, 1);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "text", id: readout, text: "Copies: 2" },
  ]);
  const uncontrolled = stepper(runtime, "Uncontrolled, steps of 5").id;
  step(runtime, uncontrolled, 15, 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "text", id: raw(runtime, "no change yet"), text: "15" },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("the minutes stepper and field edit one value both ways", () => {
  const runtime = realm();
  const minutes = stepper(runtime, "Minutes").id;
  const field = labelledInput(runtime, "Minutes field");
  // A wrap reported by native: the field follows; the stepper is an echo.
  step(runtime, minutes, 0, 1);
  const wrapped = runtime.batches.at(-1)?.ops ?? [];
  expect(wrapped).toEqual([
    {
      op: "set_input_state",
      id: field,
      expected_revision: 0,
      text: "00",
      selection: { anchor: 2, head: 2 },
    },
  ]);
  // Typing a whole minute requests it from the stepper against revision 1.
  runtime.event({
    node: field,
    kind: "change_text",
    text: "45",
    revision: 1,
    selection: { anchor: 2, head: 2 },
    composing: null,
    sync: false,
    priority: "discrete",
  });
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "set_stepper_value",
      id: minutes,
      expected_revision: 1,
      value: 45,
    },
  ]);
  // A draft that is not a minute leaves the stepper alone.
  const before = runtime.batches.length;
  runtime.event({
    node: field,
    kind: "change_text",
    text: "9x",
    revision: 2,
    selection: { anchor: 2, head: 2 },
    composing: null,
    sync: false,
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(before);
  expect(runtime.errors).toEqual([]);
});

test("the stall button blocks JS for 3 s and then commits its count", () => {
  const runtime = realm();
  const button = creates(runtime).find(
    (op) => op.kind.view?.accessibility?.label === "Stall JS 3 s",
  );
  if (!button) throw new Error("Missing stall button");
  const reads = runtime.clockReads();
  runtime.event({ node: button.id, kind: "press", priority: "discrete" });
  // Start plus three one-second reads: the loop ran until 3 s had passed.
  expect(runtime.clockReads() - reads).toBeGreaterThanOrEqual(4);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "text", id: raw(runtime, "stalls 0"), text: "stalls 1" },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("no card 39 readout that a step changes can move a stepper", () => {
  const runtime = realm();
  const kinds = new Map(creates(runtime).map((op) => [op.id, op.kind]));
  const before = runtime.batches.length;
  step(runtime, stepper(runtime, "Copies").id, 99, 1);
  step(runtime, stepper(runtime, "Uncontrolled, steps of 5").id, 15, 1);
  const changed = runtime.batches.slice(before).flatMap((batch) => batch.ops);
  expect(changed.map((op) => op.op)).toEqual(["text", "text"]);
  const { parent, children } = shape(runtime);
  for (const op of changed) {
    if (op.op !== "text") throw new Error(`unexpected ${op.op}`);
    const text = parent.get(op.id) ?? -1;
    const row = children.get(parent.get(text) ?? -1) ?? [];
    const stepperAt = row.findIndex((id) => kinds.get(id)?.stepper);
    expect(stepperAt).toBeGreaterThanOrEqual(0);
    // A readout ahead of its stepper keeps a fixed, unshrinking width; any other
    // follows the stepper, so its width moves nothing before it.
    const style = kinds.get(text)?.text?.style;
    if (row.indexOf(text) < stepperAt)
      expect(style).toMatchObject({ width: { points: 120 }, shrink: 0 });
    else expect(row.indexOf(text)).toBeGreaterThan(stepperAt);
  }
  expect(runtime.errors).toEqual([]);
});
