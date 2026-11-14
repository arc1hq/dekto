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

// The real reconciler and emitter run in a bare realm, as in menu.test.ts, so these
// tests see exactly the batches native would receive. The tests post `request_close`
// themselves, standing in for Escape, an outside press, deactivation or a lost anchor.
const source = `import React from 'react';
import {createRoot, Popover, Pressable, Text, TextInput, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const button = (label) => h(Pressable, {key: label, accessibilityLabel: label, onPress() {}}, h(Text, null, label));
// A popover with a short form; \`nested\` renders another Popover inside its content.
function popover({point, trigger = 'Open', nested, ...props}) {
  const anchor = point ?? button(trigger);
  return h(Popover, {...props, anchor},
    h(TextInput, {accessibilityLabel: 'Name'}),
    button('Cancel'),
    nested ? popover(nested) : null);
}
globalThis.api = {
  page(spec) { root.render(h(View, null, h(Text, null, 'page'), spec ? popover(spec) : null)) },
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

/** A Popover as `api.page` renders it; `point` replaces the Pressable anchor. */
interface PopoverSpec {
  visible?: boolean;
  point?: { x: number; y: number };
  /** The anchor Pressable's label and React key. Defaults to `"Open"`. */
  trigger?: string;
  placement?: string;
  offset?: number;
  matchAnchorWidth?: boolean;
  onRequestClose?: () => void;
  accessibilityLabel?: string;
  style?: Record<string, unknown>;
  nested?: PopoverSpec;
}
interface Api {
  page(spec: PopoverSpec | null): void;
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
    page(spec: PopoverSpec | null) {
      api.page(spec);
      drain();
    },
    requestClose(node: number) {
      const event: Event = {
        node,
        kind: "request_close",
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

function layers(batches: (Batch | undefined)[]): Creation[] {
  return createdViews(batches).filter((node) => node.props.layer);
}

function onlyLayer(batch: Batch | undefined): Creation {
  const [layer, ...rest] = layers([batch]);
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

/** The parent `child` was last attached to in `batches`. */
function parentOf(batches: (Batch | undefined)[], child: number): number {
  let parent: number | undefined;
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if ((op.op === "append" || op.op === "insert") && op.child === child)
        parent = op.parent;
  if (parent === undefined) throw new Error(`node ${child} was never attached`);
  return parent;
}

/** The created View with `label`, such as a Pressable. */
function labelled(batches: (Batch | undefined)[], label: string): number {
  const found = createdViews(batches).filter(
    (node) => node.props.accessibility?.label === label,
  );
  const [node, ...rest] = found;
  if (!node || rest.length) throw new Error(`expected one ${label} view`);
  return node.id;
}

function hasTextInput(batch: Batch | undefined): boolean {
  return (batch?.ops ?? []).some(
    (op) => op.op === "create" && "text_input" in op.kind,
  );
}

const DEFAULT_STYLE = {
  padding: [12, 12, 12, 12],
  background: [255, 255, 255, 255],
  border_width: 1,
  border_color: [198, 198, 200, 255],
  border_radius: 8,
};

test("an element anchor opens a tab popover on the anchor View in one batch", () => {
  const runtime = realm();
  runtime.page({ visible: false, accessibilityLabel: "Rename" });
  runtime.page({ visible: true, accessibilityLabel: "Rename" });
  expect(runtime.batches).toHaveLength(2);
  const opening = runtime.batches[1];
  const layer = onlyLayer(opening);
  const ops = opening?.ops ?? [];
  // Only the layer subtree: its creates, inner appends and one root append, last.
  expect(ops.every((op) => op.op === "create" || op.op === "append")).toBe(
    true,
  );
  expect(ops.at(-1)).toEqual({ op: "append", parent: 0, child: layer.id });
  expect(hasTextInput(opening)).toBe(true);
  const trigger = labelled(runtime.batches, "Open");
  // Not focusable itself: native's modal initial focus takes the first control.
  expect(layer.props).toEqual({
    style: DEFAULT_STYLE,
    accessibility: { label: "Rename" },
    layer: {
      popover: {
        anchor: { node: parentOf(runtime.batches, trigger) },
        side: "bottom",
        align: "start",
        offset: 0,
        match_width: false,
        navigation: "tab",
      },
    },
  });
  // The anchor View is a plain wrapper of the trigger, in the page, not the layer.
  const wrapper = anchorNode(layer.props);
  expect(
    createdViews(runtime.batches).find((node) => node.id === wrapper),
  ).toEqual({ id: wrapper, props: {} });
  expect(parentOf(runtime.batches, wrapper)).not.toBe(layer.id);
  expect(runtime.errors).toEqual([]);
});

test("a point anchor mounts only the layer, with every option on the wire", () => {
  const runtime = realm();
  runtime.page({
    visible: true,
    point: { x: 120.5, y: -44 },
    placement: "right-end",
    offset: 6,
    matchAnchorWidth: true,
    accessibilityLabel: "Details",
    style: { padding: 4, minWidth: 200 },
  });
  const layer = onlyLayer(runtime.batches[0]);
  expect(layer.props).toEqual({
    style: {
      ...DEFAULT_STYLE,
      padding: [4, 4, 4, 4],
      min_width: { points: 200 },
    },
    accessibility: { label: "Details" },
    layer: {
      popover: {
        anchor: { point: [120.5, -44] },
        side: "right",
        align: "end",
        offset: 6,
        match_width: true,
        navigation: "tab",
      },
    },
  });
  expect(() => labelled(runtime.batches, "Open")).toThrow();
  expect(runtime.errors).toEqual([]);
});

test("every placement reaches the wire as its side and alignment", () => {
  for (const side of ["top", "bottom", "left", "right"] as const)
    for (const align of [undefined, "start", "center", "end"] as const) {
      const runtime = realm();
      const placement = align === undefined ? side : `${side}-${align}`;
      runtime.page({ visible: true, placement, accessibilityLabel: "P" });
      const layer = onlyLayer(runtime.batches[0]).props.layer;
      expect(layer && "popover" in layer && layer.popover).toMatchObject({
        side,
        align: align ?? "center",
      });
      expect(runtime.errors).toEqual([]);
    }
});

test("invalid placement, offset or point throw as Popover errors before any batch", () => {
  const cases: [PopoverSpec, RegExp][] = [
    [{ placement: "below" }, /^TypeError: Popover placement must be/],
    [{ offset: -1 }, /^TypeError: Popover offset must be a number from 0/],
    [{ point: { x: Number.NaN, y: 0 } }, /^TypeError: Popover anchor x must/],
  ];
  for (const [spec, message] of cases)
    for (const visible of [true, false]) {
      const runtime = realm();
      runtime.page({ ...spec, visible, accessibilityLabel: "P" });
      expect(runtime.batches).toEqual([]);
      expect(String(runtime.errors[0]?.[1])).toMatch(message);
    }
});

test("a hidden popover mounts neither its layer nor its content", () => {
  const runtime = realm();
  runtime.page({ accessibilityLabel: "Rename" });
  runtime.page({ visible: false, accessibilityLabel: "Rename", offset: 8 });
  expect(runtime.batches).toHaveLength(1);
  expect(layers(runtime.batches)).toEqual([]);
  expect(hasTextInput(runtime.batches[0])).toBe(false);
  // The anchor is still rendered.
  labelled(runtime.batches, "Open");
});

test("request_close calls onRequestClose and leaves closing to JS", () => {
  const runtime = realm();
  const calls: string[] = [];
  let visible = true;
  const spec = (): PopoverSpec => ({
    visible,
    accessibilityLabel: "Rename",
    onRequestClose: () => calls.push("close"),
  });
  runtime.page(spec());
  const layer = onlyLayer(runtime.batches[0]);
  runtime.requestClose(layer.id);
  runtime.requestClose(layer.id);
  expect(calls).toEqual(["close", "close"]);
  // Nothing closed on its own: no batch followed either request.
  expect(runtime.batches).toHaveLength(1);
  visible = false;
  runtime.page(spec());
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a remounted anchor element keeps the anchor View; a new anchor View rebinds", () => {
  const runtime = realm();
  const spec = { visible: true, accessibilityLabel: "Rename" };
  runtime.page({ ...spec, trigger: "Open" });
  const layer = onlyLayer(runtime.batches[0]);
  const wrapper = anchorNode(layer.props);
  // A new trigger element (new key) mounts inside the same anchor View: no layer patch.
  runtime.page({ ...spec, trigger: "Reopen" });
  const remount = runtime.batches[1]?.ops ?? [];
  expect(remount.some((op) => op.op === "patch" && op.id === layer.id)).toBe(
    false,
  );
  expect(parentOf(runtime.batches, labelled(runtime.batches, "Reopen"))).toBe(
    wrapper,
  );
  // A point drops the anchor View and patches the layer in the same batch.
  runtime.page({ ...spec, point: { x: 10, y: 20 } });
  const toPoint = runtime.batches[2]?.ops ?? [];
  expect(toPoint).toContainEqual({ op: "destroy", id: wrapper });
  expect(toPoint).toContainEqual({
    op: "patch",
    id: layer.id,
    props: {
      layer: {
        set: {
          popover: {
            anchor: { point: [10, 20] },
            side: "bottom",
            align: "start",
            offset: 0,
            match_width: false,
            navigation: "tab",
          },
        },
      },
    },
  });
  // An element again: a new anchor View, which the layer names from that batch on.
  runtime.page({ ...spec, trigger: "Open" });
  const back = runtime.batches[3];
  const fresh = parentOf([back], labelled([back], "Open"));
  expect(fresh).not.toBe(wrapper);
  expect(back?.ops).toContainEqual({
    op: "patch",
    id: layer.id,
    props: {
      layer: {
        set: {
          popover: {
            anchor: { node: fresh },
            side: "bottom",
            align: "start",
            offset: 0,
            match_width: false,
            navigation: "tab",
          },
        },
      },
    },
  });
  // The layer itself was never recreated.
  expect(layers(runtime.batches.slice(1))).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("a Popover inside a Popover anchors inside the outer layer and paints after it", () => {
  const runtime = realm();
  const outer = (nestedVisible: boolean): PopoverSpec => ({
    visible: true,
    accessibilityLabel: "Outer",
    nested: {
      visible: nestedVisible,
      trigger: "More",
      accessibilityLabel: "Inner",
    },
  });
  runtime.page(outer(false));
  const outerLayer = onlyLayer(runtime.batches[0]);
  runtime.page(outer(true));
  const innerLayer = onlyLayer(runtime.batches[1]);
  // The inner layer is a root child appended after the outer one, as native requires
  // of a popover anchored inside another.
  expect(runtime.batches[1]?.ops.at(-1)).toEqual({
    op: "append",
    parent: 0,
    child: innerLayer.id,
  });
  // Its anchor View is the More trigger's wrapper, inside the outer layer.
  const anchor = anchorNode(innerLayer.props);
  expect(parentOf(runtime.batches, labelled(runtime.batches, "More"))).toBe(
    anchor,
  );
  const ancestors: number[] = [];
  for (let node = anchor; node !== 0; node = parentOf(runtime.batches, node))
    ancestors.push(node);
  expect(ancestors.at(-1)).toBe(outerLayer.id);
  // The outer layer kept its own anchor in the page.
  expect(parentOf(runtime.batches, anchorNode(outerLayer.props))).not.toBe(
    outerLayer.id,
  );
  expect(runtime.errors).toEqual([]);
});

test("golden popover-open-close", () => {
  const runtime = realm();
  let visible = false;
  const spec = (): PopoverSpec => ({
    visible,
    accessibilityLabel: "Rename",
    placement: "bottom-start",
    offset: 4,
    onRequestClose: () => {
      visible = false;
      runtime.page(spec());
    },
  });
  runtime.page(spec());
  visible = true;
  runtime.page(spec());
  runtime.requestClose(onlyLayer(runtime.batches[1]).id);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
  const name = "popover-open-close";
  const golden = { scenario: name, roots: [0], batches: runtime.batches };
  const path = new URL(
    `../../../fixtures/reconciler/${name}.json`,
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});
