import { expect, test } from "vitest";
import { lastParentOf } from "./batch-ops.test-helper.js";
import {
  type Creation,
  createdViews,
  drawnIn,
} from "./batch-styles.test-helper.js";
import { contrast, over } from "./contrast.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import { anchorNode, onlyLayer } from "./layer.test-helper.js";
import { createEmitter } from "./op-emitter.js";
import { type Batch, PROTOCOL_VERSION } from "./protocol.js";
import {
  compile,
  createRealm,
  startupEnvironment,
} from "./realm.test-helper.js";
import type { AnchorToken, RootNode } from "./shadow-tree.js";

// The real reconciler and emitter run in a bare realm, as in menu.test.ts, so these
// tests see exactly the batches native would receive. The tests post `request_close`
// themselves, standing in for Escape, an outside press, deactivation or a lost anchor.
const source = `import React from 'react';
import {createRoot, Menu, Modal, Popover, Pressable, Text, TextInput, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const button = (label) => h(Pressable, {key: label, accessibilityLabel: label, onPress() {}}, h(Text, null, label));
// A popover with a short form; \`nested\` renders another Popover inside its content.
function popover({point, trigger = 'Open', nested, raw, ...props}) {
  const anchor = point ?? button(trigger);
  return h(Popover, {...props, anchor},
    h(TextInput, {accessibilityLabel: 'Name'}),
    button('Cancel'),
    raw ?? null,
    nested ? popover(nested) : null);
}
// One open layer of a nested tree, holding \`inner\` layers; anchored ones open from a
// Pressable labelled "<label> trigger".
function layer({kind, label, inner = []}) {
  const children = inner.map(layer);
  if (kind === 'modal')
    return h(Modal, {key: label, accessibilityLabel: label}, ...children);
  const props = {key: label, visible: true, accessibilityLabel: label, anchor: button(label + ' trigger')};
  return kind === 'menu'
    ? h(Menu, props, h(Menu.Item, {title: label + ' item'}), ...children)
    : h(Popover, props, button(label + ' action'), ...children);
}
globalThis.api = {
  page(spec) { root.render(h(View, null, h(Text, null, 'page'), spec ? popover(spec) : null)) },
  nest(spec) { root.render(h(View, null, h(Text, null, 'page'), spec ? layer(spec) : null)) },
};`;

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
  /** A raw string placed directly in the popover's content, which is an error. */
  raw?: string;
}
/** An open Popover, Menu or Modal holding `inner` layers, as `api.nest` renders it. */
interface LayerSpec {
  kind: "popover" | "menu" | "modal";
  label: string;
  inner?: LayerSpec[];
}
interface Api {
  page(spec: PopoverSpec | null): void;
  nest(spec: LayerSpec | null): void;
}

function realm(code = script, scheme: "light" | "dark" | null = null) {
  const realm = createRealm(code, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    publish(scheme: "light" | "dark") {
      realm.publish({ color_scheme: scheme });
    },
    listensToEnvironment: realm.listensToEnvironment,
    page(spec: PopoverSpec | null) {
      api.page(spec);
      realm.drain();
    },
    nest(spec: LayerSpec | null) {
      api.nest(spec);
      realm.drain();
    },
    requestClose(node: number) {
      realm.event({ node, kind: "request_close", priority: "discrete" });
    },
  };
}

function layers(batches: (Batch | undefined)[]): Creation[] {
  return createdViews(batches).filter((node) => node.props.layer);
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

/**
 * NSPopover's shadow as a real one measured on screen (POPUP-SHADOW): black at 22 % with a
 * 7 pt blur, 3.5 pt down, in Light and Dark alike.
 */
const POPOVER_SHADOW = {
  color: [0, 0, 0, 56],
  offset_x: 0,
  offset_y: 3.5,
  blur: 7,
};

/** The default panel, whose colours are Light's and then Dark's. */
const DEFAULT_STYLE = {
  padding: [12, 12, 12, 12],
  background: [255, 255, 255, 255, 55, 55, 55, 255],
  border_width: 1,
  border_color: [198, 198, 200, 255, 87, 87, 87, 255],
  border_radius: 8,
  shadow: POPOVER_SHADOW,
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
        anchor: { node: lastParentOf(runtime.batches, trigger) },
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
  expect(lastParentOf(runtime.batches, wrapper)).not.toBe(layer.id);
  expect(runtime.errors).toEqual([]);
});

