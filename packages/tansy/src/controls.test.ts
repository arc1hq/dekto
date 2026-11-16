import { readFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "./host.js";
import {
  type Batch,
  type Event,
  type EnvironmentSnapshot,
  type MenuItem,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { snapSlider } from "./shadow-tree.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive.
const source = `import React, {Activity, useState} from 'react';
import {createRoot, ActivityIndicator, Button, Checkbox, ProgressBar, Slider, Switch, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const label = (text) => text === undefined ? undefined : h(Text, null, text);
function ControlledSliderState({record}) {
  const [value, setValue] = useState(0);
  return h(Slider, {value, maximumValue: 100,
    onValueChange: value => {record(value); setValue(Math.min(value, 50))},
    onSlidingComplete: value => record(['end', value])});
}
function SliderState({record}) {
  const [value, setValue] = useState(0);
  return h(View, null, h(Slider, {onValueChange: setValue, onSlidingStart: () => record('start'), onSlidingComplete: value => {record(value); setValue(value + 1)}}), h(Text, null, String(value)));
}
globalThis.api = {
  controlledSliderState(props) {root.render(h(ControlledSliderState, props))},
  sliderState(props) {root.render(h(SliderState, props))},
  slider(props, mode) { root.render(mode === "unmount" ? null : h(View, {hidden: mode === "hidden"}, h(Activity, {mode: mode === "activity" ? "hidden" : "visible"}, h(Slider, props)))) },
  indicator(props) { root.render(h(ActivityIndicator, props)) },
  button(props) { root.render(h(Button, props)) },
  progress(props) { root.render(h(ProgressBar, props)) },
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
  slider(props: Props, mode?: string): void;
  sliderState(props: Props): void;
  controlledSliderState(props: Props): void;
  indicator(props: Props): void;
  button(props: Props): void;
  progress(props: Props): void;
  checkbox(props: Props, text?: string): void;
  switch(props: Props, text?: string): void;
}

function realm(
  bundle = script,
  now: () => number = () => 0,
  services: Partial<ServiceHost> = {},
) {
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
  let environment = host.startup.environment;
  let environmentListener:
    | ((snapshot: EnvironmentSnapshot) => void)
    | undefined;
  const environmentHost = {
    ...host,
    getEnvironment: () => environment,
    listenEnvironment(listener: (snapshot: EnvironmentSnapshot) => void) {
      environmentListener = listener;
    },
    ...services,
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
  return {
    batches,
    drain,
    rowCalls: () => globals.galleryRowCalls,
    environment(snapshot: EnvironmentSnapshot) {
      environment = snapshot;
      environmentListener?.(snapshot);
      drain();
    },
    errors,
    warnings,
    render(kind: keyof Api, props: Props, text?: string) {
      api[kind](props, text);
      drain();
    },
    event(event: Event) {
      receivers?.event(event);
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

const BLUE = [0, 122, 255, 255];
const WHITE = [255, 255, 255, 255];
const BORDER = [140, 144, 150, 255];
const GREY = [201, 204, 209, 255];

test("the JS accent equals the native Slider default fill colour", () => {
  const controls = readFileSync(
    new URL("./controls.ts", import.meta.url),
    "utf8",
  );
  const slider = readFileSync(
    new URL("../../../crates/tansy-core/src/slider.rs", import.meta.url),
    "utf8",
  );
  const accent = /const ACCENT = "(#[\da-f]{6})";/i.exec(controls)?.[1];
  const nativeFill =
    /pub const DEFAULT_FILL_COLOR: crate::Color = crate::Color\s*\{\s*r:\s*(\d+),\s*g:\s*(\d+),\s*b:\s*(\d+),\s*a:\s*(\d+),\s*\}/.exec(
      slider,
    );
  if (accent === undefined || nativeFill === null)
    throw new Error("Missing JS accent or native Slider default fill constant");
  const channels = nativeFill.slice(1).map(Number);
  expect(channels).toEqual(BLUE);
  expect(accent.toUpperCase()).toBe(
    `#${channels
      .slice(0, 3)
      .map((channel) => channel.toString(16).padStart(2, "0"))
      .join("")}`.toUpperCase(),
  );
});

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

function sliderId(runtime: ReturnType<typeof realm>): number {
  const op = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "slider" in op.kind,
  );
  if (op?.op !== "create") throw new Error("Missing slider");
  return op.id;
}

function slide(
  runtime: ReturnType<typeof realm>,
  kind: "slide_start" | "slide_end",
) {
  runtime.event({ node: sliderId(runtime), kind, priority: "discrete" });
}

function valueChange(
  runtime: ReturnType<typeof realm>,
  value: number,
  revision = 1,
  sync = false,
) {
  runtime.event({
    node: sliderId(runtime),
    kind: "value_change",
    value,
    revision,
    sync,
    priority: "discrete",
  });
}

test("Slider defaults, style precedence, colours and focus declarations", () => {
  const runtime = realm();
  runtime.render("slider", {});
  expect(created(runtime.batches[0]).get(sliderId(runtime))).toEqual({
    min: 0,
    max: 1,
    step: 0,
    default_value: 0,
    disabled: false,
    value_change: false,
    slide: false,
    focusable: true,
    style: { height: { points: 20 } },
  });
  runtime.render("slider", {
    minimumValue: 10,
    maximumValue: 100,
    defaultValue: 32,
    step: 5,
    disabled: true,
    focusable: true,
    style: { height: 30 },
    minimumTrackTintColor: "#ff0000",
    maximumTrackTintColor: "#00ff00",
    thumbTintColor: "#ffffff",
    focusStyle: { borderColor: "#000" },
    accessibilityLabel: "ignored",
    "aria-label": "Volume",
    onFocus() {},
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: sliderId(runtime),
      props: {
        min: { set: 10 },
        max: { set: 100 },
        default_value: { set: 32 },
        step: { set: 5 },
        disabled: { set: true },
        fill_color: { set: [255, 0, 0, 255] },
        track_color: { set: [0, 255, 0, 255] },
        thumb_color: { set: WHITE },
        focusable: { set: false },
        style: { set: { height: { points: 30 } } },
        focus_style: { set: { border_color: [0, 0, 0, 255] } },
        accessibility: { set: { label: "Volume" } },
      },
    },
  ]);
  const fresh = realm();
  fresh.render("slider", { disabled: true });
  expect(created(fresh.batches[0]).get(sliderId(fresh))).toMatchObject({
    focusable: false,
  });
  expect(runtime.errors).toEqual([]);
});

test("Slider subscriptions follow callbacks and equal declarations send nothing", () => {
  const runtime = realm();
  runtime.render("slider", {});
  runtime.render("slider", { onValueChange() {} });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: sliderId(runtime),
      props: { value_change: { set: true } },
    },
  ]);
  runtime.render("slider", { onSlidingComplete() {} });
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: sliderId(runtime), props: { slide: { set: true } } },
  ]);
  runtime.render("slider", { onSlidingStart() {} });
  expect(runtime.batches).toHaveLength(3);
  runtime.render("slider", {});
  expect(runtime.batches[3]?.ops).toEqual([
    {
      op: "patch",
      id: sliderId(runtime),
      props: { value_change: { set: false }, slide: { set: false } },
    },
  ]);
});

test("Slider callbacks use snapped initial state and latest native snapshots in ordered sequences", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.render("slider", {
    maximumValue: 10,
    step: 3,
    defaultValue: 10,
    onSlidingStart: (value: number) => calls.push(["start", value]),
    onValueChange: (value: number) => calls.push(["value", value]),
    onSlidingComplete: (value: number) => calls.push(["complete", value]),
  });
  slide(runtime, "slide_start");
  // Native latest delivery has coalesced intermediate moves before JS runs.
  valueChange(runtime, 3, 7);
  valueChange(runtime, 6, 10);
  slide(runtime, "slide_end");
  slide(runtime, "slide_end");
  valueChange(runtime, 9, 11); // keyboard/a11y change, no slide
  slide(runtime, "slide_start");
  slide(runtime, "slide_end");
  expect(calls).toEqual([
    ["start", 9],
    ["value", 3],
    ["value", 6],
    ["complete", 6],
    ["value", 9],
    ["start", 9],
    ["complete", 9],
  ]);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("hidden Slider snapshots still call onValueChange; slide events are discarded", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const props = {
    onValueChange: (value: number) => calls.push(value),
    onSlidingStart: () => calls.push("start"),
    onSlidingComplete: (value: number) => calls.push(["end", value]),
  };
  runtime.render("slider", props);
  runtime.render("slider", props, "hidden");
  valueChange(runtime, 0.8);
  slide(runtime, "slide_start");
  slide(runtime, "slide_end");
  expect(calls).toEqual([0.8]);
  runtime.render("slider", props);
  slide(runtime, "slide_start");
  slide(runtime, "slide_end");
  expect(calls).toEqual([0.8, "start", ["end", 0.8]]);
});

test("hiding an active slider pairs completion once; unmount discards all queued events", () => {
  for (const hideSelf of [false, true]) {
    const runtime = realm();
    const calls: unknown[] = [];
    const props = {
      onSlidingStart: (value: number) => calls.push(["start", value]),
      onSlidingComplete: (value: number) => calls.push(["end", value]),
    };
    runtime.render("slider", props);
    slide(runtime, "slide_start");
    valueChange(runtime, 0.7);
    runtime.render(
      "slider",
      { ...props, hidden: hideSelf },
      hideSelf ? undefined : "hidden",
    );
    runtime.render(
      "slider",
      { ...props, hidden: hideSelf },
      hideSelf ? undefined : "hidden",
    );
    slide(runtime, "slide_end");
    expect(calls).toEqual([
      ["start", 0],
      ["end", 0.7],
    ]);
    runtime.render("slider", props);
    slide(runtime, "slide_start");
    runtime.render("slider", {}, "unmount");
    valueChange(runtime, 0.9);
    slide(runtime, "slide_end");
    expect(calls).toEqual([
      ["start", 0],
      ["end", 0.7],
      ["start", 0.7],
    ]);
    expect(runtime.errors).toEqual([]);
  }
});

test("Slider completion survives callback subscription removal during a gesture", () => {
  const runtime = realm();
  const completed: number[] = [];
  runtime.render("slider", {
    onSlidingComplete: (value: number) => completed.push(value),
  });
  slide(runtime, "slide_start");
  valueChange(runtime, 0.6);
  runtime.render("slider", {});
  slide(runtime, "slide_end");
  expect(completed).toEqual([0.6]);
});

test("Slider validates unsafe numbers, ranges and colours before sending", () => {
  for (const props of [
    { minimumValue: NaN },
    { maximumValue: Infinity },
    { defaultValue: 1e20 },
    { value: NaN },
    { value: Infinity },
    { value: "0.5" },
    { value: 1e20 },
    { step: -1 },
    { minimumValue: 2 },
    { disabled: "yes" },
    { thumbTintColor: "invalid" },
  ]) {
    const runtime = realm();
    runtime.render("slider", props);
    expect(runtime.batches).toEqual([]);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});

test("Activity hiding synthesizes completion outside the React commit and snapshots still arrive", () => {
  const runtime = realm();
  const completed: number[] = [];
  const props = { onSlidingComplete: (value: number) => completed.push(value) };
  runtime.render("slider", props);
  slide(runtime, "slide_start");
  valueChange(runtime, 0.4);
  runtime.render("slider", props, "activity");
  expect(completed).toEqual([0.4]);
  valueChange(runtime, 0.8, 2);
  slide(runtime, "slide_end");
  runtime.render("slider", props);
  slide(runtime, "slide_start");
  slide(runtime, "slide_end");
  expect(completed).toEqual([0.4, 0.8]);
  expect(runtime.errors).toEqual([]);
});

test("Slider native callbacks can update React state synchronously in one commit", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.render("sliderState", {
    record: (value: unknown) => calls.push(value),
  });
  slide(runtime, "slide_start");
  valueChange(runtime, 0.6);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "text", id: 65539, text: "0.6" },
  ]);
  slide(runtime, "slide_end");
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "text", id: 65539, text: "1.6" },
  ]);
  expect(calls).toEqual(["start", 0.6]);
  expect(runtime.errors).toEqual([]);
});

test("Slider uses a replacement completion handler for the current gesture", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.render("slider", {
    onSlidingStart() {},
    onSlidingComplete: () => calls.push("old"),
  });
  slide(runtime, "slide_start");
  runtime.render("slider", {
    onSlidingStart() {},
    onSlidingComplete: () => calls.push("new"),
  });
  slide(runtime, "slide_end");
  expect(calls).toEqual(["new"]);
});

test("Slider initialization matches native clamping, snapping and decimal endpoints", () => {
  for (const { props, expected } of [
    {
      props: { minimumValue: -5, maximumValue: 5, step: 2, defaultValue: -4 },
      expected: -3,
    },
    {
      props: { maximumValue: 0.3, step: 0.1, defaultValue: 0.3 },
      expected: 0.3,
    },
    {
      props: { minimumValue: 4, maximumValue: 4, defaultValue: 99 },
      expected: 4,
    },
    { props: { defaultValue: -5 }, expected: 0 },
    { props: { defaultValue: 99 }, expected: 1 },
    { props: { step: Number.MIN_VALUE, defaultValue: 0.5 }, expected: 0.5 },
    { props: { minimumValue: 0.2 }, expected: 0.2 },
  ]) {
    const runtime = realm();
    const values: number[] = [];
    const callbacks = { onSlidingStart: (value: number) => values.push(value) };
    runtime.render("slider", { ...props, ...callbacks });
    // A later defaultValue declaration never reinitializes the retained snapshot.
    runtime.render("slider", { ...props, ...callbacks, defaultValue: 0 });
    slide(runtime, "slide_start");
    expect(values).toEqual([expected]);
    expect(runtime.errors).toEqual([]);
  }
});

test("hide completion permits React updates after the hiding commit", () => {
  const runtime = realm();
  const completed: number[] = [];
  const props = {
    onSlidingComplete: (value: number) => {
      completed.push(value);
      runtime.render("slider", { disabled: true }, "hidden");
    },
  };
  runtime.render("slider", props);
  slide(runtime, "slide_start");
  valueChange(runtime, 0.5);
  runtime.render("slider", props, "hidden");
  expect(completed).toEqual([0.5]);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: sliderId(runtime),
      props: {
        disabled: { set: true },
        value_change: { set: false },
        slide: { set: false },
        focusable: { set: false },
      },
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("shared native snapping fixture also governs initialization and controlled comparisons", () => {
  const fixture: {
    cases: {
      min: number;
      max: number;
      step: number;
      value: number;
      expected: number;
    }[];
  } = JSON.parse(
    readFileSync(
      new URL(
        "../../../fixtures/protocol/slider-snapping.json",
        import.meta.url,
      ),
      "utf8",
    ),
  );
  for (const testCase of fixture.cases) {
    expect(snapSlider(testCase, testCase.value)).toBe(testCase.expected);
    const runtime = realm();
    const props = {
      minimumValue: testCase.min,
      maximumValue: testCase.max,
      step: testCase.step,
      value: testCase.value,
      onSlidingStart: (value: number) => observed.push(value),
    };
    const observed: number[] = [];
    runtime.render("slider", props);
    slide(runtime, "slide_start");
    expect(observed).toEqual([testCase.expected]);
    valueChange(runtime, testCase.expected, 1);
    runtime.render("slider", props);
    expect(runtime.batches).toHaveLength(1);
    expect(runtime.errors).toEqual([]);
  }
});

test("controlled Slider creates with value alone and reasserts rejected changes once per revision", () => {
  const runtime = realm();
  // No callback subscription: controlled native snapshots must still reconcile.
  const props = { value: 0.25 };
  runtime.render("slider", props);
  expect(created(runtime.batches[0]).get(sliderId(runtime))).toMatchObject({
    value: 0.25,
    value_change: false,
  });
  expect(created(runtime.batches[0]).get(sliderId(runtime))).not.toHaveProperty(
    "default_value",
  );
  valueChange(runtime, 0.75, 4);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 4,
      value: 0.25,
    },
  ]);
  runtime.render("slider", { value: 0.5 });
  valueChange(runtime, 0.75, 4, true);
  expect(runtime.batches).toHaveLength(2);
  // Ack for the first request reveals the revision needed to honour the newer prop.
  valueChange(runtime, 0.25, 5, true);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 5,
      value: 0.5,
    },
  ]);
  valueChange(runtime, 0.5, 6, true);
  runtime.render("slider", { value: 0.5 });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("controlled transforms use resync revisions during drag and honour the final value after slide end", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.render("controlledSliderState", {
    record: (value: unknown) => calls.push(value),
  });
  slide(runtime, "slide_start");
  valueChange(runtime, 80, 1);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 1,
      value: 50,
    },
  ]);
  // Native already moved to 90/revision 2 before that request applied: stale,
  // no yank. Its resync triggers a request against the newly observed revision.
  valueChange(runtime, 90, 2, true);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 2,
      value: 50,
    },
  ]);
  valueChange(runtime, 95, 3);
  expect(runtime.batches[3]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 3,
      value: 50,
    },
  ]);
  slide(runtime, "slide_end");
  valueChange(runtime, 50, 4, true);
  expect(calls).toEqual([80, 95, ["end", 95]]);
  expect(runtime.batches).toHaveLength(4);
  expect(runtime.errors).toEqual([]);
});

test("sync snapshots never call callbacks in either mode; controlled snapped echoes send nothing", () => {
  for (const controlled of [false, true]) {
    const runtime = realm();
    const calls: number[] = [];
    const props = {
      maximumValue: 10,
      step: 3,
      ...(controlled ? { value: 10 } : { defaultValue: 10 }),
      onValueChange: (value: number) => calls.push(value),
    };
    runtime.render("slider", props);
    valueChange(runtime, 9, 1, true);
    runtime.render("slider", props);
    expect(calls).toEqual([]);
    expect(runtime.batches).toHaveLength(1);
    valueChange(runtime, 9, 2);
    expect(calls).toEqual([9]);
    expect(runtime.batches).toHaveLength(1);
  }
});

test("mode switches warn once and never patch value or control an uncontrolled slider", () => {
  for (const controlled of [false, true]) {
    const runtime = realm();
    runtime.render(
      "slider",
      controlled ? { value: 0.2 } : { defaultValue: 0.2 },
    );
    runtime.render(
      "slider",
      controlled ? { defaultValue: 0.3 } : { value: 0.3 },
    );
    runtime.render(
      "slider",
      controlled ? { defaultValue: 0.4 } : { value: 0.4 },
    );
    valueChange(runtime, 0.7, 1);
    expect(runtime.warnings).toHaveLength(1);
    expect(
      runtime.batches
        .flatMap((batch) => batch.ops)
        .filter((op) => op.op === "set_slider_value"),
    ).toEqual([]);
    for (const op of runtime.batches.flatMap((batch) => batch.ops))
      if (op.op === "patch") expect(op.props).not.toHaveProperty("value");
    expect(runtime.errors).toEqual([]);
  }
});

test("conflicting untyped values warn once, prefer value, and never send a conflicting declaration", () => {
  const runtime = realm();
  runtime.render("slider", { value: 0.4, defaultValue: 0 });
  runtime.render("slider", { value: 0.4, defaultValue: 0 });
  expect(runtime.warnings).toHaveLength(1);
  expect(created(runtime.batches[0]).get(sliderId(runtime))).not.toHaveProperty(
    "default_value",
  );
  expect(runtime.batches).toHaveLength(1);
});

test("unmount discards controlled snapshots and pending reconciliation", () => {
  const runtime = realm();
  const calls: number[] = [];
  runtime.render("slider", {
    value: 0.2,
    onValueChange: (value: number) => calls.push(value),
  });
  valueChange(runtime, 0.6, 1);
  runtime.render("slider", {}, "unmount");
  const count = runtime.batches.length;
  valueChange(runtime, 0.2, 2, true);
  valueChange(runtime, 0.9, 3);
  expect(runtime.batches).toHaveLength(count);
  expect(calls).toEqual([0.6]);
  expect(runtime.errors).toEqual([]);
});

test("a pinned value is restored by the reply and subsequent slides observe it", () => {
  const runtime = realm();
  const starts: number[] = [];
  const props = {
    value: 0.2,
    onSlidingStart: (value: number) => starts.push(value),
    onValueChange() {},
  };
  runtime.render("slider", props);
  valueChange(runtime, 0.8, 1);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 1,
      value: 0.2,
    },
  ]);
  valueChange(runtime, 0.2, 2, true);
  slide(runtime, "slide_start");
  slide(runtime, "slide_end");
  expect(starts).toEqual([0.2]);
  expect(runtime.batches).toHaveLength(2);
});

test("controlled prop and style changes share one commit batch using the observed revision", () => {
  const runtime = realm();
  runtime.render("slider", { value: 0.2 });
  runtime.render("slider", { value: 0.6, style: { width: 220 } });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: sliderId(runtime),
      props: {
        style: { set: { height: { points: 20 }, width: { points: 220 } } },
      },
    },
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 0,
      value: 0.6,
    },
  ]);
  runtime.render("slider", { value: 0.9, style: { width: 220 } });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("range changes compare with new snapping and reconcile through a native range resync", () => {
  const runtime = realm();
  const calls: number[] = [];
  runtime.render("slider", {
    value: 0.9,
    onValueChange: (value: number) => calls.push(value),
  });
  runtime.render("slider", {
    value: 0.9,
    maximumValue: 0.5,
    onValueChange: (value: number) => calls.push(value),
  });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: sliderId(runtime), props: { max: { set: 0.5 } } },
    {
      op: "set_slider_value",
      id: sliderId(runtime),
      expected_revision: 0,
      value: 0.9,
    },
  ]);
  // The range patch advanced native to revision 1 before the request applied.
  valueChange(runtime, 0.5, 1, true);
  valueChange(runtime, 0.5, 1);
  expect(calls).toEqual([0.5]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

const TRACK = [217, 220, 225, 255];

/** The track and fill of the one ProgressBar the first batch creates. */
function progressNodes(runtime: ReturnType<typeof realm>) {
  const nodes = created(runtime.batches[0]);
  const track = find(runtime.batches[0], role("progressbar"));
  const fill = find(
    runtime.batches[0],
    (props) =>
      (props.accessibility as { hidden?: boolean } | undefined)?.hidden ===
        true && props !== nodes.get(track),
  );
  return {
    track: nodes.get(track),
    fill: nodes.get(fill),
    ids: { track, fill },
  };
}

test("ProgressBar is a progressbar track with a numeric value over a hidden fill", () => {
  const runtime = realm();
  runtime.render("progress", { value: 0.4, accessibilityLabel: "Uploading" });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.batches[0]?.ops).toEqual([
    {
      op: "create",
      id: 65536,
      kind: {
        view: {
          style: {
            width: { points: 160 },
            height: { points: 4 },
            border_radius: 2,
            background: TRACK,
          },
          accessibility: {
            role: "progressbar",
            label: "Uploading",
            value: { now: 0.4, min: 0, max: 1 },
          },
        },
      },
    },
    {
      op: "create",
      id: 65537,
      kind: {
        view: {
          style: {
            width: { percent: 40 },
            height: { percent: 100 },
            shrink: 0,
            border_radius: 2,
            background: BLUE,
          },
          accessibility: { hidden: true },
        },
      },
    },
    { op: "append", parent: 65536, child: 65537 },
    { op: "append", parent: 0, child: 65536 },
  ]);
});

test("ProgressBar clamps finite values to 0..1 and its fill matches the value", () => {
  for (const [value, now, percent] of [
    [0, 0, 0],
    [0.4, 0.4, 40],
    [1, 1, 100],
    [-1, 0, 0],
    [-0, 0, 0],
    [1.0000001, 1, 100],
    [2, 1, 100],
    [Number.MAX_VALUE, 1, 100],
    [-Number.MAX_VALUE, 0, 0],
    // Its percentage prints in exponent form ("5e-7%"), which the fill still carries.
    [5e-9, 5e-9, 5e-9 * 100],
    [1e-6, 1e-6, 1e-6 * 100],
  ] as const) {
    const runtime = realm();
    runtime.render("progress", { value });
    expect(runtime.errors).toEqual([]);
    const { track, fill } = progressNodes(runtime);
    expect(track?.accessibility).toEqual({
      role: "progressbar",
      value: { now, min: 0, max: 1 },
    });
    expect(fill?.style).toMatchObject({ width: { percent } });
  }
});

test("ProgressBar canonicalizes -0 before anything reaches the wire", async () => {
  const { ProgressBar } = await import("./controls.js");
  const element = ProgressBar({ value: -0 }) as {
    props: { accessibilityValue: { now: number } };
  };
  expect(Object.is(element.props.accessibilityValue.now, 0)).toBe(true);
});

test("ProgressBar rejects NaN, infinities and non-numbers before sending", () => {
  for (const value of [
    Number.NaN,
    Number.POSITIVE_INFINITY,
    Number.NEGATIVE_INFINITY,
    "0.5",
    undefined,
    null,
    true,
    {},
  ]) {
    const runtime = realm();
    runtime.render("progress", { value });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toMatch(
      /TypeError: ProgressBar value must be a finite number/,
    );
  }
});

test("ProgressBar sizes, colours and their precedence over style", () => {
  const runtime = realm();
  runtime.render("progress", {
    value: 0.25,
    color: "#ff0000",
    style: { width: 240, height: 6, backgroundColor: "#00ff00", margin: 2 },
  });
  const { track, fill } = progressNodes(runtime);
  expect(track?.style).toEqual({
    width: { points: 240 },
    height: { points: 6 },
    border_radius: 2,
    margin: [2, 2, 2, 2],
    background: [0, 255, 0, 255],
  });
  expect(fill?.style).toMatchObject({
    width: { percent: 25 },
    background: [255, 0, 0, 255],
  });
  const explicit = realm();
  explicit.render("progress", {
    value: 0.25,
    trackColor: "#0000ff",
    style: { backgroundColor: "#00ff00" },
  });
  expect(progressNodes(explicit).track?.style).toMatchObject({
    background: [0, 0, 255, 255],
  });
});

test("ProgressBar rejects invalid colours before sending", () => {
  for (const props of [
    { value: 0.5, color: "blue" },
    { value: 0.5, trackColor: "#12" },
  ]) {
    const runtime = realm();
    runtime.render("progress", props);
    expect(runtime.batches).toEqual([]);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});

test("ProgressBar hidden, aliases and tooltip reach the track only", () => {
  const runtime = realm();
  runtime.render("progress", {
    value: 0.5,
    hidden: true,
    accessibilityLabel: "ignored",
    "aria-label": "Copying",
    accessibilityHint: "Copies 3 files",
    tooltip: "Half done",
    accessibilityElementsHidden: false,
    "aria-hidden": true,
  });
  const { track, fill } = progressNodes(runtime);
  expect(track).toMatchObject({
    hidden: true,
    accessibility: {
      role: "progressbar",
      label: "Copying",
      hint: "Copies 3 files",
      tooltip: "Half done",
      hidden: true,
      value: { now: 0.5, min: 0, max: 1 },
    },
  });
  expect(fill).not.toHaveProperty("hidden");
  expect(fill?.accessibility).toEqual({ hidden: true });
});

test("ProgressBar ignores untyped press, focus, children, role and value overrides", () => {
  const runtime = realm();
  runtime.render("progress", {
    value: 0.5,
    onPress: () => {},
    focusable: true,
    children: "text",
    accessibilityRole: "button",
    accessibilityValue: { text: "lie" },
    accessibilityState: { disabled: true },
  });
  expect(runtime.errors).toEqual([]);
  const nodes = created(runtime.batches[0]);
  expect(nodes.size).toBe(2);
  const { track } = progressNodes(runtime);
  expect(track).not.toHaveProperty("press");
  expect(track).not.toHaveProperty("focusable");
  expect(track?.accessibility).toEqual({
    role: "progressbar",
    value: { now: 0.5, min: 0, max: 1 },
  });
});

test("ProgressBar updates are one batch per commit and equal rerenders send nothing", () => {
  const runtime = realm();
  const props = () => ({
    value: 0.4,
    style: { width: 200 },
    color: "#ff0000",
    accessibilityLabel: "Uploading",
  });
  runtime.render("progress", props());
  runtime.render("progress", props());
  expect(runtime.batches).toHaveLength(1);
  const { ids } = progressNodes(runtime);
  runtime.render("progress", { ...props(), value: 0.6 });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: ids.fill,
      props: {
        style: {
          set: {
            width: { percent: 60 },
            height: { percent: 100 },
            shrink: 0,
            border_radius: 2,
            background: [255, 0, 0, 255],
          },
        },
      },
    },
    {
      op: "patch",
      id: ids.track,
      props: {
        accessibility: {
          set: {
            role: "progressbar",
            label: "Uploading",
            value: { now: 0.6, min: 0, max: 1 },
          },
        },
      },
    },
  ]);
  // Both clamp to the same full bar, so the canonical declarations are equal.
  runtime.render("progress", { ...props(), value: 1 });
  runtime.render("progress", { ...props(), value: 1.0000001 });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("Button creates one focusable Pressable with one white Text and native overlays", () => {
  const runtime = realm();
  runtime.render("button", { title: "Save", onPress() {} });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const batch = runtime.batches[0];
  const button = find(batch, role("button"));
  expect(created(batch).get(button)).toMatchObject({
    press: true,
    focusable: true,
    style: {
      background: BLUE,
      border_radius: 6,
      padding: [4, 12, 4, 12],
      border_width: 2,
    },
    hover_style: { background: [0, 110, 230, 255] },
    pressed_style: { background: [0, 98, 204, 255] },
    focus_style: { border_color: [153, 202, 255, 255] },
    accessibility: { role: "button", label: "Save" },
  });
  const creates = batch?.ops.filter((op) => op.op === "create");
  expect(creates).toHaveLength(3);
  const text = creates?.find((op) => "text" in op.kind);
  const raw = creates?.find((op) => "raw" in op.kind);
  expect(text).toMatchObject({ kind: { text: { style: { color: WHITE } } } });
  expect(raw).toMatchObject({ kind: { raw: "Save" } });
  expect(batch?.ops).toContainEqual({
    op: "append",
    parent: button,
    child: text?.id,
  });
  expect(batch?.ops).toContainEqual({
    op: "append",
    parent: text?.id,
    child: raw?.id,
  });
});

test("Button native press uses the current handler, equal rerenders emit nothing, and disabled drops queued presses", () => {
  const runtime = realm();
  const presses: string[] = [];
  runtime.render("button", {
    title: "Save",
    onPress: () => presses.push("first"),
  });
  const button = find(runtime.batches[0], role("button"));
  runtime.press(button);
  runtime.render("button", {
    title: "Save",
    onPress: () => presses.push("second"),
  });
  expect(runtime.batches).toHaveLength(1);
  runtime.press(button);
  expect(presses).toEqual(["first", "second"]);
  runtime.render("button", {
    title: "Save",
    disabled: true,
    onPress: () => presses.push("disabled"),
  });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: button,
      props: {
        style: {
          set: expect.objectContaining({ opacity: 0.5, cursor: "default" }),
        },
        hover_style: "reset",
        pressed_style: "reset",
        focus_style: "reset",
        press: { set: false },
        focusable: { set: false },
        accessibility: {
          set: { role: "button", label: "Save", state: { disabled: true } },
        },
      },
    },
  ]);
  runtime.press(button);
  expect(presses).toEqual(["first", "second"]);
  runtime.render("button", {
    title: "Save",
    onPress: () => presses.push("enabled again"),
  });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: button,
      props: {
        style: { set: expect.objectContaining({ background: BLUE }) },
        hover_style: { set: { background: [0, 110, 230, 255] } },
        pressed_style: { set: { background: [0, 98, 204, 255] } },
        focus_style: { set: { border_color: [153, 202, 255, 255] } },
        press: { set: true },
        focusable: { set: true },
        accessibility: { set: { role: "button", label: "Save" } },
      },
    },
  ]);
  runtime.press(button);
  expect(presses).toEqual(["first", "second", "enabled again"]);
  const fresh = realm();
  fresh.render("button", { title: "Save", disabled: true, onPress() {} });
  const declaration = created(fresh.batches[0]).get(
    find(fresh.batches[0], role("button")),
  );
  for (const key of [
    "press",
    "focusable",
    "hover_style",
    "pressed_style",
    "focus_style",
  ])
    expect(declaration).not.toHaveProperty(key);
  expect(declaration).toMatchObject({
    style: { opacity: 0.5 },
    accessibility: { state: { disabled: true } },
  });
});

test("Button labels follow ARIA, explicit label, then title precedence and carry hint/tooltip", () => {
  for (const [labels, expected] of [
    [{}, "Save"],
    [{ accessibilityLabel: "Save document" }, "Save document"],
    [{ accessibilityLabel: "ignored", "aria-label": "Store" }, "Store"],
  ] as const) {
    const runtime = realm();
    runtime.render("button", {
      title: "Save",
      ...labels,
      accessibilityHint: "Writes the file",
      tooltip: "Save (⌘S)",
    });
    expect(
      created(runtime.batches[0]).get(find(runtime.batches[0], role("button"))),
    ).toMatchObject({
      accessibility: {
        label: expected,
        hint: "Writes the file",
        tooltip: "Save (⌘S)",
      },
    });
  }
});

test("Button darkens custom accents and ignores arbitrary untyped props", () => {
  const runtime = realm();
  runtime.render("button", {
    title: "Custom",
    color: "#80402080",
    children: "wrong",
    style: { width: 999 },
    accessibilityRole: "none",
    focusable: false,
    onContextMenu() {},
  });
  const declaration = created(runtime.batches[0]).get(
    find(runtime.batches[0], role("button")),
  );
  expect(declaration).toMatchObject({
    focusable: true,
    style: { background: [128, 64, 32, 128] },
    hover_style: { background: [115, 58, 29, 128] },
    pressed_style: { background: [102, 51, 26, 128] },
  });
  expect(declaration).not.toHaveProperty("context_menu");
  expect(declaration?.style).not.toHaveProperty("width");
  expect(JSON.stringify(runtime.batches)).not.toContain("wrong");
});

test("Button rejects malformed titles, disabled flags and colors before emitting", () => {
  for (const props of [
    {},
    { title: 42 },
    { title: "Save", disabled: "yes" },
    { title: "Save", color: "bad" },
    { title: "Save", color: "bad", disabled: true },
  ]) {
    const runtime = realm();
    runtime.render("button", props);
    expect(runtime.batches).toEqual([]);
    expect(runtime.errors).not.toHaveLength(0);
  }
});

async function galleryRuntime(
  now?: () => number,
  services: Partial<ServiceHost> = {},
  instrumentRows = false,
) {
  const compiledGallery = await build({
    entryPoints: [
      new URL("../../../examples/gallery/src/index.tsx", import.meta.url)
        .pathname,
    ],
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    jsx: "automatic",
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const bundle = compiledGallery.outputFiles[0]?.text;
  // Count actual row calls, including calls whose equal output would emit no ops.
  const instrumented = instrumentRows
    ? bundle?.replace(
        /function listRow\(index, label\) \{/,
        "$& globalThis.galleryRowCalls++;",
      )
    : bundle;
  return realm(
    instrumentRows ? `globalThis.galleryRowCalls = 0;${instrumented}` : bundle,
    now,
    services,
  );
}

test("gallery Button card mounts and activates only enabled buttons", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const batch = runtime.batches[0];
  const labelled = (label: string) =>
    find(
      batch,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const enabled = labelled("Press button");
  labelled("Custom accent");
  const disabled = labelled("Disabled button");
  expect(JSON.stringify(batch)).toContain("22 · Button");
  runtime.press(disabled);
  expect(runtime.batches).toHaveLength(1);
  runtime.press(enabled);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Button presses: 1");
  expect(runtime.errors).toEqual([]);
});

test("gallery Large list card mounts every row once and changes only row 0 or the wrapper", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const mounted = runtime.batches[0];
  const ops = mounted?.ops ?? [];
  expect(JSON.stringify(mounted)).toContain("9 · Large list: 1000 rows");
  const raws = (match: (text: string) => boolean) =>
    ops.flatMap((operation) =>
      operation.op === "create" &&
      "raw" in operation.kind &&
      match(operation.kind.raw)
        ? [{ id: operation.id, text: operation.kind.raw }]
        : [],
    );
  const onlyRaw = (text: string) => {
    const [first, ...rest] = raws((candidate) => candidate === text);
    if (!first || rest.length) throw new Error(`expected one raw ${text}`);
    return first.id;
  };
  const children = (parent: number) =>
    ops.flatMap((operation) =>
      operation.op === "append" && operation.parent === parent
        ? [operation.child]
        : [],
    );
  const parentOf = (child: number) => {
    const [parent, ...rest] = ops.flatMap((operation) =>
      operation.op === "append" && operation.child === child
        ? [operation.parent]
        : [],
    );
    if (parent === undefined || rest.length)
      throw new Error(`expected one parent of ${child}`);
    return parent;
  };
  // Each row's number column is distinct, so it names exactly one row.
  const numbers = raws((text) => /^#\d+$/.test(text)).map(({ text }) => text);
  expect(numbers).toHaveLength(1000);
  expect(new Set(numbers).size).toBe(1000);
  const firstRow = parentOf(parentOf(onlyRaw("#0")));
  const lastRow = parentOf(parentOf(onlyRaw(`#${(999 * 7919) % 10007}`)));
  const scrollView = parentOf(firstRow);
  expect(parentOf(lastRow)).toBe(scrollView);
  const rows = children(scrollView);
  expect(rows).toHaveLength(1000);
  expect(rows[0]).toBe(firstRow);
  expect(rows.at(-1)).toBe(lastRow);
  const [label] = children(firstRow);
  const [labelRaw] = children(label ?? -1);
  expect(labelRaw).toBeDefined();

  runtime.press(parentOf(parentOf(onlyRaw("Edit row 0"))));
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "text",
      id: labelRaw,
      text: "Row 0, edited 1 time, now long enough to wrap onto another line and push every row below it down",
    },
  ]);

  // Hiding patches one ancestor of the rows: every row stays mounted, so the
  // scroll position survives.
  const ancestors = (node: number): number[] => {
    const parent = ops.find(
      (operation) => operation.op === "append" && operation.child === node,
    );
    return parent?.op === "append"
      ? [parent.parent, ...ancestors(parent.parent)]
      : [];
  };
  runtime.press(parentOf(parentOf(onlyRaw("Hide list"))));
  const [buttonLabel, patch, ...others] = runtime.batches[2]?.ops ?? [];
  expect(others).toEqual([]);
  expect(buttonLabel).toMatchObject({ op: "text", text: "Show list" });
  expect(patch).toMatchObject({
    op: "patch",
    props: { hidden: { set: true } },
  });
  expect(ancestors(scrollView)).toContain(
    patch?.op === "patch" ? patch.id : undefined,
  );
  expect(runtime.errors).toEqual([]);
});

