import { expect, test } from "vitest";
import { type Creation, created } from "./batch-styles.test-helper.js";
import { contrast, over, type Rgba } from "./contrast.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { PickerProps } from "./picker.js";
import type { Batch, Event, Modifiers, Props } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Run the real reconciler with deterministic scheduling and schema-check every batch.
const source = `import React from 'react';
import {createRoot, Picker, Text} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
function Controlled({spec, changed}) {
  const [value, setValue] = React.useState(spec.selectedValue);
  return h(Picker, {...spec, selectedValue: value, onValueChange(value, index) { changed(value, index); setValue(value); }}, spec.items.map((item, index) => h(Picker.Item, {key: index, ...item})));
}
const elements = (items) => items.map((item, index) => h(Picker.Item, {key: index, ...item}));
// Same as Controlled, but its children keep one reference across its own renders.
function StableControlled({spec, changed}) {
  const [value, setValue] = React.useState(spec.selectedValue);
  const children = React.useMemo(() => elements(spec.items), [spec.items]);
  return h(Picker, {...spec, selectedValue: value, onValueChange(value, index) { changed(value, index); setValue(value); }}, children);
}
let reads = 0;
globalThis.api = {
  controlled(spec, changed) { root.render(h(Controlled, {spec, changed})); },
  stableControlled(spec, changed) { root.render(h(StableControlled, {spec, changed})); },
  // Counts every element read from the array, which is what parsing items does.
  counted(items) { return new Proxy(elements(items), {get(target, key, receiver) { if (typeof key === 'string' && /^[0-9]+$/.test(key)) reads++; return Reflect.get(target, key, receiver); }}); },
  reads() { return reads; },
  iterable(items) { return new Set(elements(items)); },
  element(item) { return h(Picker.Item, item); },
  // Through props, so createElement's dev key check never reads the array.
  withChildren(props, children) { root.render(h(Picker, {...props, children})); },
  page({items = [], ...props}) { root.render(h(Picker, props, [null, false, items.map((item, index) => h(Picker.Item, {key: index, ...item})), undefined, true])); },
  item() { root.render(h(Picker.Item, {label: 'Lost', value: 'lost'})); },
  stray(child) { root.render(h(Picker, null, child === 'element' ? h(Text, null, 'stray') : child)); }
};`;
const script = await compile(source);

