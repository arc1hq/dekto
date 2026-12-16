import { expect, test } from "vitest";
import { created, currentStyles, drawnIn } from "./batch-styles.test-helper.js";
import { contrast, over, type Rgba } from "./contrast.test-helper.js";
import type { Batch } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Checkbox, Switch, ProgressBar and RadioGroup in both appearances (DARK-3), through the
// real reconciler and emitter, as native would receive them, and then in the colours that
// native draws for what it received (HUE-1).
const source = `import React from 'react';
import {createRoot, Button, Checkbox, ProgressBar, RadioGroup, Switch, Text, View} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
// Each Checkbox and Switch gets an app label, as apps pass one, unless props.label
// replaces it.
const label = (props, text) => 'label' in props ? props.label : h(Text, null, text);
globalThis.api = {
  panel(props) {
    root.render(h(View, null,
      h(Checkbox, {value: false, ...props.checkbox}, label(props, 'Off')),
      h(Checkbox, {value: true, ...props.checkbox}, label(props, 'On')),
      h(Checkbox, {value: 'mixed', ...props.checkbox}, label(props, 'Mixed')),
      h(Switch, {value: false, ...props.switch}, label(props, 'Off')),
      h(Switch, {value: true, ...props.switch}, label(props, 'On')),
      h(ProgressBar, {value: 0.5, ...props.progress}),
      h(RadioGroup, {value: 'a', ...props.radio},
        h(RadioGroup.Item, {value: 'a', label: 'A'}),
        h(RadioGroup.Item, {value: 'b', label: 'B'})),
      h(Button, {title: 'Save', ...props.button})));
  },
  button(props) { root.render(h(Button, {title: 'Save', ...props})) },
  // The element ProgressBar returns, before anything reads it.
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
  Record<
    "checkbox" | "switch" | "progress" | "radio" | "button",
    Record<string, unknown>
  >
> & { label?: unknown };

function realm(scheme: Scheme) {
  // A host that serves the appearance, so a control that read it would be seen to.
  const realm = createRealm(script, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as {
    panel(props: PanelProps): void;
    button(props: Record<string, unknown>): void;
    progressNow(value: number): void;
  };
  return {
    batches: realm.batches,
    errors: realm.errors,
    panel(props: PanelProps = {}) {
      api.panel(props);
      realm.drain();
    },
    /** A Button on its own, with no other control beside it. */
    button(props: Record<string, unknown>) {
      api.button(props);
      realm.drain();
    },
    listensToEnvironment: realm.listensToEnvironment,
    /** The `now` of the element ProgressBar returns for `value`. */
    progressNow(value: number): unknown {
      api.progressNow(value);
      realm.drain();
      return realm.globals.progressNow;
    },
    /** A live appearance change, as native samples it, then its commits. */
    flip(next: Scheme) {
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

/**
 * The colours a window in `scheme` draws the panel's controls in after `sent`. One that is
 * not `key` lays each node's `inactive_style` over its style, as native does, and is for a
 * panel of one batch.
 */
function look(sent: (Batch | undefined)[], scheme: Scheme, key = true) {
  const batches = drawnIn(sent, scheme);
  const styles = currentStyles(batches);
  if (!key)
    for (const { id, props } of created(batches))
      styles.set(id, { ...styles.get(id), ...props.inactive_style });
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

// The shipped Light controls; the off switch track is NSSwitch's black at 25/255
// (look-5), the mirror of Dark's white at 25/255.
const LIGHT_LOOK = {
  checkboxes: [
    { ring: ACCENT, fill: WHITE, border: BORDER, mark: undefined },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
  ],
  switches: [
    { ring: ACCENT, track: [0, 0, 0, 25], thumb: WHITE },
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
// NSSwitch thumb is white in every state (hue-10's probe); the NSProgressIndicator track is
// white at 20/255. Filled states keep the accent and white marks of Light.
const OFF_FACE = [255, 255, 255, 25];
const DARK_LOOK = {
  checkboxes: [
    { ring: ACCENT, fill: OFF_FACE, border: CLEAR, mark: undefined },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
    { ring: ACCENT, fill: ACCENT, border: ACCENT, mark: WHITE },
  ],
  switches: [
    { ring: ACCENT, track: OFF_FACE, thumb: WHITE },
    { ring: ACCENT, track: ACCENT, thumb: WHITE },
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
    expect(look(runtime.batches, scheme)).toEqual(expected);
  },
);

test("no control reads the appearance, and a change of it sends nothing", () => {
  for (const props of [
    {},
    {
      checkbox: { disabled: true },
      switch: { disabled: true },
      radio: { enabled: false },
    },
  ]) {
    const light = realm("light");
    light.panel(props);
    expect(light.listensToEnvironment()).toBe(false);
    light.flip("dark");
    light.panel(props);
    expect(light.batches).toHaveLength(1);
    expect(light.errors).toEqual([]);
    // The same batch in a window that opens in Dark.
    const dark = realm("dark");
    dark.panel(props);
    expect(dark.batches).toEqual(light.batches);
  }
});

// "One accent everywhere" (HUE-1): the person's accent colour is a name, so Button,
// Checkbox, Switch, RadioGroup and ProgressBar draw the one native reads.
test("every default fill and focus ring of a control is the accent by its name", () => {
  const runtime = realm("light");
  runtime.panel();
  expect(runtime.errors).toEqual([]);
  const ACCENT_BLUE = "[0,122,255,255]";
  expect(JSON.stringify(runtime.batches)).not.toContain(ACCENT_BLUE);
  const nodes = created(runtime.batches);
  const rings = nodes.map((node) => node.props.focus_style?.border_color);
  // Three checkboxes, two switches and two radios; Button's ring is its own pale blue.
  expect(rings.filter((ring) => ring === "accent")).toHaveLength(7);
  const fills = nodes.map((node) => node.props.style?.background);
  // Two filled boxes, the on track, the bar, and each radio's dot, seen or not.
  expect(fills.filter((fill) => fill === "accent")).toHaveLength(6);
});

// look-5's headless probe of an enabled off NSSwitch: one flat track of black (aqua) or
// white (darkAqua) at 25/255, 230 on white and 52 on the 30 Dark window. desk-5 read
// 227 to 229 on screen away from the thumb (223 to 225 inside its shadow, the numbers
// it first recorded) over a 249 to 254 window, and 52 in Dark. Before look-5 the Light
// track was an opaque #c9ccd1, 201.
test.each([
  ["light", 255, 230],
  ["dark", 30, 52],
] as const)(
  "an enabled %s off switch track is NSSwitch's 25/255 ink",
  (scheme, window, level) => {
    const runtime = realm(scheme);
    runtime.panel();
    expect(runtime.errors).toEqual([]);
    const track = look(runtime.batches, scheme).switches[0]
      ?.track as unknown as Rgba;
    const ground = [window, window, window, 255] as const;
    expect(Math.round(over(track, ground)[0])).toBe(level);
  },
);

/** The look of a fresh panel rendered once with `props` in `scheme`. */
function lookOf(scheme: "light" | "dark", props: PanelProps, key = true) {
  const runtime = realm(scheme);
  runtime.panel(props);
  expect(runtime.errors).toEqual([]);
  return look(runtime.batches, scheme, key);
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
// measured disabled AppKit text at 191 and 192 on white. A disabled toggle fades only
// its label, so the label, drawn in the unset label ink (216/255), lands on that ink,
// while the row and its face keep full opacity.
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
    const tree = childrenOf(runtime.batches);
    const [panel] = tree.get(0) ?? [];
    const rows = tree.get(panel ?? -1) ?? [];
    const radios = tree.get(rows[6] ?? -1) ?? [];
    const toggles = [...rows.slice(0, 5), ...radios];
    expect(toggles).toHaveLength(7);
    const texts = new Set(
      created(runtime.batches)
        .filter((node) => node.props.style?.font_size !== 12)
        .map((node) => node.id),
    );
    for (const row of toggles) {
      expect(styles.get(row)?.opacity).toBeUndefined();
      expect(styles.get(row)?.cursor).toBe("default");
      // The row holds the control, then the label: the app's children in one View
      // (Checkbox, Switch) or RadioGroup's own Text.
      const [control, faded, ...rest] = tree.get(row) ?? [];
      expect(rest).toEqual([]);
      expect(styles.get(control ?? -1)?.opacity).toBeUndefined();
      const opacity = styles.get(faded ?? -1)?.opacity;
      expect(opacity).toBe(0.2917);
      const text = texts.has(faded ?? -1) ? faded : tree.get(faded ?? -1)?.[0];
      expect(styles.get(text ?? -1)?.color).toBeUndefined();
      const drawn = over(label, window, opacity);
      expect(drawn.slice(0, 3).map(Math.round)).toEqual([ink, ink, ink]);
    }
    expect(runtime.errors).toEqual([]);
  },
);

// The label View lays the app's children out as the row did (row, centred, gap 8), and
// disabling changes only its opacity, so the label neither moves nor remounts. It keeps
// no min-content floor, so an app Text with `minWidth: 0` wraps inside a narrow row
// (dekto-gpui `toggle_label`); with a floor the View could not shrink below the line.
const LABEL = {
  direction: "row",
  align: "center",
  gap: 8,
  min_width: { points: 0 },
};

test("a toggle's app label sits in one row View that only fades when disabled", () => {
  const runtime = realm("light");
  runtime.panel();
  const labels = () => {
    const styles = currentStyles(runtime.batches);
    const tree = childrenOf(runtime.batches);
    const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
    return rows.slice(0, 5).map((row) => {
      const label = tree.get(row)?.[1] ?? -1;
      return { label, style: styles.get(label), text: tree.get(label) };
    });
  };
  const enabled = labels();
  for (const { style, text } of enabled) {
    expect(style).toEqual(LABEL);
    expect(text).toHaveLength(1);
  }
  runtime.panel({ checkbox: { disabled: true }, switch: { disabled: true } });
  const disabled = labels();
  disabled.forEach(({ label, style, text }, index) => {
    expect(label).toBe(enabled[index]?.label);
    expect(text).toEqual(enabled[index]?.text);
    expect(style).toEqual({ ...LABEL, opacity: 0.2917 });
  });
});

// RadioGroup's label is its own Text, directly in the row, so it carries no min-content
// floor and a long label wraps inside a narrow group (dekto-gpui `toggle_label`); an
// app's labelStyle still wins.
test("a RadioGroup label keeps no min-content floor unless labelStyle sets one", () => {
  const labelsOf = (radio: Record<string, unknown>) => {
    const runtime = realm("light");
    runtime.panel({ radio });
    expect(runtime.errors).toEqual([]);
    const styles = currentStyles(runtime.batches);
    const tree = childrenOf(runtime.batches);
    const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
    const items = tree.get(rows[6] ?? -1) ?? [];
    expect(items).toHaveLength(2);
    return items.map((item) => styles.get(tree.get(item)?.[1] ?? -1));
  };
  for (const style of labelsOf({}))
    expect(style).toEqual({ min_width: { points: 0 } });
  for (const style of labelsOf({ labelStyle: { minWidth: 40, fontSize: 15 } }))
    expect(style).toEqual({ min_width: { points: 40 }, font_size: 15 });
});

// A face (Checkbox box, Switch track, radio circle) never shrinks: a long label that
// overflows or wraps would otherwise take its width (dekto-gpui `toggle_label`).
test("a toggle's face never shrinks beside a long label", () => {
  const runtime = realm("light");
  runtime.panel();
  expect(runtime.errors).toEqual([]);
  const styles = currentStyles(runtime.batches);
  const tree = childrenOf(runtime.batches);
  const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
  const radios = tree.get(rows[6] ?? -1) ?? [];
  const toggles = [...rows.slice(0, 5), ...radios];
  expect(toggles).toHaveLength(7);
  for (const row of toggles) {
    const face = tree.get(row)?.[0] ?? -1;
    expect(styles.get(face)?.shrink).toBe(0);
  }
});

test("a toggle with no label has no label View", () => {
  for (const empty of [null, false, true, undefined]) {
    const runtime = realm("light");
    runtime.panel({ label: empty });
    const tree = childrenOf(runtime.batches);
    const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
    for (const row of rows.slice(0, 5)) expect(tree.get(row)).toHaveLength(1);
  }
});

// AppKit's disabled faces, all from offscreen probes (cacheDisplay over black and over
// white, solved for alpha). look-2's: an off face or track is black or white at 13/255 (242 on
// white and 41 on the 30 window, as desk-2 read them on screen). hue-10's, in a window
// that answers that it is key: a checked box and a selected radio are black or white at 19/255
// with a mark that totals 80 in Light and 77 in Dark, whatever the accent, only an on
// switch keeps the accent, at 180/255, and the thumb is white on and off. desk-22 read the same faces on screen: 236 and 46, and
// (95,157,247) and (33,98,188) for the switch.
const LIGHT_OFF = [0, 0, 0, 13];
const DARK_OFF = [255, 255, 255, 13];
const disabledLook = (
  off: number[],
  fill: number[],
  mark: number[],
  track: number[],
) => ({
  checkboxes: [
    { ring: undefined, fill: off, border: CLEAR, mark: undefined },
    { ring: undefined, fill, border: CLEAR, mark },
    { ring: undefined, fill, border: CLEAR, mark },
  ],
  switches: [
    { ring: undefined, track: off, thumb: WHITE },
    { ring: undefined, track, thumb: WHITE },
  ],
  progress: { track: expect.anything(), fill: ACCENT },
  radios: [
    { ring: undefined, face: fill, edge: CLEAR, dot: mark, dotOpacity: 1 },
    { ring: undefined, face: off, edge: CLEAR, dot: mark, dotOpacity: 0 },
  ],
});

test.each([
  [
    "light",
    disabledLook(LIGHT_OFF, [0, 0, 0, 19], [0, 0, 0, 66], [28, 116, 244, 180]),
    { window: 255, off: 242, on: 236, mark: 175, track: [95, 157, 247] },
  ],
  [
    "dark",
    disabledLook(
      DARK_OFF,
      [255, 255, 255, 19],
      [255, 255, 255, 63],
      [34, 127, 254, 180],
    ),
    { window: 30, off: 41, on: 47, mark: 98, track: [33, 98, 188] },
  ],
] as const)(
  "disabled %s controls draw AppKit's disabled faces at full opacity",
  (scheme, expected, screen) => {
    const runtime = realm(scheme);
    runtime.panel({
      checkbox: { disabled: true },
      switch: { disabled: true },
      radio: { enabled: false },
    });
    expect(runtime.errors).toEqual([]);
    const drawn = look(runtime.batches, scheme);
    expect(drawn).toEqual(expected);
    const ground = [screen.window, screen.window, screen.window, 255] as const;
    const off = drawn.checkboxes[0]?.fill as unknown as Rgba;
    expect(Math.round(over(off, ground)[0])).toBe(screen.off);
    const fill = over(drawn.checkboxes[1]?.fill as unknown as Rgba, ground);
    expect(Math.round(fill[0])).toBe(screen.on);
    const mark = over(drawn.checkboxes[1]?.mark as unknown as Rgba, fill);
    expect(Math.round(mark[0])).toBe(screen.mark);
    const track = over(drawn.switches[1]?.track as unknown as Rgba, ground);
    screen.track.forEach((level, index) => {
      expect(Math.abs((track[index] ?? 0) - level)).toBeLessThanOrEqual(1);
    });
  },
);

// A disabled NSButton checkbox or radio with an app's `bezelColor` or `contentTintColor` is
// the same grey as one without, so only a Switch draws an app's colour while disabled.
test.each(["light", "dark"] as const)(
  "only a disabled %s Switch draws an app colour, at AppKit's dimmed alpha",
  (scheme) => {
    const disabled = {
      checkbox: { disabled: true },
      switch: { disabled: true },
      radio: { enabled: false },
    };
    const colours = lookOf(scheme, {
      checkbox: { color: "#ff0000", ...disabled.checkbox },
      switch: {
        trackColor: { true: "#0000ff", false: "#00ff00" },
        ...disabled.switch,
      },
      radio: { color: "rgb(0, 255, 0)", ...disabled.radio },
    });
    const plain = lookOf(scheme, disabled);
    expect(colours.checkboxes).toEqual(plain.checkboxes);
    expect(colours.radios).toEqual(plain.radios);
    expect(colours.switches[0]?.track).toEqual([0, 255, 0, 111]);
    expect(colours.switches[1]?.track).toEqual([0, 0, 255, 180]);
  },
);

// hue-5d's offscreen probe (macOS 27.2) of NSButton's checkbox and radio and of NSSwitch, in
// a window that answers that it is not key: a filled face is black or white at 36/255 with
// no stroke, 19/255 when disabled, whatever the accent, `bezelColor` or `contentTintColor`.
// The pixels of a mark over it total 222/255, and disabled 80 in Light and 77 in Dark. Off
// faces, off tracks and the thumb are those of a key window.
const APP_COLOURS: PanelProps = {
  checkbox: { color: "#ff0000" },
  switch: { trackColor: { true: "#0000ff" } },
  radio: { color: "#00ff00" },
};
const DISABLED: PanelProps = {
  checkbox: { disabled: true },
  switch: { disabled: true },
  radio: { enabled: false },
};
const DISABLED_APP_COLOURS: PanelProps = {
  checkbox: { ...APP_COLOURS.checkbox, ...DISABLED.checkbox },
  switch: { ...APP_COLOURS.switch, ...DISABLED.switch },
  radio: { ...APP_COLOURS.radio, ...DISABLED.radio },
};

test.each([
  ["light", "enabled", [{}, APP_COLOURS], 0, 36, 222],
  ["dark", "enabled", [{}, APP_COLOURS], 255, 36, 222],
  ["light", "disabled", [DISABLED, DISABLED_APP_COLOURS], 0, 19, 80],
  ["dark", "disabled", [DISABLED, DISABLED_APP_COLOURS], 255, 19, 77],
] as const)(
  "in a window that is not key the filled %s toggles are grey, %s",
  (scheme, _state, panels, grey, face, mark) => {
    const fill = [grey, grey, grey, face];
    for (const props of panels) {
      const active = lookOf(scheme, props);
      const drawn = lookOf(scheme, props, false);
      const [off, ...filled] = drawn.checkboxes;
      expect(off).toEqual(active.checkboxes[0]);
      expect(filled).toHaveLength(2);
      const [offSwitch, onSwitch] = drawn.switches;
      expect(offSwitch).toEqual(active.switches[0]);
      expect(onSwitch).toEqual({ ...active.switches[1], track: fill });
      const [chosen, other] = drawn.radios;
      expect(other).toEqual(active.radios[1]);
      expect(chosen).toMatchObject({ face: fill, edge: CLEAR, dotOpacity: 1 });
      const inks = [chosen?.dot];
      for (const box of filled) {
        expect(box).toMatchObject({ fill, border: CLEAR });
        inks.push(box.mark);
      }
      for (const ink of inks) {
        const [red, green, blue, alpha] = ink as unknown as Rgba;
        expect([red, green, blue]).toEqual([grey, grey, grey]);
        const total = 255 * (1 - (1 - alpha / 255) * (1 - face / 255));
        expect(Math.abs(total - mark)).toBeLessThan(1);
      }
    }
  },
);

// The same probe of NSProgressIndicator's bar: opaque grey 170 in both appearances, under
// every accent. Its track does not change.
test.each(["light", "dark"] as const)(
  "in a window that is not key the %s progress fill is grey 170, whatever its colour",
  (scheme) => {
    for (const color of [undefined, "#ff0000"]) {
      const progress = color === undefined ? {} : { color };
      const { track } = lookOf(scheme, { progress }).progress;
      expect(lookOf(scheme, { progress }, false).progress).toEqual({
        track,
        fill: [170, 170, 170, 255],
      });
    }
  },
);

test("disabling and enabling a toggle patches it in place both ways", () => {
  const runtime = realm("dark");
  runtime.panel();
  runtime.panel({
    checkbox: { disabled: true },
    switch: { disabled: true },
    radio: { enabled: false },
  });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops.every((op) => op.op === "patch")).toBe(true);
  runtime.panel();
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops.every((op) => op.op === "patch")).toBe(true);
  expect(look(runtime.batches, "dark")).toEqual(DARK_LOOK);
  expect(runtime.errors).toEqual([]);
});

// AppKit's disabled push button, from look-2's offscreen probe of a disabled NSButton:
// a face of black (aqua) or white (darkAqua) at 10/255 and the title in
// disabledControlTextColor over it. desk-1 and desk-2 read 182 on 245 in Light and 92 on
// 38 in Dark on screen. The low contrast is AppKit's design for a disabled title.
test.each([
  ["light", [0, 0, 0, 216], 255, 245, 184.5, 1.81],
  ["dark", [255, 255, 255, 216], 30, 38.7, 92.2, 2.25],
] as const)(
  "a disabled %s Button draws AppKit's disabled push button",
  (scheme, label, window, face, title, ratio) => {
    for (const color of [undefined, "#ff0000"]) {
      const runtime = realm(scheme);
      runtime.panel({
        button: { disabled: true, ...(color === undefined ? {} : { color }) },
      });
      expect(runtime.errors).toEqual([]);
      const styles = currentStyles(runtime.batches);
      const tree = childrenOf(runtime.batches);
      const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
      const button = styles.get(rows[7] ?? -1);
      // One translucent grey for both appearances, whatever the app's accent.
      expect(button?.background).toEqual([135, 135, 135, 21]);
      expect(button?.opacity).toBeUndefined();
      const text = styles.get(tree.get(rows[7] ?? -1)?.[0] ?? -1);
      expect(text).toEqual({
        font_size: 13,
        line_height: 16,
        opacity: 0.2917,
      });
      const ground = [window, window, window, 255] as const;
      const drawnFace = over(button?.background as unknown as Rgba, ground);
      expect(drawnFace[0]).toBeCloseTo(face, 0);
      const drawnTitle = over(label, drawnFace, text?.opacity);
      expect(drawnTitle[0]).toBeCloseTo(title, 0);
      expect(contrast(drawnTitle, drawnFace)).toBeCloseTo(ratio, 2);
    }
  },
);

// Every cell of HUE-1's table of Button looks: the four columns, and what each draws at
// rest and in each state. Names and the pair are what native resolves per window, so the
// "Increase Contrast" row is a look whose colours are names, or numbers with `color`.
// look-d's offscreen probe of NSButton (macOS 27.2): the face black or white at 20/255,
// which is "fill", and 43/255 while held; 24 pt high; no hover. hue-5c's probe has the
// borderless column.
const FILL = "fill";
const HELD = [0, 0, 0, 43, 255, 255, 255, 43];
const DISABLED_FACE = [135, 135, 135, 21];
const RING = [153, 202, 255, 255];

/** What a fresh Button declares: its own look and its title's, state by state. */
function buttonLook(props: Record<string, unknown>) {
  const runtime = realm("light");
  runtime.button(props);
  expect(runtime.errors).toEqual([]);
  // One View and one Text.
  const [button, title, ...rest] = created(runtime.batches);
  expect(rest).toEqual([]);
  const face = button?.props;
  const text = title?.props;
  return {
    rest: [face?.style?.background, text?.style?.color],
    hover: [face?.hover_style, text?.hover_style],
    pressed: [face?.pressed_style?.background, text?.pressed_style?.color],
    focus: [face?.focus_style?.border_color, text?.focus_style],
    inactive: [face?.inactive_style?.background, text?.inactive_style?.color],
    selected: [face?.selected_style, text?.selected_style],
    titleOpacity: text?.style?.opacity,
    box: face?.style,
    line: text?.style?.line_height,
  };
}

const NONE = [undefined, undefined];
// The title alone; the face stays as it is.
const SELECTED = [undefined, { color: "selected_label" }];
const BUTTON_COLUMNS = {
  standard: {
    props: {},
    rest: [FILL, "label"],
    destructive: [FILL, "destructive"],
    hover: NONE,
    pressed: [HELD, undefined],
    destructivePressed: [HELD, undefined],
    inactive: NONE,
    selected: SELECTED,
    disabled: DISABLED_FACE,
  },
  accent: {
    props: { variant: "accent" },
    rest: ["accent", WHITE],
    destructive: ["destructive", WHITE],
    hover: NONE,
    pressed: ["accent_pressed", undefined],
    destructivePressed: ["destructive_pressed", undefined],
    inactive: [FILL, "label"],
    selected: NONE,
    disabled: DISABLED_FACE,
  },
  borderless: {
    props: { variant: "borderless" },
    rest: [undefined, "secondary_label"],
    destructive: [undefined, "destructive"],
    hover: NONE,
    // No face: the title alone, which native presses with the button.
    pressed: [undefined, "label"],
    destructivePressed: [undefined, [215, 32, 35, 255, 255, 112, 115, 255]],
    inactive: NONE,
    selected: SELECTED,
    disabled: undefined,
  },
  // `color` wins over a variant, and `destructive` has no effect beside it.
  "app-coloured": {
    props: { variant: "borderless", color: "#ff0000" },
    rest: [RED, WHITE],
    destructive: [RED, WHITE],
    hover: [{ background: [230, 0, 0, 255] }, undefined],
    pressed: [[204, 0, 0, 255], undefined],
    destructivePressed: [[204, 0, 0, 255], undefined],
    inactive: NONE,
    selected: NONE,
    disabled: DISABLED_FACE,
  },
};

for (const [column, expected] of Object.entries(BUTTON_COLUMNS)) {
  const look = (props: Record<string, unknown> = {}) =>
    buttonLook({ ...expected.props, ...props });

  test(`${column} Button at rest`, () => {
    expect(look().rest).toEqual(expected.rest);
  });
  test(`${column} Button, destructive`, () => {
    expect(look({ destructive: true }).rest).toEqual(expected.destructive);
  });
  test(`${column} Button under the pointer`, () => {
    expect(look().hover).toEqual(expected.hover);
    expect(look({ destructive: true }).hover).toEqual(expected.hover);
  });
  test(`${column} Button while held`, () => {
    expect(look().pressed).toEqual(expected.pressed);
    expect(look({ destructive: true }).pressed).toEqual(
      expected.destructivePressed,
    );
  });
  test(`${column} Button, disabled`, () => {
    for (const destructive of [false, true]) {
      const drawn = look({ disabled: true, destructive });
      // The title is the unset label ink at the shared disabled opacity.
      expect(drawn.rest).toEqual([expected.disabled, undefined]);
      expect(drawn.titleOpacity).toBe(0.2917);
      for (const state of ["hover", "pressed", "focus", "inactive"] as const)
        expect(drawn[state]).toEqual(NONE);
    }
  });
  test(`${column} Button with the keyboard focus`, () => {
    expect(look().focus).toEqual([RING, undefined]);
  });
  test(`${column} Button in a window that is not key`, () => {
    expect(look().inactive).toEqual(expected.inactive);
    expect(look({ destructive: true }).inactive).toEqual(expected.inactive);
  });
  test(`${column} Button in a selected row of a list that has the focus`, () => {
    expect(look().selected).toEqual(expected.selected);
    expect(look({ destructive: true }).selected).toEqual(expected.selected);
    // Every disabled button has the grey title, whatever its variant.
    expect(look({ disabled: true }).selected).toEqual(SELECTED);
  });
  test(`${column} Button is 24 pt high with 12 pt at each side`, () => {
    for (const disabled of [false, true]) {
      const { box, line } = look({ disabled });
      const padding = box?.padding;
      if (!Array.isArray(padding)) throw new Error("no padding");
      const [top, right, bottom, left] = padding.map(Number);
      const border = Number(box?.border_width);
      expect(Number(line) + Number(top) + Number(bottom) + 2 * border).toBe(24);
      expect([Number(left) + border, Number(right) + border]).toEqual([12, 12]);
    }
  });
  test(`${column} Button reads no appearance, so a change of it runs no JS`, () => {
    const runtime = realm("light");
    runtime.button(expected.props);
    expect(runtime.batches).toHaveLength(1);
    expect(runtime.listensToEnvironment()).toBe(false);
  });
}

// `isDefault` picks the variant and nothing else, so each column's look is the one above.
test("a default Button draws as accent unless a variant or a colour says otherwise", () => {
  for (const state of [{}, { destructive: true }, { disabled: true }]) {
    for (const [look, drawn] of [
      [{}, { variant: "accent" }],
      [{ variant: "standard" }, { variant: "standard" }],
      [{ variant: "borderless" }, { variant: "borderless" }],
      [{ color: "#ff0000" }, { color: "#ff0000" }],
    ])
      expect(buttonLook({ ...state, ...look, isDefault: true })).toEqual(
        buttonLook({ ...state, ...drawn }),
      );
  }
});

// A held NSButton's own values, over both window colours: 212 on white, 68 on 30.
test.each([
  ["light", 0, 255, 212],
  ["dark", 4, 30, 68],
] as const)(
  "a held standard Button draws AppKit's held face in %s",
  (_scheme, member, window, level) => {
    const held = buttonLook({}).pressed[0] as number[];
    const face = held.slice(member, member + 4) as unknown as Rgba;
    const ground = [window, window, window, 255] as const;
    expect(Math.round(over(face, ground)[0])).toBe(level);
  },
);

// NSSwitch separates its thumb from the off track with a soft shadow (look-4's headless
// probe: black at 9/255 more than the track beside the thumb, enabled and disabled).
// Dekto has no shadow, so an off Light thumb takes a 1 pt border over its white face.
// Disabled, it is black at 26/255, 229, what AppKit's ring reads at the sides beside a
// disabled track (desk-3). Enabled, on look-5's 230 track, 229 was one level below the
// track and invisible (desk-6), while AppKit's shadow reads 216 to 218 at the sides
// (13 to 23 below the track), so the enabled edge is black at 39/255, 216, 14 below the
// track (look-6). On the blue AppKit draws no grey ring (desk-5: the blue darkens
// towards the thumb), so an on thumb's border is clear (look-5). Dark and the on state
// keep the width with a clear colour, so a toggle or a disable never patches a layout key.
test("a Light switch thumb draws a 1 pt edge for AppKit's thumb shadow", () => {
  const thumbs = (scheme: "light" | "dark", props: Record<string, unknown>) => {
    const runtime = realm(scheme);
    runtime.panel({ switch: props });
    expect(runtime.errors).toEqual([]);
    const styles = currentStyles(drawnIn(runtime.batches, scheme));
    const tree = childrenOf(runtime.batches);
    const rows = tree.get(tree.get(0)?.[0] ?? -1) ?? [];
    return rows.slice(3, 5).map((row) => {
      const track = tree.get(row)?.[0] ?? -1;
      const style = styles.get(tree.get(track)?.[0] ?? -1);
      return { width: style?.border_width, edge: style?.border_color };
    });
  };
  const LIGHT_EDGE = [0, 0, 0, 39];
  const DISABLED_LIGHT_EDGE = [0, 0, 0, 26];
  for (const props of [{}, { disabled: true }, { thumbColor: "#123456" }]) {
    // The off thumb first, then the on one.
    expect(thumbs("light", props)).toEqual([
      {
        width: 1,
        edge: "disabled" in props ? DISABLED_LIGHT_EDGE : LIGHT_EDGE,
      },
      { width: 1, edge: CLEAR },
    ]);
    expect(thumbs("dark", props)).toEqual([
      { width: 1, edge: CLEAR },
      { width: 1, edge: CLEAR },
    ]);
  }
  const white = [255, 255, 255, 255] as const;
  expect(
    Math.round(over(DISABLED_LIGHT_EDGE as unknown as Rgba, white)[0]),
  ).toBe(229);
});

// desk-6: on look-5's 230 track the enabled off thumb's 229 edge sat one level below the
// track, while AppKit's shadow reads 216 to 218 at the sides, 13 to 23 below it. The
// enabled edge lands 14 below its track; the disabled one keeps look-4's 229 on its 242
// track byte for byte. Disabling and enabling patch only the edge's colour.
test("an enabled off Light thumb's edge stands 14 below its track; the disabled one keeps 229", () => {
  const offThumb = (props: Record<string, unknown>) => {
    const runtime = realm("light");
    runtime.panel({ switch: props });
    expect(runtime.errors).toEqual([]);
    const styles = currentStyles(drawnIn(runtime.batches, "light"));
    const tree = childrenOf(runtime.batches);
    const row = (tree.get(tree.get(0)?.[0] ?? -1) ?? [])[3] ?? -1;
    const track = tree.get(row)?.[0] ?? -1;
    return {
      track: styles.get(track)?.background as unknown as Rgba,
      edge: styles.get(tree.get(track)?.[0] ?? -1)
        ?.border_color as unknown as Rgba,
    };
  };
  const white = [255, 255, 255, 255] as const;
  const drawn = (props: Record<string, unknown>) => {
    const { track, edge } = offThumb(props);
    return {
      track: Math.round(over(track, white)[0]),
      edge: Math.round(over(edge, white)[0]),
    };
  };
  expect(drawn({})).toEqual({ track: 230, edge: 216 });
  expect(drawn({ disabled: true })).toEqual({ track: 242, edge: 229 });
  expect(offThumb({ disabled: true }).edge).toEqual([0, 0, 0, 26]);

  const runtime = realm("light");
  runtime.panel({ switch: {} });
  runtime.panel({ switch: { disabled: true } });
  runtime.panel({ switch: {} });
  expect(runtime.errors).toEqual([]);
  const tree = childrenOf(runtime.batches);
  const row = (tree.get(tree.get(0)?.[0] ?? -1) ?? [])[3] ?? -1;
  const thumb = tree.get(tree.get(row)?.[0] ?? -1)?.[0] ?? -1;
  const edges: unknown[] = [];
  for (const batch of drawnIn(runtime.batches.slice(1), "light"))
    for (const op of batch?.ops ?? [])
      if (op.op === "patch" && op.id === thumb) {
        const style = op.props.style;
        if (style === undefined || style === "keep" || style === "reset")
          throw new Error("the thumb's style must be set");
        expect(style.set.border_width).toBe(1);
        edges.push(style.set.border_color);
      }
  expect(edges).toEqual([
    [0, 0, 0, 26],
    [0, 0, 0, 39],
  ]);
});
