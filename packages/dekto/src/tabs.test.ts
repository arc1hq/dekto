import { expect, test } from "vitest";
import { type Creation, createdViews } from "./batch-styles.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

const source = `import React, {useState} from 'react';
import {createRoot, Tabs, SegmentedControl, Pressable, Text, TextInput} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
let mounts = 0;
function Content() {
  const [value, setValue] = useState(() => { mounts++; return 'original'; });
  return h(Pressable, {accessibilityLabel: 'Edit content', onPress: () => setValue('edited')},
    h(Text, null, value), h(TextInput, {defaultValue: 'retained', accessibilityLabel: 'Draft'}));
}
globalThis.api = {
  page({items, ...props}) { root.render(h(Tabs, {...props, items: items ?? [
    {key: 'draft', title: 'Draft', children: h(Content)},
    {key: 'preview', title: 'Preview', children: h(Text, null, 'Preview body')},
    {key: 'settings', title: 'Settings', children: h(Text, null, 'Settings body')},
  ]})) },
  control(values) { root.render(h(SegmentedControl, {values, selectedIndex: 0})); },
  mounts() { return mounts; },
};`;

const script = await compile(source);

interface Api {
  page(spec: Record<string, unknown>): void;
  control(values: string[]): void;
  mounts(): number;
}

function realm() {
  // The tab bar is a SegmentedControl, which reads the appearance (host interface 3).
  const realm = createRealm(script, { environmentService: true });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    mounts: () => api.mounts(),
    page(spec: Record<string, unknown>) {
      api.page(spec);
      realm.drain();
    },
    control(values: string[]) {
      api.control(values);
      realm.drain();
    },
    press(node: number) {
      realm.event({ node, kind: "press", priority: "discrete" });
    },
  };
}