interface Spec extends Omit<PickerProps, "children"> {
  items?: { label: unknown; value: unknown; enabled?: boolean }[];
}
type Item = NonNullable<Spec["items"]>[number];
interface Api {
  controlled(
    spec: Spec,
    changed: (value: string | number, index: number) => void,
  ): void;
  stableControlled(
    spec: Spec,
    changed: (value: string | number, index: number) => void,
  ): void;
  counted(items: Item[]): unknown;
  reads(): number;
  iterable(items: Item[]): unknown;
  element(item: Item): unknown;
  withChildren(props: Spec, children: unknown): void;
  page(spec: Spec): void;
  item(): void;
  stray(child: unknown): void;
}
function realm(code = script, scheme: "light" | "dark" | null = null) {
  let now = 0;
  // Menu and Picker read the appearance, which a version 3 host serves.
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
    errors: realm.errors,
    warnings: realm.warnings,
    page: run(api.page),
    controlled: run(api.controlled),
    stableControlled: run(api.stableControlled),
    withChildren: run(api.withChildren),
    counted: api.counted,
    reads: api.reads,
    iterable: api.iterable,
    element: api.element,
    item: run(api.item),
    stray: run(api.stray),
    post(event: Event) {
      realm.event(event);
    },
    /** A live appearance change, as native samples it, then its commits. */
    flip(next: "light" | "dark" | null) {
      if (!realm.listensToEnvironment())
        throw new Error("nothing listens to appearance");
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

function onlyLayer(batch: Batch | undefined): Creation {
  const layers = created([batch]).filter((node) => node.props.layer);
  const [layer, ...rest] = layers;
  if (!layer || rest.length) throw new Error("expected exactly one layer");
  return layer;
}

/** The node ID a popover layer declaration anchors to. */
function anchorNode(props: Props | undefined): number {
  const layer = props?.layer;
  if (!layer || !("popover" in layer) || !("node" in layer.popover.anchor))
    throw new Error("expected a node-anchored popover");
  return layer.popover.anchor.node;
}

function withRole(batches: (Batch | undefined)[], role: string) {
  return created(batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
}

/** IDs of created Raw text nodes holding `text`. */
function rawId(batches: (Batch | undefined)[], text: string): number {
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (op.op === "create" && "raw" in op.kind && op.kind.raw === text)
        return op.id;
  throw new Error(`no raw text ${text}`);
}

const choices = [
  { label: "Small", value: "s" },
  { label: "Medium", value: "m" },
  { label: "Large", value: "l", enabled: false },
];
const spec: Spec = {
  selectedValue: "m",
  accessibilityLabel: "Size",
  items: choices,
};

function triggerOf(runtime: ReturnType<typeof realm>) {
  const trigger = withRole(runtime.batches, "combobox")[0];
  if (!trigger) throw new Error("missing trigger");
  return trigger;
}

function open(runtime: ReturnType<typeof realm>) {
  runtime.press(triggerOf(runtime).id);
  return onlyLayer(runtime.batches.at(-1));
}

function key(
  runtime: ReturnType<typeof realm>,
  name: string,
  modifiers: Partial<Modifiers> = {},
  repeat = false,
) {
  runtime.post({
    node: triggerOf(runtime).id,
    kind: "key_down",
    key: name,
    repeat,
    modifiers: {
      control: false,
      alt: false,
      shift: false,
      platform: false,
      function: false,
      ...modifiers,
    },
    priority: "discrete",
  });
}

test("opening is one atomic batch anchored directly to the styled trigger", () => {
  const runtime = realm();
  runtime.page({
    ...spec,
    style: { width: 180, flex: 1 },
    itemStyle: { fontSize: 17 },
    accessibilityHint: "Print size",
  });
  const trigger = triggerOf(runtime);
  expect(runtime.batches).toHaveLength(1);
  expect(trigger.props.style).toMatchObject({
    width: { points: 180 },
    grow: 1,
  });
  expect(trigger.props.accessibility).toEqual({
    role: "combobox",
    label: "Size",
    hint: "Print size",
    value: { text: "Medium" },
    state: { expanded: false },
  });
  const layer = open(runtime);
  expect(runtime.batches).toHaveLength(2);
  const batch = runtime.batches[1];
  expect(anchorNode(layer.props)).toBe(trigger.id);
  expect(layer.props.layer).toEqual({
    popover: {
      anchor: { node: trigger.id },
      side: "bottom",
      align: "start",
      offset: 2,
      match_width: true,
      navigation: "menu",
      initial_focus: "checked",
    },
  });
  expect(batch?.ops.at(-1)).toEqual({
    op: "append",
    parent: 0,
    child: layer.id,
  });
  expect(
    batch?.ops.filter((op) => op.op === "append" && op.parent === 0),
  ).toHaveLength(1);
  expect(batch?.ops.filter((op) => op.op === "patch")).toEqual([
    {
      op: "patch",
      id: trigger.id,
      props: {
        accessibility: {
          set: {
            role: "combobox",
            label: "Size",
            hint: "Print size",
            value: { text: "Medium" },
            state: { expanded: true },
          },
        },
      },
    },
  ]);
  expect(
    created([batch]).some((node) => node.props.scroll === "vertical"),
  ).toBe(true);
  expect(
    created([batch]).filter((node) => node.props.style?.font_size === 17),
  ).toHaveLength(3);
  expect(
    created(runtime.batches).filter((node) => node.props.accessibility?.hidden),
  ).toHaveLength(4);
  // Native consumes presses over the trigger while open. A queued pre-open press
  // still sets true (never toggles), so JS emits no additional batch.
  runtime.press(trigger.id);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("selection remains controlled; only a different enabled choice reports its index", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  const props = {
    ...spec,
    onValueChange: (value: string | number, index: number) =>
      calls.push([value, index]),
  };
  runtime.page(props);
  open(runtime);
  const [small, medium, large] = withRole(runtime.batches, "menuitemradio");
  if (!small || !medium || !large) throw new Error("missing rows");
  expect(
    [small, medium, large].map(
      (item) => item.props.accessibility?.state?.checked,
    ),
  ).toEqual([false, true, false]);
  expect(large.props).toMatchObject({
    accessibility: { state: { disabled: true } },
  });
  expect(large.props.press).toBeUndefined();
  expect(large.props.focusable).toBeUndefined();
  runtime.press(large.id);
  expect(runtime.batches).toHaveLength(2);
  runtime.press(medium.id);
  expect(calls).toEqual([]);
  expect(runtime.batches).toHaveLength(3);
  open(runtime);
  const first = withRole([runtime.batches.at(-1)], "menuitemradio")[0];
  if (!first) throw new Error("missing choice");
  runtime.press(first.id);
  expect(calls).toEqual([["s", 0]]);
  // No update from the owner: reopening still checks Medium.
  open(runtime);
  expect(
    withRole([runtime.batches.at(-1)], "menuitemradio").map(
      (item) => item.props.accessibility?.state?.checked,
    ),
  ).toEqual([false, true, false]);
  runtime.page({ ...props, selectedValue: "s" });
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: triggerOf(runtime).id,
    props: {
      accessibility: {
        set: {
          role: "combobox",
          label: "Size",
          value: { text: "Small" },
          state: { expanded: true },
        },
      },
    },
  });
  expect(
    runtime.batches
      .at(-1)
      ?.ops.filter(
        (op) => op.op === "patch" && op.props.accessibility !== undefined,
      ),
  ).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("disabled trigger has no activation or focus and declares disabled", () => {
  const runtime = realm();
  runtime.page({ ...spec, enabled: false });
  const trigger = triggerOf(runtime);
  expect(trigger.props.press).toBeUndefined();
  expect(trigger.props.focusable).toBeUndefined();
  expect(trigger.props.focus_style).toBeUndefined();
  expect(trigger.props.accessibility?.state).toEqual({
    disabled: true,
    expanded: false,
  });
  // The trigger keeps full opacity: it draws AppKit's disabled face and only its
  // content fades ("a disabled … Picker draws NSPopUpButton's disabled face").
  expect(trigger.props.style?.opacity).toBeUndefined();
  runtime.press(trigger.id);
  key(runtime, "down");
  expect(runtime.batches).toHaveLength(1);
});

test.each(["up", "down"])(
  "%s opens via the focused trigger's key_down",
  (name) => {
    const runtime = realm();
    runtime.page(spec);
    key(runtime, name);
    expect(runtime.batches).toHaveLength(2);
    expect(onlyLayer(runtime.batches[1])).toBeDefined();
  },
);

test.each([
  "a",
  "left",
  "right",
  "home",
  "end",
  "escape",
  "tab",
  "enter",
  "space",
])(
  "%s key_down does not itself open (Enter/Space use native press)",
  (name) => {
    const runtime = realm();
    runtime.page(spec);
    key(runtime, name);
    expect(runtime.batches).toHaveLength(1);
  },
);

test("the trigger draws NSPopUpButton's native up-and-down chevrons, not a glyph", () => {
  const runtime = realm();
  runtime.page(spec);
  const marks = created(runtime.batches).filter(
    (node) => node.props.chevron !== undefined,
  );
  expect(marks.map((node) => node.props.chevron)).toEqual([
    { direction: "up_down", color: [0, 0, 0, 216] },
  ]);
  // The mark is a childless View with no accessibility declaration of its own.
  expect(marks[0]?.props.accessibility).toBeUndefined();
  expect(() => rawId(runtime.batches, "⌄")).toThrow("no raw text");
});

test.each([undefined, "missing"])(
  "no matching value %s shows placeholder and checks nothing",
  (selectedValue) => {
    const runtime = realm();
    const { selectedValue: _selected, ...withoutSelection } = spec;
    runtime.page({
      ...withoutSelection,
      ...(selectedValue === undefined ? {} : { selectedValue }),
      placeholder: "Choose",
    });
    expect(triggerOf(runtime).props.accessibility).toEqual({
      role: "combobox",
      label: "Size",
      value: { text: "Choose" },
      state: { expanded: false },
    });
    expect(rawId(runtime.batches, "Choose")).toBeGreaterThan(0);
    expect(
      created(runtime.batches).some(
        (node) => node.props.style?.color?.join() === "128,128,128,255",
      ),
    ).toBe(true);
    open(runtime);
    expect(
      withRole(runtime.batches, "menuitemradio").every(
        (item) => item.props.accessibility?.state?.checked === false,
      ),
    ).toBe(true);
  },
);

test("empty no-match, aria alias and numeric values", () => {
  const runtime = realm();
  runtime.page({
    items: [
      { label: "Zero", value: 0 },
      { label: "String zero", value: "0" },
    ],
    selectedValue: 0,
    accessibilityLabel: "Wrong",
    "aria-label": "Count",
  });
  expect(triggerOf(runtime).props.accessibility).toMatchObject({
    label: "Count",
    value: { text: "Zero" },
  });
  open(runtime);
  expect(
    withRole(runtime.batches, "menuitemradio").map(
      (item) => item.props.accessibility?.state?.checked,
    ),
  ).toEqual([true, false]);
  // No label, no match and no placeholder: only the role and state remain.
  const empty = realm();
  empty.page({ items: [{ label: "One", value: 1 }], selectedValue: 2 });
  expect(triggerOf(empty).props.accessibility).toEqual({
    role: "combobox",
    state: { expanded: false },
  });
  const blank = realm();
  blank.page({ placeholder: "", "aria-label": "" });
  expect(triggerOf(blank).props.accessibility).toEqual({
    role: "combobox",
    state: { expanded: false },
  });
});

test("long labels remain visible with a UTF-8 bounded value", () => {
  const runtime = realm();
  const label = "😀".repeat(2000);
  runtime.page({ selectedValue: 1, items: [{ label, value: 1 }] });
  expect(rawId(runtime.batches, label)).toBeGreaterThan(0);
  expect(triggerOf(runtime).props.accessibility?.value).toEqual({
    text: "😀".repeat(1024),
  });
  expect(runtime.errors).toEqual([]);
});

const utf8Bytes = (text: string) => new TextEncoder().encode(text).length;

test.each([
  // The 4-byte emoji would occupy bytes 4095 to 4098.
  ["a".repeat(4094), "😀b", "a".repeat(4094)],
  // The 3-byte euro sign would occupy bytes 4096 to 4098.
  ["a".repeat(4095), "€", "a".repeat(4095)],
  // The 2-byte e-acute would occupy bytes 4096 and 4097.
  ["a".repeat(4095), "é", "a".repeat(4095)],
  // An emoji ending exactly at the cap is kept whole.
  ["a".repeat(4092), "😀", `${"a".repeat(4092)}😀`],
  ["a".repeat(4096), "", "a".repeat(4096)],
])(
  "value text drops a code point straddling 4096 bytes (%#)",
  (head, tail, expected) => {
    const visible = head + tail;
    for (const spec of [
      { selectedValue: 1, items: [{ label: visible, value: 1 }] },
      { placeholder: visible },
    ]) {
      const runtime = realm();
      runtime.page(spec);
      const value = triggerOf(runtime).props.accessibility?.value?.text ?? "";
      expect(value).toBe(expected);
      expect(utf8Bytes(value)).toBeLessThanOrEqual(4096);
      // Only the published value is cut; the trigger still shows everything.
      expect(rawId(runtime.batches, visible)).toBeGreaterThan(0);
      expect(runtime.errors).toEqual([]);
    }
  },
);

test("equal props emit no batch, open or closed, and the open layer is not patched", () => {
  const runtime = realm();
  const props = (): Spec => ({
    ...spec,
    style: { width: 160 },
    itemStyle: { fontSize: 13 },
    accessibilityHint: "Print size",
    placeholder: "Choose",
  });
  runtime.page(props());
  runtime.page(props());
  expect(runtime.batches).toHaveLength(1);
  const layer = open(runtime);
  runtime.page(props());
  expect(runtime.batches).toHaveLength(2);
  // A real value change patches only the trigger declaration and item states.
  runtime.page({ ...props(), selectedValue: "s" });
  const patches = runtime.batches.at(-1)?.ops ?? [];
  expect(
    patches.filter((op) => op.op === "patch" && op.id === layer.id),
  ).toEqual([]);
  expect(patches).toContainEqual({
    op: "patch",
    id: triggerOf(runtime).id,
    props: {
      accessibility: {
        set: {
          role: "combobox",
          label: "Size",
          hint: "Print size",
          value: { text: "Small" },
          state: { expanded: true },
        },
      },
    },
  });
  expect(runtime.errors).toEqual([]);
});

test.each([
  [{ label: 1, value: "a" }],
  [{ label: "A", value: null }],
  [{ label: "A", value: {} }],
  [{ label: "A", value: Number.NaN }],
  [{ label: "A", value: Infinity }],
  [
    { label: "A", value: "a" },
    { label: "B", value: "a" },
  ],
  [
    { label: "A", value: 0 },
    { label: "B", value: -0 },
  ],
])("bad item input throws TypeError before any batch: %j", (...items) => {
  const runtime = realm();
  runtime.page({ items });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toContain("TypeError: Picker");
});

test.each([
  "stray",
  7,
  "element",
  { bad: true },
  Symbol("stray"),
  () => {},
  [null, [() => {}]],
])("stray child %j throws TypeError", (child) => {
  const runtime = realm();
  runtime.stray(child);
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toContain(
    "TypeError: Picker children",
  );
});

test("Item outside Picker throws TypeError", () => {
  const runtime = realm();
  runtime.item();
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toContain(
    "TypeError: Picker.Item must be rendered inside a Picker",
  );
});

test("large closed Picker validates each item once without mounting menu rows", () => {
  const runtime = realm();
  let reads = 0;
  const items = Array.from({ length: 10000 }, (_, value) => ({
    label: String(value),
    get value() {
      reads++;
      return value;
    },
  }));
  runtime.page({ items, selectedValue: 9999 });
  expect(reads).toBe(10000);
  expect(withRole(runtime.batches, "menuitemradio")).toEqual([]);
  expect(triggerOf(runtime).props.accessibility?.value).toEqual({
    text: "9999",
  });
  runtime.page({ items, selectedValue: 9999 });
  expect(reads).toBe(20000);
  expect(runtime.batches).toHaveLength(1);
});

// The stable variant re-renders with its cached items on open and on choose; its
// batches must equal the fixture byte for byte too.
test.each(["controlled", "stableControlled"] as const)(
  "golden picker-open-choose (%s)",
  (variant) => {
    const runtime = realm();
    const calls: unknown[] = [];
    runtime[variant](spec, (value, index) => {
      calls.push([value, index]);
    });
    const layer = open(runtime);
    const first = withRole(runtime.batches, "menuitemradio")[0];
    if (!first) throw new Error("missing choice");
    runtime.press(first.id);
    expect(calls).toEqual([["s", 0]]);
    expect(runtime.batches).toHaveLength(3);
    expect(runtime.batches[2]?.ops).toContainEqual({
      op: "remove",
      parent: 0,
      child: layer.id,
    });
    expect(runtime.errors).toEqual([]);
    expectGolden("picker-open-choose", runtime.batches, {
      update: variant === "controlled",
    });
  },
);

test("native request_close closes without changing selection", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.page({ ...spec, onValueChange: (...args) => calls.push(args) });
  const layer = open(runtime);
  runtime.requestClose(layer.id);
  expect(calls).toEqual([]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toContainEqual({
    op: "destroy",
    id: layer.id,
  });
  open(runtime);
  expect(
    withRole([runtime.batches.at(-1)], "menuitemradio").map(
      (item) => item.props.accessibility?.state?.checked,
    ),
  ).toEqual([false, true, false]);
  expect(runtime.errors).toEqual([]);
});

test("invalid selectedValue throws even without any items", () => {
  for (const selectedValue of [null, NaN, Infinity, {}, true]) {
    const runtime = realm();
    // The runtime boundary also receives untyped app bundles.
    Reflect.apply(runtime.page, undefined, [{ selectedValue }]);
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toContain(
      "TypeError: Picker value must be a string or finite number",
    );
  }
});

const { items: _items, ...label } = spec;

test("a re-render with the same children reference reads no item again", () => {
  const runtime = realm();
  const children = runtime.counted(choices);
  runtime.withChildren(label, children);
  const parsed = runtime.reads();
  expect(parsed).toBeGreaterThanOrEqual(choices.length);
  runtime.withChildren({ ...label, selectedValue: "s" }, children);
  expect(runtime.reads()).toBe(parsed);
  // Cached items still answer the new selection and fill the menu when open.
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: triggerOf(runtime).id,
    props: {
      accessibility: {
        set: {
          role: "combobox",
          label: "Size",
          value: { text: "Small" },
          state: { expanded: false },
        },
      },
    },
  });
  runtime.withChildren(
    { ...label, selectedValue: "s", enabled: false },
    children,
  );
  runtime.withChildren({ ...label, selectedValue: "s" }, children);
  expect(runtime.batches).toHaveLength(4);
  runtime.withChildren({ ...label, selectedValue: "s" }, children);
  open(runtime);
  expect(runtime.reads()).toBe(parsed);
  expect(
    withRole([runtime.batches.at(-1)], "menuitemradio").map(
      (item) => item.props.accessibility?.state?.checked,
    ),
  ).toEqual([true, false, false]);
  // A new reference to equal items is parsed again.
  runtime.withChildren(label, runtime.counted(choices));
  expect(runtime.reads()).toBeGreaterThanOrEqual(parsed * 2);
  expect(runtime.errors).toEqual([]);
});

test.each([
  [[{ label: "Again", value: "m" }], "Picker.Item values must be unique"],
  [[{ label: 2, value: "two" }], "Picker.Item label must be a string"],
  [[{ label: "Bad", value: Number.NaN }], "Picker value must be a string"],
])(
  "new bad children throw on the render that introduces them (%#)",
  (extra, message) => {
    const runtime = realm();
    runtime.withChildren(label, runtime.counted(choices));
    expect(runtime.batches).toHaveLength(1);
    const bad = runtime.counted([...choices, ...extra]);
    runtime.withChildren(label, bad);
    expect(runtime.errors).toHaveLength(1);
    expect(String(runtime.errors[0]?.[1])).toContain(`TypeError: ${message}`);
    // A throwing render caches nothing: the same reference throws again.
    runtime.withChildren(label, bad);
    expect(runtime.errors).toHaveLength(2);
    expect(String(runtime.errors[1]?.[1])).toContain(`TypeError: ${message}`);
  },
);

test("an invalid selectedValue throws even when the children are cached", () => {
  const runtime = realm();
  const children = runtime.counted(choices);
  runtime.withChildren(label, children);
  Reflect.apply(runtime.withChildren, undefined, [
    { ...label, selectedValue: Number.NaN },
    children,
  ]);
  expect(String(runtime.errors[0]?.[1])).toContain(
    "TypeError: Picker value must be a string or finite number",
  );
});

test("iterable children, alone or nested in an array, are still read by React's visitor", () => {
  for (const children of [
    (runtime: ReturnType<typeof realm>) => runtime.iterable(choices),
    (runtime: ReturnType<typeof realm>) => [
      runtime.element({ label: "Tiny", value: "t" }),
      runtime.iterable(choices),
    ],
  ]) {
    const runtime = realm();
    runtime.withChildren(label, children(runtime));
    expect(triggerOf(runtime).props.accessibility?.value).toEqual({
      text: "Medium",
    });
    open(runtime);
    expect(
      withRole(runtime.batches, "menuitemradio").length,
    ).toBeGreaterThanOrEqual(3);
    expect(runtime.errors).toEqual([]);
  }
});

test.each([
  // A duplicate ahead of an iterable is still reported as a duplicate.
  [
    (runtime: ReturnType<typeof realm>) => [
      runtime.element({ label: "Medium", value: "m" }),
      runtime.counted(choices),
      runtime.iterable(choices),
    ],
    "TypeError: Picker.Item values must be unique",
  ],
  // A plain object after valid items is rejected by React, then reported as ours.
  [
    (runtime: ReturnType<typeof realm>) => [
      runtime.counted(choices),
      { bad: true },
    ],
    "TypeError: Picker children must be Picker.Item elements",
  ],
  // So is a duplicate inside the iterable itself.
  [
    (runtime: ReturnType<typeof realm>) => [
      runtime.counted(choices),
      runtime.iterable(choices),
    ],
    "TypeError: Picker.Item values must be unique",
  ],
])("mixed children keep the visitor's errors (%#)", (children, message) => {
  const runtime = realm();
  runtime.withChildren(label, children(runtime));
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toContain(message);
});

test("number values are distinct by number, never by their text", () => {
  const values = [1, "1", 0.1 + 0.2, 0.3, 1e21, "1e+21", -1, 0, "-0"];
  const items = values.map((value) => ({ label: `v${String(value)}`, value }));
  for (const [selectedValue, label] of [
    [0.3, "v0.3"],
    [0.1 + 0.2, "v0.30000000000000004"],
    ["1", "v1"],
    [-0, "v0"],
    ["-0", "v-0"],
    [1e21, "v1e+21"],
    [2, "Choose"],
  ] as const) {
    const runtime = realm();
    runtime.page({ items, selectedValue, placeholder: "Choose" });
    expect(triggerOf(runtime).props.accessibility?.value).toEqual({
      text: label,
    });
    expect(runtime.errors).toEqual([]);
  }
  const runtime = realm();
  runtime.page({
    items: [
      { label: "A", value: 1e21 },
      { label: "B", value: 1000000000000000000000 },
    ],
  });
  expect(String(runtime.errors[0]?.[1])).toContain(
    "TypeError: Picker.Item values must be unique",
  );
});

function typedPicker(items = choices, selectedValue: string | number = "m") {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.stableControlled({ ...spec, items, selectedValue }, (...args) =>
    calls.push(args),
  );
  return { runtime, calls };
}

function releaseSpace(runtime: ReturnType<typeof realm>) {
  runtime.post({
    node: triggerOf(runtime).id,
    kind: "key_up",
    key: "space",
    modifiers: {
      control: false,
      alt: false,
      shift: false,
      platform: false,
      function: false,
    },
    priority: "discrete",
  });
  runtime.press(triggerOf(runtime).id);
}

test("closed s from Medium selects Small without opening or reparsing stable children", () => {
  const { runtime, calls } = typedPicker();
  key(runtime, "s");
  expect(calls).toEqual([["s", 0]]);
  expect(runtime.batches).toHaveLength(2);
  expect(created(runtime.batches.slice(1))).toEqual([]);
  expect(runtime.batches[1]?.ops).toContainEqual({
    op: "patch",
    id: triggerOf(runtime).id,
    props: {
      accessibility: {
        set: {
          role: "combobox",
          label: "Size",
          value: { text: "Small" },
          state: { expanded: false },
        },
      },
    },
  });
  expect(runtime.errors).toEqual([]);
});

test("type-select skips disabled matches, wraps and starts at the first placeholder item", () => {
  const { runtime, calls } = typedPicker([
    ...choices,
    { label: "Little", value: "little" },
  ]);
  key(runtime, "l");
  expect(calls).toEqual([["little", 3]]);
  runtime.advance(1001);
  key(runtime, "s");
  expect(calls).toEqual([
    ["little", 3],
    ["s", 0],
  ]);
  const placeholder = realm();
  const selected: unknown[] = [];
  placeholder.page({
    items: choices,
    onValueChange: (...args) => selected.push(args),
  });
  key(placeholder, "s");
  expect(selected).toEqual([["s", 0]]);
  const disabled = typedPicker();
  key(disabled.runtime, "l");
  expect(disabled.calls).toEqual([]);
  expect(disabled.runtime.batches).toHaveLength(1);
});

const similarChoices = [
  { label: "Small", value: "small" },
  { label: "Smaller", value: "smaller" },
  { label: "Medium", value: "m" },
  { label: "Stone", value: "stone" },
];

test("repeated single characters cycle, including native repeats and Shift", () => {
  const { runtime, calls } = typedPicker(similarChoices);
  key(runtime, "S", { shift: true });
  key(runtime, "s", {}, true);
  key(runtime, "s", {}, true);
  key(runtime, "s", {}, true);
  expect(calls).toEqual([
    ["stone", 3],
    ["small", 0],
    ["smaller", 1],
    ["stone", 3],
  ]);
});

test("sm within one second keeps the current matching item; no match emits nothing", () => {
  const { runtime, calls } = typedPicker(similarChoices, "stone");
  key(runtime, "s");
  runtime.advance(1000);
  key(runtime, "m");
  expect(calls).toEqual([["small", 0]]);
  key(runtime, "z");
  expect(calls).toHaveLength(1);
  expect(runtime.batches).toHaveLength(2);
});

test("a multi-character prefix searches forward if the current item no longer matches", () => {
  const { runtime, calls } = typedPicker(similarChoices);
  key(runtime, "s");
  runtime.advance(999);
  key(runtime, "m");
  expect(calls).toEqual([
    ["stone", 3],
    ["small", 0],
  ]);
});

test("prefix restarts strictly after one second on the fake monotonic clock", () => {
  const { runtime, calls } = typedPicker(similarChoices);
  key(runtime, "s");
  runtime.advance(1001);
  key(runtime, "m");
  expect(calls).toEqual([
    ["stone", 3],
    ["m", 2],
  ]);
});

test.each(["control", "alt", "platform", "function"] as const)(
  "%s bypasses typing without extending its buffer",
  (modifier) => {
    const { runtime, calls } = typedPicker(similarChoices);
    key(runtime, "s", { [modifier]: true });
    key(runtime, "m");
    expect(calls).toEqual([]);
    expect(runtime.batches).toHaveLength(1);
  },
);

test("disabled Picker ignores typing and repeat matches never report the current item", () => {
  const runtime = realm();
  const calls: unknown[] = [];
  runtime.page({
    ...spec,
    enabled: false,
    onValueChange: (...args) => calls.push(args),
  });
  key(runtime, "s");
  expect(calls).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  runtime.page({
    ...spec,
    selectedValue: "s",
    onValueChange: (...args) => calls.push(args),
  });
  key(runtime, "s");
  key(runtime, "s");
  expect(calls).toEqual([]);
  expect(runtime.batches).toHaveLength(2);
});

test("Space extends a live prefix and suppresses only its release press", () => {
  const { runtime, calls } = typedPicker([
    { label: "Small one", value: "one" },
    { label: "S two", value: "two" },
    { label: "Medium", value: "m" },
  ]);
  key(runtime, "s");
  runtime.advance(1000);
  key(runtime, "space");
  releaseSpace(runtime);
  expect(calls).toEqual([
    ["one", 0],
    ["two", 1],
  ]);
  expect(withRole(runtime.batches, "menuitemradio")).toEqual([]);
  // A later pointer press still opens normally.
  open(runtime);
  expect(withRole(runtime.batches, "menuitemradio")).toHaveLength(3);
});

test.each([false, true])(
  "Space opens with an empty or expired buffer (expired=%s)",
  (expired) => {
    const { runtime } = typedPicker();
    if (expired) {
      key(runtime, "s");
      runtime.advance(1001);
    }
    key(runtime, "space");
    releaseSpace(runtime);
    expect(withRole(runtime.batches, "menuitemradio")).toHaveLength(3);
  },
);

test("blur and opening reset the closed prefix", () => {
  const { runtime, calls } = typedPicker(similarChoices);
  key(runtime, "s");
  runtime.post({
    node: triggerOf(runtime).id,
    kind: "blur",
    priority: "discrete",
  });
  key(runtime, "m");
  expect(calls).toEqual([
    ["stone", 3],
    ["m", 2],
  ]);
  key(runtime, "s");
  const layer = open(runtime);
  runtime.requestClose(layer.id);
  key(runtime, "m");
  expect(calls.at(-1)).toEqual(["m", 2]);
});

test("Unicode printable keys match case-insensitively; control and named keys are ignored", () => {
  const { runtime, calls } = typedPicker([
    { label: "Éclair", value: "e" },
    { label: "😀 smile", value: "emoji" },
  ]);
  for (const name of ["tab", "left", "\n", "\u0085"]) key(runtime, name);
  expect(calls).toEqual([]);
  key(runtime, "é");
  runtime.advance(1001);
  key(runtime, "😀");
  expect(calls).toEqual([
    ["e", 0],
    ["emoji", 1],
  ]);
});

test("label folding follows native scalar lowercase rather than contextual sigma", () => {
  const { runtime, calls } = typedPicker([{ label: "ΟΣ", value: "greek" }]);
  key(runtime, "ο");
  key(runtime, "σ");
  expect(calls).toEqual([["greek", 0]]);
  const placeholder = realm();
  const changes: unknown[] = [];
  placeholder.page({
    items: [{ label: "ΟΣ", value: "greek" }],
    onValueChange: (...args) => changes.push(args),
  });
  key(placeholder, "ο");
  key(placeholder, "σ");
  // This owner ignores selection changes, so the second key must match too.
  expect(changes).toEqual([
    ["greek", 0],
    ["greek", 0],
  ]);
});

test("an overflowing unmatched prefix stays unmatched until expiry", () => {
  const { runtime, calls } = typedPicker([{ label: "Ab", value: "ab" }]);
  key(runtime, "x");
  for (let index = 0; index < 100; index++) key(runtime, "a");
  expect(calls).toEqual([]);
  runtime.advance(1001);
  key(runtime, "a");
  expect(calls).toEqual([["ab", 0]]);
});

/** Every node's props after replaying `batches`' creates and patches. */
function replayed(batches: (Batch | undefined)[]): Map<number, Props> {
  const nodes = new Map<number, Props>();
  for (const node of created(batches)) nodes.set(node.id, node.props);
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "patch") continue;
      const props: Record<string, unknown> = { ...nodes.get(op.id) };
      for (const [name, change] of Object.entries(op.props)) {
        if (change === "keep") continue;
        if (change === "reset") delete props[name];
        else props[name] = (change as { set: unknown }).set;
      }
      nodes.set(op.id, props as Props);
    }
  return nodes;
}

