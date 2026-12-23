import { expect, test } from "vitest";
import { parentOf } from "./batch-ops.test-helper.js";
import { created, drawnIn, withRole } from "./batch-styles.test-helper.js";
import { contrast, over, type Rgba } from "./contrast.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import { anchorNode, onlyLayer } from "./layer.test-helper.js";
import { parsePlacement } from "./menu.js";
import { createEmitter } from "./op-emitter.js";
import {
  type Batch,
  type Event,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import {
  compile,
  createRealm,
  startupEnvironment,
} from "./realm.test-helper.js";
import type { AnchorToken, RootNode } from "./shadow-tree.js";

// The real reconciler and emitter run in a bare realm, as in modal.test.ts, so these
// tests see exactly the batches native would receive. Native posts no popover or
// context-menu events yet, so the tests post them directly.
const source = `import React, {Activity} from 'react';
import {createRoot, Menu, Pressable, Text, TextInput, View} from './src/index.ts';
import {AnchoredMenu, anchorProps, useAnchorToken} from './src/menu.ts';
const root = createRoot(0);
const h = React.createElement;
const item = (spec, index) => spec === 'separator' ? h(Menu.Separator, {key: index}) : spec.separator ? h(Menu.Separator, {key: index, style: spec.separator}) : h(Menu.Item, {key: index, ...spec});
const menu = ({items = [], ...props}) => h(Menu, props, items.map(item));
// The internal anchor API: the trigger Pressable carries the token itself.
function Own({spec, trigger, menuFirst}) {
  const token = useAnchorToken();
  const {items = [], ...props} = spec;
  const pressable = trigger ? h(Pressable, anchorProps({key: trigger, onPress() {}}, token), h(Text, null, trigger)) : null;
  const opened = h(AnchoredMenu, {...props, anchor: token}, items.map(item));
  return menuFirst ? h(View, null, opened, pressable) : h(View, null, pressable, opened);
}
globalThis.api = {
  page(spec, options = {}) {
    const anchor = spec && (spec.point ?? h(Pressable, {onPress() {}}, h(Text, null, 'File')));
    const {point, ...props} = spec ?? {};
    root.render(h(View, null, h(Text, null, 'page'), h(Activity, {mode: options.activity ?? 'visible'}, spec ? menu({...props, anchor}) : null)));
  },
  own(spec, trigger, menuFirst = false) { root.render(h(View, null, h(Own, {spec, trigger, menuFirst}))) },
  context(handlers) {
    root.render(h(View, {onContextMenu: handlers.view},
      h(Text, null, 'para ', h(Text, {onContextMenu: handlers.span}, 'span')),
      h(Pressable, {onContextMenu: handlers.pressable}, h(Text, null, 'press'))));
  },
  host(type, props) { root.render(h(type, props)) },
  item(spec) { root.render(h(Menu.Item, spec)) },
};`;

const script = await compile(source);

interface ItemSpec {
  title?: string;
  children?: string | (string | number)[];
  onPress?: () => void;
  disabled?: boolean;
  checked?: boolean;
  role?: "menuitemradio";
  accessibilityLabel?: string;
  style?: Record<string, unknown>;
  titleStyle?: Record<string, unknown>;
}
/** A separator with an app style. */
interface SeparatorSpec {
  separator: Record<string, unknown>;
}
/** A Menu as `api.page` renders it; `point` replaces the default Pressable anchor. */
interface MenuSpec {
  visible?: boolean;
  point?: { x: number; y: number };
  placement?: string;
  offset?: number;
  matchAnchorWidth?: boolean;
  onRequestClose?: () => void;
  accessibilityLabel?: string;
  style?: Record<string, unknown>;
  highlightColor?: string;
  items?: (ItemSpec | SeparatorSpec | "separator")[];
}
interface ContextHandlers {
  view?: (event: unknown) => void;
  span?: (event: unknown) => void;
  pressable?: (event: unknown) => void;
}
interface Api {
  page(
    spec: MenuSpec | null,
    options?: { activity?: "visible" | "hidden" },
  ): void;
  own(
    spec: MenuSpec & { initialFocus?: "first" | "checked" },
    trigger: string | null,
    menuFirst?: boolean,
  ): void;
  context(handlers: ContextHandlers): void;
  host(type: string, props: Record<string, unknown>): void;
  item(spec: ItemSpec): void;
}

function realm(code = script, scheme: "light" | "dark" | null = null) {
  const realm = createRealm(code, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as Api;
  const run =
    <Args extends unknown[]>(call: (...args: Args) => void) =>
    (...args: Args) => {
      call(...args);
      realm.drain();
    };
  return {
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    page: run(api.page),
    own: run(api.own),
    context: run(api.context),
    host: run(api.host),
    item: run(api.item),
    post(event: Event) {
      realm.event(event);
    },
    /** A live appearance change, as native samples it, then its commits. */
    flip(next: "light" | "dark" | null) {
      realm.publish({ color_scheme: next });
    },
    listensToEnvironment: realm.listensToEnvironment,
    press(node: number) {
      this.post({ node, kind: "press", priority: "discrete" });
    },
    requestClose(node: number) {
      this.post({ node, kind: "request_close", priority: "discrete" });
    },
    contextMenu(node: number, x: number, y: number) {
      this.post({ node, kind: "context_menu", x, y, priority: "discrete" });
    },
  };
}

/** IDs of created Raw text nodes holding `text`. */
function rawId(batches: (Batch | undefined)[], text: string): number {
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (op.op === "create" && "raw" in op.kind && op.kind.raw === text)
        return op.id;
  throw new Error(`no raw text ${text}`);
}

/**
 * NSMenu's shadow as a real one measured on screen (POPUP-SHADOW): black at 20 % with a
 * 16 pt blur, 10 pt down, in Light and Dark alike.
 */
const MENU_SHADOW = {
  color: [0, 0, 0, 51],
  offset_x: 0,
  offset_y: 10,
  blur: 16,
};

const fileMenu: MenuSpec = {
  accessibilityLabel: "File",
  items: [{ title: "New" }, "separator", { title: "Close", disabled: true }],
};

test("opening sends one batch with the layer's creates and its root append", () => {
  const runtime = realm();
  runtime.page({ ...fileMenu, visible: false });
  expect(runtime.batches).toHaveLength(1);
  expect(created(runtime.batches).filter((node) => node.props.layer)).toEqual(
    [],
  );
  runtime.page({ ...fileMenu, visible: true });
  expect(runtime.batches).toHaveLength(2);
  const opening = runtime.batches[1];
  const layer = onlyLayer(opening);
  const ops = opening?.ops ?? [];
  // Nothing but the layer subtree: its creates, inner appends and the root append last.
  expect(ops.every((op) => op.op === "create" || op.op === "append")).toBe(
    true,
  );
  expect(ops.at(-1)).toEqual({ op: "append", parent: 0, child: layer.id });
  expect(
    ops.filter((op) => op.op === "append" && op.parent === 0),
  ).toHaveLength(1);
  const pressable = withRole(runtime.batches, "button")[0];
  if (!pressable) throw new Error("missing trigger");
  expect(layer.props).toEqual({
    style: {
      padding: [4, 4, 4, 4],
      min_width: { points: 160 },
      background: [255, 255, 255, 255, 55, 55, 55, 255],
      border_width: 1,
      border_color: [198, 198, 200, 255, 87, 87, 87, 255],
      border_radius: 6,
      shadow: MENU_SHADOW,
    },
    focusable: true,
    accessibility: { label: "File" },
    layer: {
      popover: {
        anchor: { node: parentOf(runtime.batches, pressable.id) },
        side: "bottom",
        align: "start",
        offset: 0,
        match_width: false,
        navigation: "menu",
      },
    },
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.warnings).toEqual([]);
});

test("an open menu casts NSMenu's shadow from its box alone, the same in both appearances", () => {
  for (const scheme of ["light", "dark", null] as const) {
    const runtime = realm(script, scheme);
    runtime.page({
      accessibilityLabel: "Long",
      visible: true,
      items: Array.from({ length: 200 }, (_, index) => ({
        title: `Item ${index}`,
      })),
    });
    // One shadow per open menu, never one per row: a frame paints it once.
    const shadowed = created(runtime.batches).filter(
      (node) => node.props.style?.shadow,
    );
    expect(shadowed.map((node) => node.id)).toEqual([
      onlyLayer(runtime.batches[0]).id,
    ]);
    // A plain colour, so native draws it unchanged when the appearance turns.
    expect(onlyLayer(runtime.batches[0]).props.style?.shadow).toEqual(
      MENU_SHADOW,
    );
    expect(runtime.errors).toEqual([]);
  }
});

test("a menu style drops the default shadow or changes one of its keys", () => {
  const without = realm();
  without.page({ ...fileMenu, visible: true, style: { shadowOpacity: 0 } });
  expect(onlyLayer(without.batches[0]).props.style?.shadow).toBeUndefined();
  const softer = realm();
  softer.page({ ...fileMenu, visible: true, style: { shadowRadius: 4 } });
  expect(onlyLayer(softer.batches[0]).props.style?.shadow).toEqual({
    ...MENU_SHADOW,
    blur: 4,
  });
  expect([...without.errors, ...softer.errors]).toEqual([]);
});

test("closing removes and destroys the layer in one batch", () => {
  const runtime = realm();
  runtime.page({ ...fileMenu, visible: true });
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page({ ...fileMenu, visible: false });
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ]);
});

test("the anchor is the anchor View whatever order the layer and it were created in", () => {
  // Open on the first render: React places the portal's layer before the page.
  const first = realm();
  first.page({ ...fileMenu, visible: true });
  const early = onlyLayer(first.batches[0]);
  const trigger = withRole(first.batches, "button")[0];
  if (!trigger) throw new Error("missing trigger");
  const wrapper = parentOf(first.batches, trigger.id);
  expect(anchorNode(early.props)).toBe(wrapper);
  expect(early.id).toBeLessThan(wrapper);

  // Opened later: the anchor View already exists.
  const later = realm();
  later.page({ ...fileMenu, visible: false });
  later.page({ ...fileMenu, visible: true });
  const opened = onlyLayer(later.batches[1]);
  const laterTrigger = withRole(later.batches, "button")[0];
  if (!laterTrigger) throw new Error("missing trigger");
  const laterWrapper = parentOf(later.batches, laterTrigger.id);
  expect(anchorNode(opened.props)).toBe(laterWrapper);
  expect(opened.id).toBeGreaterThan(laterWrapper);

  // The internal API: the trigger itself is the anchor, before or after the menu.
  for (const menuFirst of [false, true]) {
    const own = realm();
    own.own({ ...fileMenu, visible: true }, "Pick", menuFirst);
    const layer = onlyLayer(own.batches[0]);
    const [pressable] = withRole(own.batches, "button");
    expect(anchorNode(layer.props)).toBe(pressable?.id);
  }
  expect(first.errors).toEqual([]);
});

test("an unmounted anchor resolves to its old ID and a new anchor rebinds the layer", () => {
  const runtime = realm();
  const spec = { ...fileMenu, visible: true };
  runtime.own(spec, "Pick");
  const layer = onlyLayer(runtime.batches[0]);
  const old = anchorNode(layer.props);
  // The anchor goes; the menu stays mounted one more commit and is not patched.
  runtime.own(spec, null);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "remove", parent: parentOf(runtime.batches, old), child: old },
    { op: "destroy", id: old },
  ]);
  // A new trigger carrying the token is the anchor from the commit that creates it.
  runtime.own(spec, "Again");
  const third = runtime.batches[2]?.ops ?? [];
  const [created3] = created([runtime.batches[2]]);
  expect(third.at(-1)).toEqual({
    op: "patch",
    id: layer.id,
    props: {
      layer: {
        set: {
          popover: {
            anchor: { node: created3?.id },
            side: "bottom",
            align: "start",
            offset: 0,
            match_width: false,
            navigation: "menu",
          },
        },
      },
    },
  });
  // A menu opened in the commit that destroys its anchor names the destroyed ID.
  const late = realm();
  late.own({ ...spec, visible: false }, "Pick");
  const [trigger] = withRole(late.batches, "button");
  late.own(spec, null);
  expect(anchorNode(onlyLayer(late.batches[1]).props)).toBe(trigger?.id);
  expect(late.batches[1]?.ops).toContainEqual({
    op: "destroy",
    id: trigger?.id,
  });
  expect(runtime.errors).toEqual([]);
});