// v51 text with no colour is near-white in Dark, so the default panel follows the
// appearance: white in Light, and in Dark a real NSPopover's panel over the 30 window on
// macOS 27.2 (55, POPUP-DARK), lighter than the window and than a field's opaque 30
// bezel fill, as AppKit's 27 field is on it; an app's own panel colour is kept in both.
// The border is #c6c6c8 in Light and, in Dark, the 1 pt rim (87) Menu has too.
const DARK_PANEL = [55, 55, 55, 255] as const;

test("the Dark panel keeps unset text at least 4.5:1 and differs from a field", () => {
  // NSColor.labelColor in Dark, which unset text draws in.
  const label = [255, 255, 255, 216] as const;
  expect(contrast(over(label, DARK_PANEL), DARK_PANEL)).toBeGreaterThan(4.5);
  // The panel stands out from the 30 window, and a field's opaque 30 fill on it.
  const field = [30, 30, 30, 255] as const;
  expect(contrast(DARK_PANEL, field)).toBeGreaterThan(1.25);
});

test.each(["light", "dark", null] as const)(
  "the default panel follows the %s appearance and an app background wins",
  (scheme) => {
    const panel = scheme === "dark" ? DARK_PANEL : [255, 255, 255, 255];
    const border = scheme === "dark" ? [87, 87, 87, 255] : [198, 198, 200, 255];
    const runtime = realm(script, scheme);
    runtime.page({ visible: true, accessibilityLabel: "Rename" });
    expect(drawnIn(onlyLayer(runtime.batches[0]).props.style, scheme)).toEqual({
      ...DEFAULT_STYLE,
      background: panel,
      border_color: border,
    });
    const texts = (runtime.batches[0]?.ops ?? []).flatMap((op) =>
      op.op === "create" && op.kind.text !== undefined ? [op.kind.text] : [],
    );
    expect(texts.length).toBeGreaterThan(0);
    for (const text of texts) expect(text.style?.color).toBeUndefined();
    // A style without a colour keeps the appearance's panel under its own keys.
    const sized = realm(script, scheme);
    sized.page({
      visible: true,
      accessibilityLabel: "Rename",
      style: { width: 240 },
    });
    expect(drawnIn(onlyLayer(sized.batches[0]).props.style, scheme)).toEqual({
      ...DEFAULT_STYLE,
      background: panel,
      border_color: border,
      width: { points: 240 },
    });
    const own = realm(script, scheme);
    own.page({
      visible: true,
      accessibilityLabel: "Rename",
      style: { backgroundColor: "#fafafa" },
    });
    expect(drawnIn(onlyLayer(own.batches[0]).props.style, scheme)).toEqual({
      ...DEFAULT_STYLE,
      background: [250, 250, 250, 255],
      border_color: border,
    });
    // An app's own border colour wins in both appearances and keeps the panel.
    const bordered = realm(script, scheme);
    bordered.page({
      visible: true,
      accessibilityLabel: "Rename",
      style: { borderColor: "#123456" },
    });
    expect(drawnIn(onlyLayer(bordered.batches[0]).props.style, scheme)).toEqual(
      {
        ...DEFAULT_STYLE,
        background: panel,
        border_color: [18, 52, 86, 255],
      },
    );
    expect(runtime.errors).toEqual([]);
  },
);

test("a popover style drops the default shadow or changes one of its keys", () => {
  const open = { visible: true, accessibilityLabel: "Rename" };
  const without = realm();
  without.page({ ...open, style: { shadowOpacity: 0 } });
  expect(onlyLayer(without.batches[0]).props.style?.shadow).toBeUndefined();
  const moved = realm();
  moved.page({ ...open, style: { shadowOffset: { width: 2, height: 6 } } });
  expect(onlyLayer(moved.batches[0]).props.style?.shadow).toEqual({
    ...POPOVER_SHADOW,
    offset_x: 2,
    offset_y: 6,
  });
  const tinted = realm();
  tinted.page({ ...open, style: { shadowColor: "#102030" } });
  expect(onlyLayer(tinted.batches[0]).props.style?.shadow).toEqual({
    ...POPOVER_SHADOW,
    color: [16, 32, 48, 56],
  });
  expect([...without.errors, ...moved.errors, ...tinted.errors]).toEqual([]);
});

