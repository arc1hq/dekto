import { expect, test } from "vitest";
import {
  created,
  createdViews,
  currentStyles,
  drawnIn,
  withRole,
} from "./batch-styles.test-helper.js";
import { over, type Rgba } from "./contrast.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Event } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";
import { StyleSheet } from "./style.js";

const source = `import React from 'react';
import {createRoot, SegmentedControl, RadioGroup, Text} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
const strict = child => h(React.StrictMode, null, child);
globalThis.api = {
  segments(props) { root.render(strict(h(SegmentedControl, props))); },
  radios(props, items) { root.render(strict(h(RadioGroup, props, items.map((item, index) => item == null || typeof item === 'boolean' ? item : h(RadioGroup.Item, {key: index, ...item}))))); },
  stray(child) { root.render(child === 'outside' ? h(RadioGroup.Item, {label:'Lost', value:1}) : h(RadioGroup, {children: child === 'element' ? h(Text, null, 'bad') : child})); }
};`;
const script = await compile(source);

interface Api {
  segments(props: Record<string, unknown>): void;
  radios(props: Record<string, unknown>, items: unknown[]): void;
  stray(child: unknown): void;
}
function realm(code = script, scheme: "light" | "dark" | null = null) {
  let now = 0;
  // A host that serves the appearance, so a control that read it would be seen to.
  const realm = createRealm(code, {
    environment: { color_scheme: scheme },
    environmentService: true,
    now: () => now,
  });
  const api = realm.globals.api as Api;
  const run =
    <Args extends unknown[]>(call: (...args: Args) => void) =>
    (...args: Args) => {
      call(...args);
      realm.drain();
    };
  return {
    advance(milliseconds: number) {
      now += milliseconds;
    },
    batches: realm.batches,
    scheme,
    listensToEnvironment: realm.listensToEnvironment,
    errors: realm.errors,
    warnings: realm.warnings,
    segments: run(api.segments),
    radios: run(api.radios),
    stray: run(api.stray),
    post(event: Event) {
      realm.event(event);
    },
    /** A live appearance change, as native samples it, then its commits. */
    flip(next: "light" | "dark" | null) {
      realm.publish({ color_scheme: next });
    },
    press(node: number) {
      this.post({ node, kind: "press", priority: "discrete" });
    },
    requestClose(node: number) {
      this.post({ node, kind: "request_close", priority: "discrete" });
    },
    contextMenu(node: number, x: number, y: number) {
      this.post({ node, kind: "context_menu", x, y, priority: "discrete" });
    },
  };
}

const values = [
  "Small",
  { label: "Medium", accessibilityLabel: "Mid" },
  { label: "Large", enabled: false },
];

