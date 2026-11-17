import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { gzipSync } from "node:zlib";
import { build, type Plugin } from "esbuild";
import ts from "typescript";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { ComboBoxProps } from "./combo-box.js";
import type { Host } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
  type TextSelection,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

// The public component through the real reconciler, with schema-checked batches.
// `Filtering` is an app that filters by prefix, `Controlled` one that owns `value`.
const source = `import React from 'react';
import {createRoot, ComboBox, View} from './src/index.ts';
const root = createRoot(0);
function Filtering(props) {
  const [query, setQuery] = React.useState("");
  const items = React.useMemo(
    () => props.items.filter((item) => item.startsWith(query)),
    [props.items, query],
  );
  return React.createElement(ComboBox, { ...props, items, onChangeText: setQuery });
}
function Controlled(props) {
  const [value, setValue] = React.useState("");
  return React.createElement(ComboBox, {
    ...props,
    value,
    onChangeText(text) { setValue(text); props.onChangeText?.(text); },
    onSelect(item, index) { setValue(item); props.onSelect?.(item, index); },
  });
}
// A 390 pt column whose children stretch, as the gallery's cards are.
function Stretch(props) {
  return React.createElement(View, { style: { width: 390 } }, React.createElement(ComboBox, props));
}
const kinds = { plain: ComboBox, filter: Filtering, controlled: Controlled, stretch: Stretch };
globalThis.api = {
  page(kind, props) { root.render(React.createElement(kinds[kind], props)); },
};`;