function withRole(runtime: ReturnType<typeof realm>, role: string): Creation[] {
  return createdViews(runtime.batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
}

function tab(runtime: ReturnType<typeof realm>, index: number): Creation {
  const found = withRole(runtime, "tab")[index];
  if (!found) throw new Error("Missing tab");
  return found;
}

test("tablist declares automatic native arrow activation and labelled tab panels", () => {
  const runtime = realm();
  runtime.page({ accessibilityLabel: "Document" });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(withRole(runtime, "tablist")[0]?.props).toMatchObject({
    accessibility: { role: "tablist", label: "Document" },
    focus_group: {
      orientation: "horizontal",
      wrap: true,
      activation: "automatic",
    },
  });
  expect(
    withRole(runtime, "tab").every(
      (node) =>
        node.props.focusable === "keyboard" && node.props.press === true,
    ),
  ).toBe(true);
  expect(
    withRole(runtime, "tab").map((node) => node.props.accessibility),
  ).toEqual([
    { role: "tab", label: "Draft", state: { selected: true } },
    { role: "tab", label: "Preview", state: { selected: false } },
    { role: "tab", label: "Settings", state: { selected: false } },
  ]);
  expect(
    withRole(runtime, "tabpanel").map((node) => ({
      label: node.props.accessibility?.label,
      hidden: node.props.hidden === true,
    })),
  ).toEqual([
    { label: "Draft", hidden: false },
    { label: "Preview", hidden: true },
    { label: "Settings", hidden: true },
  ]);
});

test("native automatic activation selects uncontrolled tabs with one batch and no redundant selection", () => {
  const runtime = realm();
  const changes: unknown[] = [];
  runtime.page({
    defaultSelectedKey: "preview",
    onSelectionChange: (key: unknown) => changes.push(key),
  });
  expect(tab(runtime, 1).props.accessibility?.state?.selected).toBe(true);
  // Native arrows dispatch press(new) after moving focus; JS has no key handler.
  runtime.press(tab(runtime, 2).id);
  expect(changes).toEqual(["settings"]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toContainEqual({
    op: "patch",
    id: withRole(runtime, "tabpanel")[2]?.id,
    props: { hidden: { set: false } },
  });
  runtime.press(tab(runtime, 2).id);
  runtime.page({
    defaultSelectedKey: "draft",
    onSelectionChange: (key: unknown) => changes.push(key),
  });
  expect(changes).toEqual(["settings"]);
  expect(runtime.batches).toHaveLength(2);
});

test("controlled selection requests wait for the owner and equal props send nothing", () => {
  const runtime = realm();
  const changes: unknown[] = [];
  const onSelectionChange = (key: unknown) => changes.push(key);
  runtime.page({ selectedKey: "draft", onSelectionChange });
  runtime.press(tab(runtime, 1).id);
  runtime.press(tab(runtime, 1).id);
  expect(changes).toEqual(["preview", "preview"]);
  expect(runtime.batches).toHaveLength(1);
  runtime.page({ selectedKey: "preview", onSelectionChange });
  expect(runtime.batches).toHaveLength(2);
  runtime.page({ selectedKey: "preview", onSelectionChange });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

for (const unmountInactive of [false, true])
  test(`inactive panels ${unmountInactive ? "drop" : "keep"} edited state`, () => {
    const runtime = realm();
    runtime.page({ unmountInactive });
    expect(withRole(runtime, "tabpanel")).toHaveLength(unmountInactive ? 1 : 3);
    const edit = createdViews(runtime.batches).find(
      (node) => node.props.accessibility?.label === "Edit content",
    );
    if (!edit) throw new Error("Missing editor");
    runtime.press(edit.id);
    expect(runtime.batches.at(-1)?.ops).toContainEqual(
      expect.objectContaining({ op: "text", text: "edited" }),
    );
    const start = runtime.batches.length;
    runtime.press(tab(runtime, 1).id);
    runtime.press(tab(runtime, 0).id);
    expect(runtime.mounts()).toBe(unmountInactive ? 2 : 1);
    const switches = runtime.batches.slice(start);
    expect(switches).toHaveLength(2);
    if (unmountInactive) {
      expect(switches[0]?.ops).toContainEqual({
        op: "destroy",
        id: withRole(runtime, "tabpanel")[0]?.id,
      });
      expect(switches[1]?.ops).toContainEqual(
        expect.objectContaining({ op: "create", kind: { raw: "original" } }),
      );
    } else {
      expect(
        switches.every((batch) => batch.ops.every((op) => op.op === "patch")),
      ).toBe(true);
      expect(switches[0]?.ops).toContainEqual({
        op: "patch",
        id: withRole(runtime, "tabpanel")[0]?.id,
        props: { hidden: { set: true } },
      });
      expect(switches[1]?.ops).toContainEqual({
        op: "patch",
        id: withRole(runtime, "tabpanel")[0]?.id,
        props: { hidden: { set: false } },
      });
      runtime.page({ unmountInactive });
      expect(runtime.batches).toHaveLength(start + 2);
    }
    expect(runtime.errors).toEqual([]);
  });

test("unmountInactive defers inactive content until its first selection", () => {
  const runtime = realm();
  runtime.page({ defaultSelectedKey: "preview", unmountInactive: true });
  expect(runtime.mounts()).toBe(0);
  expect(withRole(runtime, "tabpanel")[0]?.props.accessibility?.label).toBe(
    "Preview",
  );
  runtime.press(tab(runtime, 0).id);
  expect(runtime.mounts()).toBe(1);
});

for (const props of [
  { selectedKey: "draft", defaultSelectedKey: "preview" },
  { selectedKey: "missing" },
  { defaultSelectedKey: "missing" },
  { selectedKey: null },
  { defaultSelectedKey: 1 },
  { unmountInactive: "yes" },
  { items: [] },
  { items: "bad" },
  { items: [null] },
  { items: [{}] },
  { items: [{ key: 1, title: "Bad" }] },
  { items: [{ key: "a", title: 1 }] },
  {
    items: [
      { key: "a", title: "A" },
      { key: "a", title: "B" },
    ],
  },
])
  test(`invalid declarations fail before committing: ${JSON.stringify(props)}`, () => {
    const runtime = realm();
    runtime.page(props);
    expect(runtime.batches).toEqual([]);
    expect(
      runtime.errors
        .flat()
        .some((error) => String(error).includes("TypeError")),
    ).toBe(true);
  });

test("stable panel keys retain wrappers across reorder and removed selection falls back", () => {
  const runtime = realm();
  runtime.page({ defaultSelectedKey: "preview" });
  const panels = withRole(runtime, "tabpanel");
  runtime.page({
    items: [
      { key: "preview", title: "Renamed" },
      { key: "draft", title: "Draft" },
    ],
  });
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: panels[1]?.id,
    props: { accessibility: { set: { role: "tabpanel", label: "Renamed" } } },
  });
  expect(runtime.batches.at(-1)?.ops.every((op) => op.op !== "create")).toBe(
    true,
  );
  runtime.page({
    defaultSelectedKey: "preview",
    items: [{ key: "draft", title: "Draft" }],
  });
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "patch",
    id: panels[0]?.id,
    props: { hidden: { set: false } },
  });
  expect(runtime.errors).toEqual([]);
});

test("all three style overrides reach their wrappers", () => {
  const runtime = realm();
  runtime.page({
    style: { gap: 9 },
    tabListStyle: { padding: 7 },
    panelStyle: { padding: 11 },
  });
  expect(
    createdViews(runtime.batches).some((node) => node.props.style?.gap === 9),
  ).toBe(true);
  expect(withRole(runtime, "tablist")[0]?.props.style?.padding).toEqual([
    7, 7, 7, 7,
  ]);
  expect(
    withRole(runtime, "tabpanel").every(
      (node) => node.props.style?.padding?.[0] === 11,
    ),
  ).toBe(true);
});

