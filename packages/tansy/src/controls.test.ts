import { readFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive.
const source = `import React from 'react';
import {createRoot, ActivityIndicator, Checkbox, Switch, Text} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const label = (text) => text === undefined ? undefined : h(Text, null, text);
globalThis.api = {
  indicator(props) { root.render(h(ActivityIndicator, props)) },
  checkbox(props, text) { root.render(h(Checkbox, props, label(text))) },
  switch(props, text) { root.render(h(Switch, props, label(text))) },
};`;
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
  define: hostDefines(false),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing test bundle");

type Props = Record<string, unknown>;
interface Api {
  indicator(props: Props): void;
  checkbox(props: Props, text?: string): void;
  switch(props: Props, text?: string): void;
}

function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  const host: Host = {
    startup: { version: PROTOCOL_VERSION, roots: [0] },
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
    __tansy: host,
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
    batches,
    errors,
    render(kind: keyof Api, props: Props, text?: string) {
      api[kind](props, text);
      drain();
    },
    press(node: number) {
      receivers?.event({ node, kind: "press", priority: "discrete" });
      drain();
    },
  };
}

/** The props of every node the first batch creates, by id. */
function created(batch: Batch | undefined) {
  const nodes = new Map<number, Props>();
  for (const op of batch?.ops ?? [])
    if (op.op === "create") {
      const kind = Object.values(op.kind)[0];
      nodes.set(op.id, typeof kind === "object" ? kind : {});
    }
  return nodes;
}

/** The id of the one created node whose props satisfy `match`. */
function find(batch: Batch | undefined, match: (props: Props) => boolean) {
  const ids = [...created(batch)].filter(([, props]) => match(props));
  if (ids.length !== 1) throw new Error(`expected one match, got ${ids}`);
  const [entry] = ids;
  if (!entry) throw new Error("no match");
  return entry[0];
}

const role = (name: string) => (props: Props) =>
  (props.accessibility as { role?: string } | undefined)?.role === name;
const width = (points: number) => (props: Props) =>
  JSON.stringify((props.style as { width?: unknown } | undefined)?.width) ===
  JSON.stringify({ points });

const BLUE = [37, 99, 235, 255];
const WHITE = [255, 255, 255, 255];
const BORDER = [140, 144, 150, 255];
const GREY = [201, 204, 209, 255];

test("Checkbox declares its role and state on a focusable pressable row", () => {
  const runtime = realm();
  runtime.render(
    "checkbox",
    { value: "mixed", onValueChange() {}, accessibilityHint: "Selects all" },
    "All",
  );
  expect(runtime.batches).toHaveLength(1);
  const [batch] = runtime.batches;
  const row = find(batch, role("checkbox"));
  expect(created(batch).get(row)).toMatchObject({
    press: true,
    focusable: true,
    focus_style: { border_color: BLUE },
    accessibility: {
      role: "checkbox",
      hint: "Selects all",
      state: { checked: "mixed" },
    },
  });
  const box = find(batch, width(16));
  expect(created(batch).get(box)).toMatchObject({
    style: { background: BLUE, border_color: BLUE },
  });
  // Mixed draws an 8x2 bar and no glyph; the label text is the only raw text.
  find(batch, width(8));
  expect(
    batch?.ops.flatMap((op) =>
      op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
    ),
  ).toEqual(["All"]);
});

test("Checkbox presses request the next state and each toggle is one patch batch", () => {
  const runtime = realm();
  const requests: boolean[] = [];
  const props = (value: boolean | "mixed") => ({
    value,
    onValueChange: (next: boolean) => requests.push(next),
  });
  runtime.render("checkbox", props("mixed"));
  const [mount] = runtime.batches;
  const row = find(mount, role("checkbox"));
  const box = find(mount, width(16));
  const dash = find(mount, width(8));
  runtime.press(row);
  expect(requests).toEqual([true]);
  // A press alone changes nothing: the app owns the value.
  expect(runtime.batches).toHaveLength(1);

  runtime.render("checkbox", props(true));
  expect(runtime.batches).toHaveLength(2);
  const checked = runtime.batches[1];
  const mark = find(checked, (props) => "style" in props && !("text" in props));
  const glyph = checked?.ops.find(
    (op) => op.op === "create" && "raw" in op.kind,
  );
  if (glyph?.op !== "create") throw new Error("missing glyph");
  expect(glyph.kind).toEqual({ raw: "✓" });
  expect(checked?.ops).toEqual([
    { op: "remove", parent: box, child: dash },
    { op: "destroy", id: dash },
    {
      op: "create",
      id: mark,
      kind: {
        text: {
          style: {
            color: WHITE,
            font_size: 12,
            font_weight: "bold",
            line_height: 14,
          },
          accessibility: { hidden: true },
        },
      },
    },
    glyph,
    { op: "append", parent: mark, child: glyph.id },
    { op: "append", parent: box, child: mark },
    {
      op: "patch",
      id: row,
      props: {
        accessibility: {
          set: { role: "checkbox", state: { checked: true } },
        },
      },
    },
  ]);
  runtime.press(row);
  expect(requests).toEqual([true, false]);

  runtime.render("checkbox", props(false));
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: box, child: mark },
    { op: "destroy", id: mark },
    {
      op: "patch",
      id: box,
      props: {
        style: {
          set: expect.objectContaining({
            background: WHITE,
            border_color: BORDER,
          }),
        },
      },
    },
    {
      op: "patch",
      id: row,
      props: {
        accessibility: {
          set: { role: "checkbox", state: { checked: false } },
        },
      },
    },
  ]);
  runtime.press(row);
  expect(requests).toEqual([true, false, true]);
  expect(runtime.errors).toEqual([]);
});