const compiled = await build({
  stdin: {
    contents: source,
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
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing test bundle");

const FRUITS = [
  "Apple",
  "Apricot",
  "Banana",
  "Cherry",
  "apple pie",
  "Date",
  "Elderberry",
  "Fig",
  "Grape",
  "Kiwi",
];

type Kind = "plain" | "filter" | "controlled" | "stretch";
type Props = Partial<ComboBoxProps<string>>;
const NONE = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  function: false,
};

function realm(colorScheme: "light" | "dark" | null = null) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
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
    caught(error) {
      errors.push([error]);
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
    __tansy: {
      ...host,
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
    },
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
  const api = globals.api as { page(kind: Kind, props: Props): void };
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  let inputRevision = 0;
  const runtime = {
    batches,
    errors,
    warnings,
    page(kind: Kind, props: Props) {
      api.page(kind, { items: FRUITS, ...props });
      drain();
    },
    /** Delivers events in one turn, as one native delivery, then settles. */
    events(...events: Event[]) {
      for (const event of events) receivers?.event(event);
      drain();
    },
    signal(
      node: number,
      kind: "focus" | "blur" | "press" | "submit" | "request_close",
    ) {
      runtime.events({ node, kind, priority: "discrete" });
    },
    key(node: number, key: string, modifiers: Partial<typeof NONE> = {}) {
      runtime.events({
        node,
        kind: "key_down",
        priority: "discrete",
        key,
        modifiers: { ...NONE, ...modifiers },
        repeat: false,
      });
    },
    /** A native edit snapshot; the revision advances unless given. */
    typed(
      node: number,
      text: string,
      options: {
        selection?: TextSelection;
        composing?: { start: number; end: number } | null;
        sync?: boolean;
        revision?: number;
      } = {},
    ): Event {
      inputRevision = options.revision ?? inputRevision + 1;
      return {
        node,
        kind: "change_text",
        priority: "discrete",
        text,
        revision: inputRevision,
        selection: options.selection ?? {
          anchor: text.length,
          head: text.length,
        },
        composing: options.composing ?? null,
        sync: options.sync ?? false,
      };
    },
    highlight(list: number, revision: number, row: number | null): Event {
      return {
        node: list,
        kind: "selection_change",
        priority: "discrete",
        revision,
        rows_revision: 1,
        ranges: row === null ? [] : [{ start: row, count: 1 }],
        anchor: row,
        cursor: row,
        sync: false,
      };
    },
  };
  return runtime;
}

type Runtime = ReturnType<typeof realm>;

function creates(runtime: Runtime) {
  return runtime.batches.flatMap((batch) =>
    batch.ops.flatMap((op) => (op.op === "create" ? [op] : [])),
  );
}

/** The latest created node whose declaration matches. */
function latest(
  runtime: Runtime,
  match: (op: Extract<Op, { op: "create" }>) => boolean,
) {
  const found = creates(runtime).filter(match).at(-1);
  if (!found) throw new Error("Missing node");
  return found;
}

const inputOf = (runtime: Runtime) =>
  latest(runtime, (op) => "text_input" in op.kind);
const listOf = (runtime: Runtime) =>
  latest(runtime, (op) => "view" in op.kind && op.kind.view.list !== undefined);
const layerOf = (runtime: Runtime) =>
  latest(
    runtime,
    (op) => "view" in op.kind && op.kind.view.layer !== undefined,
  );
const buttonOf = (runtime: Runtime) =>
  latest(
    runtime,
    (op) =>
      "view" in op.kind &&
      op.kind.view.accessibility?.label === "Show suggestions",
  );

/** Mounts, focuses the input and returns the IDs; mounting is one batch. */
function mounted(kind: Kind = "plain", props: Props = {}) {
  const runtime = realm();
  runtime.page(kind, props);
  expect(runtime.batches).toHaveLength(1);
  const input = inputOf(runtime).id;
  runtime.signal(input, "focus");
  expect(runtime.batches).toHaveLength(1);
  return { runtime, input };
}

function opened(kind: Kind = "plain", props: Props = {}) {
  const { runtime, input } = mounted(kind, props);
  runtime.key(input, "down");
  expect(runtime.batches).toHaveLength(2);
  return {
    runtime,
    input,
    list: listOf(runtime).id,
    layer: layerOf(runtime).id,
  };
}

const lastOps = (runtime: Runtime) => runtime.batches.at(-1)?.ops ?? [];

/** The row wrapper at `index` among the list's appended children. */
function rowOf(runtime: Runtime, list: number, index: number): number {
  const rows = runtime.batches.flatMap((batch) =>
    batch.ops.flatMap((op) =>
      op.op === "append" && op.parent === list ? [op.child] : [],
    ),
  );
  const row = rows[index];
  if (row === undefined) throw new Error("Missing row");
  return row;
}

const action = (runtime: Runtime, list: number, index: number): Event => ({
  node: list,
  kind: "row_action",
  priority: "discrete",
  row: rowOf(runtime, list, index),
  index,
});

test("mount links the button by token, resolved after both elements exist", () => {
  const runtime = realm();
  runtime.page("plain", { placeholder: "Fruit" });
  const input = inputOf(runtime);
  if (!("text_input" in input.kind)) throw new Error("not an input");
  // The button is created after the input in the same batch, so only a flush-time
  // resolution can name it; the list token has no element yet and is omitted.
  expect(input.kind.text_input.combobox).toEqual({
    button: buttonOf(runtime).id,
  });
  expect(buttonOf(runtime).id).toBeGreaterThan(input.id);
  expect(
    runtime.batches
      .flatMap((batch) => batch.ops)
      .filter((op) => op.op === "patch"),
  ).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("without a button the input links nothing until the list exists", () => {
  const runtime = realm();
  runtime.page("plain", { showButton: false });
  const input = inputOf(runtime);
  if (!("text_input" in input.kind)) throw new Error("not an input");
  expect(input.kind.text_input.combobox).toEqual({});
  expect(() => buttonOf(runtime)).toThrow("Missing node");
});

test("plain Down opens one passive popup batch whose list the input links", () => {
  const { runtime, input } = mounted();
  for (const modifiers of [{ shift: true }, { alt: true }, { platform: true }])
    runtime.key(input, "down", modifiers);
  runtime.key(input, "up");
  expect(runtime.batches).toHaveLength(1);
  runtime.key(input, "down");
  expect(runtime.batches).toHaveLength(2);
  const ops = lastOps(runtime);
  const layer = layerOf(runtime);
  const list = listOf(runtime);
  if (!("view" in layer.kind) || !("view" in list.kind))
    throw new Error("views");
  const popover = layer.kind.view.layer;
  if (!popover || !("popover" in popover)) throw new Error("not a popover");
  expect(popover.popover).toMatchObject({
    side: "bottom",
    align: "start",
    offset: 0,
    match_width: true,
    navigation: "none",
  });
  // The anchor is the field wrapper: the measured popup frame (x − 10, width + 8,
  // 1 pt overlap) as margins around the field.
  const anchor = creates(runtime).find(
    (op) =>
      "node" in popover.popover.anchor && op.id === popover.popover.anchor.node,
  );
  expect(
    anchor && "view" in anchor.kind && anchor.kind.view.style,
  ).toMatchObject({
    margin: [2, 2, 1, -10],
    padding: [0, 0, 0, 10],
  });
  expect(layer.kind.view.focusable).toBeUndefined();
  // Selectable but no Tab stop: focus stays in the input.
  expect(list.kind.view.list?.selection).toMatchObject({ mode: "single" });
  expect(list.kind.view.focusable).toBeUndefined();
  expect(layer.kind.view.style).toMatchObject({
    height: { points: 5 * 18 + 10 },
  });
  expect(ops).toContainEqual({ op: "append", parent: 0, child: layer.id });
  expect(ops).toContainEqual({
    op: "patch",
    id: input,
    props: {
      combobox: { set: { list: list.id, button: buttonOf(runtime).id } },
    },
  });
  expect(runtime.warnings).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("the popup shows only while the input has focus (CB-5)", () => {
  const runtime = realm();
  const changes: boolean[] = [];
  runtime.page("plain", {
    open: true,
    onOpenChange: (open) => changes.push(open),
  });
  expect(() => layerOf(runtime)).toThrow("Missing node");
  const input = inputOf(runtime).id;
  runtime.signal(input, "focus");
  const layer = layerOf(runtime).id;
  runtime.signal(input, "blur");
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
  ]);
  expect(changes).toEqual([false]);
});

test("the button opens and then closes the popup; openOnType is opt-in", () => {
  const { runtime, input } = mounted();
  runtime.events(runtime.typed(input, "B"));
  expect(runtime.batches).toHaveLength(1);
  const button = buttonOf(runtime).id;
  runtime.signal(button, "press");
  const layer = layerOf(runtime).id;
  expect(runtime.batches).toHaveLength(2);
  runtime.signal(button, "press");
  expect(lastOps(runtime)).toContainEqual({ op: "destroy", id: layer });
  const typing = mounted("plain", { openOnType: true });
  typing.runtime.events(typing.runtime.typed(typing.input, "B"));
  expect(typing.runtime.batches).toHaveLength(2);
  expect(() => layerOf(typing.runtime)).not.toThrow();
});

test("while open, native's own keys change nothing in JS", () => {
  const submitted: string[] = [];
  const { runtime, input, layer } = opened("plain", {
    onSubmit: (text) => submitted.push(text),
  });
  for (const key of ["down", "up", "escape", "enter"]) runtime.key(input, key);
  expect(runtime.batches).toHaveLength(2);
  expect(submitted).toEqual([]);
  // Escape's close arrives as request_close; the typed text stays.
  runtime.signal(layer, "request_close");
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
  ]);
});

test("an open that outlives a native dismissal remounts the layer in one batch", () => {
  // A controlled owner that keeps `open` true: the close and the reopen land in one
  // commit, and native never shows the popover it dismissed again.
  const changes: boolean[] = [];
  const runtime = realm();
  runtime.page("plain", {
    open: true,
    onOpenChange: (open) => changes.push(open),
  });
  const input = inputOf(runtime).id;
  runtime.signal(input, "focus");
  expect(runtime.batches).toHaveLength(2);
  const layer = layerOf(runtime).id;
  const list = listOf(runtime).id;
  runtime.signal(layer, "request_close");
  expect(changes).toEqual([false]);
  expect(runtime.batches).toHaveLength(3);
  const ops = lastOps(runtime);
  const reopened = layerOf(runtime).id;
  const relisted = listOf(runtime).id;
  expect(reopened).not.toBe(layer);
  expect(relisted).not.toBe(list);
  expect(ops).toContainEqual({ op: "destroy", id: layer });
  expect(ops).toContainEqual({ op: "append", parent: 0, child: reopened });
  // The new list is linked in the same batch.
  expect(ops).toContainEqual({
    op: "patch",
    id: input,
    props: {
      combobox: { set: { list: relisted, button: buttonOf(runtime).id } },
    },
  });
});

test("a commit is one batch: the item text, all selected, and the close", () => {
  const selected: [string, number][] = [];
  const changed: string[] = [];
  const { runtime, input, list, layer } = opened("plain", {
    onSelect: (item, index) => selected.push([item, index]),
    onChangeText: (text) => changed.push(text),
  });
  runtime.events(runtime.highlight(list, 1, 1));
  expect(runtime.batches).toHaveLength(2);
  runtime.events(action(runtime, list, 1));
  expect(selected).toEqual([["Apricot", 1]]);
  expect(changed).toEqual([]);
  expect(runtime.batches).toHaveLength(3);
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
    {
      op: "set_input_state",
      id: input,
      expected_revision: 0,
      text: "Apricot",
      selection: { anchor: 0, head: 7 },
    },
  ]);
  // The acknowledgement sends nothing; a later caret move is the user's.
  runtime.events(
    runtime.typed(input, "Apricot", {
      selection: { anchor: 0, head: 7 },
      sync: true,
      revision: 1,
    }),
  );
  runtime.events(
    runtime.typed(input, "Apricot", { selection: { anchor: 3, head: 3 } }),
  );
  expect(runtime.batches).toHaveLength(3);
});