test("an equal re-render sends nothing; a changed declaration patches the resolved layer", () => {
  const runtime = realm();
  const spec = { ...fileMenu, visible: true, onRequestClose: () => {} };
  runtime.page(spec);
  const layer = onlyLayer(runtime.batches[0]);
  const anchor = anchorNode(layer.props);
  runtime.page({ ...spec, onRequestClose: () => {} });
  expect(runtime.batches).toHaveLength(1);
  runtime.page({
    ...spec,
    placement: "top-end",
    offset: 4,
    matchAnchorWidth: true,
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: {
        layer: {
          set: {
            popover: {
              anchor: { node: anchor },
              side: "top",
              align: "end",
              offset: 4,
              match_width: true,
              navigation: "menu",
            },
          },
        },
      },
    },
  ]);
  // A point anchor patches the same layer, and back to the element anchor again.
  runtime.page({ ...spec, point: { x: 10.5, y: -3 } });
  expect(runtime.batches[2]?.ops).toContainEqual({
    op: "patch",
    id: layer.id,
    props: {
      layer: {
        set: {
          popover: {
            anchor: { point: [10.5, -3] },
            side: "bottom",
            align: "start",
            offset: 0,
            match_width: false,
            navigation: "menu",
          },
        },
      },
    },
  });
  runtime.page(spec);
  const back = runtime.batches[3]?.ops ?? [];
  const patch = back.find((op) => op.op === "patch" && op.id === layer.id);
  if (patch?.op !== "patch") throw new Error("missing layer patch");
  const set = patch.props.layer;
  if (!set || set === "keep" || set === "reset")
    throw new Error("expected a layer set");
  const wrapper = created([runtime.batches[3]]).find((node) =>
    back.some(
      (op) => op.op === "append" && op.parent === node.id && op.child !== 0,
    ),
  );
  expect(anchorNode({ layer: set.set })).toBe(wrapper?.id);
  expect(runtime.errors).toEqual([]);
});