/**
 * The Text that holds the raw `text`: the first created (the trigger's value) or the
 * last (a menu row of the latest open).
 */
function textOf(
  batches: (Batch | undefined)[],
  text: string,
  which: "first" | "last" = "first",
): number {
  let found: number | undefined;
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (
        op.op === "create" &&
        "raw" in op.kind &&
        op.kind.raw === text &&
        (which === "last" || found === undefined)
      )
        found = op.id;
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if ((op.op === "append" || op.op === "insert") && op.child === found)
        return op.parent;
  throw new Error(`no text ${text}`);
}

/** What the trigger and, when open, its menu paint, after replaying the batches. */
function pickerLook(runtime: ReturnType<typeof realm>) {
  const { batches } = runtime;
  const nodes = replayed(batches);
  const trigger = nodes.get(triggerOf(runtime).id)?.style;
  const mark = created(batches).find((node) => node.props.chevron)?.id;
  const layer = created(batches)
    .filter((node) => node.props.layer)
    .at(-1)?.id;
  const items = withRole(batches, "menuitemradio")
    .slice(-3)
    .map((item) => nodes.get(item.id)?.focus_style);
  return {
    face: trigger?.background,
    border: trigger?.border_color,
    value: nodes.get(textOf(batches, "Medium"))?.style?.color,
    chevron: mark === undefined ? undefined : nodes.get(mark)?.chevron,
    panel:
      layer === undefined ? undefined : nodes.get(layer)?.style?.background,
    item:
      layer === undefined
        ? undefined
        : nodes.get(textOf(batches, "Small", "last"))?.style?.color,
    highlights: layer === undefined ? undefined : items,
  };
}