test("committing the text already typed still selects all of it", () => {
  const { runtime, input } = mounted();
  runtime.events(runtime.typed(input, "Fig"));
  runtime.key(input, "down");
  const list = listOf(runtime).id;
  const layer = layerOf(runtime).id;
  runtime.events(action(runtime, list, 7));
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
    {
      op: "set_input_state",
      id: input,
      expected_revision: 1,
      text: "Fig",
      selection: { anchor: 0, head: 3 },
    },
  ]);
});

test("Enter without a highlight closes and submits the typed text", () => {
  const submitted: string[] = [];
  const { runtime, input, layer } = opened("plain", {
    onSubmit: (text) => submitted.push(text),
  });
  runtime.events(runtime.typed(input, "Kiw"));
  runtime.events(
    { node: layer, kind: "request_close", priority: "discrete" },
    { node: input, kind: "submit", priority: "discrete" },
  );
  expect(submitted).toEqual(["Kiw"]);
  expect(lastOps(runtime)).toContainEqual({ op: "destroy", id: layer });
});

test("completion is case-sensitive, selects the suffix and skips deletion and composition", () => {
  const { runtime, input } = mounted("plain", { completes: true });
  runtime.events(runtime.typed(input, "A"));
  expect(lastOps(runtime)).toEqual([
    {
      op: "set_input_state",
      id: input,
      expected_revision: 1,
      text: "Apple",
      selection: { anchor: 1, head: 5 },
    },
  ]);
  runtime.events(
    runtime.typed(input, "Apple", {
      selection: { anchor: 1, head: 5 },
      sync: true,
    }),
  );
  // Typing over the selected suffix completes again.
  runtime.events(runtime.typed(input, "Apr"));
  expect(lastOps(runtime)).toEqual([
    {
      op: "set_input_state",
      id: input,
      expected_revision: 3,
      text: "Apricot",
      selection: { anchor: 3, head: 7 },
    },
  ]);
  runtime.events(
    runtime.typed(input, "Apricot", {
      selection: { anchor: 3, head: 7 },
      sync: true,
    }),
  );
  const sent = runtime.batches.length;
  // Backspace removes the selected suffix: no completion.
  runtime.events(runtime.typed(input, "Apr"));
  runtime.events(runtime.typed(input, "Ap"));
  expect(runtime.batches).toHaveLength(sent);
  // Lower case finds the lower-case item.
  runtime.events(runtime.typed(input, ""));
  runtime.events(runtime.typed(input, "a"));
  expect(lastOps(runtime)).toMatchObject([
    { text: "apple pie", selection: { anchor: 1, head: 9 } },
  ]);
  runtime.events(
    runtime.typed(input, "apple pie", {
      selection: { anchor: 1, head: 9 },
      sync: true,
    }),
  );
  // Marked text belongs to the input method.
  const composing = mounted("plain", { completes: true });
  composing.runtime.events(
    composing.runtime.typed(composing.input, "D", {
      composing: { start: 0, end: 1 },
    }),
  );
  expect(composing.runtime.batches).toHaveLength(1);
});

