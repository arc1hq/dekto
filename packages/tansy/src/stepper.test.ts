import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build, type Plugin } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { clampStepper } from "./shadow-tree.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in controls.test.ts, so
// these tests see exactly the batches native would receive.
const source = `import React, {useState} from 'react';
import {createRoot, Stepper, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
function Readout({record, initial, accept, ...range}) {
  const [value, setValue] = useState(initial);
  return h(View, null,
    h(Text, null, String(value)),
    h(Stepper, {...range, value, accessibilityLabel: 'Count',
      onValueChange: next => {record(next); if (accept) setValue(next)}}));
}
globalThis.api = {
  stepper(props, mode) {
    root.render(mode === 'unmount' ? null : h(View, {hidden: mode === 'hidden'}, h(Stepper, props)));
  },
  readout(props) { root.render(h(Readout, props)) },
  host(props) { root.render(h('Stepper', props)) },
};`;

async function compile(production: boolean): Promise<string> {
  const result = await build({
    stdin: {
      contents: source,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    // As scripts/bundle.mjs: production bundles are minified, dropping dead warnings.
    minify: production,
    define: hostDefines(production),
    plugins: hostPlugins(),
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const development = await compile(false);

type Props = Record<string, unknown>;
interface Api {
  stepper(props: Props, mode?: string): void;
  readout(props: Props): void;
  host(props: Props): void;
}

function realm(bundle = development) {
  const batches: Batch[] = [];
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
        color_scheme: null,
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
  runInContext(bundle, createContext(globals));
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
  drain();
  const runtime = {
    batches,
    errors,
    warnings,
    render(kind: keyof Api, props: Props, mode?: string) {
      api[kind](props, mode);
      drain();
    },
    event(event: Event) {
      receivers?.event(event);
      drain();
    },
    /** The one stepper the first batch created. */
    id(): number {
      const op = batches[0]?.ops.find(
        (op) => op.op === "create" && "stepper" in op.kind,
      );
      if (op?.op !== "create") throw new Error("Missing stepper");
      return op.id;
    },
    /** A native snapshot on the stepper's value channel. */
    value(value: number, revision: number, sync = false) {
      runtime.event({
        node: runtime.id(),
        kind: "value_change",
        value,
        revision,
        sync,
        priority: "discrete",
      });
    },
    created(): Props {
      const op = batches[0]?.ops.find(
        (op) => op.op === "create" && "stepper" in op.kind,
      );
      if (op?.op !== "create" || !op.kind.stepper)
        throw new Error("Missing stepper");
      return { ...op.kind.stepper };
    },
    requests(): Extract<Op, { op: "set_stepper_value" }>[] {
      return batches
        .flatMap((batch) => batch.ops)
        .filter(
          (op): op is Extract<Op, { op: "set_stepper_value" }> =>
            op.op === "set_stepper_value",
        );
    },
  };
  return runtime;
}

const LABEL = { accessibilityLabel: "Minutes" };

test("Stepper mounts arrows-only with AppKit defaults, no size and one batch", () => {
  const runtime = realm();
  runtime.render("stepper", LABEL);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.created()).toEqual({
    min: 0,
    max: 59,
    step: 1,
    wraps: true,
    autorepeat: true,
    disabled: false,
    value_change: false,
    focusable: true,
    accessibility: { label: "Minutes" },
  });
  expect(runtime.batches[0]?.ops).toContainEqual({
    op: "append",
    parent: 65536,
    child: runtime.id(),
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("Stepper patches only changed fields; equal declarations and callback replacement send nothing", () => {
  const runtime = realm();
  runtime.render("stepper", { ...LABEL, onValueChange() {} });
  runtime.render("stepper", { ...LABEL, onValueChange() {} });
  expect(runtime.batches).toHaveLength(1);
  runtime.render("stepper", {
    ...LABEL,
    minimumValue: 1,
    maximumValue: 99,
    step: 0.5,
    wraps: false,
    autorepeat: false,
    defaultValue: 3,
    style: { width: 30 },
    focusStyle: { borderColor: "#000" },
    accessibilityLabel: "Copies",
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: runtime.id(),
      props: {
        min: { set: 1 },
        max: { set: 99 },
        step: { set: 0.5 },
        default_value: { set: 3 },
        wraps: { set: false },
        autorepeat: { set: false },
        value_change: { set: false },
        style: { set: { width: { points: 30 } } },
        focus_style: { set: { border_color: [0, 0, 0, 255] } },
        accessibility: { set: { label: "Copies" } },
      },
    },
  ]);
  runtime.render("stepper", { ...LABEL, disabled: true, hidden: true });
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: runtime.id(),
      props: {
        min: { set: 0 },
        max: { set: 59 },
        step: { set: 1 },
        default_value: "reset",
        wraps: { set: true },
        autorepeat: { set: true },
        disabled: { set: true },
        style: "reset",
        focus_style: "reset",
        focusable: { set: false },
        hidden: { set: true },
        accessibility: { set: { label: "Minutes" } },
      },
    },
  ]);
  runtime.render("stepper", { ...LABEL, disabled: true, hidden: true });
  expect(runtime.batches).toHaveLength(3);
  runtime.render("stepper", {}, "unmount");
  // The wrapping View's destroy retires the stepper and its value channel.
  expect(runtime.batches[3]?.ops).toEqual([
    { op: "remove", parent: 0, child: 65536 },
    { op: "destroy", id: 65536 },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("uncontrolled Stepper reports native changes, never requests, and ignores later defaults", () => {
  const runtime = realm();
  const calls: number[] = [];
  const props = {
    ...LABEL,
    defaultValue: 30,
    onValueChange: (value: number) => calls.push(value),
  };
  runtime.render("stepper", props);
  expect(runtime.created()).toMatchObject({
    default_value: 30,
    value_change: true,
  });
  expect(runtime.created()).not.toHaveProperty("value");
  runtime.value(31, 1);
  runtime.value(0, 2);
  runtime.render("stepper", { ...props, defaultValue: 10 });
  expect(calls).toEqual([31, 0]);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: runtime.id(),
      props: { default_value: { set: 10 } },
    },
  ]);
  expect(runtime.requests()).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("controlled Stepper reasserts a rejected edit once per observed revision", () => {
  const runtime = realm();
  const calls: number[] = [];
  // No state update: the app rejects every native step.
  const props = {
    ...LABEL,
    value: 5,
    onValueChange: (value: number) => calls.push(value),
  };
  runtime.render("stepper", props);
  expect(runtime.created()).toMatchObject({ value: 5 });
  expect(runtime.created()).not.toHaveProperty("default_value");
  runtime.value(6, 1);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 1,
      value: 5,
    },
  ]);
  // Native latest delivery re-sends revision 1; JS already requested against it.
  runtime.value(6, 1);
  runtime.render("stepper", props);
  expect(runtime.batches).toHaveLength(2);
  // The user stepped again before the request applied: native resyncs revision 2.
  runtime.value(7, 2);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 2,
      value: 5,
    },
  ]);
  runtime.value(7, 2, true);
  expect(runtime.batches).toHaveLength(3);
  // The ack restores the app's value: an echo sends nothing and calls nothing.
  runtime.value(5, 3, true);
  runtime.render("stepper", props);
  expect(calls).toEqual([6, 6, 7]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("sync snapshots never call onValueChange in either mode", () => {
  for (const controlled of [false, true]) {
    const runtime = realm();
    const calls: number[] = [];
    const props = {
      ...LABEL,
      ...(controlled ? { value: 4 } : { defaultValue: 4 }),
      onValueChange: (value: number) => calls.push(value),
    };
    runtime.render("stepper", props);
    runtime.value(4, 1, true);
    expect(calls).toEqual([]);
    runtime.value(5, 2);
    expect(calls).toEqual([5]);
    expect(runtime.batches).toHaveLength(controlled ? 2 : 1);
  }
});

test("an accepted edit commits the readout in one batch with no request", () => {
  const runtime = realm();
  const calls: number[] = [];
  runtime.render("readout", {
    record: (value: number) => calls.push(value),
    initial: 1,
    accept: true,
    minimumValue: 1,
    maximumValue: 99,
  });
  const text = runtime.batches[0]?.ops.find(
    (op) => op.op === "text" || (op.op === "create" && "raw" in op.kind),
  );
  if (text?.op !== "create") throw new Error("Missing readout text");
  runtime.value(2, 1);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: text.id, text: "2" },
  ]);
  runtime.value(3, 2);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "text", id: text.id, text: "3" },
  ]);
  expect(runtime.batches).toHaveLength(3);
  expect(calls).toEqual([2, 3]);
  expect(runtime.errors).toEqual([]);
});