/** Each raw text node's content and parent across `batches`, in emission order. */
function texts(batches: Batch[]) {
  const raws = new Map<number, string>();
  const parents = new Map<number, number>();
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op === "create" && "raw" in op.kind) raws.set(op.id, op.kind.raw);
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
    }
  /** The parent of the raw node holding exactly `content`. */
  const owner = (content: string) => {
    const ids = [...raws].filter(([, raw]) => raw === content);
    if (ids.length !== 1)
      throw new Error(`expected one ${content}, got ${ids}`);
    const parent = parents.get(ids[0]?.[0] ?? -1);
    if (parent === undefined) throw new Error(`${content} is detached`);
    return parent;
  };
  return { owner, parents };
}

test("gallery Selectable text card mounts its selectable paragraphs and press targets", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("25 · Selectable text");
  const nodes = created(mounted);
  const { owner, parents } = texts(runtime.batches);
  const error = owner(
    "Error E1042: the bundle signature does not match the public key.",
  );
  const address = owner("Ship to ");
  const bold = owner("Ada Lovelace");
  const link = owner("Open in Maps");
  const selectable = [...nodes]
    .filter(([, props]) => props.selectable === true)
    .map(([id]) => id);
  // Error, address and the scrolled article; the dialog's paragraph mounts on open.
  expect(selectable).toHaveLength(3);
  expect(selectable).toEqual(expect.arrayContaining([error, address]));
  const article = selectable.find((id) => id !== error && id !== address);
  expect(
    nodes.get(parents.get(parents.get(article ?? -1) ?? -1) ?? -1),
  ).toMatchObject({
    scroll: expect.anything(),
  });
  // Spans sit inside the address and are not selectable themselves.
  expect(parents.get(bold)).toBe(address);
  expect(parents.get(link)).toBe(address);
  expect(nodes.get(bold)).not.toHaveProperty("selectable");
  expect(nodes.get(link)).toMatchObject({ press: true });
  expect(nodes.get(link)).not.toHaveProperty("selectable");
  // The Pressable row's label is plain text inside a press target.
  const label = owner("This row is a Pressable, so its text never selects");
  expect(nodes.get(label)).not.toHaveProperty("selectable");
  const row = parents.get(label) ?? -1;
  expect(nodes.get(row)).toMatchObject({ press: true });
  runtime.press(link);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Map link presses: 1 · row presses: 0",
  );
  runtime.press(row);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Map link presses: 1 · row presses: 1",
  );
  const open = find(
    mounted,
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Open dialog",
  );
  runtime.press(open);
  const opened = runtime.batches.at(-1);
  const dialog = texts(runtime.batches).owner("Order 7F3K-22Q9 is confirmed.");
  expect(created(opened).get(dialog)).toMatchObject({ selectable: true });
  expect(runtime.errors).toEqual([]);
});