test("changing only initialFocus patches a mounted token-anchored menu", () => {
  const runtime = realm();
  const spec = { ...fileMenu, visible: true };
  runtime.own(spec, "Pick");
  const layer = onlyLayer(runtime.batches[0]);
  const anchor = anchorNode(layer.props);
  for (const initialFocus of ["checked", "first", "checked"] as const) {
    const batchCount = runtime.batches.length;
    runtime.own({ ...spec, initialFocus }, "Pick");
    expect(runtime.batches).toHaveLength(batchCount + 1);
    expect(runtime.batches.at(-1)?.ops).toEqual([
      {
        op: "patch",
        id: layer.id,
        props: {
          layer: {
            set: {
              popover: {
                anchor: { node: anchor },
                side: "bottom",
                align: "start",
                offset: 0,
                match_width: false,
                navigation: "menu",
                initial_focus: initialFocus,
              },
            },
          },
        },
      },
    ]);
    runtime.own({ ...spec, initialFocus }, "Pick");
    expect(runtime.batches).toHaveLength(batchCount + 1);
  }
  runtime.own(spec, "Pick");
  expect(runtime.batches).toHaveLength(5);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: { layer: { set: layer.props.layer } },
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("absent and first initialFocus are equal on a token-anchored menu", () => {
  const runtime = realm();
  const spec = { ...fileMenu, visible: true };
  runtime.own(spec, "Pick");
  runtime.own({ ...spec, initialFocus: "first" }, "Pick");
  runtime.own(spec, "Pick");
  runtime.own(spec, "Pick");
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("a context menu at a point mounts only the layer", () => {
  const runtime = realm();
  runtime.page({ ...fileMenu, visible: true, point: { x: 120.5, y: 44 } });
  const layer = onlyLayer(runtime.batches[0]);
  expect(layer.props.layer).toEqual({
    popover: {
      anchor: { point: [120.5, 44] },
      side: "bottom",
      align: "start",
      offset: 0,
      match_width: false,
      navigation: "menu",
    },
  });
  expect(withRole(runtime.batches, "button")).toEqual([]);
});

test("pressing an enabled item calls its onPress, then the menu's onRequestClose", () => {
  const runtime = realm();
  const calls: string[] = [];
  let visible = true;
  const spec = (): MenuSpec => ({
    ...fileMenu,
    visible,
    onRequestClose: () => {
      calls.push("close");
      visible = false;
      runtime.page(spec());
    },
    items: [
      { title: "New", onPress: () => calls.push("new") },
      { title: "Bare" },
    ],
  });
  runtime.page(spec());
  const layer = onlyLayer(runtime.batches[0]);
  const [newItem, bare] = withRole(runtime.batches, "menuitem");
  if (!newItem || !bare) throw new Error("missing items");
  expect(newItem.props).toEqual({
    style: {
      direction: "row",
      align: "center",
      padding: [3, 12, 3, 0],
      border_radius: 4,
    },
    focus_style: { background: [213, 227, 251, 255, 0, 98, 204, 255] },
    focusable: true,
    accessibility: { role: "menuitem" },
    press: true,
  });
  runtime.press(newItem.id);
  expect(calls).toEqual(["new", "close"]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ]);
  // An item without onPress still closes the menu.
  visible = true;
  runtime.page(spec());
  const [, again] = withRole([runtime.batches[2]], "menuitem");
  if (!again) throw new Error("missing item");
  runtime.press(again.id);
  expect(calls).toEqual(["new", "close", "close"]);
  // request_close on the layer reaches onRequestClose.
  visible = true;
  runtime.page(spec());
  runtime.requestClose(onlyLayer(runtime.batches[4]).id);
  expect(calls).toEqual(["new", "close", "close", "close"]);
  expect(runtime.errors).toEqual([]);
});

test("a disabled item is neither focusable nor pressable", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.page({
    ...fileMenu,
    visible: true,
    onRequestClose: () => calls.push("close"),
    items: [{ title: "Close", disabled: true, onPress: () => calls.push("x") }],
  });
  const [item] = withRole(runtime.batches, "menuitem");
  if (!item) throw new Error("missing item");
  expect(item.props.focusable).toBeUndefined();
  expect(item.props.press).toBeUndefined();
  expect(item.props.focus_style).toBeUndefined();
  expect(item.props.accessibility).toEqual({
    role: "menuitem",
    state: { disabled: true },
  });
  expect(item.props.style?.opacity).toBe(0.2917);
  runtime.press(item.id);
  expect(calls).toEqual([]);
});

test("checked and radio items declare their role and state; separators are role none", () => {
  const runtime = realm();
  runtime.page({
    ...fileMenu,
    visible: true,
    items: [
      { title: "Sidebar", checked: true },
      { title: "Toolbar", checked: false },
      "separator",
      { title: "Small", role: "menuitemradio" },
      { title: "Large", role: "menuitemradio", checked: true },
    ],
  });
  const roles = (role: string) =>
    withRole(runtime.batches, role).map((node) => node.props.accessibility);
  expect(roles("menuitemcheckbox")).toEqual([
    { role: "menuitemcheckbox", state: { checked: true } },
    { role: "menuitemcheckbox", state: { checked: false } },
  ]);
  expect(roles("menuitemradio")).toEqual([
    { role: "menuitemradio", state: { checked: false } },
    { role: "menuitemradio", state: { checked: true } },
  ]);
  const [separator] = withRole(runtime.batches, "none");
  expect(separator?.props).toEqual({
    style: {
      margin: [4, 0, 4, 0],
      height: { points: 1 },
      background: [198, 198, 200, 255, 83, 83, 83, 255],
    },
    accessibility: { role: "none" },
  });
  // The check mark is decoration hidden from assistive technology.
  const mark = rawId(runtime.batches, "✓");
  expect(runtime.batches[0]?.ops).toContainEqual({
    op: "append",
    parent: expect.any(Number),
    child: mark,
  });
  expect(
    created(runtime.batches).filter(
      (node) => node.props.accessibility?.hidden === true,
    ),
  ).toHaveLength(4);
});

test("onContextMenu sets and resets interest and passes pageX and pageY", () => {
  const runtime = realm();
  const events: unknown[] = [];
  const view = (event: unknown) => events.push(["view", event]);
  const span = (event: unknown) => events.push(["span", event]);
  const pressable = (event: unknown) => events.push(["pressable", event]);
  runtime.context({ view, span, pressable });
  const interested = created(runtime.batches).filter(
    (node) => node.props.context_menu === true,
  );
  expect(interested).toHaveLength(3);
  const [outer, inner, button] = interested;
  if (!outer || !inner || !button) throw new Error("missing targets");
  expect(button.props.accessibility).toEqual({ role: "button" });
  runtime.contextMenu(outer.id, 120.5, 44);
  runtime.contextMenu(inner.id, 1, 2);
  runtime.contextMenu(button.id, -3, 0);
  expect(events).toEqual([
    ["view", { nativeEvent: { pageX: 120.5, pageY: 44 } }],
    ["span", { nativeEvent: { pageX: 1, pageY: 2 } }],
    ["pressable", { nativeEvent: { pageX: -3, pageY: 0 } }],
  ]);
  // A new handler is not a change; removing one resets the interest.
  runtime.context({ view: () => events.push("new"), pressable });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: inner.id, props: { context_menu: "reset" } },
  ]);
  runtime.contextMenu(outer.id, 0, 0);
  runtime.contextMenu(inner.id, 0, 0);
  expect(events.at(-1)).toBe("new");
  expect(events).toHaveLength(4);
  runtime.context({ view, span });
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: inner.id, props: { context_menu: { set: true } } },
    { op: "patch", id: button.id, props: { context_menu: "reset" } },
  ]);
  expect(runtime.errors).toEqual([]);
});

