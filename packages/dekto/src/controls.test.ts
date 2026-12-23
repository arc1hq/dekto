import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { childrenOf, currentStyles } from "./batch-styles.test-helper.js";
import {
  createdProps,
  findCreated,
  hasRole,
  type NodeProps,
} from "./created-props.test-helper.js";
import type { Event } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { snapSlider } from "./shadow-tree.js";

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
  host(props) { root.render(h('View', props)) },
  progress(props) { root.render(h(ProgressBar, props)) },
  checkbox(props, text) { root.render(h(Checkbox, props, label(text))) },
  switch(props, text) { root.render(h(Switch, props, label(text))) },
};`;
const script = await compile(source);

type Props = NodeProps;
interface Api {
  slider(props: Props, mode?: string): void;
  sliderState(props: Props): void;
  controlledSliderState(props: Props): void;
  indicator(props: Props): void;
  button(props: Props): void;
  host(props: Props): void;
  progress(props: Props): void;
  checkbox(props: Props, text?: string): void;
  switch(props: Props, text?: string): void;
}

function realm() {
  const realm = createRealm(script, { environmentService: true, settle: true });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    render(kind: keyof Api, props: Props, text?: string) {
      api[kind](props, text);
      realm.drain();
    },
    event(event: Event) {
      realm.event(event);
    },
    press(node: number) {
      realm.event({ node, kind: "press", priority: "discrete" });
    },
  };
}

const width = (points: number) => (props: Props) =>
  JSON.stringify((props.style as { width?: unknown } | undefined)?.width) ===
  JSON.stringify({ points });

const WHITE = [255, 255, 255, 255];
// A held grey Button: black at 43/255 in Light, white at 43/255 in Dark.
const PRESSED_GREY = [0, 0, 0, 43, 255, 255, 255, 43];
// An off face in Light and then in Dark.
const OFF_FACE = [0, 0, 0, 25, 255, 255, 255, 25];
// A checkbox's or radio's face without its colour: no border in any state.
const FACE = {
  width: { points: 16 },
  height: { points: 16 },
  shrink: 0,
  align: "center",
  justify: "center",
};

test("Checkbox declares its role and state on a focusable pressable row", () => {
  const runtime = realm();
  runtime.render(
    "checkbox",
    { value: "mixed", onValueChange() {}, accessibilityHint: "Selects all" },
    "All",
  );
  expect(runtime.batches).toHaveLength(1);
  const [batch] = runtime.batches;
  const row = findCreated(batch, hasRole("checkbox"));
  expect(createdProps(batch).get(row)).toMatchObject({
    press: true,
    focusable: "keyboard",
    accessibility: {
      role: "checkbox",
      hint: "Selects all",
      state: { checked: "mixed" },
    },
  });
  const box = findCreated(batch, width(16));
  expect(createdProps(batch).get(box)).toMatchObject({
    style: { background: "accent" },
    focus_ring: true,
  });
  // Mixed draws a 7x2 bar and no glyph; the label text is the only raw text.
  findCreated(batch, width(7));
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
  const row = findCreated(mount, hasRole("checkbox"));
  const box = findCreated(mount, width(16));
  const dash = findCreated(mount, width(7));
  runtime.press(row);
  expect(requests).toEqual([true]);
  // A press alone changes nothing: the app owns the value.
  expect(runtime.batches).toHaveLength(1);

  runtime.render("checkbox", props(true));
  expect(runtime.batches).toHaveLength(2);
  const checked = runtime.batches[1];
  const mark = findCreated(
    checked,
    (props) => "style" in props && !("text" in props),
  );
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
            font_size: 13.5,
            font_weight: "bold",
            line_height: 14,
          },
          inactive_style: { color: "label" },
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
          set: { ...FACE, border_radius: 5.5, background: OFF_FACE },
        },
        // An off box looks the same in a window that is not key.
        inactive_style: "reset",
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
  const row = findCreated(runtime.batches[0], hasRole("checkbox"));
  runtime.render("checkbox", { value: false, onValueChange, disabled: true });
  // The row keeps full opacity; its box takes the disabled face in its own patch.
  expect(runtime.batches[1]?.ops).toContainEqual({
    op: "patch",
    id: row,
    props: {
      style: { set: expect.not.objectContaining({ opacity: 0.2917 }) },
      press: { set: false },
      focusable: { set: false },
      accessibility: {
        set: {
          role: "checkbox",
          state: { disabled: true, checked: false },
        },
      },
    },
  });
  expect(runtime.batches[1]?.ops).toHaveLength(2);
  // A press queued before the patch applied reaches no handler.
  runtime.press(row);
  expect(requests).toEqual([]);
  const fresh = realm();
  fresh.render("checkbox", { value: true, disabled: true });
  const props = createdProps(fresh.batches[0]).get(
    findCreated(fresh.batches[0], hasRole("checkbox")),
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

/**
 * The two shadows of a thumb, the wide one first: its only edge, in every state. The Slider's
 * native ones are held to the same file (`tests/slider.rs` in dekto-gpui), a line each of the
 * alpha out of 255, the distance down and the blur.
 */
const [WIDE_SHADOW, TIGHT_SHADOW] = readFileSync(
  new URL(
    "../../../crates/dekto-gpui/src/tests/thumb-shadows.txt",
    import.meta.url,
  ),
  "utf8",
)
  .trim()
  .split("\n")
  .map((line) => {
    const [alpha, offset_y, blur] = line.split(" ").map(Number);
    return { color: [0, 0, 0, alpha], offset_x: 0, offset_y, blur };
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
  const row = findCreated(mount, hasRole("switch"));
  const track = findCreated(mount, width(54));
  const thumb = findCreated(mount, width(32));
  const nodes = createdProps(mount);
  expect(nodes.get(row)).toMatchObject({
    press: true,
    focusable: "keyboard",
    accessibility: { role: "switch", state: { checked: false } },
  });
  const motion = readFileSync(
    new URL(
      "../../../crates/dekto-gpui/src/tests/switch-motion.txt",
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
      background: [0, 0, 0, 25, 255, 255, 255, 25],
      transition_duration: 150,
      transition_easing: "ease_out",
    },
  });
  expect(nodes.get(track)?.style).toMatchObject({
    height: { points: 24 },
    border_radius: 12,
    padding: [2, 2, 2, 2],
  });
  expect(nodes.get(thumb)?.style).toEqual({
    width: { points: 32 },
    height: { points: 20 },
    border_radius: 10,
    margin: [0, 0, 0, 0],
    shadow: WIDE_SHADOW,
    transition_duration: 150,
    transition_easing: "ease_out",
  });
  // The face fills the box that moves, so it needs no motion of its own.
  const [face] = childrenOf([mount]).get(thumb) ?? [];
  expect(nodes.get(face ?? -1)?.style).toEqual({
    height: { percent: 100 },
    border_radius: 10,
    background: WHITE,
    shadow: TIGHT_SHADOW,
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
            margin: [0, 0, 0, 18],
            shadow: WIDE_SHADOW,
          }),
        },
      },
    },
    {
      op: "patch",
      id: track,
      props: {
        style: { set: expect.objectContaining({ background: "accent" }) },
        // The same fill's grey in a window that is not key.
        inactive_style: {
          set: {
            background: [0, 0, 0, 36, 255, 255, 255, 36],
          },
        },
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
  expect(runtime.batches[2]?.ops[1]).toMatchObject({
    props: { inactive_style: "reset" },
  });
});

test("a disabled Switch has no press or focus and declares disabled", () => {
  const runtime = realm();
  runtime.render("switch", { value: true, disabled: true });
  const nodes = createdProps(runtime.batches[0]);
  const props = nodes.get(findCreated(runtime.batches[0], hasRole("switch")));
  expect(props).toMatchObject({
    style: { cursor: "default" },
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
    createdProps(runtime.batches[0]).get(
      findCreated(runtime.batches[0], hasRole("switch")),
    ),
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
  const props = createdProps(runtime.batches[0]).get(65536);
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
  expect(createdProps(runtime.batches[0]).get(sliderId(runtime))).toEqual({
    min: 0,
    max: 1,
    step: 0,
    default_value: 0,
    disabled: false,
    value_change: false,
    slide: false,
    focusable: true,
    style: { height: { points: 16 } },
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
  expect(createdProps(fresh.batches[0]).get(sliderId(fresh))).toMatchObject({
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
    { op: "append_text", id: 65539, text: ".6" },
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
  expect(createdProps(runtime.batches[0]).get(sliderId(runtime))).toMatchObject(
    {
      value: 0.25,
      value_change: false,
    },
  );
  expect(
    createdProps(runtime.batches[0]).get(sliderId(runtime)),
  ).not.toHaveProperty("default_value");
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
  expect(
    createdProps(runtime.batches[0]).get(sliderId(runtime)),
  ).not.toHaveProperty("default_value");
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
        style: { set: { height: { points: 16 }, width: { points: 220 } } },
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

/** The fill in a window that is not key: grey 170 in both appearances. */
const INACTIVE_BAR = [170, 170, 170, 255];
// NSProgressIndicator's empty part, 240 on white and 48 on the 30 window, and what its edge
// adds to it there, 32 and 29 of 255 in all (hue-12's offscreen probe, macOS 27.2).
const TRACK = [0, 0, 0, 15, 255, 255, 255, 20];
const EDGE = [0, 0, 0, 18, 255, 255, 255, 10];

/**
 * The Views of the one ProgressBar the first batch creates: the track, its edge if it has
 * one, the part of the bar that shows the fill, and the fill in it.
 */
function progressNodes(runtime: ReturnType<typeof realm>) {
  const [batch] = runtime.batches;
  const nodes = createdProps(batch);
  const children = childrenOf([batch]);
  const track = findCreated(batch, hasRole("progressbar"));
  const inside = children.get(track) ?? [];
  const shown = inside.at(-1) ?? -1;
  const [fill] = children.get(shown) ?? [];
  return {
    track: nodes.get(track),
    edge: inside.length > 1 ? nodes.get(inside[0] ?? -1) : undefined,
    shown: nodes.get(shown),
    fill: nodes.get(fill ?? -1),
    count: nodes.size,
    ids: { track, shown },
  };
}

/** What shows of a fill that is `percent` of the bar: 4 pt at least, cut square. */
const shownStyle = (percent: number) => ({
  width: { percent },
  min_width: { points: 4 },
  height: { percent: 100 },
  shrink: 0,
  overflow: "hidden",
});

test("ProgressBar is a progressbar track with a numeric value, an edge and a hidden fill", () => {
  const runtime = realm();
  runtime.render("progress", { value: 0.4, accessibilityLabel: "Uploading" });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const { track, edge, shown, fill, count } = progressNodes(runtime);
  expect(count).toBe(4);
  expect(track).toEqual({
    style: {
      width: { points: 160 },
      height: { points: 8 },
      border_radius: 4,
      background: TRACK,
    },
    accessibility: {
      role: "progressbar",
      label: "Uploading",
      value: { now: 0.4, min: 0, max: 1 },
    },
  });
  // Under the fill, as AppKit's is, so it is no border of the track's.
  expect(edge).toEqual({
    style: {
      position: "absolute",
      inset: [0, 0, 0, 0].map((points) => ({ points })),
      border_width: 0.5,
      border_radius: 4,
      border_color: EDGE,
    },
    accessibility: { hidden: true },
  });
  expect(shown).toEqual({
    style: shownStyle(40),
    accessibility: { hidden: true },
  });
  // A circle of the bar's height at least, so a short fill begins with the bar's round end.
  expect(fill).toEqual({
    style: {
      min_width: { points: 8 },
      height: { percent: 100 },
      border_radius: 4,
      background: "accent",
    },
    inactive_style: { background: INACTIVE_BAR },
  });
});

test("a ProgressBar with a track of the app's own has no edge", () => {
  for (const props of [
    { trackColor: "#0000ff" },
    { style: { backgroundColor: "#00ff00" } },
    { style: [{ width: 100 }, { borderWidth: 1, borderColor: "#00ff00" }] },
    { style: { borderRadius: 2 } },
    { style: { borderTopLeftRadius: 0 } },
  ]) {
    const runtime = realm();
    runtime.render("progress", { value: 0.4, ...props });
    expect(runtime.errors).toEqual([]);
    expect(progressNodes(runtime)).toMatchObject({ edge: undefined, count: 3 });
  }
  const runtime = realm();
  runtime.render("progress", {
    value: 0.4,
    color: "#ff0000",
    style: { width: 240, margin: 4, opacity: 0.5, backgroundColor: undefined },
  });
  expect(progressNodes(runtime).edge?.style).toMatchObject({
    border_color: EDGE,
  });
});

test("ProgressBar clamps finite values to 0..1 and shows that much of the fill", () => {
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
    const { track, shown } = progressNodes(runtime);
    expect(track?.accessibility).toEqual({
      role: "progressbar",
      value: { now, min: 0, max: 1 },
    });
    expect(shown?.style).toEqual(shownStyle(percent));
  }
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
  const { track, shown, fill } = progressNodes(runtime);
  expect(track?.style).toEqual({
    width: { points: 240 },
    height: { points: 6 },
    border_radius: 4,
    margin: [2, 2, 2, 2],
    background: [0, 255, 0, 255],
  });
  expect(shown?.style).toMatchObject({ width: { percent: 25 } });
  expect(fill?.style).toMatchObject({ background: [255, 0, 0, 255] });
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

// The default width is a definite size, which wins over a stretch, so a bar the app stretches
// takes the width its parent gives it. A grow keeps it: a width is only the basis a grow starts
// from, and the bar shrinks below it, as the on-screen probe of controls-1 showed.
test("ProgressBar leaves its default width out when the app's style stretches it", () => {
  const trackStyle = (style: unknown) => {
    const runtime = realm();
    runtime.render("progress", { value: 0.5, style });
    expect(runtime.errors).toEqual([]);
    return progressNodes(runtime).track?.style;
  };
  const bar = { height: { points: 8 }, border_radius: 4, background: TRACK };
  for (const [style, extra] of [
    [{ alignSelf: "stretch" }, { align_self: "stretch" }],
    [
      [{ alignSelf: "stretch" }, { margin: 4 }],
      { align_self: "stretch", margin: [4, 4, 4, 4] },
    ],
    // In a row only the minimum keeps the bar from its fill's width; an app's own replaces it.
    [
      { alignSelf: "stretch", minWidth: 40 },
      { align_self: "stretch", min_width: { points: 40 } },
    ],
  ] as const)
    expect(trackStyle(style), JSON.stringify(style)).toEqual({
      ...bar,
      min_width: { points: 160 },
      ...extra,
    });
  // An app's width still wins, and a style that does not stretch keeps 160.
  for (const [style, width] of [
    [{ alignSelf: "stretch", width: 200 }, 200],
    [{ alignSelf: "stretch", width: "50%" }, null],
    [{ flexGrow: 1 }, 160],
    [{ flex: 1 }, 160],
    [{ alignSelf: "center" }, 160],
    [[{ alignSelf: "stretch" }, { alignSelf: "auto" }], 160],
    [undefined, 160],
  ] as const) {
    const found = (trackStyle(style) as { width?: unknown } | undefined)?.width;
    if (width === null) expect(found).toEqual({ percent: 50 });
    else expect(found, JSON.stringify(style)).toEqual({ points: width });
  }
});

test("Slider has no default width, so an app's stretch or grow reaches it", () => {
  for (const [style, extra] of [
    [{ alignSelf: "stretch" }, { align_self: "stretch" }],
    [{ flexGrow: 1 }, { grow: 1 }],
  ] as const) {
    const runtime = realm();
    runtime.render("slider", { style });
    expect(
      createdProps(runtime.batches[0]).get(sliderId(runtime))?.style,
    ).toEqual({
      height: { points: 16 },
      ...extra,
    });
  }
});

test("a ProgressBar that starts or stops stretching patches its width in place", () => {
  const runtime = realm();
  runtime.render("progress", { value: 0.5 });
  runtime.render("progress", { value: 0.5, style: { alignSelf: "stretch" } });
  runtime.render("progress", { value: 0.5 });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(3);
  const { track, ids } = progressNodes(runtime);
  const styles = [1, 2, 3].map((count) =>
    currentStyles(runtime.batches.slice(0, count)).get(ids.track),
  );
  expect(styles[0]?.width).toEqual({ points: 160 });
  expect(styles[1]?.width).toBeUndefined();
  expect(styles[1]?.align_self).toBe("stretch");
  expect(styles[2]).toEqual(track?.style);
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
  const { track, edge, shown, fill } = progressNodes(runtime);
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
  for (const part of [edge, shown, fill])
    expect(part).not.toHaveProperty("hidden");
  for (const part of [edge, shown])
    expect(part?.accessibility).toEqual({ hidden: true });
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
  const { track, count } = progressNodes(runtime);
  expect(count).toBe(4);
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
      id: ids.shown,
      props: { style: { set: shownStyle(60) } },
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

test("Button creates one focusable Pressable with one Text and native overlays, and has no hover look", () => {
  const runtime = realm();
  runtime.render("button", { title: "Save", onPress() {} });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  const batch = runtime.batches[0];
  const button = findCreated(batch, hasRole("button"));
  expect(createdProps(batch).get(button)).toMatchObject({
    press: true,
    focusable: "keyboard",
    style: {
      background: "fill",
      border_radius: 6,
      padding: [4, 12, 4, 12],
    },
    pressed_style: { background: PRESSED_GREY },
    focus_ring: true,
    accessibility: { role: "button", label: "Save" },
  });
  expect(createdProps(batch).get(button)).not.toHaveProperty("hover_style");
  const creates = batch?.ops.filter((op) => op.op === "create");
  expect(creates).toHaveLength(3);
  const text = creates?.find((op) => "text" in op.kind);
  const raw = creates?.find((op) => "raw" in op.kind);
  expect(text).toMatchObject({ kind: { text: { style: { color: "label" } } } });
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
  const button = findCreated(runtime.batches[0], hasRole("button"));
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
  // The title Text takes the disabled ink in its own patch.
  expect(runtime.batches[1]?.ops).toContainEqual({
    op: "patch",
    id: button,
    props: {
      style: {
        set: expect.objectContaining({ background: [135, 135, 135, 21] }),
      },
      pressed_style: "reset",
      press: { set: false },
      focusable: { set: false },
      accessibility: {
        set: { role: "button", label: "Save", state: { disabled: true } },
      },
    },
  });
  expect(runtime.batches[1]?.ops).toHaveLength(2);
  runtime.press(button);
  expect(presses).toEqual(["first", "second"]);
  runtime.render("button", {
    title: "Save",
    onPress: () => presses.push("enabled again"),
  });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toContainEqual({
    op: "patch",
    id: button,
    props: {
      style: { set: expect.objectContaining({ background: "fill" }) },
      pressed_style: { set: { background: PRESSED_GREY } },
      press: { set: true },
      focusable: { set: "keyboard" },
      accessibility: { set: { role: "button", label: "Save" } },
    },
  });
  expect(runtime.batches[2]?.ops).toHaveLength(2);
  runtime.press(button);
  expect(presses).toEqual(["first", "second", "enabled again"]);
  const fresh = realm();
  fresh.render("button", { title: "Save", disabled: true, onPress() {} });
  const declaration = createdProps(fresh.batches[0]).get(
    findCreated(fresh.batches[0], hasRole("button")),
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
    style: { background: [135, 135, 135, 21] },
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
      createdProps(runtime.batches[0]).get(
        findCreated(runtime.batches[0], hasRole("button")),
      ),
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
  const declaration = createdProps(runtime.batches[0]).get(
    findCreated(runtime.batches[0], hasRole("button")),
  );
  expect(declaration).toMatchObject({
    focusable: "keyboard",
    style: { background: [128, 64, 32, 128] },
    hover_style: { background: [115, 58, 29, 128] },
    pressed_style: { background: [102, 51, 26, 128] },
  });
  expect(declaration).not.toHaveProperty("context_menu");
  expect(declaration?.style).not.toHaveProperty("width");
  expect(JSON.stringify(runtime.batches)).not.toContain("wrong");
});

test("Button changes its look in place, and an equal look sends nothing", () => {
  const runtime = realm();
  const render = (look: Record<string, unknown>) => {
    const sent = runtime.batches.length;
    runtime.render("button", { title: "Delete", ...look });
    return runtime.batches.slice(sent).flatMap((batch) => batch?.ops ?? []);
  };
  render({ variant: "accent", destructive: true });
  expect(render({ variant: "accent", destructive: true })).toEqual([]);
  const button = findCreated(runtime.batches[0], hasRole("button"));
  const text = runtime.batches[0]?.ops.find(
    (op) => op.op === "create" && "text" in op.kind,
  );
  const styled = (style: Record<string, unknown>) => ({
    set: expect.objectContaining(style),
  });
  // Losing the filled look also drops what only it declares, on both nodes.
  expect(render({ destructive: true })).toEqual([
    {
      op: "patch",
      id: text?.op === "create" ? text.id : undefined,
      props: {
        style: styled({ color: "destructive" }),
        inactive_style: "reset",
        selected_style: { set: { color: "selected_label" } },
      },
    },
    {
      op: "patch",
      id: button,
      props: {
        style: styled({ background: "fill" }),
        pressed_style: { set: { background: PRESSED_GREY } },
        inactive_style: "reset",
      },
    },
  ]);
  // The default, spelled out, is the default.
  expect(render({ destructive: true, variant: "standard" })).toEqual([]);
  // Untyped code can pass null, which also means the default.
  expect(render({ destructive: true, variant: null, color: null })).toEqual([]);
  expect(render({}).map((op) => op.op)).toEqual(["patch"]);
  expect(render({ destructive: false })).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("isDefault declares the default action and draws as accent, and a disabled Button keeps the declaration", () => {
  const runtime = realm();
  const render = (props: Record<string, unknown>) => {
    const sent = runtime.batches.length;
    runtime.render("button", { title: "Done", onPress() {}, ...props });
    return runtime.batches.slice(sent).flatMap((batch) => batch?.ops ?? []);
  };
  render({ isDefault: true });
  const button = findCreated(runtime.batches[0], hasRole("button"));
  expect(createdProps(runtime.batches[0]).get(button)).toMatchObject({
    press: true,
    default_action: true,
    style: { background: "accent" },
  });
  // The button's own patch of each change; its title only changes style.
  const patched = (props: Record<string, unknown>) =>
    render(props).flatMap((op) =>
      op.op === "patch" && op.id === button ? [op.props] : [],
    );
  expect(render({ isDefault: true })).toEqual([]);
  // The look is the accent one exactly, so only the declaration goes.
  expect(render({ variant: "accent" })).toEqual([
    { op: "patch", id: button, props: { default_action: { set: false } } },
  ]);
  expect(render({ variant: "accent", isDefault: false })).toEqual([]);
  expect(render({ variant: "accent", isDefault: true })).toEqual([
    { op: "patch", id: button, props: { default_action: { set: true } } },
  ]);
  // An explicit variant or a colour keeps its look and still declares the action.
  for (const look of [{ variant: "standard" }, { color: "#ff0000" }]) {
    const [props] = patched({ isDefault: true, ...look });
    expect(props).not.toHaveProperty("default_action");
    expect(props?.style).toEqual({
      set: expect.objectContaining({
        background: "color" in look ? [255, 0, 0, 255] : "fill",
      }),
    });
  }
  // Native tells a disabled default button from none by the declaration without `press`.
  for (const disabled of [true, false]) {
    const [props] = patched({ isDefault: true, disabled });
    expect(props).toMatchObject({ press: { set: !disabled } });
    expect(props).not.toHaveProperty("default_action");
  }
  expect(runtime.errors).toEqual([]);
  // Created disabled, and without an `onPress`, it declares the action and no press.
  for (const props of [{ disabled: true, onPress() {} }, {}]) {
    const still = realm();
    still.render("button", { title: "Done", isDefault: true, ...props });
    const [batch] = still.batches;
    const created = createdProps(batch).get(
      findCreated(batch, hasRole("button")),
    );
    expect(created).toMatchObject({ default_action: true });
    expect(created).not.toHaveProperty("press");
  }
});

test("a defaultAction of false is absence, so changing between the two sends nothing", () => {
  const runtime = realm();
  for (const props of [{}, { defaultAction: false }, {}])
    runtime.render("host", props);
  expect(runtime.batches).toHaveLength(1);
  expect(JSON.stringify(runtime.batches)).not.toContain("default_action");
  runtime.render("host", { defaultAction: true });
  expect(runtime.batches[1]?.ops).toMatchObject([
    { op: "patch", props: { default_action: { set: true } } },
  ]);
});

test("Button rejects malformed titles, flags, variants and colors before emitting", () => {
  const title = "Button title must be a string";
  const color = "Button color: invalid value bad";
  const variant =
    'Button variant must be "standard", "accent" or "borderless": filled';
  for (const [props, message] of [
    [{}, title],
    [{ title: 42 }, title],
    [{ title: "Save", disabled: "yes" }, "Button disabled must be boolean"],
    [{ title: "Save", color: "bad" }, color],
    [{ title: "Save", color: "bad", disabled: true }, color],
    [
      { title: "Save", destructive: "yes" },
      "Button destructive must be boolean",
    ],
    [{ title: "Save", isDefault: "yes" }, "Button isDefault must be boolean"],
    [{ title: "Save", variant: "filled" }, variant],
    [
      { title: "Save", variant: "filled", color: "#ff0000", disabled: true },
      variant,
    ],
  ] as const) {
    const runtime = realm();
    runtime.render("button", props);
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toContain(`TypeError: ${message}`);
  }
});