test("a range and value change share one batch: patch first, request after", () => {
  const runtime = realm();
  runtime.render("stepper", { ...LABEL, value: 40 });
  runtime.render("stepper", { ...LABEL, value: 20, maximumValue: 30 });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: runtime.id(), props: { max: { set: 30 } } },
    {
      op: "set_stepper_value",
      id: runtime.id(),
      expected_revision: 0,
      value: 20,
    },
  ]);
  expect(runtime.batches).toHaveLength(2);
});

test("a controlled value clamped to the range is an echo and sends nothing", () => {
  const runtime = realm();
  runtime.render("stepper", { ...LABEL, value: 100, maximumValue: 59 });
  runtime.render("stepper", { ...LABEL, value: 59, maximumValue: 59 });
  runtime.render("stepper", { ...LABEL, value: 1e6, maximumValue: 59 });
  expect(runtime.batches).toHaveLength(1);
});

test("hidden steppers still deliver snapshots; unmount discards them", () => {
  const runtime = realm();
  const calls: number[] = [];
  const props = {
    ...LABEL,
    value: 2,
    onValueChange: (value: number) => calls.push(value),
  };
  runtime.render("stepper", props);
  runtime.render("stepper", props, "hidden");
  runtime.value(3, 1);
  expect(calls).toEqual([3]);
  expect(runtime.requests()).toHaveLength(1);
  runtime.render("stepper", props, "unmount");
  const count = runtime.batches.length;
  runtime.value(9, 3);
  expect(calls).toEqual([3]);
  expect(runtime.batches).toHaveLength(count);
  expect(runtime.errors).toEqual([]);
});