test("StrictMode segments declare labelled radio states, disabled focus and hidden text", () => {
  const runtime = realm();
  runtime.segments({
    values,
    selectedIndex: 1,
    accessibilityLabel: "Size",
    "aria-label": "Sizes",
    accessibilityHint: "Choose",
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(
    withRole(runtime.batches, "radiogroup")[0]?.props.accessibility,
  ).toEqual({ role: "radiogroup", label: "Sizes", hint: "Choose" });
  const radios = withRole(runtime.batches, "radio");
  expect(radios.map((node) => node.props.accessibility)).toEqual([
    { role: "radio", label: "Small", state: { checked: false } },
    { role: "radio", label: "Mid", state: { checked: true } },
    {
      role: "radio",
      label: "Large",
      state: { checked: false, disabled: true },
    },
  ]);
  expect(radios.map((node) => node.props.focusable)).toEqual([
    "keyboard",
    "keyboard",
    undefined,
  ]);
  expect(radios.map((node) => node.props.press)).toEqual([
    true,
    true,
    undefined,
  ]);
  // No segment fades as a whole: a disabled one fades only its label (look-4).
  expect(radios.map((node) => node.props.style?.opacity)).toEqual([
    undefined,
    undefined,
    undefined,
  ]);
  expect(
    created(runtime.batches).filter((node) => node.props.accessibility?.hidden),
  ).toHaveLength(5);
});

test("tab mode declares selected only and equal fresh props emit nothing", () => {
  const runtime = realm();
  runtime.segments({ values, selectedIndex: 0, accessibilityRole: "tablist" });
  expect(
    withRole(runtime.batches, "tab").map(
      (node) => node.props.accessibility?.state,
    ),
  ).toEqual([
    { selected: true },
    { selected: false },
    { selected: false, disabled: true },
  ]);
  runtime.segments({
    values: [...values],
    selectedIndex: 0,
    accessibilityRole: "tablist",
  });
  expect(runtime.batches).toHaveLength(1);
});

test("press requests selection in event order without mutating controlled state", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const props = {
    values,
    selectedIndex: 0,
    onChange: (event: unknown) => calls.push(event),
    onValueChange: (value: string, index: number) => calls.push([value, index]),
  };
  runtime.segments(props);
  const radios = withRole(runtime.batches, "radio");
  for (const node of radios) runtime.press(node.id);
  expect(calls).toEqual([
    { nativeEvent: { selectedSegmentIndex: 1, value: "Medium" } },
    ["Medium", 1],
  ]);
  expect(runtime.batches).toHaveLength(1);
  runtime.segments({ ...props, selectedIndex: 1 });
  const segmentIds = new Set(radios.map((node) => node.id));
  expect(
    runtime.batches[1]?.ops.filter(
      (op) => op.op === "patch" && segmentIds.has(op.id),
    ),
  ).toHaveLength(2);
  expect(runtime.batches[1]?.ops.every((op) => op.op === "patch")).toBe(true);
});

test("undefined and -1 select nothing; duplicates use index identity", () => {
  const runtime = realm();
  runtime.segments({ values: ["Same", "Same"] });
  expect(
    withRole(runtime.batches, "radio").map(
      (node) => node.props.accessibility?.state,
    ),
  ).toEqual([{ checked: false }, { checked: false }]);
  runtime.segments({ values: ["Same", "Same"], selectedIndex: -1 });
  expect(runtime.batches).toHaveLength(1);
});

test("disabled groups remove every press and focus", () => {
  for (const kind of ["segments", "radios"] as const) {
    const runtime = realm();
    if (kind === "segments") runtime.segments({ values, enabled: false });
    else
      runtime.radios({ enabled: false }, [
        { label: "One", value: 1 },
        { label: "Two", value: 2 },
      ]);
    for (const node of withRole(runtime.batches, "radio")) {
      expect(node.props.focusable).toBeUndefined();
      expect(node.props.press).toBeUndefined();
      expect(node.props.accessibility?.state?.disabled).toBe(true);
    }
  }
});

const items = [
  { label: "One", value: 1 },
  { label: "String one", value: "1", accessibilityLabel: "Text one" },
  { label: "Two", value: 2, enabled: false },
];
test("RadioGroup uses typed values, labels and controlled row activation", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const props = {
    value: 1,
    "aria-label": "Numbers",
    accessibilityHint: "Choose",
    orientation: "horizontal",
    onValueChange: (value: unknown, index: number) =>
      calls.push([value, index]),
  };
  runtime.radios(props, items);
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(
    withRole(runtime.batches, "radiogroup")[0]?.props.accessibility,
  ).toEqual({ role: "radiogroup", label: "Numbers", hint: "Choose" });
  const radios = withRole(runtime.batches, "radio");
  expect(radios.map((node) => node.props.accessibility)).toEqual([
    { role: "radio", label: "One", state: { checked: true } },
    { role: "radio", label: "Text one", state: { checked: false } },
    { role: "radio", label: "Two", state: { checked: false, disabled: true } },
  ]);
  for (const node of radios) runtime.press(node.id);
  expect(calls).toEqual([["1", 1]]);
  runtime.radios({ ...props }, [...items]);
  expect(runtime.batches).toHaveLength(1);
  runtime.radios({ ...props, value: "1" }, items);
  expect(runtime.batches).toHaveLength(2);
});

test("RadioGroup ignores empty children and accepts empty or unmatched selection", () => {
  const runtime = realm();
  runtime.radios({ value: "absent" }, [null, false, ...items, true]);
  expect(
    withRole(runtime.batches, "radio").every(
      (node) => node.props.accessibility?.state?.checked === false,
    ),
  ).toBe(true);
  runtime.radios({}, []);
  expect(runtime.errors).toEqual([]);
});