test("a disabled Checkbox has no press or focus and declares disabled", () => {
  const runtime = realm();
  const requests: boolean[] = [];
  const onValueChange = (next: boolean) => requests.push(next);
  runtime.render("checkbox", { value: false, onValueChange });
  const row = find(runtime.batches[0], role("checkbox"));
  runtime.render("checkbox", { value: false, onValueChange, disabled: true });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: row,
      props: {
        style: {
          set: expect.objectContaining({ opacity: 0.5, cursor: "default" }),
        },
        focus_style: "reset",
        press: { set: false },
        focusable: { set: false },
        accessibility: {
          set: {
            role: "checkbox",
            state: { disabled: true, checked: false },
          },
        },
      },
    },
  ]);
  // A press queued before the patch applied reaches no handler.
  runtime.press(row);
  expect(requests).toEqual([]);
  const fresh = realm();
  fresh.render("checkbox", { value: true, disabled: true });
  const props = created(fresh.batches[0]).get(
    find(fresh.batches[0], role("checkbox")),
  );
  expect(props).not.toHaveProperty("press");
  expect(props).not.toHaveProperty("focusable");
  expect(props).not.toHaveProperty("focus_style");
});

test("equal Checkbox and Switch props in fresh objects send nothing", () => {
  const runtime = realm();
  const checkbox = () => ({
    value: "mixed",
    color: "#ff0000",
    style: { padding: 2 },
    accessibilityLabel: "All",
    onValueChange() {},
  });
  runtime.render("checkbox", checkbox(), "All");
  runtime.render("checkbox", checkbox(), "All");
  expect(runtime.batches).toHaveLength(1);
  const toggle = () => ({
    value: true,
    trackColor: { true: "#00ff00", false: "#333333" },
    thumbColor: "#eeeeee",
    onValueChange() {},
  });
  runtime.render("switch", toggle(), "Wi-Fi");
  expect(runtime.batches).toHaveLength(2);
  runtime.render("switch", toggle(), "Wi-Fi");
  expect(runtime.batches).toHaveLength(2);
});

test("Switch toggles by patching only the track fill and the thumb margin", () => {
  const runtime = realm();
  const requests: boolean[] = [];
  const props = (value: boolean) => ({
    value,
    onValueChange: (next: boolean) => requests.push(next),
  });
  runtime.render("switch", props(false), "Wi-Fi");
  const [mount] = runtime.batches;
  const row = find(mount, role("switch"));
  const track = find(mount, width(40));
  const thumb = find(mount, width(20));
  const nodes = created(mount);
  expect(nodes.get(row)).toMatchObject({
    press: true,
    focusable: true,
    accessibility: { role: "switch", state: { checked: false } },
  });
  const motion = readFileSync(
    new URL(
      "../../../crates/tansy-gpui/src/tests/switch-motion.txt",
      import.meta.url,
    ),
    "utf8",
  )
    .trim()
    .split(" ");
  expect(nodes.get(thumb)).toMatchObject({
    style: {
      transition_duration: Number(motion[0]),
      transition_easing: motion[1],
      margin: [0, 0, 0, Number(motion[2])],
    },
  });
  expect(nodes.get(track)).toMatchObject({
    style: {
      transition_duration: Number(motion[0]),
      transition_easing: motion[1],
    },
  });
  expect(nodes.get(track)).toMatchObject({
    style: {
      background: GREY,
      transition_duration: 150,
      transition_easing: "ease_out",
    },
  });
  expect(nodes.get(thumb)).toMatchObject({
    style: { background: WHITE, margin: [0, 0, 0, 0] },
  });
  runtime.press(row);
  expect(requests).toEqual([true]);
  expect(runtime.batches).toHaveLength(1);

  runtime.render("switch", props(true), "Wi-Fi");
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: thumb,
      props: {
        style: {
          set: expect.objectContaining({
            margin: [0, 0, 0, 16],
          }),
        },
      },
    },
    {
      op: "patch",
      id: track,
      props: {
        style: { set: expect.objectContaining({ background: BLUE }) },
      },
    },
    {
      op: "patch",
      id: row,
      props: {
        accessibility: { set: { role: "switch", state: { checked: true } } },
      },
    },
  ]);
  const thumbPatch = runtime.batches[1]?.ops.find(
    (op) => op.op === "patch" && op.id === thumb,
  );
  expect(thumbPatch).toMatchObject({
    props: { style: { set: { margin: [0, 0, 0, Number(motion[3])] } } },
  });
  runtime.press(row);
  expect(requests).toEqual([true, false]);
  runtime.render("switch", props(false), "Wi-Fi");
  expect(runtime.batches).toHaveLength(3);
  expect(
    runtime.batches[2]?.ops.map((op) => op.op === "patch" && op.id),
  ).toEqual([thumb, track, row]);
});

