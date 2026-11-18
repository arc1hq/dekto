import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// Exercise the public component through the real reconciler and schema-checked batches.
const source = `import React from 'react';
import {createRoot, SearchField} from './src/index.ts';
const root = createRoot(0);
globalThis.api = { page(props) { root.render(React.createElement(SearchField, props)); } };`;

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
  page(spec: import("./search-field.js").SearchFieldProps): void;
}

function realm(colorScheme: "light" | "dark" | null = null) {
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
        color_scheme: colorScheme,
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
    __tansy: {
      ...host,
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
    },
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
    page(spec: import("./search-field.js").SearchFieldProps) {
      api.page(spec);
      drain();
    },
    event(event: Event) {
      receivers?.event(event);
      drain();
    },
  };
}

function input(runtime: ReturnType<typeof realm>) {
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      if (op.op === "create" && "text_input" in op.kind)
        return { id: op.id, props: op.kind.text_input };
  throw new Error("Missing search input");
}
function clearButton(runtime: ReturnType<typeof realm>) {
  for (const batch of [...runtime.batches].reverse())
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.accessibility?.label === "Clear search"
      )
        return { id: op.id, props: op.kind.view };
  throw new Error("Missing clear button");
}
function pressEscape(runtime: ReturnType<typeof realm>) {
  runtime.event({
    node: input(runtime).id,
    kind: "key_down",
    priority: "discrete",
    key: "escape",
    repeat: false,
    modifiers: {
      shift: false,
      control: false,
      alt: false,
      platform: false,
      function: false,
    },
  });
}
function edit(runtime: ReturnType<typeof realm>, text: string) {
  runtime.event({
    node: input(runtime).id,
    kind: "change_text",
    priority: "discrete",
    text,
    revision: 1,
    selection: { anchor: text.length, head: text.length },
    composing: null,
    sync: false,
  });
}
test("empty search has native role, default placeholder, and hidden magnifier; Escape does nothing", () => {
  const runtime = realm();
  const changes: string[] = [];
  let clears = 0;
  runtime.page({
    onChangeText: (text) => changes.push(text),
    onClear: () => clears++,
  });
  expect(input(runtime).props).toMatchObject({
    accessibility: { role: "searchbox" },
    placeholder: "Search",
    value: "",
  });
  expect(JSON.stringify(runtime.batches)).not.toContain("Clear search");
  expect(runtime.batches[0]?.ops).toContainEqual(
    expect.objectContaining({
      op: "create",
      kind: {
        text: expect.objectContaining({ accessibility: { hidden: true } }),
      },
    }),
  );
  pressEscape(runtime);
  expect(changes).toEqual([]);
  expect(clears).toBe(0);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});