test("gallery List scrolling card emits one targeted scroll per action and appends chat in that batch", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("23 · List scrolling");
  const nodes = created(mounted);
  const largeList = find(mounted, (props) => {
    const list = props.list as
      | { windowed?: boolean; item_extent?: number }
      | undefined;
    return list?.windowed === true && list.item_extent === 30;
  });
  const chatList = find(mounted, (props) => {
    const list = props.list as { estimated_item_extent?: number } | undefined;
    return list?.estimated_item_extent === 40;
  });
  const sectionList = find(mounted, (props) => {
    const list = props.list as
      | { item_extent?: number; row_metadata?: unknown[] }
      | undefined;
    return list?.item_extent === 30 && list.row_metadata?.length === 3;
  });
  expect(nodes.get(sectionList)).toMatchObject({
    list: {
      row_metadata: [
        { index: 0, kind: "header", sticky: true },
        { index: 13, kind: "header", sticky: true },
        { index: 26, kind: "header", sticky: true },
      ],
    },
  });
  expect(
    mounted?.ops.find(
      (operation) => operation.op === "list_rows" && operation.id === largeList,
    ),
  ).toMatchObject({
    count: 100_000,
    mounted: [{ start: 0, count: 10 }],
  });
  let messageNumber = 12;
  for (const { label, id, target, status } of [
    {
      label: "Top",
      id: largeList,
      target: { index: 0, view_position: 0, view_offset: 0 },
      status: "Top",
    },
    {
      label: "Row 50,000 centred",
      id: largeList,
      target: { index: 50_000, view_position: 0.5, view_offset: 0 },
      status: "Row 50,000 centred",
    },
    { label: "End", id: largeList, target: { end: true }, status: "End" },
    {
      label: "Offset 1,000 pt",
      id: largeList,
      target: { offset: 1_000 },
      status: "Offset 1,000 pt",
    },
    {
      label: "Section One",
      id: sectionList,
      target: { index: 1, view_position: 0, view_offset: 0 },
      status: "Section One",
    },
    {
      label: "Section Two",
      id: sectionList,
      target: { index: 14, view_position: 0, view_offset: 0 },
      status: "Section Two",
    },
    {
      label: "Section Three",
      id: sectionList,
      target: { index: 27, view_position: 0, view_offset: 0 },
      status: "Section Three",
    },
    {
      label: "Send",
      id: chatList,
      target: { end: true },
      status: "Send · appended and followed",
    },
    {
      label: "Send",
      id: chatList,
      target: { end: true },
      status: "Send · appended and followed",
    },
  ]) {
    const button = find(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
    const before = runtime.batches.length;
    runtime.press(button);
    expect(runtime.batches).toHaveLength(before + 1);
    const batch = runtime.batches.at(-1);
    expect(
      batch?.ops.filter((operation) => operation.op === "scroll_list"),
    ).toEqual([{ op: "scroll_list", id, ...target }]);
    if (label === "Send") {
      messageNumber++;
      const raw = batch?.ops.find(
        (operation) =>
          operation.op === "create" &&
          typeof operation.kind === "object" &&
          "raw" in operation.kind &&
          operation.kind.raw === `Message ${messageNumber}`,
      );
      expect(raw).toBeDefined();
      expect(batch?.ops).toContainEqual(
        expect.objectContaining({ op: "append", parent: chatList }),
      );
    } else {
      expect(JSON.stringify(batch)).toContain(`Last action: ${status}`);
    }
  }
  expect(runtime.errors).toEqual([]);
});

