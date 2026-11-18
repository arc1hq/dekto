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

// Exercise the public component through the real reconciler and schema-checked batches.
const source = `import React, {useState} from 'react';
import {createRoot, DisclosureGroup, Pressable, Text, TextInput} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
let mounts = 0;
function Content() {
  const [value, setValue] = useState(() => { mounts++; return 'original'; });
  return h(Pressable, {accessibilityLabel: 'Edit content', onPress: () => setValue('edited')},
    h(Text, null, value), h(TextInput, {defaultValue: 'retained', accessibilityLabel: 'Draft'}));
}
globalThis.api = {
  page({nodeTitle, ...props}) { root.render(h(DisclosureGroup, {...props, title: nodeTitle ? h(Text, null, 'Node title') : 'Details'}, h(Content))) },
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

interface DisclosureSpec {
  expanded?: boolean;
  defaultExpanded?: boolean;
  disabled?: boolean;
  onExpandedChange?: (expanded: boolean) => void;
  accessibilityLabel?: string;
  nodeTitle?: boolean;
  style?: Record<string, unknown>;
  headerStyle?: Record<string, unknown>;
  contentStyle?: Record<string, unknown>;
  markStyle?: Record<string, unknown>;
}
interface Api {
  page(spec: DisclosureSpec): void;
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
    page(spec: DisclosureSpec) {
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

function header(runtime: ReturnType<typeof realm>): Creation {
  const found = createdViews(runtime.batches).find(
    (node) => node.props.accessibility?.state?.expanded !== undefined,
  );
  if (!found) throw new Error("Missing disclosure header");
  return found;
}

function content(runtime: ReturnType<typeof realm>): Creation {
  const found = createdViews(runtime.batches).find(
    (node) => node.props.style?.padding?.[3] === 24,
  );
  if (!found) throw new Error("Missing disclosure content");
  return found;
}

test("collapsed content mounts immediately with one focusable button and expanded semantics", () => {
  const runtime = realm();
  runtime.page({});
  expect(runtime.batches).toHaveLength(1);
  expect(header(runtime).props).toMatchObject({
    press: true,
    focusable: true,
    accessibility: { role: "button", state: { expanded: false } },
  });
  expect(content(runtime).props.hidden).toBe(true);
  expect(runtime.mounts()).toBe(1);
  expect(
    runtime.batches[0]?.ops.some(
      (op) => op.op === "create" && "text_input" in op.kind,
    ),
  ).toBe(true);
  expect(runtime.errors).toEqual([]);
});

test("uncontrolled activation patches one hidden wrapper and preserves edited content state", () => {
  const runtime = realm();
  const changes: boolean[] = [];
  runtime.page({
    defaultExpanded: true,
    onExpandedChange: (value) => changes.push(value),
  });
  expect(content(runtime).props.hidden).not.toBe(true);
  const edit = createdViews(runtime.batches).find(
    (node) => node.props.accessibility?.label === "Edit content",
  );
  if (!edit) throw new Error("Missing content editor");
  runtime.press(edit.id);
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({ op: "text", text: "edited" }),
  );
  const start = runtime.batches.length;
  runtime.press(header(runtime).id);
  runtime.press(header(runtime).id);
  expect(changes).toEqual([false, true]);
  expect(runtime.batches.slice(start)).toHaveLength(2);
  for (const [index, batch] of runtime.batches.slice(start).entries()) {
    expect(
      batch.ops.filter(
        (op) => op.op === "patch" && op.props.hidden !== undefined,
      ),
    ).toEqual([
      {
        op: "patch",
        id: content(runtime).id,
        props: { hidden: { set: index === 0 } },
      },
    ]);
    expect(batch.ops.every((op) => op.op === "patch" || op.op === "text")).toBe(
      true,
    );
    expect(batch.ops.filter((op) => op.op === "patch")).toHaveLength(2);
    expect(batch.ops).toContainEqual({
      op: "patch",
      id: header(runtime).id,
      props: {
        accessibility: {
          set: { role: "button", state: { expanded: index === 1 } },
        },
      },
    });
  }
  // Re-rendering the content would expose a reset value if it had been remounted.
  runtime.page({
    defaultExpanded: false,
    onExpandedChange: (value) => changes.push(value),
  });
  expect(runtime.batches).toHaveLength(start + 2);
  expect(runtime.mounts()).toBe(1);
  expect(runtime.errors).toEqual([]);
});

test("controlled expansion only changes after the owner accepts the request", () => {
  const runtime = realm();
  const changes: boolean[] = [];
  const onExpandedChange = (value: boolean) => changes.push(value);
  runtime.page({ expanded: false, onExpandedChange });
  runtime.press(header(runtime).id);
  runtime.press(header(runtime).id);
  expect(changes).toEqual([true, true]);
  expect(runtime.batches).toHaveLength(1);
  runtime.page({ expanded: true, onExpandedChange });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toContainEqual({
    op: "patch",
    id: content(runtime).id,
    props: { hidden: { set: false } },
  });
  runtime.press(header(runtime).id);
  expect(changes).toEqual([true, true, false]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("disabled headers have no press or focus and reject stale activation", () => {
  const runtime = realm();
  const changes: boolean[] = [];
  runtime.page({
    disabled: true,
    onExpandedChange: (value) => changes.push(value),
  });
  expect(header(runtime).props).toMatchObject({
    accessibility: { state: { disabled: true, expanded: false } },
  });
  expect(header(runtime).props.press).not.toBe(true);
  expect(header(runtime).props.focusable).not.toBe(true);
  runtime.press(header(runtime).id);
  expect(changes).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  runtime.page({
    disabled: false,
    onExpandedChange: (value) => changes.push(value),
  });
  runtime.page({
    disabled: true,
    onExpandedChange: (value) => changes.push(value),
  });
  runtime.press(header(runtime).id);
  expect(changes).toEqual([]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("controlled and default props together throw before committing", () => {
  for (const expanded of [true, false]) {
    const runtime = realm();
    runtime.page({ expanded, defaultExpanded: false });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toContain(
      "DisclosureGroup cannot combine expanded and defaultExpanded",
    );
  }
});

test("invalid boolean props throw before committing", () => {
  for (const name of ["expanded", "defaultExpanded", "disabled"]) {
    const runtime = realm();
    runtime.page({ [name]: "invalid" });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toContain(
      `DisclosureGroup ${name} must be boolean`,
    );
  }
});

test("node title, accessible name and all three style overrides reach their wrappers", () => {
  const runtime = realm();
  runtime.page({
    nodeTitle: true,
    accessibilityLabel: "Advanced options",
    style: { gap: 3 },
    headerStyle: { padding: 7 },
    contentStyle: { paddingLeft: 24, marginTop: 5 },
  });
  expect(header(runtime).props).toMatchObject({
    accessibility: { label: "Advanced options" },
    style: { padding: [7, 7, 7, 7] },
  });
  expect(content(runtime).props.style).toMatchObject({ margin: [5, 0, 0, 0] });
  expect(
    createdViews(runtime.batches).some((node) => node.props.style?.gap === 3),
  ).toBe(true);
  expect(runtime.batches[0]?.ops).toContainEqual(
    expect.objectContaining({ op: "create", kind: { raw: "Node title" } }),
  );
  expect(runtime.errors).toEqual([]);
});

/** The Text holding one of `raws`, with that raw node's id. */
function textOf(runtime: ReturnType<typeof realm>, raws: readonly string[]) {
  const ops = runtime.batches.flatMap((batch) => batch.ops);
  const texts = new Map<number, Props>();
  const parents = new Map<number, number>();
  let raw: number | undefined;
  for (const op of ops)
    if (op.op === "create" && "text" in op.kind) texts.set(op.id, op.kind.text);
    else if (
      op.op === "create" &&
      "raw" in op.kind &&
      raws.includes(op.kind.raw)
    )
      raw = op.id;
    else if (op.op === "append") parents.set(op.child, op.parent);
  const id = raw === undefined ? undefined : parents.get(raw);
  const props = id === undefined ? undefined : texts.get(id);
  if (raw === undefined || id === undefined || !props)
    throw new Error(`Missing Text for ${raws.join(" or ")}`);
  return { raw, id, props };
}

const mark = (runtime: ReturnType<typeof realm>) => textOf(runtime, ["▸", "▾"]);

test("an unset markStyle sends the marks no style, so they follow the label ink", () => {
  const runtime = realm();
  runtime.page({});
  expect(mark(runtime).props).toEqual({ accessibility: { hidden: true } });
  expect(runtime.errors).toEqual([]);
});

test("markStyle styles both marks and never the title", () => {
  const runtime = realm();
  // An app drawing a light surface in Dark pins the marks' ink as it does the title's.
  runtime.page({ markStyle: { color: "#000000", fontSize: 11 } });
  const collapsed = mark(runtime);
  expect(collapsed.props).toEqual({
    style: { color: [0, 0, 0, 255], font_size: 11 },
    accessibility: { hidden: true },
  });
  expect(textOf(runtime, ["Details"]).props.style).toBeUndefined();
  // Expanding swaps the glyph in the same Text, which keeps its style.
  runtime.press(header(runtime).id);
  const toggled = runtime.batches.at(-1)?.ops ?? [];
  expect(toggled).toContainEqual(
    expect.objectContaining({ id: collapsed.raw, text: "▾" }),
  );
  expect(toggled.some((op) => "id" in op && op.id === collapsed.id)).toBe(
    false,
  );
  expect(runtime.errors).toEqual([]);
  const expanded = realm();
  expanded.page({ defaultExpanded: true, markStyle: { color: "#000000" } });
  expect(mark(expanded).props.style).toEqual({ color: [0, 0, 0, 255] });
  expect(expanded.errors).toEqual([]);
});

test("golden disclosure-toggle", () => {
  const runtime = realm();
  runtime.page({});
  runtime.press(header(runtime).id);
  runtime.press(header(runtime).id);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
  const name = "disclosure-toggle";
  const golden = { scenario: name, roots: [0], batches: runtime.batches };
  const path = new URL(
    `../../../fixtures/reconciler/${name}.json`,
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});
