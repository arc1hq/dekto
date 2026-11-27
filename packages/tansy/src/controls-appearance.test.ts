import { expect, test } from "vitest";
import { created, currentStyles } from "./batch-styles.test-helper.js";
import { over } from "./contrast.test-helper.js";
import type { Batch } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Checkbox, Switch, ProgressBar and RadioGroup in both appearances (DARK-3), through the
// real reconciler and emitter, as native would receive them.
const source = `import React from 'react';
import {createRoot, Checkbox, ProgressBar, RadioGroup, Switch, View} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
globalThis.api = {
  panel(props) {
    root.render(h(View, null,
      h(Checkbox, {value: false, ...props.checkbox}),
      h(Checkbox, {value: true, ...props.checkbox}),
      h(Checkbox, {value: 'mixed', ...props.checkbox}),
      h(Switch, {value: false, ...props.switch}),
      h(Switch, {value: true, ...props.switch}),
      h(ProgressBar, {value: 0.5, ...props.progress}),
      h(RadioGroup, {value: 'a', ...props.radio},
        h(RadioGroup.Item, {value: 'a', label: 'A'}),
        h(RadioGroup.Item, {value: 'b', label: 'B'}))));
  },
  // ProgressBar reads the appearance, so it is called inside a render to see its element.
  progressNow(value) {
    function Probe() {
      globalThis.progressNow = ProgressBar({value}).props.accessibilityValue.now;
      return null;
    }
    root.render(h(Probe));
  },
};`;
const script = await compile(source);

type Scheme = "light" | "dark" | null;
type PanelProps = Partial<
  Record<"checkbox" | "switch" | "progress" | "radio", Record<string, unknown>>
>;

function realm(scheme: Scheme) {
  // The controls read the appearance, which a version 3 host serves.
  const realm = createRealm(script, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as {
    panel(props: PanelProps): void;
    progressNow(value: number): void;
  };
  return {
    batches: realm.batches,
    errors: realm.errors,
    panel(props: PanelProps = {}) {
      api.panel(props);
      realm.drain();
    },
    /** The `now` of the element ProgressBar returns for `value`. */
    progressNow(value: number): unknown {
      api.progressNow(value);
      realm.drain();
      return realm.globals.progressNow;
    },
    /** A live appearance change, as native samples it, then its commits. */
    flip(next: Scheme) {
      if (!realm.listensToEnvironment())
        throw new Error("nothing listens to appearance");
      realm.publish({ color_scheme: next });
    },
  };
}

/** Each node's children after `batches`, in order. */
function childrenOf(batches: (Batch | undefined)[]): Map<number, number[]> {
  const children = new Map<number, number[]>();
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "append" && op.op !== "insert") continue;
      const list = children.get(op.parent) ?? [];
      const at = op.op === "insert" ? list.indexOf(op.before) : list.length;
      list.splice(at, 0, op.child);
      children.set(op.parent, list);
    }
  return children;
}

/** The colours the panel's controls draw after every batch so far. */
function look(batches: (Batch | undefined)[]) {
  const styles = currentStyles(batches);
  const focus = new Map(
    created(batches).map((node) => [node.id, node.props.focus_style]),
  );
  const tree = childrenOf(batches);
  const child = (id: number | undefined, index = 0) => {
    const found = tree.get(id ?? -1)?.[index];
    if (found === undefined)
      throw new Error(`node ${id} has no child ${index}`);
    return found;
  };
  const style = (id: number) => styles.get(id);
  const ring = (id: number | undefined) => focus.get(id ?? -1)?.border_color;
  const [panel] = tree.get(0) ?? [];
  const rows = tree.get(panel ?? -1) ?? [];
  const [box0, box1, box2, switch0, switch1, progress, radios] = rows;
  const checkbox = (row: number | undefined) => {
    const box = child(row);
    const mark = tree.get(box)?.[0];
    return {
      ring: ring(row),
      fill: style(box)?.background,
      border: style(box)?.border_color,
      mark:
        mark === undefined
          ? undefined
          : (style(mark)?.color ?? style(mark)?.background),
    };
  };
  const toggle = (row: number | undefined) => {
    const track = child(row);
    return {
      ring: ring(row),
      track: style(track)?.background,
      thumb: style(child(track))?.background,
    };
  };
  const radio = (row: number) => {
    const circle = child(row);
    const dot = child(circle);
    return {
      ring: ring(row),
      face: style(circle)?.background,
      edge: style(circle)?.border_color,
      dot: style(dot)?.background,
      dotOpacity: style(dot)?.opacity,
    };
  };
  return {
    checkboxes: [box0, box1, box2].map(checkbox),
    switches: [switch0, switch1].map(toggle),
    progress: {
      track: style(progress ?? -1)?.background,
      fill: style(child(progress))?.background,
    },
    radios: (tree.get(radios ?? -1) ?? []).map(radio),
  };
}

