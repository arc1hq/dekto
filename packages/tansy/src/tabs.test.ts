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

const source = `import React, {useState} from 'react';
import {createRoot, Tabs, Pressable, Text, TextInput} from './src/index.ts';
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
  mounts() { return mounts; },
};`;

async function compile(contents: string) {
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
    define: hostDefines(false),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const script = await compile(source);

interface Api {
  page(spec: Record<string, unknown>): void;
  mounts(): number;
}

function realm() {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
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
    mounts: () => api.mounts(),
    page(spec: Record<string, unknown>) {
      api.page(spec);
      drain();
    },
    press(node: number) {
      const event: Event = {
        node,
        kind: "press",
        priority: "discrete",
      };
      receivers?.event(event);
      drain();
    },
  };
}

type Creation = { id: number; props: Props };
/** Every created View of `batches`, in creation order, with its props. */
function createdViews(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (op.op === "create" && "view" in op.kind)
        found.push({ id: op.id, props: op.kind.view });
  return found;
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
      (node) => node.props.focusable === true && node.props.press === true,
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

test("golden tabs-switch", () => {
  const runtime = realm();
  runtime.page({});
  runtime.press(tab(runtime, 1).id);
  runtime.press(tab(runtime, 0).id);
  runtime.page({});
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
  const golden = {
    scenario: "tabs-switch",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/tabs-switch.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});