test("gallery List scrolling JS block reports completion without requesting a scroll", async () => {
  // Advance a logical clock instead of spending real time in the busy-wait.
  let milliseconds = 0;
  const runtime = await galleryRuntime(() => milliseconds++);
  const button = find(
    runtime.batches[0],
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Block JS 2 s",
  );
  const before = milliseconds;
  runtime.press(button);
  expect(milliseconds - before).toBeGreaterThanOrEqual(2_000);
  expect(runtime.batches).toHaveLength(2);
  expect(
    runtime.batches[1]?.ops.filter(
      (operation) => operation.op === "scroll_list",
    ),
  ).toEqual([]);
  expect(JSON.stringify(runtime.batches[1])).toContain(
    "Last action: Blocked JS for 2 s",
  );
  expect(runtime.errors).toEqual([]);
});

test("gallery Menu bar card declares the menu and title once and patches only what changes", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("24 · Menu bar & title");
  const ofKind = (batch: Batch | undefined, kind: string) =>
    (batch?.ops ?? []).filter((operation) => operation.op === kind);
  const [menuOp, ...extraMenus] = ofKind(mounted, "menu_bar");
  expect(extraMenus).toEqual([]);
  expect(ofKind(mounted, "window")).toEqual([
    { op: "window", root: 0, title: "Tansy gallery", edited: false },
  ]);
  if (menuOp?.op !== "menu_bar" || !menuOp.menu)
    throw new Error("expected a menu declaration");
  // Item tokens are allocated per declaration, so compare without them.
  const tokens: number[] = [];
  const withoutTokens = (value: unknown): unknown =>
    JSON.parse(JSON.stringify(value), (key, entry) => {
      if (key !== "item") return entry;
      tokens.push(entry);
      return "token";
    });
  const command = (label: string, extra: Props = {}) => ({
    item: "token",
    label,
    checked: false,
    disabled: false,
    ...extra,
  });
  const declaration = (toolbar: boolean) => ({
    app_items: [],
    menus: [
      {
        label: "File",
        items: [
          command("New", { shortcut: { key: "n", mods: ["cmd", "shift"] } }),
          command("Open…"),
          { separator: true },
          command("Revert", { disabled: true }),
          {
            label: "Export",
            items: [command("As PDF"), command("As PNG")],
          },
        ],
      },
      { standard: "edit" },
      {
        label: "View",
        items: [command("Show toolbar", { checked: toolbar })],
      },
      { standard: "window" },
    ],
  });
  expect(withoutTokens(menuOp.menu)).toEqual(declaration(true));
  expect(new Set(tokens).size).toBe(6);

  const latestMenu = () => {
    const operation = runtime.batches
      .flatMap((batch) => ofKind(batch, "menu_bar"))
      .at(-1);
    if (operation?.op !== "menu_bar" || !operation.menu)
      throw new Error("expected a menu declaration");
    return operation.menu;
  };
  const token = (path: readonly string[]) => {
    let items: MenuItem[] = latestMenu().menus.flatMap((menu) =>
      "items" in menu && menu.label === path[0] ? menu.items : [],
    );
    for (const label of path.slice(1, -1))
      items = items.flatMap((entry) =>
        "items" in entry && entry.label === label ? entry.items : [],
      );
    const found = items.find(
      (entry) => "item" in entry && entry.label === path.at(-1),
    );
    if (!found || !("item" in found)) throw new Error(`no item ${path}`);
    return found.item;
  };
  const select = (path: readonly string[]) =>
    runtime.event({
      node: 0,
      kind: "menu_select",
      item: token(path),
      priority: "discrete",
    });
  const labelled = (label: string) =>
    find(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );

  // The Switch and the View menu checkmark share one state: a toggle sends one
  // batch whose menu changes only that item's checkmark.
  // The Switch is named natively by its text, so find it as that text's
  // nearest switch ancestor.
  const switchNamed = (text: string) => {
    const ops = mounted?.ops ?? [];
    const raw = ops.find(
      (operation) =>
        operation.op === "create" &&
        "raw" in operation.kind &&
        operation.kind.raw === text,
    );
    const switches = created(mounted);
    let node = raw?.op === "create" ? raw.id : undefined;
    while (node !== undefined) {
      const props = switches.get(node);
      if (props && role("switch")(props)) return node;
      const child = node;
      const parent = ops.find(
        (operation) => operation.op === "append" && operation.child === child,
      );
      node = parent?.op === "append" ? parent.parent : undefined;
    }
    throw new Error(`no switch named ${text}`);
  };
  runtime.press(switchNamed("Show toolbar"));
  expect(runtime.batches).toHaveLength(2);
  const toggled = runtime.batches[1];
  expect(ofKind(toggled, "menu_bar")).toHaveLength(1);
  expect(ofKind(toggled, "window")).toEqual([]);
  expect(withoutTokens(latestMenu())).toEqual(declaration(false));
  expect(toggled?.ops).toContainEqual(
    expect.objectContaining({ op: "patch", props: { hidden: { set: true } } }),
  );

  select(["File", "New"]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    expect.objectContaining({
      op: "text",
      text: "Last menu command: File › New",
    }),
  ]);

  // The checkmark item toggles back from the menu and reports itself.
  select(["View", "Show toolbar"]);
  expect(runtime.batches).toHaveLength(4);
  expect(withoutTokens(latestMenu())).toEqual(declaration(true));
  expect(JSON.stringify(runtime.batches[3])).toContain(
    "Last menu command: View › Show toolbar",
  );

  select(["File", "Export", "As PNG"]);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Last menu command: File › Export › As PNG",
  );

  const change = labelled("Make a change");
  runtime.press(change);
  const changed = runtime.batches.length;
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "Tansy gallery — Edited", edited: true },
  ]);
  // A second change re-renders the card with fresh, equal declarations.
  runtime.press(change);
  expect(runtime.batches).toHaveLength(changed);

  runtime.press(labelled("Save"));
  expect(runtime.batches).toHaveLength(changed + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "window", root: 0, title: "Tansy gallery", edited: false },
  ]);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Tooltips card declares every tooltip once and re-renders without a batch", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("26 · Tooltips");
  const tooltipOf = (props: Props) =>
    (props.accessibility as { tooltip?: string } | undefined)?.tooltip;
  const withTooltip = (batch: Batch | undefined, tooltip: string) =>
    find(batch, (props) => tooltipOf(props) === tooltip);
  const labelled = (batch: Batch | undefined, label: string) =>
    find(
      batch,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const nodes = created(mounted);

  const toolbar = [
    ["Bold", "Bold (⌘B)"],
    ["Italic", "Italic (⌘I)"],
    ["Underline", "Underline (⌘U)"],
    ["Strikethrough", "Strikethrough (⇧⌘X)"],
    ["Paragraph marks", "Show paragraph marks"],
  ] as const;
  for (const [label, tooltip] of toolbar)
    expect(tooltipOf(nodes.get(labelled(mounted, label)) ?? {})).toBe(tooltip);

  const long = tooltipOf(nodes.get(labelled(mounted, "Long tooltip")) ?? {});
  expect(long?.split("\n")).toHaveLength(4);
  expect(long).toContain("Explicit line breaks start a new line.\n\n");
  expect(new TextEncoder().encode(long).length).toBeLessThanOrEqual(4096);

  // The Text keeps its implicit role; only the tooltip is declared.
  expect(
    nodes.get(withTooltip(mounted, "Plain text can carry a tooltip too.")),
  ).toMatchObject({
    accessibility: { tooltip: "Plain text can carry a tooltip too." },
  });
  // Every one of the 20 rows mounts with its own tooltip.
  for (const row of [1, 7, 20]) withTooltip(mounted, `Row ${row} of 20`);
  expect(
    [...nodes.values()].filter((props) =>
      /^Row \d+ of 20$/.test(tooltipOf(props) ?? ""),
    ),
  ).toHaveLength(20);
  withTooltip(
    mounted,
    "This tooltip stays inside the window near its right edge.",
  );
  // The dialog is closed at mount.
  expect(JSON.stringify(mounted)).not.toContain("Closes this dialog");

  // Pressing a tool changes only the status text; pressing it again re-renders
  // the card with equal declarations and sends nothing.
  const bold = labelled(mounted, "Bold");
  runtime.press(bold);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    expect.objectContaining({ op: "text", text: "Last tool: Bold" }),
  ]);
  runtime.press(bold);
  expect(runtime.batches).toHaveLength(2);

  runtime.press(labelled(mounted, "Open tooltip dialog"));
  expect(runtime.batches).toHaveLength(3);
  const opened = runtime.batches[2];
  expect(JSON.stringify(opened)).toContain("Tooltip dialog");
  withTooltip(opened, "Keeps the dialog open");
  const close = withTooltip(opened, "Closes this dialog");
  runtime.press(close);
  expect(runtime.batches).toHaveLength(4);
  expect(
    runtime.batches[3]?.ops.some((operation) => operation.op === "remove"),
  ).toBe(true);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Host APIs toolbar responds locally and unchanged samples send no batch", async () => {
  const runtime = await galleryRuntime(undefined, {}, true);
  expect(runtime.errors).toEqual([]);
  expect(JSON.stringify(runtime.batches[0])).toContain("27 · Host APIs");
  expect(JSON.stringify(runtime.batches[0])).toContain("Host toolbar: compact");
  const rows = runtime.rowCalls();
  expect(rows).toBe(1000);
  const snapshot = (revision: number, width: number): EnvironmentSnapshot => ({
    root: 0,
    revision,
    color_scheme: null,
    titlebar: { style: "standard" as const, height: 0, leading: 0 },
    locale: enUSLocale,
    window: { width, height: 600, scale: 1, font_scale: 1 },
  });
  runtime.environment(snapshot(1, 850));
  expect(runtime.batches).toHaveLength(1);
  runtime.environment(snapshot(2, 900));
  const changed = runtime.batches.at(-1);
  expect(changed?.ops).toHaveLength(2);
  expect(changed?.ops).toContainEqual({
    op: "text",
    id: expect.any(Number),
    text: "Host toolbar: regular",
  });
  expect(changed?.ops).toContainEqual({
    op: "patch",
    id: expect.any(Number),
    props: { style: { set: { direction: "row", gap: 6 } } },
  });
  runtime.environment(snapshot(3, 900));
  expect(runtime.batches).toHaveLength(2);
  runtime.environment({ ...snapshot(4, 900), color_scheme: "dark" });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Color scheme: dark",
  );
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("[33,37,41,255]");
  runtime.environment(snapshot(5, 899));
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Host toolbar: compact",
  );
  expect(runtime.rowCalls()).toBe(rows);
  expect(runtime.errors).toEqual([]);
});

