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
  // The anchor is the field wrapper: the measured popup frame (frame x − 10, width
  // + 8, 1 pt inside the frame's top and bottom) as margins around the field.
  const anchor = creates(runtime).find(
    (op) =>
      "node" in popover.popover.anchor && op.id === popover.popover.anchor.node,
  );
  expect(
    anchor && "view" in anchor.kind && anchor.kind.view.style,
  ).toMatchObject({
    margin: [1, 2, 1, -10],
    padding: [0, 0, 0, 9],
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

test("a click commit is one batch: the item text, all selected, and the close", () => {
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

test("clicking the item already typed only closes, as Return does (C3-13)", () => {
  const selected: string[] = [];
  const { runtime, input } = mounted("plain", {
    onSelect: (item) => selected.push(item),
  });
  // All of it, backwards: rule 2's map would send it forwards.
  runtime.events(
    runtime.typed(input, "Fig", { selection: { anchor: 3, head: 0 } }),
  );
  runtime.key(input, "down");
  const list = listOf(runtime).id;
  const layer = layerOf(runtime).id;
  runtime.events(action(runtime, list, 7));
  expect(selected).toEqual(["Fig"]);
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
  ]);
});

test("Enter without a highlight closes and submits the typed text", () => {
  const submitted: string[] = [];
  const { runtime, input, layer } = opened("plain", {
    onSubmit: (text) => submitted.push(text),
  });
  runtime.events(runtime.typed(input, "Kiw"));
  runtime.key(input, "enter");
  runtime.events(
    { node: layer, kind: "request_close", priority: "discrete" },
    { node: input, kind: "submit", priority: "discrete" },
  );
  expect(submitted).toEqual(["Kiw"]);
  // The open popup's Enter only closes it (R3): no selection request.
  expect(lastOps(runtime)).toEqual([
    { op: "remove", parent: 0, child: layer },
    { op: "destroy", id: layer },
  ]);
});

// NP-1's NSComboBox probe (section 4, rule R3), with its items in its order.
const PROBE = [
  "Apple",
  "Apricot",
  "Banana",
  "Blueberry",
  "Cherry",
  "Grape",
  "Lemon",
];

interface ReturnCase {
  /** The field's text and native selection before any key. */
  text?: string;
  selection?: TextSelection;
  completes?: boolean;
  /** Text typed natively, after opening when `open`. */
  type?: string;
  /** Down opens the popup; Return then commits row `highlight`, if any. */
  open?: boolean;
  highlight?: number;
  /** Native highlight moves before Return; default `[highlight]`, none when JS set it. */
  moves?: number[];
  /** Delivers native's Return events one turn each instead of in one turn. */
  separate?: boolean;
  /** Clicks row `highlight` instead: its `row_action` alone, with no Enter. */
  click?: boolean;
}

/**
 * Presses Return as native answers it (`key_down` first, then `row_action` and
 * `request_close` on a highlight, `request_close` and `submit` on an open popup
 * without one, `submit` alone while closed), or clicks the highlighted row, and
 * returns the batches it caused.
 */
function pressReturn(spec: ReturnCase) {
  const submitted: string[] = [];
  const selected: string[] = [];
  const { runtime, input } = mounted("plain", {
    items: PROBE,
    defaultValue: spec.text ?? "",
    completes: spec.completes ?? false,
    onSubmit: (text) => submitted.push(text),
    onSelect: (item) => selected.push(item),
  });
  let text = spec.text ?? "";
  if (spec.selection)
    runtime.events(runtime.typed(input, text, { selection: spec.selection }));
  if (spec.open) runtime.key(input, "down");
  if (spec.type !== undefined) {
    const sent = runtime.batches.length;
    text = spec.type;
    runtime.events(runtime.typed(input, text));
    // A completion's request, acknowledged as native does.
    const request = runtime.batches
      .slice(sent)
      .flatMap((batch) => batch.ops)
      .find((op) => op.op === "set_input_state");
    if (request?.op === "set_input_state" && request.text !== undefined) {
      text = request.text;
      runtime.events(
        runtime.typed(input, text, {
          ...(request.selection ? { selection: request.selection } : {}),
          sync: true,
        }),
      );
    }
  }
  const layer = spec.open ? layerOf(runtime).id : undefined;
  const list = spec.open ? listOf(runtime).id : undefined;
  if (list !== undefined)
    for (const [step, row] of (
      spec.moves ?? (spec.highlight === undefined ? [] : [spec.highlight])
    ).entries())
      runtime.events(runtime.highlight(list, 9 + step, row));
  const events: Event[] = [
    {
      node: input,
      kind: "key_down",
      priority: "discrete",
      key: "enter",
      modifiers: NONE,
      repeat: false,
    },
  ];
  const close = (node: number): Event => ({
    node,
    kind: "request_close",
    priority: "discrete",
  });
  const submit: Event = { node: input, kind: "submit", priority: "discrete" };
  if (spec.click) {
    if (list === undefined || spec.highlight === undefined)
      throw new Error("A click needs an open popup and a row");
    events.splice(0, 1, action(runtime, list, spec.highlight));
  } else if (list !== undefined && layer !== undefined)
    events.push(
      ...(spec.highlight === undefined
        ? [close(layer), submit]
        : [action(runtime, list, spec.highlight), close(layer)]),
    );
  else events.push(submit);
  const before = runtime.batches.length;
  if (spec.separate) for (const event of events) runtime.events(event);
  else runtime.events(...events);
  const ops = runtime.batches.slice(before).flatMap((batch) => batch.ops);
  expect(runtime.batches.length - before).toBeLessThanOrEqual(1);
  expect(runtime.errors).toEqual([]);
  const requests = ops.filter((op) => op.op === "set_input_state");
  return {
    ops,
    input,
    layer,
    submitted,
    selected,
    /** The one selection request as (location, length), or null for none. */
    range: requests.length
      ? requests.map((op) => {
          if (op.op !== "set_input_state" || !op.selection)
            throw new Error("Missing selection");
          const { anchor, head } = op.selection;
          return [op.text, Math.min(anchor, head), Math.abs(head - anchor)];
        })[0]
      : null,
  };
}

const at = (location: number, length = 0): TextSelection => ({
  anchor: location,
  head: location + length,
});

const enter = (node: number): Event => ({
  node,
  kind: "key_down",
  priority: "discrete",
  key: "enter",
  modifiers: NONE,
  repeat: false,
});

test("R3: Return on the closed popup commits and selects all, whatever the selection", () => {
  // [case, completes, setup, expected text]; NP-1 section 4 (b), (c), (d), (d2).
  const cases: [string, boolean, ReturnCase, string][] = [
    ["(b) on: Apr completes", true, { type: "Apr" }, "Apricot"],
    ["(b) off: Apr", false, { type: "Apr" }, "Apr"],
    ["(b) on: lower case apr", true, { type: "apr" }, "apr"],
    ["(c) caret mid", false, { text: "Baxnana", selection: at(3) }, "Baxnana"],
    [
      "(d) Shift+Left x2 from the end",
      false,
      { text: "Banana", selection: { anchor: 6, head: 4 } },
      "Banana",
    ],
    [
      "(d2) Shift+Left from 2",
      true,
      { text: "Banana", selection: { anchor: 2, head: 1 } },
      "Banana",
    ],
  ];
  for (const separate of [false, true])
    for (const [name, completes, setup, expected] of cases) {
      const result = pressReturn({ ...setup, completes, separate });
      expect([name, result.range]).toEqual([
        name,
        [expected, 0, expected.length],
      ]);
      expect([name, result.submitted]).toEqual([name, [expected]]);
    }
  // Already all selected: nothing to send, and the text is still submitted.
  const all = pressReturn({ text: "Fig", selection: at(0, 3) });
  expect(all.ops).toEqual([]);
  expect(all.submitted).toEqual(["Fig"]);
});

test("R3: Return on a highlight replaces the text and maps the selection, in one batch", () => {
  // NP-1 (a) and (g), on and off.
  for (const completes of [false, true]) {
    const empty = pressReturn({ completes, open: true, highlight: 2 });
    expect(empty.ops).toEqual([
      { op: "remove", parent: 0, child: empty.layer },
      { op: "destroy", id: empty.layer },
      {
        op: "set_input_state",
        id: empty.input,
        expected_revision: 0,
        text: "Banana",
        selection: { anchor: 0, head: 6 },
      },
    ]);
    expect(empty.selected).toEqual(["Banana"]);
    expect(empty.submitted).toEqual([]);
    // (a') Down x4: Blueberry, all of it.
    expect(pressReturn({ completes, open: true, highlight: 3 }).range).toEqual([
      "Blueberry",
      0,
      9,
    ]);
  }
  // (g) on: "Apr" completes to Apricot (3,4), Down to Banana keeps (3,3) "ana".
  expect(
    pressReturn({ completes: true, open: true, type: "Apr", highlight: 2 })
      .range,
  ).toEqual(["Banana", 3, 3]);
  // (g) off: "Apr" with the caret at its end, Up to Apple: the caret at the end.
  expect(
    pressReturn({ completes: false, open: true, type: "Apr", highlight: 0 })
      .range,
  ).toEqual(["Apple", 5, 0]);
});

test("R3: NP-1's three grids map the prior range exactly, completes on and off", () => {
  // [from, to row, prior (location, length), expected (location, length)].
  const grid: [string, number, [number, number], [number, number]][] = [
    // "Grape" to "Lemon", the same length: every range is kept.
    ...[
      [0, 0],
      [2, 0],
      [1, 2],
      [5, 0],
      [0, 5],
    ].map(
      ([location = 0, length = 0]): [
        string,
        number,
        [number, number],
        [number, number],
      ] => ["Grape", 6, [location, length], [location, length]],
    ),
    ["Banana", 3, [2, 0], [2, 0]],
    ["Banana", 3, [1, 2], [1, 2]],
    ["Banana", 3, [6, 0], [9, 0]],
    ["Banana", 3, [2, 4], [2, 4]],
    ["Banana", 3, [0, 6], [0, 9]],
    ["Banana", 3, [0, 0], [0, 0]],
    ["Blueberry", 2, [7, 0], [6, 0]],
    ["Blueberry", 2, [2, 5], [2, 4]],
    ["Blueberry", 2, [9, 0], [6, 0]],
    ["Blueberry", 2, [3, 6], [3, 3]],
    ["Blueberry", 2, [0, 0], [0, 0]],
  ];
  // A click maps as Return does (CUA-3 C3-13).
  for (const click of [false, true])
    for (const completes of [false, true])
      for (const [text, row, [location, length], expected] of grid) {
        const result = pressReturn({
          text,
          selection: at(location, length),
          completes,
          open: true,
          highlight: row,
          separate: completes,
          click,
        });
        expect([click, text, location, length, result.range]).toEqual([
          click,
          text,
          location,
          length,
          [PROBE[row], ...expected],
        ]);
        expect(result.ops.slice(0, 2)).toEqual([
          { op: "remove", parent: 0, child: result.layer },
          { op: "destroy", id: result.layer },
        ]);
      }
});

test("R3: Return with no highlight, or on the field's own text, only closes", () => {
  const closes = (result: ReturnType<typeof pressReturn>) =>
    expect(result.ops).toEqual([
      { op: "remove", parent: 0, child: result.layer },
      { op: "destroy", id: result.layer },
    ]);
  for (const separate of [false, true]) {
    // (b2) on: open, "Apr" completes and highlights Apricot; (3,4) is kept.
    // Native posts no highlight: JS highlighted the completed item itself, and
    // its live (3,7) request must not resend.
    const completed = pressReturn({
      completes: true,
      open: true,
      type: "Apr",
      highlight: 1,
      moves: [],
      separate,
    });
    closes(completed);
    expect(completed.selected).toEqual(["Apricot"]);
    // (b2) off: open, "Apr" and no highlight: closes, then submits "Apr".
    const typed = pressReturn({ open: true, type: "Apr", separate });
    closes(typed);
    expect(typed.submitted).toEqual(["Apr"]);
    // (e) "Apricot" with the caret at 2 opens on its exact match, which JS
    // highlighted; (f) the same after Down and Up back to it.
    for (const completes of [false, true])
      for (const moves of [[], [2, 1]]) {
        const exact = pressReturn({
          text: "Apricot",
          selection: at(2),
          completes,
          open: true,
          highlight: 1,
          moves,
          separate,
        });
        closes(exact);
        expect(exact.submitted).toEqual([]);
      }
    // All of it selected backwards stays exactly so: rule 3, not rule 2's map.
    closes(
      pressReturn({
        text: "Apricot",
        selection: { anchor: 7, head: 0 },
        open: true,
        highlight: 1,
        moves: [],
        separate,
      }),
    );
  }
});

test("R3: a clamped endpoint never splits a surrogate pair", () => {
  const { runtime, input } = mounted("plain", {
    items: ["Ab", "\u{1F600}x"],
    defaultValue: "Ab",
  });
  runtime.events(runtime.typed(input, "Ab", { selection: at(1) }));
  runtime.key(input, "down");
  const list = listOf(runtime).id;
  runtime.events(runtime.highlight(list, 2, 1));
  runtime.key(input, "enter");
  runtime.events(action(runtime, list, 1));
  expect(lastOps(runtime).at(-1)).toEqual({
    op: "set_input_state",
    id: input,
    expected_revision: 1,
    text: "\u{1F600}x",
    selection: { anchor: 0, head: 0 },
  });
});

test("C3-13: a click maps the selection as Return does, whatever came before it", () => {
  // CUA-3: AppKit "Ba" (2,0), click Cherry: (6,0).
  expect(
    pressReturn({ open: true, type: "Ba", highlight: 4, click: true }).range,
  ).toEqual(["Cherry", 6, 0]);
  const clicked = (prepare: (runtime: Runtime, input: number) => void) => {
    const { runtime, input } = mounted("plain", {
      items: PROBE,
      defaultValue: "Banana",
    });
    runtime.events(runtime.typed(input, "Banana", { selection: at(2) }));
    runtime.key(input, "down");
    prepare(runtime, input);
    const list = listOf(runtime).id;
    runtime.events(action(runtime, list, 3));
    return lastOps(runtime).at(-1);
  };
  const mapped = (caret: number) => ({
    op: "set_input_state",
    text: "Blueberry",
    selection: at(caret),
  });
  // A press on another row after an Enter native consumed (an unmounted row).
  expect(
    clicked((runtime, input) => {
      runtime.key(input, "enter");
      runtime.events(runtime.highlight(listOf(runtime).id, 2, 3));
    }),
  ).toMatchObject(mapped(2));
  // A blur, then the chevron (no key) and a click whose press moved nothing.
  expect(
    clicked((runtime, input) => {
      runtime.key(input, "enter");
      runtime.signal(input, "blur");
      runtime.signal(input, "focus");
      runtime.signal(buttonOf(runtime).id, "press");
    }),
  ).toMatchObject(mapped(2));
  // An Enter native answered with `submit`, then the chevron.
  expect(
    clicked((runtime, input) => {
      runtime.key(input, "enter");
      runtime.events(
        {
          node: layerOf(runtime).id,
          kind: "request_close",
          priority: "discrete",
        },
        { node: input, kind: "submit", priority: "discrete" },
      );
      runtime.signal(buttonOf(runtime).id, "press");
    }),
  ).toMatchObject(mapped(2));
  // A native text edit moves the caret the click maps.
  expect(
    clicked((runtime, input) => {
      runtime.key(input, "enter");
      runtime.events(runtime.typed(input, "Banana", { selection: at(1) }));
    }),
  ).toMatchObject(mapped(1));
  // A click with the caret at 2 and no Enter at all.
  expect(clicked(() => {})).toMatchObject(mapped(2));
});

test("R3: Enter reads its own key, so a commit by Enter leaves no marker behind", () => {
  // Each `submit` follows its own Enter `key_down`: after a commit by Enter, Enter
  // on the closed popup selects all again, in either delivery shape.
  for (const separate of [false, true]) {
    const submitted: string[] = [];
    const { runtime, input } = mounted("plain", {
      items: PROBE,
      onSubmit: (text) => submitted.push(text),
    });
    runtime.events(runtime.typed(input, "Ba", { selection: at(1) }));
    runtime.key(input, "down");
    const list = listOf(runtime).id;
    const layer = layerOf(runtime).id;
    runtime.events(runtime.highlight(list, 2, 4));
    const commit: Event[] = [
      enter(input),
      action(runtime, list, 4),
      { node: layer, kind: "request_close", priority: "discrete" },
    ];
    if (separate) for (const event of commit) runtime.events(event);
    else runtime.events(...commit);
    expect(lastOps(runtime).at(-1)).toMatchObject({
      op: "set_input_state",
      text: "Cherry",
      selection: at(1),
    });
    // Native applies the request and acknowledges it.
    runtime.events(
      runtime.typed(input, "Cherry", { selection: at(1), sync: true }),
    );
    runtime.events(enter(input), {
      node: input,
      kind: "submit",
      priority: "discrete",
    });
    expect(submitted).toEqual(["Cherry"]);
    expect(lastOps(runtime)).toEqual([
      {
        op: "set_input_state",
        id: input,
        expected_revision: 2,
        text: "Cherry",
        selection: { anchor: 0, head: 6 },
      },
    ]);
  }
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
  // frame through its margins, so the matched popup is the frame's width + 8.
  expect(created(runtime, anchor).style).toEqual({
    margin: [1, 2, 1, -10],
    padding: [0, 0, 0, 9],
  });
  const own = created(runtime, field).style;
  // The field's own height is the drawn bezel's, which overflows the frame by 1 pt.
  expect(own).toMatchObject({
    height: { points: 30 },
    background: [255, 0, 0, 255],
    margin: [-2, -3, -2, 0],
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
  // [scheme, button, popup border, popup fill, field border, field fill, ink]:
  // CUA-3 C3-12 for the field and the Dark button, 17 over the field as AppKit's.
  for (const [scheme, button, border, fill, bezel, field, ink] of [
    [
      "light",
      [236, 236, 236, 255],
      [168, 168, 168, 255],
      [230, 231, 230, 255],
      [243, 243, 243, 255],
      [255, 255, 255, 255],
      [34, 34, 34, 255],
    ],
    [
      "dark",
      [47, 47, 47, 255],
      [107, 107, 107, 255],
      [85, 85, 85, 255],
      [40, 40, 40, 255],
      [30, 30, 30, 255],
      [230, 230, 230, 255],
    ],
  ] as const) {
    const runtime = realm(scheme);
    runtime.page("plain", {});
    const input = inputOf(runtime).id;
    runtime.signal(input, "focus");
    runtime.key(input, "down");
    // The field View holds the input and the button; TI-1 rings it because it
    // paints a border while the input paints none.
    const box = latest(
      runtime,
      (op) => "view" in op.kind && op.kind.view.style?.direction === "row",
    );
    expect(box.kind).toMatchObject({
      view: {
        style: { border_width: 1, border_color: bezel, background: field },
      },
    });
    expect(inputOf(runtime).kind).toMatchObject({
      text_input: { style: { border_width: 0, background: [0, 0, 0, 0] } },
    });
    // A centred 7.5 x 4.5 pt chevron (C3-11), drawn natively in the ink by the
    // button itself: the button has no child, and no glyph Text remains.
    expect(
      creates(runtime).filter(
        (op) =>
          "raw" in op.kind && (op.kind.raw === "⌵" || op.kind.raw === "⌄"),
      ),
    ).toEqual([]);
    const buttonId = buttonOf(runtime).id;
    expect(
      runtime.batches
        .flatMap((batch) => batch.ops)
        .filter((op) => op.op === "append" && op.parent === buttonId),
    ).toEqual([]);
    expect(buttonOf(runtime).kind).toMatchObject({
      view: {
        style: {
          width: { points: 23.5 },
          height: { points: 17.5 },
          // 4 pt inside the bezel line on the right; centred with 0.5 pt below, it
          // sits 3 pt under the line and 3.5 pt over it, as NSComboBox's (CUA-4).
          margin: [0, 4, 0.5, 0],
          border_radius: 5,
          background: button,
        },
        // `down` is the default, so ComboBox omits it.
        chevron: { color: ink },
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

test("the bezel is AppKit's: drawn 26 pt, 1 pt outside a 24 pt frame, radius 6.375 (C4-7, C4-8)", () => {
  const { runtime, input } = mounted("plain", { style: { width: 200 } });
  const field = parentOf(runtime, input);
  const anchor = parentOf(runtime, field);
  const outer = parentOf(runtime, anchor);
  const box = created(runtime, field).style;
  expect(box).toMatchObject({
    direction: "row",
    align: "center",
    height: { points: 26 },
    border_width: 1,
    border_radius: 6.375,
    margin: [-2, -3, -2, 0],
  });
  // Frame arithmetic, as Taffy lays the boxes out: the anchor's content box starts
  // 1 pt left of the frame and is 1 pt narrower, and the field overflows it by 2 pt
  // above, 2 pt below and 3 pt right, so the drawn bezel is the 200 x 24 frame
  // dilated by 1 on every side (the Rust field_ring and combobox tests lay it out).
  const anchorStyle = created(runtime, anchor).style;
  if (!anchorStyle?.margin || !anchorStyle.padding || !box?.margin)
    throw new Error("margins");
  const [top, right, bottom, left] = anchorStyle.margin;
  const [fieldTop, fieldRight, fieldBottom] = box.margin;
  expect(left + anchorStyle.padding[3]).toBe(-1);
  expect(200 - left - right - anchorStyle.padding[3] - fieldRight).toBe(202);
  expect(26 + fieldTop + fieldBottom + top + bottom).toBe(24);
  expect(top + fieldTop).toBe(-1);
  expect(created(runtime, outer).style).toEqual({ width: { points: 200 } });
  // The text sits 0.5 pt below centre, as AppKit's.
  expect(inputOf(runtime).kind).toMatchObject({
    text_input: {
      style: {
        height: { points: 20 },
        inset: [{ points: 0.5 }, "auto", "auto", "auto"],
      },
    },
  });
  expect(runtime.errors).toEqual([]);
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
// chevron button, popup border and flip overlap (N10) the rest. CB-FIX-2 measured
// 2,092 B against a revised 2,100 B: AppKit's Return (R3), the Enter marker, the
// selection map and its surrogate guard, cost ~150 B. CB-FIX-3 measured 2,100 B:
// the chevron's glyph style (C3-11) cost 8 B more than the Enter marker's dropped
// clear points (C3-13) saved. CHEV-1 (v50) measured 2,091 B: the button declares the
// native chevron itself (its default `down` direction omitted), replacing the glyph
// Text child and its calibrated style.
test("ComboBox adds at most 2,100 B gzip and nothing when unused", async () => {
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
  expect(added).toBeLessThanOrEqual(2100);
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