test("a Popover inside a Popover casts its own shadow, and its content none", () => {
  const runtime = realm();
  runtime.page({
    visible: true,
    accessibilityLabel: "Outer",
    nested: { visible: true, accessibilityLabel: "Inner", trigger: "More" },
  });
  const shadowed = createdViews(runtime.batches).filter(
    (node) => node.props.style?.shadow,
  );
  expect(
    shadowed.map((node) => node.props.accessibility?.label).sort(),
  ).toEqual(["Inner", "Outer"]);
  for (const node of shadowed)
    expect(node.props.style?.shadow).toEqual(POPOVER_SHADOW);
  expect(runtime.errors).toEqual([]);
});

test("an open popover changes appearance with no batch from JS", () => {
  const open = { visible: true, accessibilityLabel: "Rename" };
  const runtime = realm(script, "light");
  runtime.page(open);
  runtime.publish("dark");
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.listensToEnvironment()).toBe(false);
  // What it sent holds both appearances' colours, so a Dark window gets the same batch.
  const dark = realm(script, "dark");
  dark.page(open);
  expect(dark.batches).toEqual(runtime.batches);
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
  expect(
    lastParentOf(runtime.batches, labelled(runtime.batches, "Reopen")),
  ).toBe(wrapper);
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
  const fresh = lastParentOf([back], labelled([back], "Open"));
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
  expect(lastParentOf(runtime.batches, labelled(runtime.batches, "More"))).toBe(
    anchor,
  );
  const ancestors: number[] = [];
  for (
    let node = anchor;
    node !== 0;
    node = lastParentOf(runtime.batches, node)
  )
    ancestors.push(node);
  expect(ancestors.at(-1)).toBe(outerLayer.id);
  // The outer layer kept its own anchor in the page.
  expect(lastParentOf(runtime.batches, anchorNode(outerLayer.props))).not.toBe(
    outerLayer.id,
  );
  expect(runtime.errors).toEqual([]);
});

/** Root 0's children after `batches`, in order, as native applies the ops. */
function rootOrder(batches: (Batch | undefined)[]): number[] {
  const order: number[] = [];
  const drop = (id: number) => {
    const at = order.indexOf(id);
    if (at >= 0) order.splice(at, 1);
  };
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op === "destroy") drop(op.id);
      else if (op.op === "remove" && op.parent === 0) drop(op.child);
      else if (op.op === "append" && op.parent === 0) order.push(op.child);
      else if (op.op === "insert" && op.parent === 0) {
        const at = order.indexOf(op.before);
        if (at < 0) throw new Error(`insert before detached ${op.before}`);
        order.splice(at, 0, op.child);
      }
    }
  return order;
}

/** The root ops of `batch`: appends, inserts and removes whose parent is root 0. */
function rootOps(batch: Batch | undefined) {
  return (batch?.ops ?? []).filter(
    (op) =>
      (op.op === "append" || op.op === "insert" || op.op === "remove") &&
      op.parent === 0,
  );
}

/** The root child that holds `node`. */
function rootChildOf(batches: (Batch | undefined)[], node: number): number {
  let current = node;
  for (let parent = lastParentOf(batches, current); parent !== 0; )
    [current, parent] = [parent, lastParentOf(batches, parent)];
  return current;
}

/**
 * Native's ordering rule for every open node-anchored popover: its anchor lives in an
 * ordinary root child, or in a layer earlier in root order. Also checks that every
 * attached node was created first, as the Rust tree requires.
 */
function expectValidLayerOrder(batches: (Batch | undefined)[]): void {
  const created = new Set<number>([0]);
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op === "create") created.add(op.id);
      if (op.op === "append" || op.op === "insert") {
        expect(created.has(op.parent)).toBe(true);
        expect(created.has(op.child)).toBe(true);
      }
    }
  const order = rootOrder(batches);
  const isLayer = new Set(layers(batches).map((node) => node.id));
  for (const node of layers(batches)) {
    if (!order.includes(node.id)) continue;
    const layer = node.props.layer;
    if (!layer || !("popover" in layer) || !("node" in layer.popover.anchor))
      continue;
    const holder = rootChildOf(batches, layer.popover.anchor.node);
    if (isLayer.has(holder))
      expect(order.indexOf(holder)).toBeLessThan(order.indexOf(node.id));
  }
}