test("uncontrolled native edits submit current text and Escape clears once", () => {
  const runtime = realm();
  const changes: string[] = [];
  const submits: string[] = [];
  let clears = 0;
  runtime.page({
    defaultValue: "old",
    onChangeText: (text) => changes.push(text),
    onSubmit: (text) => submits.push(text),
    onClear: () => clears++,
  });
  edit(runtime, "Ada");
  runtime.event({
    node: input(runtime).id,
    kind: "submit",
    priority: "discrete",
  });
  expect(submits).toEqual(["Ada"]);
  pressEscape(runtime);
  pressEscape(runtime);
  expect(changes).toEqual(["Ada", ""]);
  expect(clears).toBe(1);
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({ op: "destroy", id: clearButton(runtime).id }),
  );
  expect(runtime.errors).toEqual([]);
});
test("clear is outside Tab order and clears without replacing input; native pointer focus is tested in Rust", () => {
  const runtime = realm();
  const changes: string[] = [];
  runtime.page({
    defaultValue: "query",
    onChangeText: (text) => changes.push(text),
  });
  const field = input(runtime).id;
  const button = clearButton(runtime);
  expect(button.props.focusable).not.toBe(true);
  expect(button.props.press).toBe(true);
  runtime.event({ node: field, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  runtime.event({ node: button.id, kind: "press", priority: "discrete" });
  expect(changes).toEqual([""]);
  expect(
    runtime.batches.slice(before).flatMap((batch) => batch.ops),
  ).toContainEqual(
    expect.objectContaining({ op: "set_input_state", id: field, text: "" }),
  );
  expect(
    runtime.batches
      .slice(before)
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "destroy" && op.id === field),
  ).toBe(false);
  expect(runtime.errors).toEqual([]);
});
test("controlled clear requests a change and waits for the owner; placeholder and callbacks forward", () => {
  const runtime = realm();
  const changes: string[] = [];
  const submitted: string[] = [];
  const props = {
    value: "query",
    placeholder: "Find names",
    onChangeText: (text: string) => changes.push(text),
    onSubmit: (text: string) => submitted.push(text),
  };
  runtime.page(props);
  pressEscape(runtime);
  pressEscape(runtime);
  expect(changes).toEqual(["", ""]);
  expect(runtime.batches).toHaveLength(1);
  runtime.event({
    node: input(runtime).id,
    kind: "submit",
    priority: "discrete",
  });
  expect(submitted).toEqual(["query"]);
  runtime.page({ ...props, value: "" });
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({ op: "destroy", id: clearButton(runtime).id }),
  );
  expect(input(runtime).props.placeholder).toBe("Find names");
  expect(runtime.errors).toEqual([]);
});
test("controlled/default conflict and mode changes fail before an invalid commit", () => {
  const runtime = realm();
  runtime.page({ value: "a", defaultValue: "b" });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors)).toContain(
    "cannot combine value and defaultValue",
  );
});

test("defaultValue is initial only and read-only search has no cancel activation", () => {
  const runtime = realm();
  const changes: string[] = [];
  runtime.page({
    defaultValue: "initial",
    editable: false,
    onChangeText: (text) => changes.push(text),
  });
  runtime.page({
    defaultValue: "ignored",
    editable: false,
    onChangeText: (text) => changes.push(text),
  });
  pressEscape(runtime);
  expect(changes).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(input(runtime).props.value).toBe("initial");
  expect(JSON.stringify(runtime.batches)).not.toContain("Clear search");
  expect(runtime.errors).toEqual([]);
});

test("changing controlled mode reports an error", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "initial" });
  const before = runtime.batches.length;
  runtime.page({ value: "controlled" });
  expect(String(runtime.errors)).toContain(
    "SearchField mode is fixed at mount",
  );
  expect(
    runtime.batches
      .slice(before)
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "create"),
  ).toBe(false);
});

test("public package gzip delta and unused SearchField leaves 0 B", async () => {
  const { gzipSync } = await import("node:zlib");
  async function bundle(contents: string, strip: boolean) {
    const result = await build({
      stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      define: hostDefines(true),
      plugins: [
        ...hostPlugins(),
        {
          name: "omit-search-field",
          setup(builder) {
            if (!strip) return;
            builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
              const { readFile } = await import("node:fs/promises");
              const source = await readFile(args.path, "utf8");
              return {
                contents: source.replace(
                  /export \{[^}]*\} from "\.\/search-field\.js";\n/g,
                  "",
                ),
                loader: "ts",
              };
            });
          },
        },
      ],
    });
    const code = result.outputFiles[0]?.text;
    if (!code) throw new Error("Missing production bundle");
    return code;
  }
  const full = await bundle("export * from './index.ts'", false);
  const baseline = await bundle("export * from './index.ts'", true);
  const added = gzipSync(full).length - gzipSync(baseline).length;
  console.log(
    `SearchField public entry gzip: full=${gzipSync(full).length}, without=${gzipSync(baseline).length}, added=${added}`,
  );
  // CB-FIX-4 measured 455 B and 7d933a18 433 B. SF-1's frame box and its copy of
  // ComboBox's placement split cost about 125 B of the 605 B it measured.
  expect(added).toBeLessThanOrEqual(610);
  expect(full).toContain("Clear search");
  expect(baseline).not.toContain("Clear search");
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await bundle(unusedEntry, false);
  expect(unused).not.toContain("Clear search");
  // Side-effect free package: not even a React import wrapper remains.
  expect(unused).toBe(await bundle(unusedEntry, true));
});