// NSPopUpButton's face measured offscreen (look-5): black (aqua) or white (darkAqua) at
// 20/255 with no stroke, so the border is clear; labelColor ink (black or white at 216,
// look-6) for text and chevrons.
const LIGHT_PICKER = {
  face: [0, 0, 0, 20],
  border: [0, 0, 0, 0],
  value: [0, 0, 0, 216],
  chevron: { direction: "up_down", color: [0, 0, 0, 216] },
};
const DARK_PICKER = {
  face: [255, 255, 255, 20],
  border: [0, 0, 0, 0],
  value: [255, 255, 255, 216],
  chevron: { direction: "up_down", color: [255, 255, 255, 216] },
};
const LIGHT_OPEN = {
  panel: [255, 255, 255, 255],
  item: [0, 0, 0, 255],
  // Large is disabled: no highlight.
  highlights: [
    { background: [213, 227, 251, 255] },
    { background: [213, 227, 251, 255] },
    undefined,
  ],
};
// The open list is Menu's: desk-1's on-screen NSPopUpButton menu in Dark, panel 25, and
// desk-2's hovered item in sRGB, highlight (20,85,185).
const DARK_OPEN = {
  panel: [25, 25, 25, 255],
  item: [255, 255, 255, 216],
  highlights: [
    { background: [20, 85, 185, 255] },
    { background: [20, 85, 185, 255] },
    undefined,
  ],
};
const closedLook = { panel: undefined, item: undefined, highlights: undefined };

