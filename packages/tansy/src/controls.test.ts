import { readFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import { type Batch, type Event, PROTOCOL_VERSION } from "./protocol.js";
import { snapSlider } from "./shadow-tree.js";
import { batchSchema } from "./protocol.schema.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive.
const source = `import React, {Activity, useState} from 'react';
import {createRoot, ActivityIndicator, Checkbox, Slider, Switch, Text, View} from './src/index.ts';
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
  checkbox(props: Props, text?: string): void;
  switch(props: Props, text?: string): void;
}

function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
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