test.each([
  ["light", [243, 243, 243, 255], [255, 255, 255, 255]],
  ["dark", [49, 49, 49, 255], [30, 30, 30, 255]],
  [null, [243, 243, 243, 255], [255, 255, 255, 255]],
] as const)(
  "the %s bezel is AppKit's and the text takes the native inks (DARK-POLISH)",
  (scheme, line, fill) => {
    const runtime = realm(scheme);
    runtime.page({});
    // No colour on the input: the value and the placeholder follow the native label
    // and placeholder inks, which flip with the window and no commit.
    expect(input(runtime).props.style).not.toHaveProperty("color");
    const bezels = runtime.batches
      .flatMap((batch) => batch.ops)
      .filter(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.style?.border_width === 1,
      );
    expect(bezels).toEqual([
      expect.objectContaining({
        kind: {
          view: expect.objectContaining({
            style: expect.objectContaining({
              border_color: [...line],
              background: [...fill],
            }),
          }),
        },
      }),
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("an app's text colour and bezel colours still win in both appearances", () => {
  for (const scheme of ["light", "dark"] as const) {
    const runtime = realm(scheme);
    runtime.page({
      inputStyle: { color: "#102030" },
      style: { backgroundColor: "#fafafa", borderColor: "#808080" },
    });
    expect(input(runtime).props.style?.color).toEqual([16, 32, 48, 255]);
    const bezel = runtime.batches
      .flatMap((batch) => batch.ops)
      .find(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.style?.border_width === 1,
      );
    expect(bezel).toMatchObject({
      kind: {
        view: {
          style: {
            background: [250, 250, 250, 255],
            border_color: [128, 128, 128, 255],
          },
        },
      },
    });
  }
});
/** Every create op of every batch, by id, and each child's parent. */
function tree(runtime: ReturnType<typeof realm>) {
  const created = new Map<number, Extract<Op, { op: "create" }>>();
  const parents = new Map<number, number>();
  for (const op of runtime.batches.flatMap((batch) => batch.ops))
    if (op.op === "create") created.set(op.id, op);
    else if (op.op === "append") parents.set(op.child, op.parent);
  const parentOf = (id: number) => {
    const parent = parents.get(id);
    if (parent === undefined) throw new Error(`No parent for ${id}`);
    return parent;
  };
  const viewStyle = (id: number) => {
    const op = created.get(id);
    if (!op || !("view" in op.kind)) throw new Error(`No view ${id}`);
    return op.kind.view.style ?? {};
  };
  const textStyle = (id: number) => {
    const op = created.get(id);
    if (!op || !("text" in op.kind)) throw new Error(`No text ${id}`);
    return op.kind.text.style ?? {};
  };
  const textWith = (raw: string) => {
    for (const [id, op] of created)
      if ("raw" in op.kind && op.kind.raw === raw) return parentOf(id);
    throw new Error(`No text ${raw}`);
  };
  return { parentOf, viewStyle, textStyle, textWith };
}

test("the bezel is AppKit's: drawn 26 pt, 1 pt outside a 24 pt frame, radius 6.375 (C4-7, SF-1)", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "query", style: { width: 200 } });
  const bezels = runtime.batches
    .flatMap((batch) => batch.ops)
    .filter(
      (op) =>
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.style?.border_width === 1,
    );
  // The one bordered View is the box the native TI-1 ring surrounds; the ring's
  // outer corner is then 6.375 + 2.75 = 9.125, AppKit's.
  expect(bezels).toHaveLength(1);
  const { parentOf, viewStyle } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  expect(bezels[0]).toMatchObject({ id: bezel });
  const frame = parentOf(bezel);
  expect(parentOf(frame)).toBe(0);
  // NSSearchField's regular frame is 24 pt and its bezel draws 1 pt outside it on
  // every side (JSP-1 offscreen probe, both appearances), as NSComboBox's does. The
  // frame takes the placement keys and no height of its own: Taffy gives it the
  // bezel's 26 less the two -1 margins.
  expect(viewStyle(frame)).toEqual({ width: { points: 200 } });
  expect(viewStyle(bezel)).toMatchObject({
    height: { points: 26 },
    margin: [-1, -1, -1, -1],
    border_width: 1,
    border_radius: 6.375,
  });
  expect(runtime.errors).toEqual([]);
});

test("magnifier, text and cancel sit at NSSearchField's insets (SF-1)", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "query" });
  const { parentOf, viewStyle, textStyle, textWith } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  // From the drawn left edge, AppKit's magnifier ink starts at 8.5 and its text
  // pen at 25; the 10 pt emoji's ink starts 0.75 into its 14 pt advance (CoreText,
  // which CUA-5's capture of the 15 pt glyph matches): 1 + 6.75 + 0.75 = 8.5 and
  // 1 + 6.75 + 14 + 3.25 = 25. Its 12.5 pt ink is AppKit's 12.5 pt magnifier.
  expect(viewStyle(bezel)).toMatchObject({
    direction: "row",
    align: "center",
    gap: 3.25,
    padding: [0, 4, 0, 6.75],
  });
  expect(textStyle(textWith("🔍︎"))).toMatchObject({ font_size: 10 });
  // AppKit's cancel ink is 13 pt and ends 6.5 pt inside the drawn right edge: the
  // 16 pt glyph's 12.75 pt ink ends 1.5 pt inside the 16 pt button, which ends
  // 1 + 4 pt inside that edge.
  const cancel = clearButton(runtime).id;
  expect(viewStyle(cancel)).toMatchObject({
    width: { points: 16 },
    height: { points: 20 },
  });
  expect(textStyle(textWith("⊗"))).toMatchObject({ font_size: 16 });
  expect(parentOf(cancel)).toBe(bezel);
  // Half a point below centre, where AppKit's text sits in its bezel, as ComboBox's.
  expect(input(runtime).props.style).toMatchObject({
    inset: [{ points: 0.5 }, "auto", "auto", "auto"],
  });
  expect(runtime.errors).toEqual([]);
});