test("a context-menu event on a hidden target is dropped", () => {
  const runtime = realm();
  const events: unknown[] = [];
  runtime.host("View", {
    hidden: true,
    onContextMenu: (event: unknown) => events.push(event),
  });
  const [target] = created(runtime.batches);
  if (!target) throw new Error("missing target");
  runtime.contextMenu(target.id, 1, 1);
  expect(events).toEqual([]);
});

test("onContextMenu on a leaf kind fails in JS before native sees it", () => {
  for (const type of ["TextInput", "Image", "ActivityIndicator", "Slider"]) {
    const runtime = realm();
    runtime.host(type, {
      onContextMenu: () => {},
      ...(type === "Image" ? { source: { bundle: "a.png" } } : {}),
    });
    expect(runtime.batches).toEqual([]);
    expect(String(runtime.errors[0]?.[1])).toContain(
      `TypeError: ${type} does not support onContextMenu`,
    );
  }
});

test("placement parses every side and alignment and rejects anything else", () => {
  const sides = ["top", "bottom", "left", "right"] as const;
  for (const side of sides) {
    expect(parsePlacement(side)).toEqual({ side, align: "center" });
    for (const align of ["start", "center", "end"] as const)
      expect(parsePlacement(`${side}-${align}`)).toEqual({ side, align });
  }
  // Untyped callers reach the parser at runtime.
  for (const placement of [
    "",
    "bottom-",
    "-start",
    "middle",
    "Bottom",
    "bottom-left",
    "top-start-end",
    "top start",
    7,
    null,
  ])
    expect(() => Reflect.apply(parsePlacement, undefined, [placement])).toThrow(
      /^Menu placement must be "<side>" or "<side>-<align>"/,
    );
});