// A Text's min-content width is its unwrapped width, so a segment whose minimum is
// automatic never shrinks below its label: in desk-6's 220 pt Tabs box a long title ran
// about 7 pt past the bar. Both bars size their segments from their labels (an auto
// basis that may grow), so a standalone control in a centring column is as wide as its
// labels rather than Taffy's sum of zero bases (tz-1). Both bars' segments also shrink
// with a zero minimum, and their labels keep one line, cut with the default tail ellipsis
// (none is declared), so a standalone control fits a parent narrower than its labels as
// Tabs does (tz-3); dekto-gpui's segmented_layout lays the bars out.
test("Tabs' segments and a standalone control's size from one-line labels and may shrink below them", () => {
  const titles = ["General", "A much longer tab title"];
  const tabs = realm();
  tabs.page({
    items: titles.map((title) => ({ key: title, title })),
  });
  const standalone = realm();
  standalone.control(titles);
  for (const runtime of [tabs, standalone]) {
    expect(runtime.errors).toEqual([]);
    const segments = createdViews(runtime.batches).filter((node) =>
      ["tab", "radio"].includes(node.props.accessibility?.role ?? ""),
    );
    expect(segments).toHaveLength(2);
    for (const segment of segments) {
      const { grow, shrink, basis, min_width } = segment.props.style ?? {};
      expect({ grow, shrink, basis, min_width }).toEqual({
        grow: 1,
        shrink: 1,
        basis: "auto",
        min_width: { points: 0 },
      });
    }
    // The panels hold nothing, so the only Texts are the two labels.
    const labels = runtime.batches.flatMap((batch) =>
      (batch?.ops ?? []).flatMap((op) =>
        op.op === "create" && "text" in op.kind ? [op.kind.text] : [],
      ),
    );
    expect(labels).toHaveLength(2);
    for (const label of labels) {
      expect(label.number_of_lines).toBe(1);
      expect(label.ellipsize_mode).toBeUndefined();
    }
  }
});

// Flex layout never shrinks a box below its padding and border, so a segment that pads
// its label by 8 pt on each side is at least 20 pt wide: desk-10's four segments ran
// 16.5 pt past a 63.5 pt track. NSSegmentedControl keeps its segments inside its bounds
// at any width, so both bars split the 8 pt beside each label: 4 pt of segment padding,
// which keeps a segment at least 12 pt wide (four fit a 50 pt track), and 4 pt of label
// margin, which shrinks with the label's room (tz-6; tz-4 put all 8 pt in the margin,
// whose share of a shortfall cost "Draft" its "D…" at 560 pt). dekto-gpui's
// segmented_layout lays out a track narrower than the old paddings.
test("Tabs' and a standalone control's segments split the room beside each label between padding and margin", () => {
  const titles = ["Tight", "Regular", "Roomy"];
  const tabs = realm();
  tabs.page({
    items: titles.map((title) => ({ key: title, title })),
  });
  const standalone = realm();
  standalone.control(titles);
  for (const runtime of [tabs, standalone]) {
    expect(runtime.errors).toEqual([]);
    const segments = createdViews(runtime.batches).filter((node) =>
      ["tab", "radio"].includes(node.props.accessibility?.role ?? ""),
    );
    expect(segments).toHaveLength(3);
    for (const segment of segments) {
      expect(segment.props.style?.padding).toEqual([1.5, 4, 1.5, 4]);
      expect(segment.props.style?.border_width).toBe(2);
    }
    const labels = runtime.batches.flatMap((batch) =>
      (batch?.ops ?? []).flatMap((op) =>
        op.op === "create" && "text" in op.kind ? [op.kind.text] : [],
      ),
    );
    expect(labels).toHaveLength(3);
    for (const label of labels)
      expect(label.style?.margin).toEqual([0, 4, 0, 4]);
  }
});

// A one-line label's min-content width is its whole width, so a Tabs with no bound is as
// wide as its titles even in a narrower row or centring column, past its parent (tz-1).
// The outer View declares `maxWidth: "100%"`, which fits it to such a parent, and
// `minWidth: 0`, which lets a row shrink it for margins and siblings. The app's style
// comes after both, so its keys replace them: `"auto"` for both removes the bound. The
// segments size from their one-line labels whatever that style is. dekto-gpui's
// segmented_layout lays these trees out.
test("Tabs' outer View is no wider than its parent unless the app's style replaces the bound", () => {
  const bound = { max_width: { percent: 100 }, min_width: { points: 0 } };
  for (const [style, expected] of [
    [undefined, bound],
    [{ width: 300 }, { ...bound, width: { points: 300 } }],
    [{ flexGrow: 1 }, { ...bound, grow: 1 }],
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
    runtime.page(style === undefined ? {} : { style });
    expect(runtime.errors).toEqual([]);
    const bar = withRole(runtime, "tablist")[0];
    const outer = runtime.batches
      .flatMap((batch) => batch.ops)
      .find((op) => op.op === "append" && op.child === bar?.id);
    if (outer?.op !== "append") throw new Error("Missing tab bar parent");
    const tabs = createdViews(runtime.batches).find(
      (node) => node.id === outer.parent,
    );
    expect(tabs?.props.style).toEqual(expected);
    const segments = withRole(runtime, "tab");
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
    expect(labels.filter((label) => label.number_of_lines === 1)).toHaveLength(
      3,
    );
  }
});

test("golden tabs-switch", () => {
  const runtime = realm();
  runtime.page({});
  runtime.press(tab(runtime, 1).id);
  runtime.press(tab(runtime, 0).id);
  runtime.page({});
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
  expectGolden("tabs-switch", runtime.batches);
});