const ACCENT = [0, 122, 255, 255];
const WHITE = [255, 255, 255, 255];
const CLEAR = [0, 0, 0, 0];
const BORDER = [140, 144, 150, 255];

// The shipped Light controls, unchanged by DARK-3.
const LIGHT_LOOK = {
  checkboxes: [
    { ring: ACCENT, fill: WHITE, border: BORDER, mark: undefined },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
  ],
  switches: [
    { ring: ACCENT, track: [201, 204, 209, 255], thumb: WHITE },
    { ring: ACCENT, track: ACCENT, thumb: WHITE },
  ],
  progress: { track: [217, 220, 225, 255], fill: ACCENT },
  radios: [
    { ring: ACCENT, face: WHITE, edge: ACCENT, dot: ACCENT, dotOpacity: 1 },
    { ring: ACCENT, face: WHITE, edge: BORDER, dot: ACCENT, dotOpacity: 0 },
  ],
};

// AppKit under darkAqua, drawn offscreen (DARK-3): an off NSButton checkbox or radio is
// one flat face of white at 25/255 with no stroke, and so is an off NSSwitch track; the
// NSSwitch thumb is white at 221/255 in both states; the NSProgressIndicator track is
// white at 20/255. Filled states keep the accent and white marks of Light.
const OFF_FACE = [255, 255, 255, 25];
const DARK_THUMB = [255, 255, 255, 221];
const DARK_LOOK = {
  checkboxes: [
    { ring: ACCENT, fill: OFF_FACE, border: CLEAR, mark: undefined },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
  ],
  switches: [
    { ring: ACCENT, track: OFF_FACE, thumb: DARK_THUMB },
    { ring: ACCENT, track: ACCENT, thumb: DARK_THUMB },
  ],
  progress: { track: [255, 255, 255, 20], fill: ACCENT },
  radios: [
    { ring: ACCENT, face: OFF_FACE, edge: ACCENT, dot: ACCENT, dotOpacity: 1 },
    { ring: ACCENT, face: OFF_FACE, edge: CLEAR, dot: ACCENT, dotOpacity: 0 },
  ],
};

test.each([
  ["light", LIGHT_LOOK],
  [null, LIGHT_LOOK],
  ["dark", DARK_LOOK],
] as const)(
  "the default controls follow the %s appearance",
  (scheme, expected) => {
    const runtime = realm(scheme);
    runtime.panel();
    expect(runtime.errors).toEqual([]);
    expect(runtime.batches).toHaveLength(1);
    expect(look(runtime.batches)).toEqual(expected);
  },
);

test("a live flip repaints every control in one patch batch each way", () => {
  const runtime = realm("light");
  runtime.panel();
  runtime.flip("dark");
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops.every((op) => op.op === "patch")).toBe(true);
  expect(look(runtime.batches)).toEqual(DARK_LOOK);
  runtime.flip("light");
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops.every((op) => op.op === "patch")).toBe(true);
  expect(look(runtime.batches)).toEqual(LIGHT_LOOK);
  // A flip to the same appearance sends nothing.
  runtime.flip("light");
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