test("a stale completion re-runs against the newer native text", () => {
  const { runtime, input } = mounted("plain", { completes: true });
  runtime.events(runtime.typed(input, "B"));
  expect(lastOps(runtime)).toMatchObject([
    { expected_revision: 1, text: "Banana", selection: { anchor: 1, head: 6 } },
  ]);
  // Native typed "a" before the request arrived: the user's snapshot comes first,
  // then the resync reply of the stale request.
  runtime.events(runtime.typed(input, "Ba"));
  expect(lastOps(runtime)).toEqual([
    {
      op: "set_input_state",
      id: input,
      expected_revision: 2,
      text: "Banana",
      selection: { anchor: 2, head: 6 },
    },
  ]);
  const sent = runtime.batches.length;
  runtime.events(runtime.typed(input, "Ba", { sync: true, revision: 2 }));
  expect(runtime.batches).toHaveLength(sent);
  // A newer edit with no match leaves the typed text alone.
  runtime.events(runtime.typed(input, "Bx"));
  expect(runtime.batches).toHaveLength(sent);
});

test("completion while open highlights and reveals the item in the same batch", () => {
  const { runtime, input, list } = opened("plain", { completes: true });
  runtime.events(runtime.typed(input, "G"));
  expect(runtime.batches).toHaveLength(3);
  const ops = lastOps(runtime);
  expect(ops).toContainEqual({
    op: "set_input_state",
    id: input,
    expected_revision: 1,
    text: "Grape",
    selection: { anchor: 1, head: 5 },
  });
  const highlighted = {
    op: "set_list_selection",
    id: list,
    ranges: [{ start: 8, count: 1 }],
    anchor: 8,
    cursor: 8,
  } as const;
  expect(ops).toContainEqual({ ...highlighted, expected_revision: 0 });
  expect(ops).toContainEqual({
    op: "scroll_list",
    id: list,
    index: 8,
    view_position: 0,
    view_offset: 0,
  });
  // Native cleared the highlight on the edit, so that request was stale; the
  // completion's highlight survives the clear and is asked for once more, unscrolled.
  runtime.events(runtime.highlight(list, 1, null));
  expect(lastOps(runtime)).toEqual([{ ...highlighted, expected_revision: 1 }]);
  // An arrow move replaces it and is not fought.
  runtime.events(runtime.highlight(list, 3, 7));
  expect(runtime.batches).toHaveLength(4);
});