/** The created layer labelled `label`. */
function layerNamed(batches: (Batch | undefined)[], label: string): number {
  const found = layers(batches).filter(
    (node) => node.props.accessibility?.label === label,
  );
  const [node, ...rest] = found;
  if (!node || rest.length) throw new Error(`expected one ${label} layer`);
  return node.id;
}

/** Opens `spec` in one commit after a page without it; returns that commit's batch. */
function openNested(runtime: ReturnType<typeof realm>, spec: LayerSpec) {
  runtime.nest(null);
  const before = runtime.batches.length;
  runtime.nest(spec);
  expect(runtime.batches).toHaveLength(before + 1);
  return runtime.batches[before];
}

test("an outer and an inner Popover opened in one commit put the outer layer first", () => {
  const runtime = realm();
  const opening = openNested(runtime, {
    kind: "popover",
    label: "Outer",
    inner: [{ kind: "popover", label: "Inner" }],
  });
  const outer = layerNamed(runtime.batches, "Outer");
  const inner = layerNamed(runtime.batches, "Inner");
  // React places the inner portal first; the outer layer is inserted before it.
  expect(rootOps(opening)).toEqual([
    { op: "append", parent: 0, child: inner },
    { op: "insert", parent: 0, child: outer, before: inner },
  ]);
  expect(rootOrder(runtime.batches).slice(1)).toEqual([outer, inner]);
  const innerLayer = layers(runtime.batches).find((node) => node.id === inner);
  expect(rootChildOf(runtime.batches, anchorNode(innerLayer?.props))).toBe(
    outer,
  );
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("three nested Popovers opened in one commit open outermost first", () => {
  const runtime = realm();
  const opening = openNested(runtime, {
    kind: "popover",
    label: "A",
    inner: [
      { kind: "popover", label: "B", inner: [{ kind: "popover", label: "C" }] },
    ],
  });
  const a = layerNamed(runtime.batches, "A");
  const b = layerNamed(runtime.batches, "B");
  const c = layerNamed(runtime.batches, "C");
  expect(rootOps(opening)).toEqual([
    { op: "append", parent: 0, child: c },
    { op: "insert", parent: 0, child: b, before: c },
    { op: "insert", parent: 0, child: a, before: b },
  ]);
  expect(rootOrder(runtime.batches).slice(1)).toEqual([a, b, c]);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("sibling Popovers inside one opened in the same commit keep their order after it", () => {
  const runtime = realm();
  openNested(runtime, {
    kind: "popover",
    label: "Outer",
    inner: [
      {
        kind: "popover",
        label: "First",
        inner: [{ kind: "menu", label: "Deep" }],
      },
      { kind: "popover", label: "Second" },
    ],
  });
  const ids = ["Outer", "First", "Deep", "Second"].map((label) =>
    layerNamed(runtime.batches, label),
  );
  expect(rootOrder(runtime.batches).slice(1)).toEqual(ids);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("a Menu inside a Popover opened in one commit opens after the Popover", () => {
  const runtime = realm();
  const opening = openNested(runtime, {
    kind: "popover",
    label: "Options",
    inner: [{ kind: "menu", label: "Sort" }],
  });
  const popover = layerNamed(runtime.batches, "Options");
  const menu = layerNamed(runtime.batches, "Sort");
  expect(rootOps(opening)).toEqual([
    { op: "append", parent: 0, child: menu },
    { op: "insert", parent: 0, child: popover, before: menu },
  ]);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("a Popover inside a Modal opened in one commit opens after the Modal", () => {
  const runtime = realm();
  const opening = openNested(runtime, {
    kind: "modal",
    label: "Settings",
    inner: [{ kind: "popover", label: "Help" }],
  });
  const modal = layerNamed(runtime.batches, "Settings");
  const popover = layerNamed(runtime.batches, "Help");
  // The modal's layer is not a popover, but the popover's anchor lives in it: a
  // popover before the modal would paint under it and the modal would block it.
  expect(rootOps(opening)).toEqual([
    { op: "append", parent: 0, child: popover },
    { op: "insert", parent: 0, child: modal, before: popover },
  ]);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("nested layers open in a first render: the page root child stays appended last", () => {
  const runtime = realm();
  runtime.nest({
    kind: "popover",
    label: "Outer",
    inner: [{ kind: "popover", label: "Inner" }],
  });
  const outer = layerNamed(runtime.batches, "Outer");
  const inner = layerNamed(runtime.batches, "Inner");
  const [page] = rootOrder(runtime.batches).filter(
    (id) => id !== outer && id !== inner,
  );
  // The page holds the outer anchor but is no layer, so React's append stands.
  expect(rootOps(runtime.batches[0])).toEqual([
    { op: "append", parent: 0, child: inner },
    { op: "insert", parent: 0, child: outer, before: inner },
    { op: "append", parent: 0, child: page },
  ]);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("layers opened in later commits than their anchor's layer are appended as before", () => {
  const runtime = realm();
  const outer = (inner: boolean): PopoverSpec => ({
    visible: true,
    accessibilityLabel: "Outer",
    nested: { visible: inner, trigger: "More", accessibilityLabel: "Inner" },
  });
  runtime.page(null);
  runtime.page(outer(false));
  const outerLayer = layerNamed(runtime.batches, "Outer");
  expect(rootOps(runtime.batches[1])).toEqual([
    { op: "append", parent: 0, child: outerLayer },
  ]);
  runtime.page(outer(true));
  const first = onlyLayer(runtime.batches[2]).id;
  expect(rootOps(runtime.batches[2])).toEqual([
    { op: "append", parent: 0, child: first },
  ]);
  runtime.page(outer(false));
  runtime.page(outer(true));
  const second = onlyLayer(runtime.batches[4]).id;
  expect(rootOps(runtime.batches[4])).toEqual([
    { op: "append", parent: 0, child: second },
  ]);
  // Closing everything and opening both again in one commit reorders again.
  runtime.page(null);
  runtime.page(outer(true));
  const reopened = runtime.batches.slice(6);
  const reopenedOuter = layerNamed(reopened, "Outer");
  const reopenedInner = layerNamed(reopened, "Inner");
  expect(rootOps(runtime.batches[6])).toEqual([
    { op: "append", parent: 0, child: reopenedInner },
    { op: "insert", parent: 0, child: reopenedOuter, before: reopenedInner },
  ]);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
});

test("an unlabelled Popover warns as a Popover in development only", async () => {
  const runtime = realm();
  runtime.page({ visible: true });
  expect(runtime.warnings).toEqual([
    [
      "Popover: set accessibilityLabel so assistive technology can name the popover",
    ],
  ]);
  const production = realm(await compile(source, { production: true }));
  production.page({ visible: true });
  expect(production.warnings).toEqual([]);
  expect(onlyLayer(production.batches[0]).props.layer).toBeDefined();
});

test("raw text directly inside a Popover fails as a Popover error", () => {
  const runtime = realm();
  runtime.page({ visible: true, accessibilityLabel: "Rename", raw: "loose" });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toMatch(
    /^TypeError: Popover cannot contain raw text/,
  );
});

/** The emitter and host config alone, recording every committed batch. */
function hostConfig() {
  const committed: Batch[] = [];
  const host: Host = {
    startup: {
      environment: startupEnvironment(),
      version: PROTOCOL_VERSION,
      roots: [0, 1],
      fonts: [],
    },
    acknowledge() {},
    caught() {},
    commit(batch) {
      committed.push(batch);
    },
    listen() {},
  };
  const emitter = createEmitter(
    host,
    (error) => {
      throw error;
    },
    () => false,
  );
  const config = createHostConfig(emitter, { current: 0 });
  const root = (id: number): RootNode => ({
    type: "Root",
    id,
    first: null,
    last: null,
  });
  /** A Popover's layer holding a View that anchors every token of `holds`. */
  function popoverLayer(anchor: AnchorToken, holds: AnchorToken[] = []) {
    const layer = config.createInstance(
      "PopoverLayer",
      {
        layer: { popover: { anchor } },
        accessibilityLabel: "Layer",
      },
      root(0),
      "Root",
    );
    for (const token of holds)
      config.appendInitialChild(
        layer,
        config.createInstance("View", { anchor: token }, root(0), "Popover"),
      );
    return layer;
  }
  /** A View in `window`, outside any layer, that carries a new anchor token. */
  function pageAnchor(window: RootNode): AnchorToken {
    const token: AnchorToken = { target: null };
    emitter.place(
      window,
      config.createInstance("View", { anchor: token }, window, "Root"),
    );
    return token;
  }
  return { committed, config, emitter, root, popoverLayer, pageAnchor };
}

test("the PopoverLayer host type names Popover in its errors", () => {
  const { config, root } = hostConfig();
  const token: AnchorToken = { target: null };
  const props = { layer: { popover: { anchor: token } } };
  expect(() =>
    config.createInstance("PopoverLayer", props, root(0), "View"),
  ).toThrow(
    /^PopoverLayer must be a direct child of a root; render a Popover instead$/,
  );
  expect(() =>
    config.createInstance(
      "PopoverLayer",
      { layer: { modal: {} } },
      root(0),
      "Root",
    ),
  ).toThrow(/^PopoverLayer needs a popover declaration$/);
  expect(() =>
    config.createInstance("PopoverLayer", {}, root(0), "Root"),
  ).toThrow(/^PopoverLayer needs a popover declaration$/);
  expect(config.getChildHostContext("Root", "PopoverLayer")).toBe("Popover");
  expect(() => config.createTextInstance("text", root(0), "Popover")).toThrow(
    /^Popover cannot contain raw text/,
  );
});

test("only layers appended in the same commit are moved after their anchor's layer", () => {
  const { committed, emitter, root, popoverLayer, pageAnchor } = hostConfig();
  const window = root(0);
  const page = pageAnchor(window);
  const inner = pageAnchor(window);
  const early = popoverLayer(inner);
  emitter.place(window, early);
  emitter.flush();
  // A later commit's new layer takes over the anchor of `early`, which is no longer
  // placed in this commit, so React's append stands.
  const later = popoverLayer(page, [inner]);
  emitter.place(window, later);
  emitter.flush();
  const [, second] = committed;
  expect(rootOps(second)).toEqual([
    { op: "append", parent: 0, child: later.id },
  ]);
});

test("a layer removed in the same commit is not an insertion point", () => {
  const { committed, emitter, root, popoverLayer, pageAnchor } = hostConfig();
  const window = root(0);
  const page = pageAnchor(window);
  emitter.flush();
  const first: AnchorToken = { target: null };
  const second: AnchorToken = { target: null };
  const removed = popoverLayer(first);
  const kept = popoverLayer(second);
  emitter.place(window, removed);
  emitter.place(window, kept);
  emitter.remove(window, removed);
  const outer = popoverLayer(page, [first, second]);
  emitter.place(window, outer);
  emitter.flush();
  expect(rootOps(committed[1]).at(-1)).toEqual({
    op: "insert",
    parent: 0,
    child: outer.id,
    before: kept.id,
  });
});

test("a layer anchored in another root's new layer stays where React appends it", () => {
  const { committed, emitter, root, popoverLayer, pageAnchor } = hostConfig();
  const first = root(0);
  const second = root(1);
  const page = pageAnchor(first);
  emitter.flush();
  const token: AnchorToken = { target: null };
  emitter.place(first, popoverLayer(token));
  const holder = popoverLayer(page, [token]);
  emitter.place(second, holder);
  emitter.flush();
  const ops = committed[1]?.ops ?? [];
  expect(ops.at(-1)).toEqual({ op: "append", parent: 1, child: holder.id });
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
  expectGolden("popover-open-close", runtime.batches);
});

test("golden popover-nested-open", () => {
  const runtime = realm();
  openNested(runtime, {
    kind: "popover",
    label: "Outer",
    inner: [{ kind: "popover", label: "Inner" }],
  });
  runtime.nest(null);
  expect(runtime.batches).toHaveLength(3);
  expectValidLayerOrder(runtime.batches);
  expect(runtime.errors).toEqual([]);
  expectGolden("popover-nested-open", runtime.batches);
});
