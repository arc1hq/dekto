import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host } from "./host.js";
import { type Batch, type Op, PROTOCOL_VERSION } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive. Native snapshots are
// posted by the tests.
//
// `input` renders View(65536) > [TextInput(65537), Text(65538) > Raw(65539)].
// `controlled` renders the same shape around a controlled multiline TextInput whose
// parent keeps CRLF line breaks in its state, as text from a Windows file would.
const source = `import React, {useState} from 'react';
import {createRoot, Text, TextInput, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
let setValue, setLabel;
function Controlled({initial, extra}) {
  const [value, set] = useState(initial);
  const [label, relabel] = useState('label');
  setValue = set; setLabel = relabel;
  const onChangeText = text => set(text.replace(/\\n/g, '\\r\\n'));
  return h(View, null, h(TextInput, {multiline: true, value, onChangeText, ...extra}), h(Text, null, label));
}
globalThis.api = {
  input(props) { root.render(h(View, null, h(TextInput, props), h(Text, null, 'after'))) },
  host(props) { root.render(h('TextInput', props)) },
  controlled(initial, extra = {}) { root.render(h(Controlled, {initial, extra})) },
  setValue(value) { setValue(value) },
  setLabel(label) { setLabel(label) },
  unmount() { root.unmount() },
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

// Counts the emitter's line-separator normalizations: String.prototype.replace calls
// with the U+2028 pattern. Installed before the bundle runs, inside the bare realm.
// The realm's String, Object and RegExp globals come from another context, so the
// prototype is reached through a primitive and the pattern is matched by its source.
const countNormalizations = `{
  const prototype = ''.constructor.prototype;
  const replace = prototype.replace;
  globalThis.normalizations = 0;
  prototype.replace = function (pattern, replacement) {
    if (typeof pattern?.source === 'string' && pattern.source.includes('u2028')) globalThis.normalizations++;
    return replace.call(this, pattern, replacement);
  };
}
`;

interface Api {
  input(props: Record<string, unknown>): void;
  host(props: Record<string, unknown>): void;
  controlled(initial: string, extra?: Record<string, unknown>): void;
  setValue(value: string): void;
  setLabel(label: string): void;
  unmount(): void;
}

function realm(code = script) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const caught: unknown[] = [];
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
    caught(value) {
      caught.push(value);
    },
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
  return {
    batches,
    errors,
    caught,
    normalizations: () => globals.normalizations,
    input(props: Record<string, unknown>) {
      api.input(props);
      drain();
    },
    host(props: Record<string, unknown>) {
      api.host(props);
      drain();
    },
    controlled(initial: string, extra?: Record<string, unknown>) {
      api.controlled(initial, extra);
      drain();
    },
    setValue(value: string) {
      api.setValue(value);
      drain();
    },
    setLabel(label: string) {
      api.setLabel(label);
      drain();
    },
    unmount() {
      api.unmount();
      drain();
    },
    /** Posts a native edit snapshot for `node`; selection is a caret at the end. */
    snapshot(node: number, text: string, revision: number, sync: boolean) {
      receivers?.event({
        node,
        kind: "change_text",
        priority: "discrete",
        text,
        revision,
        selection: { anchor: text.length, head: text.length },
        composing: null,
        sync,
      });
      drain();
    },
  };
}

const INPUT = 65537;

/** The `text_input` declaration of the input `batch` creates. */
function createdInput(batch: Batch | undefined) {
  const created = (batch?.ops ?? []).flatMap((op) =>
    op.op === "create" && "text_input" in op.kind ? [op.kind.text_input] : [],
  );
  if (created.length !== 1) throw new Error("expected exactly one input");
  return created[0];
}

/** The ops of each batch committed since `start`. */
function since(runtime: ReturnType<typeof realm>, start: number): Op[][] {
  return runtime.batches.slice(start).map((batch) => batch.ops);
}

const multilinePatch = (multiline: Record<string, unknown>) => ({
  op: "patch",
  id: INPUT,
  props: { multiline: { set: multiline } },
});

test.each([
  [{}, { enter: "newline", min_lines: 1 }],
  [{ maxNumberOfLines: 5 }, { enter: "newline", min_lines: 1, max_lines: 5 }],
  [{ numberOfLines: 3 }, { enter: "newline", min_lines: 3, max_lines: 3 }],
  [
    { numberOfLines: 2, maxNumberOfLines: 8 },
    { enter: "newline", min_lines: 2, max_lines: 2 },
  ],
  [{ submitBehavior: "newline" }, { enter: "newline", min_lines: 1 }],
  [{ submitBehavior: "submit" }, { enter: "submit", min_lines: 1 }],
  [
    { submitBehavior: "submit", maxNumberOfLines: 10_000 },
    { enter: "submit", min_lines: 1, max_lines: 10_000 },
  ],
])("multiline with %j creates %j", (props, multiline) => {
  const runtime = realm();
  runtime.input({ multiline: true, ...props });
  expect(runtime.batches).toHaveLength(1);
  expect(createdInput(runtime.batches[0])).toEqual({
    focusable: true,
    multiline,
  });
  expect(runtime.caught).toEqual([]);
});

test("a single-line input ignores multiline-only props and sends no config", () => {
  const runtime = realm();
  // Bypasses the types: invalid counts are not even validated without multiline.
  runtime.input({
    multiline: false,
    numberOfLines: 0,
    maxNumberOfLines: 1.5,
    submitBehavior: "newline",
  });
  expect(createdInput(runtime.batches[0])).toEqual({ focusable: true });
  runtime.input({ numberOfLines: 4, submitBehavior: "newline" });
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.caught).toEqual([]);
});

test("changing a mounted config sends one complete set; equal configs send nothing", () => {
  const runtime = realm();
  runtime.input({ multiline: true });
  runtime.input({ multiline: true, maxNumberOfLines: 6 });
  runtime.input({ multiline: true, maxNumberOfLines: 6 });
  // numberOfLines wins, so a different maxNumberOfLines beside it changes nothing.
  runtime.input({ multiline: true, numberOfLines: 2, maxNumberOfLines: 6 });
  runtime.input({ multiline: true, numberOfLines: 2, maxNumberOfLines: 9 });
  runtime.input({
    multiline: true,
    numberOfLines: 2,
    submitBehavior: "submit",
  });
  runtime.input({ multiline: true, submitBehavior: "newline" });
  expect(since(runtime, 1)).toEqual([
    [multilinePatch({ enter: "newline", min_lines: 1, max_lines: 6 })],
    [multilinePatch({ enter: "newline", min_lines: 2, max_lines: 2 })],
    [multilinePatch({ enter: "submit", min_lines: 2, max_lines: 2 })],
    [multilinePatch({ enter: "newline", min_lines: 1 })],
  ]);
});

test("toggling multiline remounts the input in one batch, restarting from defaultValue", () => {
  const runtime = realm();
  runtime.input({ multiline: true, defaultValue: "a\nb" });
  runtime.snapshot(INPUT, "a\nb typed", 1, false);
  runtime.input({ defaultValue: "a b" });
  expect(since(runtime, 1)).toEqual([
    [
      { op: "remove", parent: 65536, child: INPUT },
      { op: "destroy", id: INPUT },
      {
        op: "create",
        id: 65540,
        kind: { text_input: { focusable: true, default_value: "a b" } },
      },
      { op: "insert", parent: 65536, child: 65540, before: 65538 },
    ],
  ]);
  runtime.input({ multiline: true, defaultValue: "a b" });
  expect(since(runtime, 2)).toEqual([
    [
      { op: "remove", parent: 65536, child: 65540 },
      { op: "destroy", id: 65540 },
      {
        op: "create",
        id: 65541,
        kind: {
          text_input: {
            focusable: true,
            default_value: "a b",
            multiline: { enter: "newline", min_lines: 1 },
          },
        },
      },
      { op: "insert", parent: 65536, child: 65541, before: 65538 },
    ],
  ]);
});

test("a host TextInput that switches mode in place is a TypeError, never a wire patch", () => {
  const runtime = realm();
  runtime.host({ multiline: { enter: "newline", min_lines: 1 } });
  runtime.host({});
  expect(String(runtime.caught[0])).toBe(
    "TypeError: TextInput cannot switch multiline mode; change its key to remount it",
  );
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      expect(op.op === "patch" && "multiline" in op.props).toBe(false);
});

test("multiline defaultValue and placeholder store LF as the only separator", () => {
  const runtime = realm();
  runtime.input({
    multiline: true,
    defaultValue: "a\r\nb\rc d e\n\r\n",
    placeholder: "one\r\ntwo",
  });
  expect(createdInput(runtime.batches[0])).toEqual({
    focusable: true,
    default_value: "a\nb\nc\nd\ne\n\n",
    placeholder: "one\ntwo",
    multiline: { enter: "newline", min_lines: 1 },
  });
  runtime.input({ multiline: true, placeholder: "\r\r\n " });
  expect(since(runtime, 1)).toEqual([
    [{ op: "patch", id: INPUT, props: { placeholder: { set: "\n\n\n" } } }],
  ]);
});

test("single-line text keeps its separators, which native rejects as input_text", () => {
  const runtime = realm();
  runtime.input({ defaultValue: "a\r\nb", placeholder: "c d" });
  expect(createdInput(runtime.batches[0])).toEqual({
    focusable: true,
    default_value: "a\r\nb",
    placeholder: "c d",
  });
});

test.each([
  ["numberOfLines 0", { numberOfLines: 0 }, "numberOfLines"],
  ["numberOfLines 10001", { numberOfLines: 10_001 }, "numberOfLines"],
  ["numberOfLines 2.5", { numberOfLines: 2.5 }, "numberOfLines"],
  ["numberOfLines NaN", { numberOfLines: Number.NaN }, "numberOfLines"],
  ['numberOfLines "3"', { numberOfLines: "3" }, "numberOfLines"],
  ["maxNumberOfLines -1", { maxNumberOfLines: -1 }, "maxNumberOfLines"],
  [
    "maxNumberOfLines Infinity",
    { maxNumberOfLines: Number.POSITIVE_INFINITY },
    "maxNumberOfLines",
  ],
  // Validated even though numberOfLines wins.
  [
    "maxNumberOfLines 0 beside numberOfLines",
    { numberOfLines: 2, maxNumberOfLines: 0 },
    "maxNumberOfLines",
  ],
])("multiline with %s throws before any batch", (_label, props, name) => {
  const runtime = realm();
  runtime.input({ multiline: true, ...props });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.caught[0])).toBe(
    `TypeError: TextInput ${name} must be an integer from 1 to 10000`,
  );
});

test("an unsupported submitBehavior throws before any batch", () => {
  const runtime = realm();
  runtime.input({ multiline: true, submitBehavior: "blurAndSubmit" });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.caught[0])).toBe(
    'TypeError: TextInput submitBehavior must be "newline" or "submit"',
  );
});

test("an invalid count on a mounted input throws before that commit's batch", () => {
  const runtime = realm();
  runtime.input({ multiline: true, numberOfLines: 2 });
  runtime.input({ multiline: true, numberOfLines: 0 });
  expect(String(runtime.caught[0])).toBe(
    "TypeError: TextInput numberOfLines must be an integer from 1 to 10000",
  );
  // React unmounts the failed root; no batch carries the invalid config.
  for (const batch of runtime.batches.slice(1))
    for (const op of batch.ops)
      expect(op.op === "patch" && "multiline" in op.props).toBe(false);
});

const request = (expected: number, text: string) => ({
  op: "set_input_state",
  id: INPUT,
  expected_revision: expected,
  text,
  selection: { anchor: text.length, head: text.length },
});

test("a CRLF value sends one normalized request and never loops on acks", () => {
  const runtime = realm();
  runtime.controlled("a\r\nb");
  expect(createdInput(runtime.batches[0])).toEqual({
    focusable: true,
    value: "a\nb",
    change_text: true,
    multiline: { enter: "newline", min_lines: 1 },
  });
  // Typing: the parent stores "a\r\nbc", which is native's "a\nbc" normalized.
  runtime.snapshot(INPUT, "a\nbc", 1, false);
  expect(runtime.batches).toHaveLength(1);
  runtime.setValue("x\r\ny\rz w ");
  expect(since(runtime, 1)).toEqual([[request(1, "x\ny\nz\nw\n")]]);
  // The acknowledgement matches the normalized value: no second request.
  runtime.snapshot(INPUT, "x\ny\nz\nw\n", 2, true);
  runtime.setLabel("relabelled");
  runtime.snapshot(INPUT, "x\ny\nz\nw\nq", 3, false);
  runtime.setLabel("again");
  expect(since(runtime, 2)).toEqual([
    [{ op: "text", id: 65539, text: "relabelled" }],
    [{ op: "text", id: 65539, text: "again" }],
  ]);
  expect(runtime.caught).toEqual([]);
});

test("a controlled multiline value is normalized once, not on every commit", () => {
  const runtime = realm(countNormalizations + script);
  runtime.controlled("a\r\nb");
  runtime.setValue("c\r\nd");
  const afterChange = runtime.normalizations();
  expect(afterChange).toBeGreaterThan(0);
  runtime.snapshot(INPUT, "c\nd", 1, true);
  runtime.setLabel("one");
  runtime.setLabel("two");
  expect(runtime.normalizations()).toBe(afterChange);
  expect(since(runtime, 1)).toEqual([
    [request(0, "c\nd")],
    [{ op: "text", id: 65539, text: "one" }],
    [{ op: "text", id: 65539, text: "two" }],
  ]);
});

function scenario(
  name: string,
  run: (runtime: ReturnType<typeof realm>) => void,
) {
  test(`golden ${name}`, () => {
    const runtime = realm();
    run(runtime);
    const golden = { scenario: name, roots: [0], batches: runtime.batches };
    const path = new URL(
      `../../../fixtures/reconciler/${name}.json`,
      import.meta.url,
    );
    if (process.env.TANSY_UPDATE_GOLDENS === "1")
      writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
    expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  });
}

scenario("text-input-multiline", (runtime) => {
  runtime.input({
    multiline: true,
    maxNumberOfLines: 5,
    defaultValue: "first\r\nsecond",
    placeholder: "Notes",
  });
  runtime.input({
    multiline: true,
    numberOfLines: 3,
    submitBehavior: "submit",
    placeholder: "Notes",
  });
  runtime.input({
    multiline: true,
    numberOfLines: 3,
    submitBehavior: "submit",
    placeholder: "Notes",
  });
  runtime.input({ defaultValue: "single" });
  expect(runtime.batches).toHaveLength(3);
});

// The Rust runner sees no native typing, so only the acknowledged revision appears.
scenario("text-input-multiline-controlled", (runtime) => {
  runtime.controlled("a\r\nb");
  runtime.setValue("x\r\ny");
  runtime.snapshot(INPUT, "x\ny", 1, true);
  runtime.setLabel("relabelled");
  expect(runtime.batches).toHaveLength(3);
});