test("the popup closes when filtering empties it, in the edit's one batch", () => {
  const { runtime, input, layer } = opened("filter");
  runtime.events(runtime.typed(input, "Ch"));
  expect(runtime.batches).toHaveLength(3);
  // One match: the popup shrinks to one row plus its 10 pt of padding.
  expect(lastOps(runtime)).toContainEqual({
    op: "patch",
    id: layer,
    props: {
      style: { set: expect.objectContaining({ height: { points: 28 } }) },
    },
  });
  runtime.events(runtime.typed(input, "Chz"));
  expect(runtime.batches).toHaveLength(4);
  expect(lastOps(runtime)).toContainEqual({ op: "destroy", id: layer });
  // Without openOnType a match does not reopen it.
  runtime.events(runtime.typed(input, "Ch"));
  expect(runtime.batches).toHaveLength(4);
});

test("a controlled ComboBox commits through its own value", () => {
  const { runtime, input, list, layer } = opened("controlled");
  runtime.events(action(runtime, list, 2));
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
    {
      op: "set_input_state",
      id: input,
      expected_revision: 0,
      text: "Banana",
      selection: { anchor: 0, head: 6 },
    },
  ]);
});

test("invalid props throw before any batch", () => {
  for (const props of [
    { visibleItems: 0 },
    { visibleItems: 2.5 },
    { itemHeight: Number.NaN },
    { value: "a", defaultValue: "b" },
  ]) {
    const runtime = realm();
    runtime.page("plain", props);
    expect(runtime.batches).toEqual([]);
    expect(runtime.errors.length).toBeGreaterThan(0);
  }
});