for (const props of [
  { values: [] },
  { values: null },
  { values: "a" },
  { values: [null] },
  { values: [{}] },
  { values: [1] },
  { values: [{ label: 1 }] },
  { values: [{ label: "a", enabled: 1 }] },
  { values: [{ label: "a", accessibilityLabel: 1 }] },
  { values: ["a"], selectedIndex: null },
  ...[-2, 1, 0.5, NaN, Infinity, "0"].map((selectedIndex) => ({
    values: ["a"],
    selectedIndex,
  })),
  { values: ["a"], accessibilityRole: "button" },
  { values: ["a"], enabled: 1 },
  { values: ["a"], selectionFollowsFocus: 1 },
])
  test(`invalid segments throw before a batch: ${JSON.stringify(props)}`, () => {
    const runtime = realm();
    runtime.segments(props);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
    expect(runtime.batches).toHaveLength(0);
  });

for (const invalidItems of [
  [{ label: 1, value: 1 }],
  [{ label: "Bad", value: NaN }],
  [{ label: "Bad", value: null }],
  [{ label: "Bad", value: {} }],
  [{ label: "Bad", value: 1, enabled: 1 }],
  [{ label: "Bad", value: 1, accessibilityLabel: 1 }],
  [
    { label: "One", value: 1 },
    { label: "Duplicate", value: 1 },
  ],
  [
    { label: "Zero", value: 0 },
    { label: "Minus zero", value: -0 },
  ],
])
  test(`invalid radio items throw before a batch: ${JSON.stringify(invalidItems)}`, () => {
    const runtime = realm();
    runtime.radios({}, invalidItems);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
    expect(runtime.batches).toHaveLength(0);
  });

for (const child of [
  "outside",
  "element",
  "text",
  1,
  () => {},
  Symbol("bad"),
  [[() => {}]],
  {},
])
  test(`RadioGroup rejects stray children: ${String(child)}`, () => {
    const runtime = realm();
    runtime.stray(child);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
    expect(runtime.batches).toHaveLength(0);
  });

for (const props of [
  { value: NaN },
  { value: null },
  { value: {} },
  { enabled: 1 },
  { orientation: "diagonal" },
])
  test(`RadioGroup rejects malformed props: ${JSON.stringify(props)}`, () => {
    const runtime = realm();
    runtime.radios(props, items);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
    expect(runtime.batches).toHaveLength(0);
  });

test("segment styling sizes segments from their labels, with a stable focus border", () => {
  const runtime = realm();
  runtime.segments({
    values: ["A", "B"],
    selectedIndex: 1,
    tintColor: "#ff0000",
    backgroundColor: "#00ff00",
    fontStyle: { fontSize: 17 },
    activeFontStyle: { fontWeight: "bold" },
  });
  const radios = withRole(runtime.batches, "radio");
  for (const radio of radios)
    expect(radio.props).toMatchObject({
      style: {
        grow: 1,
        basis: "auto",
        border_width: 2,
      },
      focus_style: { border_color: [255, 0, 0, 255] },
    });
  expect(radios[1]?.props.style).toMatchObject({
    background: [255, 0, 0, 255],
  });
  expect(withRole(runtime.batches, "radiogroup")[0]?.props.style).toMatchObject(
    { background: [0, 255, 0, 255] },
  );
});

