import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import { isoToDays } from "../../../packages/tansy/src/date-iso.js";
import type { Host } from "../../../packages/tansy/src/host.js";
import { enUSLocale } from "../../../packages/tansy/src/locale.test-helper.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
  type StepperNodeProps,
} from "../../../packages/tansy/src/protocol.js";
import { batchSchema } from "../../../packages/tansy/src/protocol.schema.js";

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

/** The production gallery in a bare realm with queued timers; now is 2026-11-17. */
function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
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
    // A fixed "now", so the calendars' today marker is deterministic.
    Date: runInNewContext(
      "(class extends Date { constructor(...parts) { if (parts.length) super(...parts); else super(2026, 10, 17, 9, 30); } })",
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
  };
}

type Runtime = ReturnType<typeof realm>;

const days = (iso: string) => isoToDays(iso, "Test");

function creates(runtime: Runtime) {
  return runtime.batches.flatMap((batch) =>
    batch.ops.filter(
      (op): op is Extract<Op, { op: "create" }> => op.op === "create",
    ),
  );
}

/** The created date field named `label`, with its declaration. */
function field(
  runtime: Runtime,
  label: string,
): { id: number; props: StepperNodeProps } {
  const [op, ...rest] = creates(runtime).filter(
    (create) => create.kind.stepper?.accessibility?.label === label,
  );
  if (!op?.kind.stepper || rest.length)
    throw new Error(`expected one date field: ${label}`);
  return { id: op.id, props: op.kind.stepper };
}

/** The raw text node created with `text`. */
function raw(runtime: Runtime, text: string): number {
  const op = creates(runtime).find((create) => create.kind.raw === text);
  if (!op) throw new Error(`Missing text: ${text}`);
  return op.id;
}

function edit(runtime: Runtime, node: number, iso: string, revision: number) {
  runtime.event({
    node,
    kind: "value_change",
    value: days(iso),
    revision,
    sync: false,
    priority: "discrete",
  });
}

test("card 42 mounts three date fields with their declarations", () => {
  const runtime = realm();
  raw(runtime, "42 · DatePicker");
  expect(field(runtime, "Due date").props).toEqual({
    focusable: true,
    accessibility: { label: "Due date" },
    date: { arrows: true },
    min: days("0001-01-01"),
    max: days("9999-12-31"),
    value: days("2026-11-17"),
    disabled: false,
    value_change: true,
  });
  expect(field(runtime, "Trip start").props).toMatchObject({
    date: { arrows: false },
    min: days("2026-06-01"),
    max: days("2026-08-31"),
    default_value: days("2026-07-01"),
    value_change: true,
  });
  expect(field(runtime, "Trip start").props).not.toHaveProperty("value");
  expect(field(runtime, "Locked date").props).toMatchObject({
    date: { arrows: true },
    default_value: days("2026-01-01"),
    disabled: true,
    focusable: false,
    value_change: false,
  });
  raw(runtime, "Due: 2026-11-17");
  raw(runtime, "Trip: 2026-07-01");
  expect(runtime.errors).toEqual([]);
});

test("card 42 mounts an 11 pt field and a bounded field with arrows", () => {
  const runtime = realm();
  const small = field(runtime, "Small date");
  expect(small.props).toMatchObject({
    date: { arrows: true },
    value: days("2026-11-17"),
    value_change: true,
  });
  const smallCreate = creates(runtime).find((op) => op.id === small.id);
  expect(smallCreate?.kind.stepper?.style).toMatchObject({ font_size: 11 });
  expect(field(runtime, "Bounded date").props).toMatchObject({
    date: { arrows: true },
    min: days("2026-03-10"),
    max: days("2026-03-20"),
    value: days("2026-03-19"),
    value_change: true,
  });
  raw(runtime, "Small: 2026-11-17");
  raw(runtime, "Bounded: 2026-03-19");
  edit(runtime, field(runtime, "Bounded date").id, "2026-03-20", 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "text",
      id: raw(runtime, "Bounded: 2026-03-19"),
      text: "Bounded: 2026-03-20",
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a native date edit updates its ISO echo in one batch with no request", () => {
  const runtime = realm();
  const due = field(runtime, "Due date").id;
  const before = runtime.batches.length;
  edit(runtime, due, "2026-12-25", 1);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "text",
      id: raw(runtime, "Due: 2026-11-17"),
      text: "Due: 2026-12-25",
    },
  ]);
  edit(runtime, field(runtime, "Trip start").id, "2026-08-31", 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "text",
      id: raw(runtime, "Trip: 2026-07-01"),
      text: "Trip: 2026-08-31",
    },
  ]);
  expect(runtime.batches).toHaveLength(before + 2);
  expect(runtime.errors).toEqual([]);
});