test.each([
  ["light", LIGHT_PICKER, LIGHT_OPEN, [128, 128, 128, 255]],
  [null, LIGHT_PICKER, LIGHT_OPEN, [128, 128, 128, 255]],
  ["dark", DARK_PICKER, DARK_OPEN, [255, 255, 255, 140]],
] as const)(
  "the trigger, chevrons, placeholder and menu follow the %s appearance",
  (scheme, closed, opened, placeholder) => {
    const runtime = realm(script, scheme);
    runtime.page(spec);
    expect(pickerLook(runtime)).toEqual({ ...closed, ...closedLook });
    open(runtime);
    expect(pickerLook(runtime)).toEqual({ ...closed, ...opened });
    // The focus ring is the accent border in both appearances.
    expect(triggerOf(runtime).props.focus_style).toEqual({
      border_color: [0, 122, 255, 255],
    });
    const empty = realm(script, scheme);
    const { selectedValue: _selected, ...withoutSelection } = spec;
    empty.page({ ...withoutSelection, placeholder: "Choose" });
    expect(
      replayed(empty.batches).get(textOf(empty.batches, "Choose"))?.style
        ?.color,
    ).toEqual(placeholder);
    expect(runtime.errors).toEqual([]);
  },
);

// look-5's headless probe: an enabled NSPopUpButton at sizeToFit is 24 pt tall (its
// accessibility frame adds 1 pt on each side, the 26 pt desk-5 read), filled edge to
// edge with black or white at 20/255 and no stroke: 235 on white and 47.6 on the 30
// Dark window, where desk-5 read AppKit's at 236 and 47 on screen. The 1 pt border
// keeps its width for the focus ring, so focusing moves nothing.
test.each([
  ["light", 255, 235],
  ["dark", 30, 47.6],
] as const)(
  "an enabled %s Picker draws NSPopUpButton's face with no border at its 24 pt height",
  (scheme, window, face) => {
    const runtime = realm(script, scheme);
    runtime.page(spec);
    expect(runtime.errors).toEqual([]);
    const trigger = replayed(runtime.batches).get(triggerOf(runtime).id)?.style;
    const ground = [window, window, window, 255] as const;
    const drawn = over(trigger?.background as unknown as Rgba, ground);
    expect(drawn[0]).toBeCloseTo(face, 0);
    expect(trigger?.border_color).toEqual([0, 0, 0, 0]);
    expect(trigger?.border_width).toBe(1);
    expect(trigger?.height).toEqual({ points: 24 });
    expect(triggerOf(runtime).props.focus_style).toEqual({
      border_color: [0, 122, 255, 255],
    });
  },
);

