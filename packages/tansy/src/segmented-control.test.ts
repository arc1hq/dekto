import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import {
  type Batch,
  type Event,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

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
async function compile(production: boolean, contents: string) {
  const compiled = await build({
    stdin: {
      contents,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    minify: production,
    define: hostDefines(production),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const script = await compile(false, source);

interface Api {
  segments(props: Record<string, unknown>): void;
  radios(props: Record<string, unknown>, items: unknown[]): void;
  stray(child: unknown): void;
}
function realm(code = script) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let now = 0;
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
    performance: { now: () => now },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(code, createContext(globals));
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
  const run =
    <Args extends unknown[]>(call: (...args: Args) => void) =>
    (...args: Args) => {
      call(...args);
      drain();
    };
  return {
    advance(milliseconds: number) {
      now += milliseconds;
    },
    batches,
    errors,
    warnings,
    segments: run(api.segments),
    radios: run(api.radios),
    stray: run(api.stray),
    post(event: Event) {
      receivers?.event(event);
      drain();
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

type Creation = { id: number; props: Props };
/** Every created View or Text of `batches`, in creation order, with its props. */
function created(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "create") continue;
      const props =
        "view" in op.kind
          ? op.kind.view
          : "text" in op.kind
            ? op.kind.text
            : undefined;
      if (props) found.push({ id: op.id, props });
    }
  return found;
}

function withRole(batches: (Batch | undefined)[], role: string) {
  return created(batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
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
    true,
    true,
    undefined,
  ]);
  expect(radios.map((node) => node.props.press)).toEqual([
    true,
    true,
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

test("segment styling declares equal widths, native transitions and a stable focus border", () => {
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
        basis: { points: 0 },
        border_width: 2,
        transition_duration: 150,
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
  const golden = {
    scenario: "segmented-control",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/segmented-control.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});