/** The View with `id`'s latest create, or throws. */
function created(runtime: Runtime, id: number) {
  const op = creates(runtime).find((create) => create.id === id);
  if (!op || !("view" in op.kind)) throw new Error("Missing view");
  return op.kind.view;
}

/** The parent `child` was appended to. */
function parentOf(runtime: Runtime, child: number): number {
  const op = runtime.batches
    .flatMap((batch) => batch.ops)
    .find((entry) => entry.op === "append" && entry.child === child);
  if (op?.op !== "append") throw new Error("Missing append");
  return op.parent;
}

test("placement keys size an outer box the anchor fills, so a stretching parent cannot widen the popup (B4)", () => {
  const { runtime, input } = mounted("stretch", {
    style: [
      { width: 200, margin: 4, flexGrow: 1 },
      [{ height: 30, backgroundColor: "#ff0000" }, null],
    ],
  });
  const field = parentOf(runtime, input);
  const anchor = parentOf(runtime, field);
  const outer = parentOf(runtime, anchor);
  // The outer box takes every placement key; the stretching card sizes only it.
  expect(created(runtime, outer).style).toEqual({
    width: { points: 200 },
    margin: [4, 4, 4, 4],
    grow: 1,
  });
  // The anchor has no size of its own: it fills the outer box, 8 pt wider than the
  // field through its margins, so the matched popup is the field's width + 8.
  expect(created(runtime, anchor).style).toEqual({
    margin: [2, 2, 1, -10],
    padding: [0, 0, 0, 10],
  });
  const own = created(runtime, field).style;
  expect(own).toMatchObject({
    height: { points: 30 },
    background: [255, 0, 0, 255],
    margin: [-2, -2, -1, 0],
  });
  expect(own).not.toHaveProperty("width");
  expect(own).not.toHaveProperty("grow");
  runtime.key(input, "down");
  const layer = layerOf(runtime);
  if (!("view" in layer.kind)) throw new Error("not a view");
  const popover = layer.kind.view.layer;
  if (!popover || !("popover" in popover)) throw new Error("not a popover");
  expect(popover.popover.anchor).toEqual({ node: anchor });
  expect(runtime.errors).toEqual([]);
});

test("the chevron sits in a grey button and the popup has a 1 pt border (N10)", () => {
  for (const [scheme, button, border, fill] of [
    ["light", [236, 236, 236, 255], [168, 168, 168, 255], [230, 231, 230, 255]],
    ["dark", [65, 65, 68, 255], [107, 107, 107, 255], [85, 85, 85, 255]],
  ] as const) {
    const runtime = realm(scheme);
    runtime.page("plain", {});
    const input = inputOf(runtime).id;
    runtime.signal(input, "focus");
    runtime.key(input, "down");
    expect(buttonOf(runtime).kind).toMatchObject({
      view: {
        style: {
          width: { points: 23.5 },
          height: { points: 17.5 },
          margin: [0, 2, 0, 0],
          border_radius: 5,
          background: button,
        },
      },
    });
    // Border and padding still inset the rows 5 pt, and the height stays 5 x 18 + 10.
    expect(layerOf(runtime).kind).toMatchObject({
      view: {
        style: {
          padding: [4, 4, 4, 4],
          border_width: 1,
          border_color: border,
          background: fill,
          height: { points: 100 },
        },
      },
    });
  }
});