/** The look of a fresh panel rendered once with `props` in `scheme`. */
function lookOf(scheme: "light" | "dark", props: PanelProps) {
  const runtime = realm(scheme);
  runtime.panel(props);
  expect(runtime.errors).toEqual([]);
  return look(runtime.batches);
}

const RED = [255, 0, 0, 255];
const GREEN = [0, 255, 0, 255];
const BLUE = [0, 0, 255, 255];
const INK = [18, 52, 86, 255];

test.each(["light", "dark"] as const)(
  "app colours win over the %s controls",
  (scheme) => {
    const colours = lookOf(scheme, {
      checkbox: { color: "#ff0000" },
      switch: {
        trackColor: { false: "#00ff00", true: "#0000ff" },
        thumbColor: "#123456",
      },
      progress: { color: "#ff0000", trackColor: "#00ff00" },
      radio: { color: "#0000ff" },
    });
    // `color` fills and rings a checked or mixed box; an off box keeps the default face.
    expect(colours.checkboxes.slice(1)).toEqual([
      { ring: RED, fill: RED, border: RED, mark: WHITE },
      { ring: RED, fill: RED, border: RED, mark: WHITE },
    ]);
    expect(colours.checkboxes[0]?.ring).toEqual(RED);
    expect(colours.switches).toEqual([
      { ring: BLUE, track: GREEN, thumb: INK },
      { ring: BLUE, track: BLUE, thumb: INK },
    ]);
    expect(colours.progress).toEqual({ track: GREEN, fill: RED });
    expect(
      colours.radios.map(({ ring, edge, dot }) => ({ ring, edge, dot })),
    ).toEqual([
      { ring: BLUE, edge: BLUE, dot: BLUE },
      {
        ring: BLUE,
        edge: scheme === "dark" ? CLEAR : BORDER,
        dot: BLUE,
      },
    ]);
    // A style background replaces the default track; an explicit trackColor wins over it.
    const styled = { style: { backgroundColor: "#123456" } };
    expect(lookOf(scheme, { progress: styled }).progress.track).toEqual(INK);
    expect(
      lookOf(scheme, { progress: { ...styled, trackColor: "#00ff00" } })
        .progress.track,
    ).toEqual(GREEN);
  },
);

test("ProgressBar canonicalizes -0 before anything reaches the wire", () => {
  const runtime = realm(null);
  expect(Object.is(runtime.progressNow(-0), 0)).toBe(true);
  expect(runtime.errors).toEqual([]);
});

// AppKit's disabled control ink, `NSColor.disabledControlTextColor`, is black or white
// at 63/255 under aqua and darkAqua (a headless NSColor probe, macOS 26.5); desk-1
// measured disabled AppKit text at 191 and 192 on white. A disabled toggle fades its
// row, so its label, drawn in the unset label ink (216/255), lands on that ink.
test.each([
  ["light", [0, 0, 0, 216], [255, 255, 255, 255], 192],
  ["dark", [255, 255, 255, 216], [30, 30, 30, 255], 86],
] as const)(
  "a disabled %s toggle's unset label draws in AppKit's disabled control ink",
  (scheme, label, window, ink) => {
    const runtime = realm(scheme);
    const disabled = { disabled: true };
    runtime.panel({
      checkbox: disabled,
      switch: disabled,
      radio: { enabled: false },
    });
    const styles = currentStyles(runtime.batches);
    const [panel] = childrenOf(runtime.batches).get(0) ?? [];
    const rows = childrenOf(runtime.batches).get(panel ?? -1) ?? [];
    const radios = childrenOf(runtime.batches).get(rows[6] ?? -1) ?? [];
    const toggles = [...rows.slice(0, 5), ...radios];
    expect(toggles).toHaveLength(7);
    for (const row of toggles) {
      const opacity = styles.get(row)?.opacity;
      expect(opacity).toBe(0.2917);
      const drawn = over(label, window, opacity);
      expect(drawn.slice(0, 3).map(Math.round)).toEqual([ink, ink, ink]);
    }
    expect(runtime.errors).toEqual([]);
  },
);