test("invalid placement, offset or point throw during render, before any batch", () => {
  const cases: [MenuSpec, RegExp][] = [
    [{ placement: "below" }, /Menu placement must be/],
    [{ offset: -1 }, /Menu offset must be a number from 0 to 2\^24: -1/],
    [{ offset: Number.NaN }, /Menu offset must be/],
    [{ offset: 2 ** 24 + 1 }, /Menu offset must be/],
    [{ point: { x: Infinity, y: 0 } }, /Menu anchor x must be/],
    [{ point: { x: 0, y: -(2 ** 24) - 1 } }, /Menu anchor y must be/],
  ];
  for (const [spec, message] of cases) {
    // Validation does not wait for the menu to open.
    for (const visible of [true, false]) {
      const runtime = realm();
      runtime.page({ ...fileMenu, ...spec, visible });
      expect(runtime.batches).toEqual([]);
      expect(String(runtime.errors[0]?.[1])).toMatch(message);
    }
  }
  const edge = realm();
  edge.page({
    ...fileMenu,
    visible: true,
    offset: 2 ** 24,
    point: { x: -(2 ** 24), y: 2 ** 24 },
  });
  expect(edge.errors).toEqual([]);
});

test("Menu.Item outside a Menu fails", () => {
  const runtime = realm();
  runtime.item({ title: "Lost" });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toContain(
    "TypeError: Menu.Item must be rendered inside a Menu",
  );
});