// A one-line label's min-content width is its whole width, so a track whose segments
// keep their labels is as wide as its labels even in a narrower parent, past its edge
// (desk-9). The track declares `maxWidth: "100%"`, which fits it to a narrower parent,
// and `minWidth: 0`, which lets a row shrink it for margins and siblings, as Tabs'
// box does; its segments may then shrink below their one-line labels, which are cut
// with a tail ellipsis as NSSegmentedControl cuts them. The app's style comes after the
// bound, so its keys replace it. dekto-gpui's segmented_layout lays these trees out.
test("a SegmentedControl's track is no wider than its parent unless the app's style replaces the bound", () => {
  const bound = { max_width: { percent: 100 }, min_width: { points: 0 } };
  for (const [style, expected] of [
    [undefined, bound],
    [{ width: 300 }, { ...bound, width: { points: 300 } }],
    [{ marginHorizontal: 10 }, { ...bound, margin: [0, 10, 0, 10] }],
    [{ maxWidth: "auto" }, { max_width: "auto", min_width: { points: 0 } }],
    [
      { minWidth: 50 },
      { max_width: { percent: 100 }, min_width: { points: 50 } },
    ],
    [
      { maxWidth: "auto", minWidth: "auto" },
      { max_width: "auto", min_width: "auto" },
    ],
  ] as const) {
    const runtime = realm();
    runtime.segments({
      values: ["Draft", "Preview", "Settings"],
      ...(style === undefined ? {} : { style }),
    });
    expect(runtime.errors).toEqual([]);
    const track = withRole(runtime.batches, "radiogroup")[0];
    const { max_width, min_width, width, margin } = track?.props.style ?? {};
    expect(
      Object.fromEntries(
        Object.entries({ max_width, min_width, width, margin }).filter(
          ([, value]) => value !== undefined,
        ),
      ),
    ).toEqual(expected);
    const segments = withRole(runtime.batches, "radio");
    expect(segments).toHaveLength(3);
    for (const segment of segments)
      expect(segment.props.style).toMatchObject({
        grow: 1,
        shrink: 1,
        basis: "auto",
        min_width: { points: 0 },
      });
    const labels = runtime.batches.flatMap((batch) =>
      batch.ops.flatMap((op) =>
        op.op === "create" && "text" in op.kind ? [op.kind.text] : [],
      ),
    );
    expect(labels).toHaveLength(3);
    for (const label of labels) {
      expect(label.number_of_lines).toBe(1);
      expect(label.ellipsize_mode).toBeUndefined();
    }
  }
});

test("segments declare horizontal wrapping focus and patch activation only", () => {
  const runtime = realm();
  runtime.segments({ values: ["A", "B"] });
  const group = withRole(runtime.batches, "radiogroup")[0];
  expect(group?.props.focus_group).toEqual({
    orientation: "horizontal",
    wrap: true,
    activation: "manual",
  });
  runtime.segments({ values: ["A", "B"], selectionFollowsFocus: false });
  expect(runtime.batches).toHaveLength(1);
  runtime.segments({ values: ["A", "B"], selectionFollowsFocus: true });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: group?.id,
      props: {
        focus_group: {
          set: {
            orientation: "horizontal",
            wrap: true,
            activation: "automatic",
          },
        },
      },
    },
  ]);
  runtime.segments({ values: ["A", "B"], selectionFollowsFocus: true });
  expect(runtime.batches).toHaveLength(2);
  runtime.segments({ values: ["A", "B"] });
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: group?.id,
      props: {
        focus_group: {
          set: {
            orientation: "horizontal",
            wrap: true,
            activation: "manual",
          },
        },
      },
    },
  ]);
});

for (const orientation of [undefined, "vertical", "horizontal"] as const)
  test(`RadioGroup maps ${orientation ?? "default"} orientation to native focus`, () => {
    const runtime = realm();
    const props = orientation === undefined ? {} : { orientation };
    runtime.radios(props, items);
    const group = withRole(runtime.batches, "radiogroup")[0];
    expect(group?.props.focus_group).toEqual({
      orientation: orientation ?? "vertical",
      wrap: true,
      activation: "automatic",
    });
    expect(group?.props.style?.direction).toBe(
      orientation === "horizontal" ? "row" : "column",
    );
    runtime.radios({ ...props }, [...items]);
    expect(runtime.batches).toHaveLength(1);
  });

test("RadioGroup orientation changes patch the retained group and layout together", () => {
  const runtime = realm();
  runtime.radios({}, items);
  const group = withRole(runtime.batches, "radiogroup")[0];
  runtime.radios({ orientation: "horizontal" }, items);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: group?.id,
      props: {
        style: { set: { direction: "row", gap: 8 } },
        focus_group: {
          set: {
            orientation: "horizontal",
            wrap: true,
            activation: "automatic",
          },
        },
      },
    },
  ]);
});