test("invalid numbers, steps, ranges and flags throw TypeError before any batch", () => {
  for (const [props, message] of [
    [{ minimumValue: Number.NaN }, "Stepper numbers must be finite"],
    [{ maximumValue: Infinity }, "Stepper numbers must be finite"],
    [{ defaultValue: 1e20 }, "Stepper numbers must be finite"],
    [{ value: -1e20 }, "Stepper numbers must be finite"],
    [{ value: "3" }, "Stepper numbers must be finite"],
    [{ value: null }, "Stepper numbers must be finite"],
    [{ step: "1" }, "Stepper numbers must be finite"],
    [{ step: 0 }, "Stepper requires positive step"],
    [{ step: -0 }, "Stepper requires positive step"],
    [{ step: -1 }, "Stepper requires positive step"],
    [{ minimumValue: 10, maximumValue: 5 }, "Stepper requires positive step"],
    [{ wraps: "no" }, "Stepper wraps, autorepeat and disabled must be boolean"],
    [
      { autorepeat: 1 },
      "Stepper wraps, autorepeat and disabled must be boolean",
    ],
    [
      { disabled: null },
      "Stepper wraps, autorepeat and disabled must be boolean",
    ],
  ] as const) {
    const runtime = realm();
    runtime.render("stepper", { ...LABEL, ...props });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors.flat())).toContain(message);
  }
  const host = realm();
  host.render("host", { stepper: {}, onPress() {} });
  expect(host.batches).toEqual([]);
  expect(String(host.errors.flat())).toContain(
    "Stepper does not support onPress",
  );
});