test("an unlabelled menu warns in development only", async () => {
  const runtime = realm();
  runtime.page({ items: [], visible: true });
  expect(runtime.warnings).toEqual([
    ["Menu: set accessibilityLabel so assistive technology can name the menu"],
  ]);
  const production = realm(
    await compile(source, { production: true, minify: true }),
  );
  production.page({ items: [], visible: true });
  expect(production.warnings).toEqual([]);
  expect(onlyLayer(production.batches[0]).props.layer).toBeDefined();
});

function hostConfig() {
  const host: Host = {
    startup: {
      environment: startupEnvironment(),
      version: PROTOCOL_VERSION,
      roots: [0],
      fonts: [],
    },
    acknowledge() {},
    caught() {},
    commit() {},
    listen() {},
  };
  const emitter = createEmitter(
    host,
    (error) => {
      throw error;
    },
    () => false,
  );
  return { config: createHostConfig(emitter, { current: 0 }), emitter };
}
const container: RootNode = { type: "Root", id: 0, first: null, last: null };

test("the Popover host type needs the root context and a popover declaration", () => {
  const { config } = hostConfig();
  const token: AnchorToken = { target: null };
  const props = { layer: { popover: { anchor: token } } };
  expect(() =>
    config.createInstance("Popover", props, container, "View"),
  ).toThrow(
    /^Popover must be a direct child of a root; render a Menu instead$/,
  );
  expect(() =>
    config.createInstance(
      "Popover",
      { layer: { modal: {} } },
      container,
      "Root",
    ),
  ).toThrow(/^Popover needs a popover declaration$/);
  expect(config.getChildHostContext("Root", "Popover")).toBe("Menu");
  expect(() => config.createTextInstance("text", container, "Menu")).toThrow(
    /^Menu cannot contain raw text/,
  );
});

test("a token that names no created element is an internal invariant failure", () => {
  const { config, emitter } = hostConfig();
  const token: AnchorToken = { target: null };
  const layer = config.createInstance(
    "Popover",
    { layer: { popover: { anchor: token } }, accessibilityLabel: "Menu" },
    container,
    "Root",
  );
  emitter.place(container, layer);
  expect(() => emitter.flush()).toThrow(
    /^Dekto internal invariant: popover anchor token names no created host element$/,
  );
});

function scenario(
  name: string,
  run: (runtime: ReturnType<typeof realm>) => void,
) {
  test(`golden ${name}`, () => {
    const runtime = realm();
    run(runtime);
    expect(runtime.errors).toEqual([]);
    expectGolden(name, runtime.batches);
  });
}

scenario("menu-open-choose", (runtime) => {
  let visible = false;
  const chosen: string[] = [];
  const spec = (): MenuSpec => ({
    visible,
    accessibilityLabel: "File",
    placement: "bottom-start",
    offset: 4,
    onRequestClose: () => {
      visible = false;
      runtime.page(spec());
    },
    items: [
      { title: "New", onPress: () => chosen.push("new") },
      { title: "Sidebar", checked: true },
      "separator",
      { title: "Close", disabled: true },
    ],
  });
  runtime.page(spec());
  visible = true;
  runtime.page(spec());
  const [item] = withRole([runtime.batches[1]], "menuitem");
  if (!item) throw new Error("missing item");
  runtime.press(item.id);
  expect(chosen).toEqual(["new"]);
  expect(runtime.batches).toHaveLength(3);
});

scenario("menu-anchor-rebind", (runtime) => {
  const spec = { accessibilityLabel: "Pick", visible: true };
  runtime.own(spec, "Pick", true);
  runtime.own(spec, null, true);
  runtime.own(spec, "Again", true);
  runtime.own({ ...spec, visible: false }, "Again", true);
  expect(runtime.batches).toHaveLength(4);
});

scenario("context-menu", (runtime) => {
  const handler = () => {};
  runtime.context({ view: handler, span: handler });
  runtime.context({ view: handler, pressable: handler });
  runtime.page({ ...fileMenu, visible: true, point: { x: 120.5, y: 44 } });
  runtime.page(null);
  expect(runtime.batches).toHaveLength(4);
});

/** Every node's props after replaying `batches`' creates and patches. */
function replayed(batches: (Batch | undefined)[]): Map<number, Props> {
  const nodes = new Map<number, Props>();
  for (const node of created(batches)) nodes.set(node.id, node.props);
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "patch") continue;
      const props: Record<string, unknown> = { ...nodes.get(op.id) };
      for (const [key, change] of Object.entries(op.props)) {
        if (change === "keep") continue;
        if (change === "reset") delete props[key];
        else props[key] = (change as { set: unknown }).set;
      }
      nodes.set(op.id, props as Props);
    }
  return nodes;
}