// NSColor.labelColor resolved under aqua and darkAqua (look-6's headless probe): black or
// white at 216/255. NSPopUpButton draws its value and chevrons in it: 36 on its 235
// Light face, where desk-6 read AppKit's at 36 and Dekto's black at 0, and 223 on the
// 47.6 Dark face, unchanged. A disabled Picker keeps its opaque black at 67/255 (181).
test.each([
  ["light", 255, 36],
  ["dark", 30, 223],
] as const)(
  "an enabled %s Picker inks its value and chevrons in labelColor",
  (scheme, window, level) => {
    const runtime = realm(script, scheme);
    runtime.page(spec);
    expect(runtime.errors).toEqual([]);
    const look = pickerLook(runtime);
    const ground = [window, window, window, 255] as const;
    const face = over(look.face as unknown as Rgba, ground);
    const ink = over(look.value as unknown as Rgba, face);
    expect(Math.round(ink[0])).toBe(level);
    expect(look.chevron?.color).toEqual(look.value);
    expect(contrast(ink, face)).toBeGreaterThanOrEqual(4.5);
  },
);

// NSPopUpButton right-aligns its chevrons, whose ink ends 10 pt from the face's right
// edge at every width (look-6's probe: 57, 97 and 163 pt at sizeToFit), while the value
// starts at the left. desk-6 read Dekto's chevrons right after the value, ending 23.5 pt
// from the edge of a 100 pt trigger: the trigger's one child was content sized, so
// `space-between` had nothing to spread. The content View fills the trigger and spreads
// the value and chevrons apart; the 1 pt border, 8 pt padding and the chevron View's
// 1 pt margin put its ink box (the View's intrinsic size) 10 pt from the edge.
// dekto-gpui's `picker_layout` test
// lays this tree out.
test("the trigger's content fills it, so its chevrons end 10 pt from the face's right edge", () => {
  const runtime = realm(script, "light");
  runtime.page(spec);
  expect(runtime.errors).toEqual([]);
  const nodes = replayed(runtime.batches);
  const trigger = nodes.get(triggerOf(runtime).id)?.style;
  const content = parentOf(runtime.batches, textOf(runtime.batches, "Medium"));
  const contentStyle = nodes.get(content)?.style;
  expect(contentStyle?.grow).toBe(1);
  expect(contentStyle?.justify).toBe("space_between");
  expect(contentStyle?.gap).toBe(8);
  const mark = created(runtime.batches).find((node) => node.props.chevron);
  expect(parentOf(runtime.batches, mark?.id ?? -1)).toBe(content);
  const margin = nodes.get(mark?.id ?? -1)?.style?.margin ?? [];
  const [, right, , left] = trigger?.padding ?? [];
  expect(left).toBe(8);
  expect(
    // The trigger's border is uniform, so it is a bare number (a tuple would be NaN).
    Number(trigger?.border_width ?? 0) + (right ?? 0) + Number(margin[1] ?? 0),
  ).toBe(10);
  expect(trigger?.min_width).toEqual({ points: 100 });
});