test("gallery Host APIs services submit facade requests and display fake completions", async () => {
  type Request = { root: number; op: string; text?: string; url?: string };
  const requests: Request[] = [];
  let finish: ((result: string | boolean | undefined) => void) | undefined;
  let fail: ((error: Error) => void) | undefined;
  const service = (request: Request) => {
    requests.push(request);
    return new Promise<string | boolean | undefined>((resolve, reject) => {
      finish = resolve;
      fail = reject;
    });
  };
  const runtime = await galleryRuntime(undefined, {
    // The request's discriminant fixes each result; tests complete the matching kind.
    clipboard: service as ServiceHost["clipboard"],
    linking: service as ServiceHost["linking"],
  });
  const press = (label: string) => {
    runtime.press(
      find(
        runtime.batches[0],
        (props) =>
          (props.accessibility as { label?: string } | undefined)?.label ===
          label,
      ),
    );
  };
  const complete = async (
    result: string | boolean | undefined,
    code?: string,
  ) => {
    if (!finish || !fail) throw new Error("No pending fake service");
    if (code) fail(Object.assign(new Error("Fake host rejection"), { code }));
    else finish(result);
    // Drain adoption by the async facade, then its status reaction. No clocks involved.
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    runtime.drain();
  };
  const status = (text: string) =>
    expect(JSON.stringify(runtime.batches.at(-1))).toContain(text);
  press("Copy sample text");
  status("Copy: pending");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "set_string",
    text: "Hello from Tansy Host APIs",
  });
  await complete(undefined);
  status("Copy: submitted (best effort)");
  press("Copy sample text");
  await complete(undefined, "rate_limited");
  status("Copy: rate_limited");
  press("Read clipboard");
  expect(requests.at(-1)).toEqual({ root: 0, op: "get_string" });
  await complete(undefined, "permission_denied");
  status("Read: permission_denied");
  press("Read clipboard");
  await complete(undefined, "unavailable");
  status("Read: unavailable");
  press("Can open https://example.com?");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "can_open_url",
    url: "https://example.com",
  });
  await complete(true);
  status("Can open: true");
  press("Can open https://example.com?");
  await complete(false);
  status("Can open: false");
  press("Can open https://example.com?");
  await complete(undefined, "unavailable");
  status("Can open: unavailable");
  press("Open https://example.com");
  expect(requests.at(-1)).toEqual({
    root: 0,
    op: "open_url",
    url: "https://example.com",
  });
  await complete(undefined);
  status("Open: accepted by OS");
  press("Open https://example.com");
  await complete(undefined, "open_failed");
  status("Open: open_failed");
  expect(runtime.errors).toEqual([]);
});