const NONE = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

/** The created node whose accessible label is `label`; the last one when repeated. */
function labelled(runtime: Runtime, label: string): number {
  const op = creates(runtime)
    .filter((create) => {
      const [declaration] = Object.values(create.kind);
      return (
        typeof declaration === "object" &&
        declaration !== null &&
        "accessibility" in declaration &&
        declaration.accessibility?.label === label
      );
    })
    .at(-1);
  if (!op) throw new Error(`Missing node: ${label}`);
  return op.id;
}

test("card 42 mounts an overlay field and an inline calendar with a role grid", () => {
  const runtime = realm();
  // Both arrive in the first commit: nothing is mounted on demand.
  expect(runtime.batches).toHaveLength(1);
  expect(field(runtime, "Meeting").props).toMatchObject({
    value: days("2026-11-20"),
    value_change: true,
  });
  const grid = creates(runtime).find(
    (op) => op.kind.view?.accessibility?.label === "Day",
  );
  expect(grid?.kind.view).toMatchObject({
    accessibility: { role: "grid" },
    focus_group: { columns: 7, activation: "automatic", wrap: false },
  });
  const cells = runtime.batches
    .flatMap((batch) => batch.ops)
    .filter((op) => op.op === "append" && op.parent === grid?.id);
  expect(cells).toHaveLength(42);
  expect(
    creates(runtime).find(
      (op) =>
        op.kind.view?.accessibility?.label === "Tuesday, November 17, 2026" &&
        op.kind.view.accessibility.state?.selected,
    ),
  ).toBeDefined();
  raw(runtime, "Meeting: 2026-11-20");
  raw(runtime, "Day: 2026-11-17");
  expect(runtime.errors).toEqual([]);
});

test("Return opens the meeting calendar and a day click updates the field in one batch and keeps it open", () => {
  const runtime = realm();
  const meeting = field(runtime, "Meeting").id;
  runtime.event({ node: meeting, kind: "focus", priority: "discrete" });
  runtime.event({
    node: meeting,
    kind: "key_down",
    key: "enter",
    modifiers: NONE,
    repeat: false,
    priority: "discrete",
  });
  const layer = creates(runtime).find((op) => op.kind.view?.layer);
  expect(layer).toBeDefined();
  const before = runtime.batches.length;
  runtime.event({
    node: labelled(runtime, "Friday, November 27, 2026"),
    kind: "press",
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(before + 1);
  const ops = runtime.batches.at(-1)?.ops ?? [];
  expect(ops).toContainEqual({
    op: "text",
    id: raw(runtime, "Meeting: 2026-11-20"),
    text: "Meeting: 2026-11-27",
  });
  expect(ops).toContainEqual({
    op: "set_stepper_value",
    id: meeting,
    expected_revision: 0,
    value: days("2026-11-27"),
  });
  // The overlay stays open after a day click, as AppKit's does (CUA-2 R5), and
  // Return then closes it (C3-6); the caption says both.
  expect(ops.filter((op) => op.op === "remove")).toEqual([]);
  runtime.event({
    node: meeting,
    kind: "key_down",
    key: "enter",
    modifiers: NONE,
    repeat: false,
    priority: "discrete",
  });
  expect(
    runtime.batches
      .at(-1)
      ?.ops.filter((op) => op.op === "remove" && op.child === layer?.id),
  ).toHaveLength(1);
  raw(
    runtime,
    "A click opens the calendar and Return opens or closes it; a day click sets the date and keeps it open; Escape or a click outside closes it.",
  );
  expect(runtime.errors).toEqual([]);
});

test("an arrow in the inline calendar picks the day natively pressed", () => {
  const runtime = realm();
  const before = runtime.batches.length;
  runtime.event({
    node: labelled(runtime, "Tuesday, November 24, 2026"),
    kind: "press",
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "text",
    id: raw(runtime, "Day: 2026-11-17"),
    text: "Day: 2026-11-24",
  });
  expect(runtime.errors).toEqual([]);
});