/** Text ID that holds the raw `text`, as its parent. */
function textOf(batches: (Batch | undefined)[], text: string): number {
  return parentOf(batches, rawId(batches, text));
}

/** What an open default menu paints in `scheme`, by part, after replaying `batches`. */
function menuLook(
  batches: (Batch | undefined)[],
  scheme: "light" | "dark" | null,
) {
  const nodes = replayed(batches);
  const props = (id: number | undefined) =>
    id === undefined ? undefined : drawnIn(nodes.get(id), scheme);
  const layers = created(batches).filter((node) => node.props.layer);
  const layer = layers.at(-1)?.id;
  const items = [
    ...withRole(batches, "menuitemcheckbox"),
    ...withRole(batches, "menuitem"),
  ].filter((item) => props(item.id)?.focusable);
  return {
    panel: props(layer)?.style,
    title: props(textOf(batches, "Sidebar"))?.style?.color,
    mark: props(textOf(batches, "✓"))?.style?.color,
    disabled: props(textOf(batches, "Export"))?.style?.color,
    highlights: items.map((item) => props(item.id)?.focus_style),
    separator: props(withRole(batches, "none")[0]?.id)?.style?.background,
  };
}

const lookMenu: MenuSpec = {
  visible: true,
  accessibilityLabel: "View",
  items: [
    { title: "Sidebar", checked: true },
    { title: "Inspector" },
    "separator",
    { title: "Export", disabled: true },
  ],
};

const PANEL = {
  padding: [4, 4, 4, 4],
  min_width: { points: 160 },
  border_width: 1,
  border_radius: 6,
  shadow: MENU_SHADOW,
};

const LIGHT_MENU = {
  panel: {
    ...PANEL,
    background: [255, 255, 255, 255],
    border_color: [198, 198, 200, 255],
  },
  title: [0, 0, 0, 255],
  mark: [0, 0, 0, 255],
  disabled: [0, 0, 0, 255],
  highlights: [
    { background: [213, 227, 251, 255] },
    { background: [213, 227, 251, 255] },
  ],
  separator: [198, 198, 200, 255],
};

// A real NSMenu in Dark over the 30 window on macOS 27.2 (POPUP-DARK): panel 55 and
// separators 83. The 1 pt rim of 87 is desk-1's (macOS 26.5). The highlight is the
// 27.2 accent #007AFF darkened in its own hue until labelColor (white at 216), which
// text and marks keep, reads 4.5:1 on it with a margin.
const DARK_MENU = {
  panel: {
    ...PANEL,
    background: [55, 55, 55, 255],
    border_color: [87, 87, 87, 255],
  },
  title: [255, 255, 255, 216],
  mark: [255, 255, 255, 216],
  disabled: [255, 255, 255, 216],
  highlights: [
    { background: [0, 98, 204, 255] },
    { background: [0, 98, 204, 255] },
  ],
  separator: [83, 83, 83, 255],
};

/** `values` as one colour; fails unless there are four. */
function rgba(values: readonly number[]): Rgba {
  expect(values).toHaveLength(4);
  const [red = 0, green = 0, blue = 0, alpha = 0] = values;
  return [red, green, blue, alpha];
}

test("the Dark menu's ink reads at least 4.5:1 on its panel and on its highlight", () => {
  const ink = rgba(DARK_MENU.title);
  const panel = rgba(DARK_MENU.panel.background);
  expect(contrast(over(ink, panel), panel)).toBeGreaterThanOrEqual(4.5);
  for (const highlight of DARK_MENU.highlights) {
    const background = rgba(highlight.background);
    expect(contrast(over(ink, background), background)).toBeGreaterThanOrEqual(
      4.5,
    );
    // AppKit's own #007AFF holds only 3.29:1 under this ink (its row text turns white).
    expect(contrast(over(ink, background), background)).toBeCloseTo(4.61, 2);
    // The highlight stands out from the panel more than the 26.5 one did on 55 (1.72:1).
    expect(contrast(background, panel)).toBeGreaterThan(2);
  }
  // The default menu sends exactly these colours.
  const runtime = realm(script, "dark");
  runtime.page(lookMenu);
  expect(menuLook(runtime.batches, "dark")).toEqual(DARK_MENU);
});

test.each([
  ["light", LIGHT_MENU],
  [null, LIGHT_MENU],
  ["dark", DARK_MENU],
] as const)("the default menu follows the %s appearance", (scheme, look) => {
  const runtime = realm(script, scheme);
  runtime.page(lookMenu);
  expect(runtime.batches).toHaveLength(1);
  expect(menuLook(runtime.batches, scheme)).toEqual(look);
  expect(runtime.errors).toEqual([]);
});