test("segmented-control reconciler golden", () => {
  const runtime = realm();
  const values = ["Small", "Medium", "Large"];
  runtime.segments({ values, selectedIndex: 0, accessibilityLabel: "Size" });
  runtime.segments({ values, selectedIndex: 1, accessibilityLabel: "Size" });
  runtime.segments({
    values: [...values],
    selectedIndex: 1,
    accessibilityLabel: "Size",
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
  expectGolden("segmented-control", runtime.batches);
});

/** The colours a three-segment control with the first selected draws in its scheme. */
function look(runtime: ReturnType<typeof realm>) {
  const current = currentStyles(drawnIn(runtime.batches, runtime.scheme));
  const style = (id: number | undefined) =>
    id === undefined ? undefined : current.get(id);
  const texts: number[] = [];
  const separators: number[] = [];
  for (const batch of runtime.batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "create") continue;
      if ("text" in op.kind) texts.push(op.id);
      else if (
        "view" in op.kind &&
        op.kind.view.accessibility?.hidden === true &&
        op.kind.view.accessibility.role === undefined
      )
        separators.push(op.id);
    }
  return {
    track: style(withRole(runtime.batches, "radiogroup")[0]?.id)?.background,
    fills: withRole(runtime.batches, "radio").map(
      (node) => style(node.id)?.background,
    ),
    labels: texts.map((id) => style(id)?.color),
    separators: separators.map((id) => style(id)?.background),
  };
}

const ACCENT = [0, 122, 255, 255];
const WHITE = [255, 255, 255, 255];
const CLEAR = [0, 0, 0, 0];
// NSSegmentedControl under aqua, drawn offscreen (look-5): the Light mirror of Dark, a
// track of black at 20/255 and a separator of NSColor.separatorColor (black at 25/255)
// over it, with the shipped #222222 ink.
const LIGHT_LOOK = {
  track: [0, 0, 0, 20],
  fills: [ACCENT, CLEAR, CLEAR],
  labels: [WHITE, [34, 34, 34, 255], [34, 34, 34, 255]],
  separators: [
    [0, 0, 0, 25],
    [0, 0, 0, 25],
  ],
};
// NSSegmentedControl under darkAqua, drawn offscreen (DARK-2): the track is white at
// 20/255, the separator is NSColor.separatorColor (white at 25/255) over it, and an
// unselected label is labelColor (white at 216/255). The selected segment keeps the
// accent fill and white label of Light.
const DARK_LOOK = {
  track: [255, 255, 255, 20],
  fills: [ACCENT, CLEAR, CLEAR],
  labels: [WHITE, [255, 255, 255, 216], [255, 255, 255, 216]],
  separators: [
    [255, 255, 255, 25],
    [255, 255, 255, 25],
  ],
};
const three = { values: ["A", "B", "C"], selectedIndex: 0 };

test.each([
  ["light", LIGHT_LOOK],
  [null, LIGHT_LOOK],
  ["dark", DARK_LOOK],
] as const)(
  "the default control follows the %s appearance",
  (scheme, expected) => {
    const runtime = realm(script, scheme);
    runtime.segments(three);
    expect(look(runtime)).toEqual(expected);
    // The focus ring and the selected fill are the person's accent in both appearances.
    const radios = withRole(runtime.batches, "radio");
    for (const radio of radios)
      expect(radio.props.focus_style).toEqual({ border_color: "accent" });
    expect(radios[0]?.props.style?.background).toBe("accent");
    expect(runtime.errors).toEqual([]);
  },
);

// What the default track and separator composite to (look-5's headless probe of
// NSSegmentedControl: 20/255 for the track and 43/255 where a separator crosses it, in
// both appearances): 235 and 212 over the white window, 47.6 and 67.9 over the 30 Dark
// one. desk-5 read AppKit's at 236 and 213 in Light and 47 and 67 in Dark on screen.
test.each([
  ["light", 255, 235, 212],
  ["dark", 30, 47.6, 67.9],
] as const)(
  "the %s track and separator land on NSSegmentedControl's",
  (scheme, window, track, separator) => {
    const drawn = lookOf(scheme, three);
    const ground = [window, window, window, 255] as const;
    const face = over(drawn.track as unknown as Rgba, ground);
    expect(face[0]).toBeCloseTo(track, 0);
    for (const line of drawn.separators)
      expect(over(line as unknown as Rgba, face)[0]).toBeCloseTo(separator, 0);
  },
);

// look-5's headless probe: NSSegmentedControl's intrinsic height is 24 pt (its
// accessibility frame adds 1 pt on each side, the 26 pt desk-5 read). Its selected fill
// covers the whole face, and each separator is 1 pt wide and 14 pt long, 5 pt from the
// top and bottom. Dekto's 31 pt was chrome around one line: 2 pt of track padding, the
// 2 pt ring border and 3 pt of padding on each side of the 17 pt default line (the
// dekto-gpui layout test `segmented_layout` measures both trees). The ring border stays
// for the focus ring, so the label takes 1.5 pt on each side and the track none; an
// app font still sizes the control, since no height is fixed.
test("a SegmentedControl declares NSSegmentedControl's 24 pt face and 14 pt separators", () => {
  const runtime = realm(script, "light");
  runtime.segments({ ...three, fontStyle: { fontSize: 20 } });
  expect(runtime.errors).toEqual([]);
  const current = currentStyles(runtime.batches);
  const track = current.get(
    withRole(runtime.batches, "radiogroup")[0]?.id ?? -1,
  );
  const LINE = 17;
  const trackPadding = track?.padding ?? [0, 0, 0, 0];
  expect(trackPadding).toEqual([0, 0, 0, 0]);
  expect(track?.height).toBeUndefined();
  expect(track?.min_height).toBeUndefined();
  for (const segment of withRole(runtime.batches, "radio")) {
    const style = current.get(segment.id);
    // Half the 8 pt beside the label is the segment's padding, half its margin (tz-6).
    expect(style?.padding).toEqual([1.5, 4, 1.5, 4]);
    expect(style?.border_width).toBe(2);
    expect(style?.height).toBeUndefined();
    expect(style?.min_height).toBeUndefined();
    const chrome = (trackPadding[0] ?? 0) + 2 + (style?.padding?.[0] ?? 0);
    expect(2 * chrome + LINE).toBe(24);
  }
  const separators = createdViews(runtime.batches).filter(
    (node) =>
      node.props.accessibility?.hidden === true &&
      node.props.accessibility.role === undefined,
  );
  expect(separators).toHaveLength(2);
  for (const separator of separators) {
    const style = current.get(separator.id);
    expect(style?.width).toEqual({ points: 1 });
    // Its ends round over one device pixel, as AppKit's fade.
    expect(style?.border_radius).toBe(0.5);
    // Insets are measured from the segment's padding box, inside its 2 pt border.
    const [top, , bottom] = style?.inset ?? [];
    const from = (inset: unknown) =>
      (trackPadding[0] ?? 0) + 2 + ((inset as { points: number }).points ?? 0);
    expect(from(top)).toBe(5);
    expect(24 - from(top) - from(bottom)).toBe(14);
  }
});

test("a SegmentedControl never reads the appearance, and a change of it sends nothing", () => {
  for (const enabled of [true, false]) {
    const light = realm(script, "light");
    light.segments({ ...three, enabled });
    expect(light.listensToEnvironment()).toBe(false);
    light.flip("dark");
    light.segments({ ...three, enabled });
    expect(light.batches).toHaveLength(1);
    expect(light.errors).toEqual([]);
    // The same batch in a window that opens in Dark.
    const dark = realm(script, "dark");
    dark.segments({ ...three, enabled });
    expect(dark.batches).toEqual(light.batches);
  }
});

test.each(["light", "dark"] as const)(
  "app colours win over the %s control",
  (scheme) => {
    const colours = lookOf(scheme, {
      ...three,
      backgroundColor: "#00ff00",
      fontStyle: { color: "#123456" },
      activeFontStyle: { color: "#654321" },
    });
    expect(colours.track).toEqual([0, 255, 0, 255]);
    expect(colours.labels).toEqual([
      [101, 67, 33, 255],
      [18, 52, 86, 255],
      [18, 52, 86, 255],
    ]);
    // A style background wins over both the default track and backgroundColor.
    expect(
      lookOf(scheme, { ...three, style: { backgroundColor: "#abcdef" } }).track,
    ).toEqual([171, 205, 239, 255]);
    expect(
      lookOf(scheme, {
        ...three,
        backgroundColor: "#00ff00",
        style: { backgroundColor: "#abcdef" },
      }).track,
    ).toEqual([171, 205, 239, 255]);
  },
);

/** The look of a fresh control rendered once with `props` in `scheme`. */
function lookOf(
  scheme: "light" | "dark",
  props: Record<string, unknown>,
): ReturnType<typeof look> {
  const session = realm(script, scheme);
  session.segments(props);
  expect(session.errors).toEqual([]);
  return look(session);
}

// A disabled NSSegmentedControl keeps its track and separators (look-4's headless
// probe draws both at the same alpha enabled and disabled) and keeps its accent at 180/255
// on the selected one (hue-10's offscreen probe in a window that answers that it is key).
// desk-22 read that over the track as (91,153,243) in Light and (38,104,194) in Dark. The
// selected label is white at 128/255 over it. Unselected labels land on 176 over the Light track (172 over the
// opaque track before look-5) and 99 over the Dark one (AppKit: 175 and 98).
test.each([
  ["light", LIGHT_LOOK, [28, 116, 244, 180], [91, 153, 243], 255, 176],
  ["dark", DARK_LOOK, [34, 127, 254, 180], [38, 104, 194], 30, 99],
] as const)(
  "a disabled %s SegmentedControl dims its selected fill and fades only its labels",
  (scheme, enabled, fill, onScreen, window, unselected) => {
    const runtime = realm(script, scheme);
    runtime.segments({ ...three, enabled: false });
    expect(runtime.errors).toEqual([]);
    const drawn = look(runtime);
    expect(drawn).toEqual({ ...enabled, fills: [fill, CLEAR, CLEAR] });
    const current = currentStyles(runtime.batches);
    const segments = withRole(runtime.batches, "radio");
    for (const segment of segments) {
      expect(current.get(segment.id)?.opacity).toBeUndefined();
      expect(current.get(segment.id)?.cursor).toBe("default");
    }
    const texts = created(runtime.batches)
      .filter((node) => node.props.style?.color !== undefined)
      .map((node) => current.get(node.id)?.opacity);
    expect(texts).toEqual([128 / 255, 0.2917, 0.2917]);
    const ground = [window, window, window, 255] as const;
    const track = over(enabled.track as unknown as Rgba, ground);
    const selected = over(fill, track);
    onScreen.forEach((level, index) => {
      expect(Math.abs((selected[index] ?? 0) - level)).toBeLessThanOrEqual(3);
    });
    const ink = enabled.labels[1] as unknown as Rgba;
    expect(Math.round(over(ink, track, 0.2917)[0])).toBe(unselected);
  },
);

// A label's ink has no transition, so a fill that had one was behind it for some frames of
// each change: white ink on the light track, dark ink on the accent (desk-21).
test("a segment's fill has no transition, so a change of selection changes fill and ink in one frame", () => {
  const runtime = realm();
  runtime.segments({ values: ["A", "B"], selectedIndex: 0 });
  const before = runtime.batches.length;
  runtime.segments({ values: ["A", "B"], selectedIndex: 1 });
  // One batch, which native applies whole.
  expect(runtime.batches).toHaveLength(before + 1);
  for (const segment of withRole(runtime.batches, "radio")) {
    const style = currentStyles(runtime.batches).get(segment.id);
    expect(style?.transition_duration).toBeUndefined();
    expect(style?.transition_easing).toBeUndefined();
  }
});

/** What each segment and each label declares for a window that is not key. */
function inactiveLook(props: Record<string, unknown>) {
  const runtime = realm();
  runtime.segments(props);
  expect(runtime.errors).toEqual([]);
  return {
    fills: withRole(runtime.batches, "radio").map(
      (node) => node.props.inactive_style,
    ),
    labels: created(runtime.batches)
      .filter((node) => node.props.style?.color !== undefined)
      .map((node) => node.props.inactive_style),
  };
}

// hue-5c's headless probe of NSSegmentedControl in a window that says whether it is key
// (macOS 27.2, the four segment styles alike, with and without a tint of its own): the
// selected segment is black or white at 50/255 in all, and 35/255 when disabled, and its
// label has the ink of the others.
test("the selected segment is grey in a window that is not key, whatever its tint, and its label has the others' ink", () => {
  const grey = [0, 0, 0, 33, 255, 255, 255, 33];
  const ink = [34, 34, 34, 255, 255, 255, 255, 216];
  for (const tintColor of [undefined, "#ff0000"])
    expect(inactiveLook({ ...three, tintColor })).toEqual({
      fills: [{ background: grey }, undefined, undefined],
      labels: [{ color: ink }, undefined, undefined],
    });
  const total = (alpha: number) =>
    Math.round(255 * (1 - (1 - 20 / 255) * (1 - alpha / 255)));
  expect(total(33)).toBe(50);

  expect(inactiveLook({ ...three, enabled: false })).toEqual({
    fills: [
      { background: [0, 0, 0, 16, 255, 255, 255, 16] },
      undefined,
      undefined,
    ],
    labels: [{ color: ink, opacity: 0.2917 }, undefined, undefined],
  });
  expect(total(16)).toBe(35);
  // Nothing is selected.
  expect(inactiveLook({ values: ["A", "B"] })).toEqual({
    fills: [undefined, undefined],
    labels: [undefined, undefined],
  });
});

// hue-10's offscreen probe held the selected segment of an NSSegmentedControl: the accent goes
// to (0,108,225) in Light and (30,139,255) in Dark, its own held shade, and a purple
// `selectedSegmentBezelColor` from (99,50,150) to (89,45,135) and from (105,56,156) to
// (120,76,166), a tenth of black and of white.
test("a held segment that is selected already has the held shade of its fill, and no other segment changes", () => {
  const held = (props: Record<string, unknown>) => {
    const runtime = realm();
    runtime.segments({ ...three, ...props });
    expect(runtime.errors).toEqual([]);
    return withRole(runtime.batches, "radio").map(
      (node) => node.props.pressed_style,
    );
  };
  expect(held({})).toEqual([
    { background: "accent_pressed" },
    undefined,
    undefined,
  ]);
  expect(held({ tintColor: "#633296" })).toEqual([
    { background: [89, 45, 135, 255, 115, 71, 161, 255] },
    undefined,
    undefined,
  ]);
  expect(held({ tintColor: "#69389c80" })[0]).toEqual({
    background: [95, 50, 140, 128, 120, 76, 166, 128],
  });
  // A disabled segment takes no press, so it declares no look for one.
  expect(held({ enabled: false })).toEqual([undefined, undefined, undefined]);
  expect(held({ selectedIndex: -1 })).toEqual([
    undefined,
    undefined,
    undefined,
  ]);
});

test("an app's unselected ink is the selected label's too in a window that is not key, and only its colour", () => {
  const { labels } = inactiveLook({
    ...three,
    fontStyle: [{ color: "#ffffff" }, [{ fontSize: 17 }, { color: "#ffff00" }]],
    activeFontStyle: { color: "#000000", fontWeight: "bold" },
  });
  expect(labels[0]).toEqual({ color: [255, 255, 0, 255] });
  // As apps write it: an entry of a sheet, and one that a condition leaves out.
  const sheet = StyleSheet.create({ label: { color: "secondaryLabel" } });
  expect(
    inactiveLook({ ...three, fontStyle: [sheet.label, false, null] }).labels[0],
  ).toEqual({ color: "secondary_label" });
});

test("a disabled selected segment draws an app tint at AppKit's dimmed alpha", () => {
  for (const scheme of ["light", "dark"] as const) {
    const colours = lookOf(scheme, {
      ...three,
      tintColor: "#ff0000",
      enabled: false,
    });
    expect(colours.fills).toEqual([[255, 0, 0, 180], CLEAR, CLEAR]);
    // One disabled segment in an enabled control takes the same dimmed fill.
    const one = lookOf(scheme, {
      values: [{ label: "A", enabled: false }, "B"],
      selectedIndex: 0,
    });
    expect(one.fills).toEqual([
      scheme === "dark" ? [34, 127, 254, 180] : [28, 116, 244, 180],
      CLEAR,
    ]);
  }
});

test("disabling and enabling a SegmentedControl patches it in place", () => {
  const runtime = realm(script, "dark");
  runtime.segments(three);
  runtime.segments({ ...three, enabled: false });
  runtime.segments(three);
  expect(runtime.batches).toHaveLength(3);
  for (const batch of runtime.batches.slice(1))
    expect(batch?.ops.every((op) => op.op === "patch")).toBe(true);
  expect(look(runtime)).toEqual(DARK_LOOK);
  expect(runtime.errors).toEqual([]);
});