test("a live flip repaints the closed and the open Picker in one batch each, both ways", () => {
  const runtime = realm(script, "light");
  runtime.page(spec);
  runtime.flip("dark");
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops.every((op) => op.op === "patch")).toBe(true);
  expect(pickerLook(runtime)).toEqual({ ...DARK_PICKER, ...closedLook });
  open(runtime);
  expect(pickerLook(runtime)).toEqual({ ...DARK_PICKER, ...DARK_OPEN });
  const before = runtime.batches.length;
  runtime.flip("light");
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops.every((op) => op.op === "patch")).toBe(
    true,
  );
  expect(pickerLook(runtime)).toEqual({ ...LIGHT_PICKER, ...LIGHT_OPEN });
  runtime.flip("dark");
  expect(pickerLook(runtime)).toEqual({ ...DARK_PICKER, ...DARK_OPEN });
  // A flip to the same appearance sends nothing.
  const settled = runtime.batches.length;
  runtime.flip("dark");
  expect(runtime.batches).toHaveLength(settled);
  expect(runtime.errors).toEqual([]);
});

test("app colours win over the Dark Picker", () => {
  const runtime = realm(script, "dark");
  runtime.page({
    ...spec,
    style: { backgroundColor: "#fafafa", borderColor: "#123456" },
    itemStyle: { color: "#202020" },
  });
  open(runtime);
  const look = pickerLook(runtime);
  expect(look.face).toEqual([250, 250, 250, 255]);
  expect(look.border).toEqual([18, 52, 86, 255]);
  expect(look.value).toEqual([32, 32, 32, 255]);
  expect(look.item).toEqual([32, 32, 32, 255]);
  // The chevrons take the app's value ink, so they read on the app's own face.
  expect(look.chevron).toEqual({
    direction: "up_down",
    color: [32, 32, 32, 255],
  });
  expect(runtime.errors).toEqual([]);
});

const placeholderSpec: Spec = {
  accessibilityLabel: "Size",
  placeholder: "Choose",
  items: choices,
};