test("equal bounds and maximum magnitudes are valid declarations", () => {
  const runtime = realm();
  runtime.render("stepper", {
    ...LABEL,
    minimumValue: -Number.MAX_SAFE_INTEGER,
    maximumValue: Number.MAX_SAFE_INTEGER,
    step: Number.MIN_VALUE,
    defaultValue: -0,
  });
  runtime.render("stepper", {
    ...LABEL,
    minimumValue: 4,
    maximumValue: 4,
    defaultValue: 4,
  });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("development warns once each for a missing label, a conflict and a mode switch", () => {
  const unlabelled = realm();
  unlabelled.render("stepper", {});
  unlabelled.render("stepper", { step: 2 });
  expect(unlabelled.warnings).toEqual([
    ["Stepper: set accessibilityLabel so assistive technology can name it"],
  ]);
  const ariaLabelled = realm();
  ariaLabelled.render("stepper", { "aria-label": "Hours" });
  expect(ariaLabelled.warnings).toEqual([]);

  const conflict = realm();
  conflict.render("stepper", { ...LABEL, value: 4, defaultValue: 0 });
  conflict.render("stepper", { ...LABEL, value: 4, defaultValue: 0 });
  expect(conflict.warnings).toEqual([
    ["Stepper: defaultValue is ignored when value is set"],
  ]);
  expect(conflict.created()).not.toHaveProperty("default_value");
  expect(conflict.batches).toHaveLength(1);

  for (const controlled of [false, true]) {
    const runtime = realm();
    const first = controlled ? { value: 2 } : { defaultValue: 2 };
    const second = controlled ? { defaultValue: 3 } : { value: 3 };
    runtime.render("stepper", { ...LABEL, ...first });
    runtime.render("stepper", { ...LABEL, ...second });
    runtime.render("stepper", { ...LABEL, ...second, step: 2 });
    runtime.value(5, 1);
    expect(runtime.warnings).toEqual([
      [
        "Stepper: switching between value and defaultValue needs a remount (change its key)",
      ],
    ]);
    expect(runtime.requests()).toEqual([]);
    for (const op of runtime.batches.flatMap((batch) => batch.ops))
      if (op.op === "patch") expect(op.props).not.toHaveProperty("value");
  }
});

test("a date-mode host Stepper names DatePicker in each development warning", () => {
  const date = { date: { arrows: true }, min: 0, max: 400 };
  const unlabelled = realm();
  unlabelled.render("host", { stepper: { ...date, default_value: 0 } });
  expect(unlabelled.warnings).toEqual([
    ["DatePicker: set accessibilityLabel so assistive technology can name it"],
  ]);

  // DatePicker never sends both; only a host element used directly conflicts.
  const conflict = realm();
  conflict.render("host", {
    ...LABEL,
    stepper: { ...date, value: 4, default_value: 0 },
  });
  expect(conflict.warnings).toEqual([
    ["DatePicker: defaultValue is ignored when value is set"],
  ]);

  const switched = realm();
  switched.render("host", { ...LABEL, stepper: { ...date, value: 2 } });
  switched.render("host", { ...LABEL, stepper: { ...date, default_value: 3 } });
  expect(switched.warnings).toEqual([
    [
      "DatePicker: switching between value and defaultValue needs a remount (change its key)",
    ],
  ]);

  // The same host element without date mode still says Stepper.
  const numeric = realm();
  numeric.render("host", { stepper: { value: 4, default_value: 0 } });
  expect(numeric.warnings).toEqual([
    ["Stepper: defaultValue is ignored when value is set"],
    ["Stepper: set accessibilityLabel so assistive technology can name it"],
  ]);
});

test("production strips every Stepper warning", async () => {
  const production = await compile(true);
  for (const text of [
    "can name it",
    "defaultValue is ignored",
    "needs a remount",
  ])
    expect(production).not.toContain(text);
  // The date-mode name exists only in the warnings, so it goes with them.
  expect(production).not.toContain("DatePicker");
  const runtime = realm(production);
  runtime.render("stepper", { value: 1, defaultValue: 0 });
  runtime.render("stepper", { defaultValue: 0 });
  expect(runtime.warnings).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const date = realm(production);
  const mode = { date: { arrows: true }, min: 0, max: 400 };
  date.render("host", { stepper: { ...mode, value: 1, default_value: 0 } });
  date.render("host", { stepper: { ...mode, default_value: 0 } });
  expect(date.warnings).toEqual([]);
  expect(date.batches).toHaveLength(1);
});

interface AdjustCase {
  note: string;
  min: number;
  max: number;
  step: number;
  wraps: boolean;
  value: number;
  direction: "increment" | "decrement";
  expected: number;
  changed: boolean;
}

const adjust: { cases: AdjustCase[] } = JSON.parse(
  readFileSync(
    new URL("../../../fixtures/protocol/stepper-adjust.json", import.meta.url),
    "utf8",
  ),
);

test("JS clamping and echo detection agree bit for bit with the core adjust fixture", () => {
  expect(adjust.cases.length).toBeGreaterThan(20);
  for (const testCase of adjust.cases) {
    // Native stores the initial value clamped, with -0 as +0; JS predicts it alike.
    const initial = clampStepper(testCase, testCase.value);
    expect(Object.is(initial, testCase.value + 0), testCase.note).toBe(true);
    expect(
      Object.is(clampStepper(testCase, testCase.expected), testCase.expected),
    ).toBe(true);
    const range = {
      ...LABEL,
      minimumValue: testCase.min,
      maximumValue: testCase.max,
      step: testCase.step,
      wraps: testCase.wraps,
    };
    // An app that rejects the native step reasserts its value exactly when core
    // reports a change, and never for a no-progress step.
    const rejecting = realm();
    rejecting.render("stepper", { ...range, value: testCase.value });
    rejecting.value(testCase.expected, 1);
    expect(rejecting.requests(), testCase.note).toEqual(
      testCase.changed
        ? [
            {
              op: "set_stepper_value",
              id: rejecting.id(),
              expected_revision: 1,
              // The wire carries -0 as 0.
              value: testCase.value + 0,
            },
          ]
        : [],
    );
    // An app that accepts it renders the reported value in the event's commit:
    // always an echo.
    const accepting = realm();
    const accepted: number[] = [];
    accepting.render("readout", {
      ...range,
      record: (value: number) => accepted.push(value),
      initial: testCase.value,
      accept: true,
    });
    accepting.value(testCase.expected, 1);
    expect(accepted).toEqual([testCase.expected]);
    expect(accepting.requests(), testCase.note).toEqual([]);
    expect(rejecting.errors).toEqual([]);
    expect(accepting.errors).toEqual([]);
  }
});

interface ProtocolStep {
  batch: Batch;
  slider_events?: Event[];
}

test("JS requests and reply handling replay the shared stepper protocol fixture", () => {
  const fixture: { steps: ProtocolStep[] } = JSON.parse(
    readFileSync(
      new URL("../../../fixtures/protocol/stepper.json", import.meta.url),
      "utf8",
    ),
  );
  const step = (match: (op: Op) => boolean) => {
    const found = fixture.steps.find(
      (candidate) =>
        candidate.batch.ops.length === 1 &&
        candidate.batch.ops.some(match) &&
        candidate.slider_events !== undefined,
    );
    if (!found) throw new Error("Missing fixture step");
    return found;
  };
  const accepted = step(
    (op) => op.op === "set_stepper_value" && op.value === 7.5,
  );
  const stale = step((op) => op.op === "set_stepper_value" && op.value === 1);
  // The fixture's controlled stepper: value 100 clamps to the default max of 59.
  const runtime = realm();
  const calls: number[] = [];
  const props = {
    ...LABEL,
    wraps: false,
    autorepeat: false,
    onValueChange: (value: number) => calls.push(value),
  };
  runtime.render("stepper", { ...props, value: 100 });
  expect(runtime.batches).toHaveLength(1);
  runtime.render("stepper", { ...props, value: 7.5 });
  const [request] = runtime.requests();
  expect({ ...request, id: 0 }).toEqual({ ...accepted.batch.ops[0], id: 0 });
  // A newer value waits for the reply that reveals the next revision.
  runtime.render("stepper", { ...props, value: 1 });
  expect(runtime.requests()).toHaveLength(1);
  for (const event of accepted.slider_events ?? [])
    runtime.event({ ...event, node: runtime.id() });
  expect(runtime.requests()[1]).toEqual({
    op: "set_stepper_value",
    id: runtime.id(),
    expected_revision: 1,
    value: 1,
  });
  // Core's resync for a stale request carries the live value as a sync snapshot.
  for (const event of stale.slider_events ?? [])
    runtime.event({ ...event, node: runtime.id() });
  expect(calls).toEqual([]);
  expect(runtime.requests()).toHaveLength(2);

  // A range patch's native clamp is a non-sync change: onValueChange sees it.
  const ranged = step((op) => op.op === "patch");
  const uncontrolled = realm();
  const values: number[] = [];
  uncontrolled.render("stepper", {
    ...LABEL,
    onValueChange: (value: number) => values.push(value),
  });
  for (const event of ranged.slider_events ?? [])
    uncontrolled.event({ ...event, node: uncontrolled.id() });
  expect(values).toEqual([3]);
  expect(runtime.errors).toEqual([]);
});

test("golden stepper", () => {
  const runtime = realm();
  runtime.render("stepper", { ...LABEL, value: 5, maximumValue: 9 });
  runtime.render("stepper", { ...LABEL, value: 5, maximumValue: 9 });
  runtime.render("stepper", {
    ...LABEL,
    value: 7,
    maximumValue: 9,
    wraps: false,
    onValueChange() {},
  });
  // The ack the core would post for that request (not stored in the file).
  runtime.value(7, 1, true);
  runtime.render("stepper", { ...LABEL, value: 8, maximumValue: 9 });
  runtime.render("stepper", {}, "unmount");
  expect(runtime.batches).toHaveLength(4);
  const golden = { scenario: "stepper", roots: [0], batches: runtime.batches };
  const path = new URL(
    "../../../fixtures/reconciler/stepper.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  expect(runtime.errors).toEqual([]);
});

/** Bundles the public entry, optionally without the Stepper export. */
async function publicBundle(contents: string, strip: boolean) {
  const omitStepper: Plugin = {
    name: "omit-stepper",
    setup(builder) {
      if (!strip) return;
      builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
        const text = readFileSync(args.path, "utf8");
        const stripped = text.replace(
          /\n {2}Stepper,\n {2}type StepperProps,/,
          "",
        );
        if (stripped === text) throw new Error("Stepper export not found");
        return { contents: stripped, loader: "ts" };
      });
    },
  };
  const result = await build({
    stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
    bundle: true,
    write: false,
    format: "esm",
    platform: "neutral",
    minify: true,
    define: hostDefines(true),
    plugins: [...hostPlugins(), omitStepper],
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing production bundle");
  return code;
}

test("the Stepper component adds at most 1,500 B gzip and is dropped when unused", async () => {
  const full = await publicBundle("export * from './index.ts'", false);
  const baseline = await publicBundle("export * from './index.ts'", true);
  const added = gzipSync(full).length - gzipSync(baseline).length;
  console.log(
    `Stepper public entry gzip: full=${gzipSync(full).length}, without=${gzipSync(baseline).length}, added=${added}`,
  );
  expect(added).toBeGreaterThan(0);
  expect(added).toBeLessThanOrEqual(1500);
  const message = "Stepper requires positive step";
  expect(full).toContain(message);
  expect(baseline).not.toContain(message);
  const unused = await publicBundle(
    "export { View, render } from './index.ts'",
    false,
  );
  expect(unused).not.toContain(message);
});