test("placement keys size the frame, every other key styles the bezel, hidden hides the frame", () => {
  const runtime = realm();
  runtime.page({
    hidden: true,
    style: [
      { flexGrow: 1, marginTop: 8, maxWidth: 300 },
      { height: 30, backgroundColor: "#ff0000" },
    ],
  });
  const { parentOf, viewStyle } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  const frame = parentOf(bezel);
  const ops = runtime.batches.flatMap((batch) => batch.ops);
  expect(ops).toContainEqual(
    expect.objectContaining({
      op: "create",
      id: frame,
      kind: { view: expect.objectContaining({ hidden: true }) },
    }),
  );
  expect(viewStyle(frame)).toEqual({
    grow: 1,
    margin: [8, 0, 0, 0],
    max_width: { points: 300 },
  });
  // A height is the drawn bezel's, so the frame is 2 pt shorter, as ComboBox's.
  expect(viewStyle(bezel)).toMatchObject({
    height: { points: 30 },
    background: [255, 0, 0, 255],
    margin: [-1, -1, -1, -1],
  });
  expect(runtime.errors).toEqual([]);
});

test("Escape during IME composition keeps the query; after commit it clears", () => {
  const runtime = realm();
  const changes: string[] = [];
  let clears = 0;
  runtime.page({
    defaultValue: "query",
    onChangeText: (text) => changes.push(text),
    onClear: () => clears++,
  });
  runtime.event({
    node: input(runtime).id,
    kind: "change_text",
    priority: "discrete",
    text: "queryあ",
    revision: 1,
    selection: { anchor: 6, head: 6 },
    composing: { start: 5, end: 6 },
    sync: false,
  });
  pressEscape(runtime);
  expect(changes).toEqual(["queryあ"]);
  expect(clears).toBe(0);
  edit(runtime, "queryあ");
  pressEscape(runtime);
  expect(changes).toEqual(["queryあ", "queryあ", ""]);
  expect(clears).toBe(1);
  expect(runtime.errors).toEqual([]);
});