test("gallery Segments & radios card declares each focus group and patches only the changed items", async () => {
  const runtime = await galleryRuntime();
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const mounted = runtime.batches[0];
  expect(JSON.stringify(mounted)).toContain("28 · Segments & radios");
  const nodes = created(mounted);
  const parents = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const operation of mounted?.ops ?? [])
    if (operation.op === "append") {
      parents.set(operation.child, operation.parent);
      children.set(operation.parent, [
        ...(children.get(operation.parent) ?? []),
        operation.child,
      ]);
    }
  type Declared = {
    role?: string;
    label?: string;
    state?: { checked?: boolean; disabled?: boolean };
  };
  const accessibility = (id: number) =>
    (nodes.get(id)?.accessibility ?? {}) as Declared;
  const group = (label: string) =>
    find(
      mounted,
      (props) =>
        (props.accessibility as Declared | undefined)?.label === label &&
        props.focus_group !== undefined,
    );
  const expectGroup = (
    label: string,
    role: string,
    focusGroup: Props,
    items: readonly [label: string, checked: boolean, enabled: boolean][],
  ) => {
    const id = group(label);
    expect(nodes.get(id)?.focus_group).toEqual(focusGroup);
    expect(accessibility(id).role).toBe(role);
    const members = children.get(id) ?? [];
    expect(members.map((member) => accessibility(member).label)).toEqual(
      items.map(([itemLabel]) => itemLabel),
    );
    for (const [index, [, checked, enabled]] of items.entries()) {
      const member = members[index] ?? -1;
      if (role === "toolbar") {
        expect(accessibility(member).role).toBe("button");
        expect(nodes.get(member)?.press).toBe(true);
        continue;
      }
      expect(accessibility(member).role).toBe("radio");
      expect(accessibility(member).state?.checked ?? false).toBe(checked);
      expect(accessibility(member).state?.disabled ?? false).toBe(!enabled);
      expect(nodes.get(member)?.focusable ?? false).toBe(enabled);
      expect(nodes.get(member)?.press ?? false).toBe(enabled);
    }
    return members;
  };
  const density = expectGroup(
    "Density",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "manual" },
    [
      ["Tight", true, true],
      ["Regular", false, true],
      ["Roomy", false, true],
      ["Spacious", false, false],
    ],
  );
  const layout = expectGroup(
    "Layout",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "automatic" },
    [
      ["List", true, true],
      ["Grid", false, true],
      ["Columns", false, true],
    ],
  );
  const shipping = expectGroup(
    "Shipping",
    "radiogroup",
    { orientation: "vertical", wrap: true, activation: "automatic" },
    [
      ["Standard", true, true],
      ["Express", false, true],
      ["Overnight", false, true],
    ],
  );
  const alignment = expectGroup(
    "Alignment",
    "radiogroup",
    { orientation: "horizontal", wrap: true, activation: "automatic" },
    [
      ["Left", true, true],
      ["Center", false, true],
      ["Right", false, true],
      ["Justify", false, false],
    ],
  );
  const tools = expectGroup(
    "Zoom",
    "toolbar",
    { orientation: "horizontal", wrap: false, activation: "manual" },
    [
      ["Zoom out", false, true],
      ["Actual size", false, true],
      ["Zoom in", false, true],
    ],
  );

  const within = (id: number, ancestors: readonly number[]) => {
    for (let node: number | undefined = id; node !== undefined; )
      if (ancestors.includes(node)) return true;
      else node = parents.get(node);
    return false;
  };
  // A press re-renders the whole card. Only the old and new item subtrees are
  // patched, plus the one status line; every other group stays silent.
  const select = (
    members: readonly number[],
    from: number,
    to: number,
    status: string,
  ) => {
    const count = runtime.batches.length;
    runtime.press(members[to] ?? -1);
    expect(runtime.batches).toHaveLength(count + 1);
    const ops = runtime.batches.at(-1)?.ops ?? [];
    const changed = [members[from] ?? -1, members[to] ?? -1];
    const patched = ops.flatMap((operation) =>
      operation.op === "patch" ? [operation.id] : [],
    );
    for (const item of changed)
      expect(patched.filter((id) => within(id, [item])).length).toBeGreaterThan(
        0,
      );
    for (const id of patched) expect(within(id, changed)).toBe(true);
    expect(ops.filter((operation) => operation.op !== "patch")).toEqual([
      expect.objectContaining({ op: "text", text: status }),
    ]);
    expect(
      ops.find(
        (operation) => operation.op === "patch" && operation.id === changed[1],
      ),
    ).toMatchObject({
      props: { accessibility: { set: { state: { checked: true } } } },
    });
  };
  select(density, 0, 1, "Density: Regular · Layout: List");
  select(layout, 0, 1, "Density: Regular · Layout: Grid");
  select(shipping, 0, 2, "Shipping: Overnight · Alignment: Left");
  select(alignment, 0, 1, "Shipping: Overnight · Alignment: Center");

  // Pressing a selected item or a disabled one asks for nothing.
  const count = runtime.batches.length;
  runtime.press(density[1] ?? -1);
  runtime.press(density[3] ?? -1);
  runtime.press(alignment[3] ?? -1);
  expect(runtime.batches).toHaveLength(count);

  // A toolbar press changes only the status text; repeating it re-renders the
  // card, every group included, with equal declarations and sends nothing.
  runtime.press(tools[1] ?? -1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    expect.objectContaining({ op: "text", text: "Last tool: Actual size" }),
  ]);
  runtime.press(tools[1] ?? -1);
  expect(runtime.batches).toHaveLength(count + 1);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery File drop targets update independently, preview handles and report load failures", async () => {
  const runtime = await galleryRuntime();
  const mounted = runtime.batches[0];
  const labelled = (label: string) =>
    find(
      mounted,
      (props) =>
        (props.accessibility as { label?: string } | undefined)?.label ===
        label,
    );
  const outer = labelled("Outer file drop zone");
  const inner = labelled("Inner file drop zone");
  const nodes = created(mounted);
  for (const node of [outer, inner]) {
    expect(nodes.get(node)).toMatchObject({
      drop: { files: true },
      drop_style: { border_color: [230, 119, 0, 255] },
    });
    expect(
      ((nodes.get(node)?.drop_style ?? {}) as Props).background,
    ).toBeDefined();
  }
  const drop = {
    node: inner,
    kind: "drop_files" as const,
    priority: "discrete" as const,
    x: 10,
    y: 20,
    total: 4,
    files: [
      { name: "photo.png", handle: 7, path: null },
      { name: "notes.txt", handle: 8, path: null },
    ],
  };
  runtime.event(drop);
  expect(runtime.batches).toHaveLength(2);
  const dropped = runtime.batches[1];
  expect(JSON.stringify(dropped)).toContain(
    "Inner: photo.png, notes.txt · total: 4 · 2 more not shown",
  );
  expect(JSON.stringify(dropped)).not.toContain("Outer:");
  const image = find(
    dropped,
    (props) =>
      (props.source as { value?: { dropped?: number } } | undefined)?.value
        ?.dropped === 7,
  );
  const request = (
    created(dropped).get(image)?.source as { request?: number } | undefined
  )?.request;
  if (request === undefined) throw new Error("Missing image request");
  runtime.event({
    node: image,
    kind: "image_error",
    request,
    code: "unsupported_format",
    priority: "default",
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Preview error: unsupported_format",
  );
  runtime.event({
    ...drop,
    node: outer,
    files: [{ name: "next.jpg", handle: 9, path: null }],
    total: 1,
  });
  const next = runtime.batches.at(-1);
  expect(JSON.stringify(next)).toContain("Outer: next.jpg · total: 1");
  expect(JSON.stringify(next)).not.toContain("Inner:");
  expect(JSON.stringify(next)).toContain('"dropped":9');
  expect(JSON.stringify(next)).toContain(
    "Preview: first file in the last drop",
  );
  // A fresh event record re-renders the card with identical declarations.
  const count = runtime.batches.length;
  runtime.event({
    ...drop,
    node: outer,
    files: [{ name: "next.jpg", handle: 9, path: null }],
    total: 1,
  });
  expect(runtime.batches).toHaveLength(count);
  runtime.event({ ...drop, node: inner, files: [], total: 0 });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Inner: none · total: 0",
  );
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({
      op: "remove",
      child: find(
        next,
        (props) =>
          (props.source as { value?: { dropped?: number } } | undefined)?.value
            ?.dropped === 9,
      ),
    }),
  );
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("gallery Reorder applies pointer and keyboard moves and unchanged rendering sends nothing", async () => {
  const runtime = await galleryRuntime();
  const mounted = runtime.batches[0];
  const nodes = created(mounted);
  const lists = [...nodes].filter(
    ([, props]) => (props.list as { reorder?: boolean } | undefined)?.reorder,
  );
  expect(lists).toHaveLength(2);
  for (const [list, props] of lists) {
    expect(props.list).toMatchObject({ reorder: true });
    const reservoir = mounted?.ops.find(
      (op) => op.op === "list_rows" && op.id === list,
    );
    const windowed = reservoir?.op === "list_rows";
    if (windowed) expect(reservoir.count).toBe(10_000);
    const rows =
      mounted?.ops.flatMap((op) =>
        (op.op === "append" || op.op === "insert") && op.parent === list
          ? [op.child]
          : [],
      ) ?? [];
    expect(rows).toHaveLength(windowed ? 12 : 8);
    const row = rows[0];
    if (row === undefined) throw new Error("Missing gallery reorder row");
    const content = mounted?.ops.find(
      (op) => op.op === "append" && op.parent === row,
    );
    if (content?.op !== "append") throw new Error("Missing focusable content");
    expect(nodes.get(content.child)).toMatchObject({ focusable: true });
    const before = runtime.batches.length;
    const event = {
      node: list,
      row,
      kind: "reorder" as const,
      from: 0,
      to: 2,
      input: "pointer" as const,
      priority: "discrete" as const,
    };
    runtime.event(event);
    expect(runtime.batches).toHaveLength(before + 1);
    const moved = runtime.batches.at(-1);
    const structural = moved?.ops.filter(
      (op) => op.op === "insert" || op.op === "remove",
    );
    expect(structural).toEqual([
      { op: "remove", parent: list, child: row },
      { op: "insert", parent: list, child: row, before: rows[3] },
    ]);
    expect(JSON.stringify(moved)).toContain(
      `Last reorder: ${windowed ? "windowed" : "short"} {from: 0, to: 2, input: pointer}`,
    );
    expect(
      moved?.ops.some((op) => op.op === "create" || op.op === "destroy"),
    ).toBe(false);
    // Identity at the old index is stale after the committed move.
    runtime.event(event);
    expect(runtime.batches).toHaveLength(before + 1);
    if (windowed) continue;
    // Keyboard moves are always one step (Option+Up here): row goes from 2 to 1.
    runtime.event({ ...event, from: 2, to: 1, input: "keyboard" });
    expect(JSON.stringify(runtime.batches.at(-1))).toContain(
      "Moved to position 2 of",
    );
    // React may place the intervening sibling on a backward move. Apply its
    // structural operations to verify the committed application order.
    const order = [...rows.slice(1, 3), row, ...rows.slice(3)];
    for (const op of runtime.batches.at(-1)?.ops ?? []) {
      if (op.op === "remove" && op.parent === list)
        order.splice(order.indexOf(op.child), 1);
      if (op.op === "insert" && op.parent === list)
        order.splice(order.indexOf(op.before), 0, op.child);
    }
    expect(order).toEqual([rows[1], row, rows[2], ...rows.slice(3)]);
  }
  const rerender = find(
    mounted,
    (props) =>
      (props.accessibility as { label?: string } | undefined)?.label ===
      "Re-render reorder",
  );
  const count = runtime.batches.length;
  runtime.press(rerender);
  runtime.press(rerender);
  expect(runtime.batches).toHaveLength(count);
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});