test.each(["light", "dark", null] as const)(
  "the %s chevrons follow an itemStyle colour, resolved like the Text's, and not the placeholder's",
  (scheme) => {
    const runtime = realm(script, scheme);
    runtime.page({
      ...spec,
      itemStyle: [
        { color: "#ff0000" },
        false,
        [{ fontSize: 12 }, { color: "#00ff00" }],
      ],
    });
    expect(pickerLook(runtime).chevron).toEqual({
      direction: "up_down",
      color: [0, 255, 0, 255],
    });
    expect(pickerLook(runtime).value).toEqual([0, 255, 0, 255]);
    // While the placeholder shows, its own grey draws the text and the chevrons keep
    // the app's ink.
    const empty = realm(script, scheme);
    empty.page({ ...placeholderSpec, itemStyle: { color: "#202020" } });
    expect(
      replayed(empty.batches).get(textOf(empty.batches, "Choose"))?.style
        ?.color,
    ).toEqual(scheme === "dark" ? [255, 255, 255, 140] : [128, 128, 128, 255]);
    expect(
      created(empty.batches).find((node) => node.props.chevron)?.props.chevron,
    ).toEqual({ direction: "up_down", color: [32, 32, 32, 255] });
    // An itemStyle with no colour keeps the appearance's default chevrons.
    const plain = realm(script, scheme);
    plain.page({ ...spec, itemStyle: { fontSize: 12 } });
    expect(pickerLook(plain).chevron).toEqual(
      scheme === "dark" ? DARK_PICKER.chevron : LIGHT_PICKER.chevron,
    );
    expect(runtime.errors).toEqual([]);
  },
);

test("an app-coloured chevron keeps its ink across a flip, and changing the colour patches it", () => {
  const runtime = realm(script, "dark");
  runtime.page({ ...spec, itemStyle: { color: "#202020" } });
  runtime.flip("light");
  expect(pickerLook(runtime).chevron).toEqual({
    direction: "up_down",
    color: [32, 32, 32, 255],
  });
  const before = runtime.batches.length;
  runtime.page({ ...spec, itemStyle: { color: "#303030" } });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops.every((op) => op.op === "patch")).toBe(
    true,
  );
  expect(pickerLook(runtime).chevron).toEqual({
    direction: "up_down",
    color: [48, 48, 48, 255],
  });
  expect(runtime.errors).toEqual([]);
});

test.each(["light", "dark"] as const)(
  "highlightColor reaches the open %s list; without it the list keeps the default",
  (scheme) => {
    const runtime = realm(script, scheme);
    runtime.page({ ...spec, highlightColor: "#cfe0ff" });
    open(runtime);
    expect(pickerLook(runtime).highlights).toEqual([
      { background: [207, 224, 255, 255] },
      { background: [207, 224, 255, 255] },
      undefined,
    ]);
    const plain = realm(script, scheme);
    plain.page(spec);
    open(plain);
    expect(pickerLook(plain).highlights).toEqual(
      (scheme === "dark" ? DARK_OPEN : LIGHT_OPEN).highlights,
    );
    expect(runtime.errors).toEqual([]);
  },
);

/** The node that appends `child`, after replaying `batches`. */
function parentOf(batches: (Batch | undefined)[], child: number): number {
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if ((op.op === "append" || op.op === "insert") && op.child === child)
        return op.parent;
  throw new Error(`no parent of ${child}`);
}

// A disabled NSPopUpButton (look-4's headless probe): the disabled push button's face,
// black (aqua) or white (darkAqua) at 10/255 with no stroke, 245 on white and 38.8 on
// the 30 Dark window (desk-2 read 245 and 38 on screen), and its title over that face
// at 181 in Light and 92 in Dark (desk-2). The face replaces an app's colours while
// disabled; only the value and chevrons fade, in one content View.
test.each([
  ["light", 255, 245.1, 67 / 255, [0, 0, 0, 255], 181],
  ["dark", 30, 38.65, 0.2917, [255, 255, 255, 216], 92],
] as const)(
  "a disabled %s Picker draws NSPopUpButton's disabled face and fades only its content",
  (scheme, window, face, opacity, ink, title) => {
    for (const style of [
      undefined,
      { backgroundColor: "#fafafa", borderColor: "#123456" },
    ]) {
      const runtime = realm(script, scheme);
      runtime.page({
        ...spec,
        enabled: false,
        ...(style === undefined ? {} : { style }),
      });
      expect(runtime.errors).toEqual([]);
      const nodes = replayed(runtime.batches);
      const trigger = nodes.get(triggerOf(runtime).id)?.style;
      expect(trigger?.background).toEqual([135, 135, 135, 21]);
      expect(trigger?.border_color).toEqual([0, 0, 0, 0]);
      expect(trigger?.opacity).toBeUndefined();
      const value = textOf(runtime.batches, "Medium");
      const content = parentOf(runtime.batches, value);
      expect(nodes.get(content)?.style?.opacity).toBe(opacity);
      expect(nodes.get(value)?.style?.color).toEqual(ink);
      const ground = [window, window, window, 255] as const;
      const drawnFace = over(trigger?.background as unknown as Rgba, ground);
      expect(drawnFace[0]).toBeCloseTo(face, 1);
      // The value, and the chevron that takes the same ink, over the face.
      expect(Math.round(over(ink, drawnFace, opacity)[0])).toBe(title);
      expect(pickerLook(runtime).chevron).toEqual({
        direction: "up_down",
        color: ink,
      });
    }
  },
);

test("disabling a Picker and flipping it patch the trigger in place", () => {
  const runtime = realm(script, "light");
  runtime.page(spec);
  runtime.page({ ...spec, enabled: false });
  runtime.flip("dark");
  runtime.page(spec);
  expect(runtime.batches).toHaveLength(4);
  for (const batch of runtime.batches.slice(1))
    expect(batch?.ops.every((op) => op.op === "patch")).toBe(true);
  // A disabled face is the same in both appearances, so the flip patched no trigger
  // style; only the content's opacity and the value and chevron inks.
  const trigger = triggerOf(runtime).id;
  expect(
    runtime.batches[2]?.ops.some(
      (op) => op.op === "patch" && op.id === trigger,
    ),
  ).toBe(false);
  expect(pickerLook(runtime)).toEqual({ ...DARK_PICKER, ...closedLook });
  const value = textOf(runtime.batches, "Medium");
  expect(
    replayed(runtime.batches).get(parentOf(runtime.batches, value))?.style
      ?.opacity,
  ).toBeUndefined();
  expect(runtime.errors).toEqual([]);
});