test("opening on an exact item highlights and reveals it in the opening batch (N11)", () => {
  const highlighted: (string | undefined)[] = [];
  const { runtime, input } = mounted("plain", {
    onHighlightChange: (item) => highlighted.push(item),
  });
  runtime.events(runtime.typed(input, "Apricot"));
  expect(runtime.batches).toHaveLength(1);
  runtime.key(input, "down");
  expect(runtime.batches).toHaveLength(2);
  const ops = lastOps(runtime);
  const list = listOf(runtime);
  if (!("view" in list.kind)) throw new Error("not a view");
  expect(list.kind.view.list?.selection).toMatchObject({ mode: "single" });
  const rows = ops.findIndex((op) => op.op === "list_rows");
  const selection = ops.findIndex(
    (op) =>
      op.op === "set_list_selection" &&
      op.id === list.id &&
      op.anchor === 1 &&
      op.cursor === 1 &&
      op.ranges.length === 1 &&
      op.ranges[0]?.start === 1 &&
      op.ranges[0]?.count === 1,
  );
  const scroll = ops.findIndex(
    (op) =>
      op.op === "scroll_list" &&
      op.id === list.id &&
      op.index === 1 &&
      op.view_position === 0,
  );
  expect(rows).toBeGreaterThanOrEqual(0);
  expect(selection).toBeGreaterThan(rows);
  expect(scroll).toBeGreaterThan(rows);
  // The field's text and selection are left alone (R3 is pending).
  expect(ops.some((op) => op.op === "set_input_state")).toBe(false);
  const sent = runtime.batches.length;
  // A caret move keeps the highlight; new items with the same keys reveal nothing.
  runtime.events(
    runtime.typed(input, "Apricot", { selection: { anchor: 2, head: 2 } }),
  );
  runtime.page("plain", {
    items: [...FRUITS],
    onHighlightChange: (item) => highlighted.push(item),
  });
  expect(runtime.batches).toHaveLength(sent);
  expect(highlighted).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("the exact match is case-sensitive, takes the first item and applies to the chevron too", () => {
  const lower = mounted();
  lower.runtime.events(lower.runtime.typed(lower.input, "apricot"));
  lower.runtime.key(lower.input, "down");
  expect(
    lastOps(lower.runtime).some(
      (op) => op.op === "set_list_selection" || op.op === "scroll_list",
    ),
  ).toBe(false);
  const twice = mounted("plain", {
    items: ["Fig", "Kiwi", "Fig"],
    itemKey: (item, index) => `${item}${index}`,
  });
  twice.runtime.events(twice.runtime.typed(twice.input, "Fig"));
  twice.runtime.signal(buttonOf(twice.runtime).id, "press");
  expect(lastOps(twice.runtime)).toContainEqual(
    expect.objectContaining({ op: "scroll_list", index: 0, view_position: 0 }),
  );
  // Reopening after a close reveals again, in the new layer's batch.
  const layer = layerOf(twice.runtime).id;
  twice.runtime.signal(layer, "request_close");
  twice.runtime.key(twice.input, "down");
  expect(lastOps(twice.runtime)).toContainEqual(
    expect.objectContaining({ op: "scroll_list", index: 0, view_position: 0 }),
  );
});

test("golden: combobox-open-commit", () => {
  const runtime = realm();
  runtime.page("plain", { placeholder: "Fruit", accessibilityLabel: "Fruit" });
  const input = inputOf(runtime).id;
  runtime.signal(input, "focus");
  runtime.key(input, "down");
  const list = listOf(runtime).id;
  runtime.events(runtime.highlight(list, 1, 2));
  runtime.events(action(runtime, list, 2));
  expect(runtime.batches).toHaveLength(3);
  const golden = {
    scenario: "combobox-open-commit",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/combobox-open-commit.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  expect(runtime.errors).toEqual([]);
});

/**
 * Bundles the public entry, optionally without the ComboBox export. `names: false`
 * keeps identifiers: esbuild picks minified names from character frequencies of the
 * barrel's whole text, so deleting any export line renames symbols elsewhere.
 */
async function publicBundle(contents: string, strip: boolean, names = true) {
  const omit: Plugin = {
    name: "omit-combo-box",
    setup(builder) {
      if (!strip) return;
      builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
        const text = readFileSync(args.path, "utf8");
        const stripped = text.replace(
          'export { ComboBox, type ComboBoxProps } from "./combo-box.js";\n',
          "",
        );
        if (stripped === text) throw new Error("ComboBox export not found");
        return { contents: stripped, loader: "ts" };
      });
    },
  };
  const result = await build({
    stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
    bundle: true,
    write: false,
    format: "esm",
    platform: "neutral",
    minifyWhitespace: true,
    minifySyntax: true,
    minifyIdentifiers: names,
    metafile: true,
    define: hostDefines(true),
    plugins: [...hostPlugins(), omit],
  });
  const code = result.outputFiles[0]?.text;
  if (!code) throw new Error("Missing production bundle");
  const inputs = Object.values(result.metafile.outputs)[0]?.inputs ?? {};
  const own = Object.entries(inputs).find(([path]) =>
    path.endsWith("src/combo-box.ts"),
  );
  return { code, own: own?.[1].bytesInOutput ?? 0 };
}

// CB-6 measured 1,643 B against a 1,800 B budget. CB-FIX-1 measured 1,942 B: the
// placement split and outer box (B4) ~125 B, the exact-match open (N11) ~60 B, the
// chevron button, popup border and flip overlap (N10) the rest.
test("ComboBox adds at most 2,000 B gzip and nothing when unused", async () => {
  const gzip = (code: string) => gzipSync(code, { level: 9 }).length;
  // As Picker was measured: the components ComboBox is built from, then the same
  // entry with ComboBox. The public barrel's own increment depends on where the
  // module lands among ~90 others, which moves gzip by hundreds of bytes.
  const parts =
    "createRoot, View, Text, TextInput, Pressable, List, Popover, useColorScheme";
  const without = await publicBundle(
    `export { ${parts} } from './index.ts'`,
    false,
  );
  const full = await publicBundle(
    `export { ${parts}, ComboBox } from './index.ts'`,
    false,
  );
  const added = gzip(full.code) - gzip(without.code);
  const barrel =
    gzip((await publicBundle("export * from './index.ts'", false)).code) -
    gzip((await publicBundle("export * from './index.ts'", true)).code);
  console.log(
    `ComboBox gzip (level 9): parts=${gzip(without.code)}, with ComboBox=${gzip(full.code)}, added=${added}; public barrel added=${barrel}`,
  );
  expect(added).toBeGreaterThan(0);
  expect(added).toBeLessThanOrEqual(2000);
  expect(full.own).toBeGreaterThan(0);
  expect(without.own).toBe(0);
  // Unused, the package carries none of it: no byte from the module, and the
  // bundle equals one built from a barrel without the export, names aside.
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await publicBundle(unusedEntry, false, false);
  expect(unused.own).toBe(0);
  expect(unused.code).toBe((await publicBundle(unusedEntry, true, false)).code);
});

test("ComboBox reaches only React and the reconciler at runtime", () => {
  const visited = new Set<string>();
  const dependencies = new Set<string>();
  function visit(file: URL) {
    if (visited.has(file.href)) return;
    visited.add(file.href);
    const emitted = ts.transpileModule(readFileSync(file, "utf8"), {
      compilerOptions: {
        module: ts.ModuleKind.ESNext,
        target: ts.ScriptTarget.ES2022,
      },
      fileName: fileURLToPath(file),
    }).outputText;
    for (const { fileName } of ts.preProcessFile(emitted, true, true)
      .importedFiles)
      if (fileName.startsWith("."))
        visit(new URL(fileName.replace(/\.js$/, ".ts"), file));
      else dependencies.add(fileName.split("/")[0] ?? fileName);
  }
  visit(new URL("./combo-box.ts", import.meta.url));
  expect(dependencies).toEqual(new Set(["react", "react-reconciler"]));
});