test("a live flip of an open or a closed menu sends nothing: one batch holds both looks", () => {
  const runtime = realm(script, "light");
  runtime.page(lookMenu);
  expect(menuLook(runtime.batches, "light")).toEqual(LIGHT_MENU);
  expect(menuLook(runtime.batches, "dark")).toEqual(DARK_MENU);
  runtime.flip("dark");
  runtime.flip("light");
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.listensToEnvironment()).toBe(false);
  // A menu opened in Dark sends what it sends in Light.
  const dark = realm(script, "dark");
  dark.page(lookMenu);
  expect(dark.batches).toEqual(runtime.batches);
  const closed = realm(script, "light");
  closed.page({ ...lookMenu, visible: false });
  closed.flip("dark");
  expect(closed.batches).toHaveLength(1);
  closed.page(lookMenu);
  expect(menuLook(closed.batches, "dark")).toEqual(DARK_MENU);
  expect(runtime.errors).toEqual([]);
});

test("app colours win over the Dark menu", () => {
  const runtime = realm(script, "dark");
  runtime.page({
    visible: true,
    accessibilityLabel: "Own",
    style: { backgroundColor: "#fafafa", borderColor: "#123456" },
    items: [
      {
        title: "Own",
        style: { backgroundColor: "#eeeeee" },
        titleStyle: { color: "#202020" },
      },
      { separator: { backgroundColor: "#cccccc" } },
    ],
  });
  const nodes = replayed(runtime.batches);
  const layer = onlyLayer(runtime.batches[0]);
  expect(layer.props.style).toMatchObject({
    background: [250, 250, 250, 255],
    border_color: [18, 52, 86, 255],
  });
  const [item] = withRole(runtime.batches, "menuitem");
  expect(item?.props.style?.background).toEqual([238, 238, 238, 255]);
  expect(nodes.get(textOf(runtime.batches, "Own"))?.style?.color).toEqual([
    32, 32, 32, 255,
  ]);
  expect(withRole(runtime.batches, "none")[0]?.props.style?.background).toEqual(
    [204, 204, 204, 255],
  );
});

// An app that paints its own light menu in Dark gives dark ink, which reads about
// 2.6:1 on the default Dark highlight; only a menu-level colour can change the fill
// native focus shows, because no item style reaches the focus overlay.
test.each(["light", "dark"] as const)(
  "highlightColor replaces the %s highlight on every enabled item, and an open menu repaints when it changes",
  (scheme) => {
    const runtime = realm(script, scheme);
    runtime.page({ ...lookMenu, highlightColor: "#cfe0ff" });
    expect(menuLook(runtime.batches, scheme).highlights).toEqual([
      { background: [207, 224, 255, 255] },
      { background: [207, 224, 255, 255] },
    ]);
    // Everything else keeps the appearance's default look.
    const look = scheme === "dark" ? DARK_MENU : LIGHT_MENU;
    expect({ ...menuLook(runtime.batches, scheme), highlights: [] }).toEqual({
      ...look,
      highlights: [],
    });
    runtime.page({ ...lookMenu, highlightColor: "rgb(10, 20, 30)" });
    expect(runtime.batches).toHaveLength(2);
    expect(runtime.batches[1]?.ops.every((op) => op.op === "patch")).toBe(true);
    expect(menuLook(runtime.batches, scheme).highlights).toEqual([
      { background: [10, 20, 30, 255] },
      { background: [10, 20, 30, 255] },
    ]);
    // Removing it restores the default highlight.
    runtime.page(lookMenu);
    expect(menuLook(runtime.batches, scheme)).toEqual(look);
    expect(runtime.errors).toEqual([]);
  },
);

test("highlightColor survives a live flip and an invalid one fails before any batch", () => {
  const runtime = realm(script, "light");
  runtime.page({ ...lookMenu, highlightColor: "#cfe0ff" });
  runtime.flip("dark");
  expect(runtime.batches).toHaveLength(1);
  expect(menuLook(runtime.batches, "dark")).toEqual({
    ...DARK_MENU,
    highlights: [
      { background: [207, 224, 255, 255] },
      { background: [207, 224, 255, 255] },
    ],
  });
  // Named colours need hex, as everywhere else; the open menu fails before any batch.
  const invalid = realm(script, "dark");
  invalid.page({ ...lookMenu, highlightColor: "blue" });
  expect(invalid.batches).toEqual([]);
  expect(String(invalid.errors[0]?.[1])).toMatch(
    /focusStyle\.backgroundColor: invalid value blue/,
  );
});

test("plain text as a Menu.Item's children is its title", () => {
  const opened = (item: ItemSpec) => {
    const runtime = realm();
    runtime.page({ visible: true, items: [item] });
    expect(runtime.errors).toEqual([]);
    return runtime.batches;
  };
  for (const extra of [
    {},
    { disabled: true },
    { checked: true, titleStyle: { fontWeight: "bold" } },
  ])
    expect(opened({ children: "Rename", ...extra })).toEqual(
      opened({ title: "Rename", ...extra }),
    );
  // `Rename {count}` is two children, which a View refuses unless one Text holds them.
  expect(JSON.stringify(opened({ children: ["Rename ", 2] }))).toContain(
    "Rename ",
  );
});
