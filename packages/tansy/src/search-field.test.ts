import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import { type Batch, type Event, PROTOCOL_VERSION } from "./protocol.js";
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
  console.log(
    `SearchField public entry gzip: full=${gzipSync(full).length}, without=${gzipSync(baseline).length}, added=${gzipSync(full).length - gzipSync(baseline).length}`,
  );
  expect(full).toContain("Clear search");
  expect(baseline).not.toContain("Clear search");
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await bundle(unusedEntry, false);
  expect(unused).not.toContain("Clear search");
  // Side-effect free package: not even a React import wrapper remains.
  expect(unused).toBe(await bundle(unusedEntry, true));
});

test("light and dark appearances declare matching text and field colours", () => {
  for (const scheme of ["light", "dark"] as const) {
    const runtime = realm(scheme);
    runtime.page({});
    expect(input(runtime).props.style?.color).toEqual(
      scheme === "dark" ? [245, 245, 247, 255] : [29, 29, 31, 255],
    );
    const fields = runtime.batches
      .flatMap((batch) => batch.ops)
      .filter((op) => op.op === "create" && "view" in op.kind);
    expect(fields).toContainEqual(
      expect.objectContaining({
        kind: {
          view: expect.objectContaining({
            style: expect.objectContaining({
              background:
                scheme === "dark" ? [48, 48, 51, 255] : [255, 255, 255, 255],
            }),
          }),
        },
      }),
    );
    expect(runtime.errors).toEqual([]);
  }
});
test("the bezel takes AppKit's text-field corner, 6.375 pt (CUA-4 C4-7)", () => {
  const runtime = realm();
  runtime.page({});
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
  expect(bezels[0]).toMatchObject({
    kind: { view: { style: { border_radius: 6.375, height: { points: 28 } } } },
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