test("a disabled Switch has no press or focus and declares disabled", () => {
  const runtime = realm();
  runtime.render("switch", { value: true, disabled: true });
  const nodes = created(runtime.batches[0]);
  const props = nodes.get(find(runtime.batches[0], role("switch")));
  expect(props).toMatchObject({
    style: { opacity: 0.5 },
    accessibility: { state: { checked: true, disabled: true } },
  });
  expect(props).not.toHaveProperty("press");
  expect(props).not.toHaveProperty("focusable");
});

test("labels and hints reach the row; ARIA wins as for every component", () => {
  const runtime = realm();
  runtime.render("switch", {
    value: false,
    accessibilityLabel: "ignored",
    "aria-label": "Bluetooth",
    accessibilityHint: "Turns the radio on",
  });
  expect(
    created(runtime.batches[0]).get(find(runtime.batches[0], role("switch"))),
  ).toMatchObject({
    accessibility: {
      role: "switch",
      label: "Bluetooth",
      hint: "Turns the radio on",
    },
  });
});

test("values TypeScript would reject are developer errors before anything is sent", () => {
  for (const [kind, value] of [
    ["checkbox", "true"],
    ["checkbox", undefined],
    ["switch", "mixed"],
    ["switch", 1],
  ] as const) {
    const runtime = realm();
    runtime.render(kind, { value });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toMatch(/value must be/);
  }
});

test("ActivityIndicator emits one native leaf with size, colour and accessibility", () => {
  for (const [size, diameter] of [
    [undefined, 20],
    ["small", 20],
    ["large", 36],
    [28, 28],
  ] as const) {
    const runtime = realm();
    runtime.render("indicator", {
      size,
      color: "#ff0000",
      accessibilityLabel: "ignored",
      "aria-label": "Loading results",
      accessibilityHint: "Please wait",
      accessibilityState: { busy: true },
      accessibilityRole: "image",
      "aria-hidden": true,
    });
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches).toHaveLength(1);
    expect(runtime.batches[0]?.ops).toEqual([
      {
        op: "create",
        id: 65536,
        kind: {
          activity_indicator: {
            animating: true,
            style: {
              width: { points: diameter },
              height: { points: diameter },
              color: [255, 0, 0, 255],
            },
            accessibility: {
              role: "image",
              label: "Loading results",
              hint: "Please wait",
              hidden: true,
              state: { busy: true },
            },
          },
        },
      },
      { op: "append", parent: 0, child: 65536 },
    ]);
  }
});

test("ActivityIndicator equal props send nothing; stopping and restarting each send one patch", () => {
  const runtime = realm();
  const props = () => ({
    size: "large",
    style: { margin: 4 },
    color: "#00ff00",
  });
  runtime.render("indicator", props());
  runtime.render("indicator", { ...props(), animating: true });
  expect(runtime.batches).toHaveLength(1);
  runtime.render("indicator", { ...props(), animating: false });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: 65536, props: { animating: { set: false } } },
  ]);
  runtime.render("indicator", { ...props(), animating: false });
  expect(runtime.batches).toHaveLength(2);
  runtime.render("indicator", props());
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: 65536, props: { animating: { set: true } } },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("ActivityIndicator has no default label or explicit colour and style overrides its size", () => {
  const runtime = realm();
  runtime.render("indicator", { style: { width: 42, padding: 2 } });
  const props = created(runtime.batches[0]).get(65536);
  expect(props).toMatchObject({
    style: {
      width: { points: 42 },
      height: { points: 20 },
      padding: [2, 2, 2, 2],
    },
  });
  expect(props).not.toHaveProperty("accessibility");
  expect(props?.style).not.toHaveProperty("color");
});

test("ActivityIndicator rejects invalid sizes and animating declarations before sending", () => {
  for (const props of [
    { size: "medium" },
    { size: -1 },
    { size: Number.NaN },
    { size: Number.POSITIVE_INFINITY },
    { animating: "yes" },
  ]) {
    const runtime = realm();
    runtime.render("indicator", props);
    expect(runtime.batches).toEqual([]);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});
