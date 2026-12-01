import { expect, test } from "vitest";
import { created } from "./batch-styles.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op, Props } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// The » menu as Toolbar mounts it from native's `toolbar_overflow`: rows in child order,
// a press that runs the item's onPress and closes in one batch, and rows that follow
// their items while open. Native decides what hides; these tests post the event.
const source = `import React from 'react';
import {createRoot, Toolbar, ToolbarItem, ToolbarSpacer, Text} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
const presses = {count: 0, share: 0, star: 0};
let change;
function App() {
  const [state, set] = React.useState({count: 0, step: 1, pinned: false, star: true, starLabel: 'Star', shareDisabled: true, shown: 'visible'});
  change = set;
  return h(React.Fragment, null, h(React.Activity, {mode: state.shown}, h(Toolbar, {accessibilityLabel: 'Editor'},
    h(Text, null, 'Presses: ' + state.count),
    h(ToolbarSpacer, {flexible: true}),
    h(ToolbarItem, {label: 'Count', accessibilityLabel: 'Count a press', onPress: () => { presses.count += state.step; set((s) => ({...s, count: s.count + 1})); }}),
    h(ToolbarItem, {label: 'Pin', selected: state.pinned, onPress: () => set((s) => ({...s, pinned: !s.pinned}))}),
    h(ToolbarItem, {label: 'Share', disabled: state.shareDisabled, onPress: () => { presses.share++; }}),
    state.star && h(ToolbarItem, {label: state.starLabel, icon: {bundle: 'star.png'}, visibilityPriority: 'low', onPress: () => { presses.star++; }}),
  )), state.other && h(Toolbar, {accessibilityLabel: 'Other', overflowLabel: 'Other tools'}, h(ToolbarItem, {label: 'Elsewhere', onPress() {}})));
}
root.render(h(App));
globalThis.api = {presses, update(patch) { change((s) => ({...s, ...patch})); }};`;
const script = await compile(source);

interface Api {
  presses: { count: number; share: number; star: number };
  update(patch: Record<string, unknown>): void;
}

function realm() {
  const realm = createRealm(script, { environmentService: true });
  realm.drain();
  const api = realm.globals.api as Api;
  const ops = () => realm.batches.flatMap((batch) => batch.ops);
  /** Every live node's latest props: its create, then each patch's `set` fields. */
  const props = () => {
    const found = new Map<number, Props>();
    for (const node of created(realm.batches)) found.set(node.id, node.props);
    for (const op of ops()) {
      if (op.op === "destroy") found.delete(op.id);
      if (op.op !== "patch") continue;
      const current = found.get(op.id);
      if (!current) continue;
      const next: Record<string, unknown> = { ...current };
      for (const [key, value] of Object.entries(op.props))
        if (value === "reset") delete next[key];
        else if (typeof value === "object" && value && "set" in value)
          next[key] = value.set;
      found.set(op.id, next);
    }
    return found;
  };
  const labelled = (label: string, role?: string) => {
    const [found, ...rest] = [...props()].filter(
      ([, declared]) =>
        declared.accessibility?.label === label &&
        (role === undefined || declared.accessibility.role === role),
    );
    if (!found || rest.length) throw new Error(`expected one node: ${label}`);
    return found[0];
  };
  const children = (parent: number) => {
    const found: number[] = [];
    for (const op of ops()) {
      if (op.op === "append" && op.parent === parent) found.push(op.child);
      if (op.op === "insert" && op.parent === parent)
        found.splice(found.indexOf(op.before), 0, op.child);
      if (op.op === "remove" && op.parent === parent)
        found.splice(found.indexOf(op.child), 1);
    }
    return found;
  };
  /** The open menu's popover node, if one is mounted. */
  const menu = () =>
    [...props()].find(([, declared]) => declared.layer)?.[0] ?? null;
  /** The open menu's rows: each row's role, label and state, in order. */
  const rows = () => {
    const layer = menu();
    if (layer === null) return null;
    const live = props();
    return children(layer).map((row) => {
      const declared = live.get(row);
      return {
        id: row,
        role: declared?.accessibility?.role,
        label: declared?.accessibility?.label,
        state: declared?.accessibility?.state,
        press: declared?.press === true,
      };
    });
  };
  return {
    realm,
    api,
    batches: realm.batches,
    errors: realm.errors,
    props,
    labelled,
    children,
    menu,
    rows,
    button: () => labelled("more toolbar items", "button"),
    overflow(items: number[], node = labelled("more toolbar items", "button")) {
      realm.event({
        node,
        kind: "toolbar_overflow",
        items,
        priority: "discrete",
      });
    },
    press(node: number) {
      realm.event({ node, kind: "press", priority: "discrete" });
    },
    requestClose(node: number) {
      realm.event({ node, kind: "request_close", priority: "discrete" });
    },
    update(patch: Record<string, unknown>) {
      api.update(patch);
      realm.drain();
    },
  };
}

type Runtime = ReturnType<typeof realm>;

/** The items native would list once Pin, Share and the low-priority Star have left. */
function hidden(runtime: Runtime): number[] {
  return [
    runtime.labelled("Pin"),
    runtime.labelled("Share"),
    runtime.labelled("Star"),
  ];
}

function opsOf(batch: Batch | undefined): Op[] {
  return batch?.ops ?? [];
}

test("toolbar_overflow opens one menu of the hidden items in child order, in one batch", () => {
  const runtime = realm();
  const button = runtime.button();
  const before = runtime.batches.length;
  runtime.overflow(hidden(runtime));
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(before + 1);
  // The button declares its menu open in the same batch that mounts it.
  expect(runtime.props().get(button)?.accessibility?.state).toEqual({
    expanded: true,
  });
  const layer = runtime.menu();
  expect(runtime.props().get(layer ?? -1)?.layer).toMatchObject({
    popover: { anchor: { node: button }, side: "bottom", align: "start" },
  });
  expect(runtime.props().get(layer ?? -1)?.accessibility?.label).toBe(
    "more toolbar items",
  );
  // A toggle shows no checkmark (NSToolbar's menu form draws none); a disabled item's
  // row is disabled; the accessibility label is the item's.
  expect(runtime.rows()?.map(({ id: _, ...row }) => row)).toEqual([
    { role: "menuitem", label: "Pin", state: undefined, press: true },
    {
      role: "menuitem",
      label: "Share",
      state: { disabled: true },
      press: false,
    },
    { role: "menuitem", label: "Star", state: undefined, press: true },
  ]);
  expect(JSON.stringify(runtime.batches.at(-1))).not.toContain("✓");
});

test("toolbar overflow menu golden: open, then choose a row", () => {
  const runtime = realm();
  runtime.overflow(hidden(runtime));
  const star = runtime.rows()?.[2]?.id ?? -1;
  runtime.press(star);
  expect(runtime.errors).toEqual([]);
  expect(runtime.api.presses.star).toBe(1);
  expectGolden("toolbar-overflow-menu", runtime.batches);
});

test("an icon item's row draws its image before the title", () => {
  const runtime = realm();
  runtime.overflow([runtime.labelled("Star")]);
  const [row] = runtime.rows() ?? [];
  const parts = runtime.children(row?.id ?? -1);
  // The checkmark column, then the 16 pt image, then the title.
  expect(parts).toHaveLength(3);
  const images = opsOf(runtime.batches.at(-1)).filter(
    (op): op is Extract<Op, { op: "create" }> =>
      op.op === "create" && "image" in op.kind,
  );
  expect(images.map((op) => op.id)).toEqual([parts[1]]);
  expect(images[0]?.kind).toMatchObject({
    image: {
      source: { value: { bundle: "star.png" } },
      accessibility: { hidden: true },
      style: { width: { points: 16 }, height: { points: 16 } },
    },
  });
});

test("choosing a row runs the item's current onPress once and closes the menu in one batch", () => {
  const runtime = realm();
  const button = runtime.button();
  runtime.overflow([runtime.labelled("Count a press")]);
  const [row] = runtime.rows() ?? [];
  expect(row?.label).toBe("Count a press");
  const before = runtime.batches.length;
  runtime.press(row?.id ?? -1);
  expect(runtime.api.presses.count).toBe(1);
  expect(runtime.batches).toHaveLength(before + 1);
  const ops = opsOf(runtime.batches.at(-1));
  expect(ops).toContainEqual(
    expect.objectContaining({ op: "text", text: "Presses: 1" }),
  );
  expect(runtime.menu()).toBeNull();
  expect(runtime.props().get(button)?.accessibility?.state).toEqual({
    expanded: false,
  });
  expect(runtime.errors).toEqual([]);
});

test("a row runs the onPress its item committed last, even when no row field changed", () => {
  const runtime = realm();
  runtime.overflow([runtime.labelled("Count a press")]);
  // The new handler changes what a press does but nothing the row shows.
  runtime.update({ step: 10 });
  runtime.press(runtime.rows()?.[0]?.id ?? -1);
  expect(runtime.api.presses.count).toBe(10);
  expect(runtime.errors).toEqual([]);
});

test("items hidden and shown again by an Activity still open the menu", () => {
  const runtime = realm();
  runtime.update({ shown: "hidden" });
  runtime.update({ shown: "visible" });
  runtime.overflow([runtime.labelled("Pin"), runtime.labelled("Star")]);
  expect(runtime.rows()?.map((row) => row.label)).toEqual(["Pin", "Star"]);
  expect(runtime.errors).toEqual([]);
});

test("a disabled row takes no press, and native's request_close closes the menu in one batch", () => {
  const runtime = realm();
  runtime.overflow(hidden(runtime));
  const share = runtime.rows()?.[1]?.id ?? -1;
  const before = runtime.batches.length;
  runtime.press(share);
  expect(runtime.api.presses.share).toBe(0);
  expect(runtime.batches).toHaveLength(before);
  runtime.requestClose(runtime.menu() ?? -1);
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.menu()).toBeNull();
  expect(runtime.errors).toEqual([]);
});

test("an item unmounted while the menu is open removes its row; the last one closes it", () => {
  const runtime = realm();
  runtime.overflow([runtime.labelled("Pin"), runtime.labelled("Star")]);
  const before = runtime.batches.length;
  runtime.update({ star: false });
  // The item's own removal, then the row's: the item tells its bar at commit, so the
  // row follows in a second batch of the same JS turn.
  expect(runtime.batches).toHaveLength(before + 2);
  expect(runtime.rows()?.map((row) => row.label)).toEqual(["Pin"]);
  // The row of an unmounted item is gone, not left for a press to reach.
  runtime.update({ star: true });
  expect(runtime.rows()?.map((row) => row.label)).toEqual(["Pin"]);
  runtime.update({ pinned: true });
  expect(runtime.rows()?.map((row) => row.label)).toEqual(["Pin"]);
  expect(runtime.errors).toEqual([]);
});

test("every row's item unmounted closes the menu", () => {
  const runtime = realm();
  const button = runtime.button();
  runtime.overflow([runtime.labelled("Star")]);
  runtime.update({ star: false });
  expect(runtime.menu()).toBeNull();
  expect(runtime.props().get(button)?.accessibility?.state).toEqual({
    expanded: false,
  });
  expect(runtime.errors).toEqual([]);
});

test("a row follows its item's label and disabled state while the menu is open", () => {
  const runtime = realm();
  runtime.overflow([runtime.labelled("Share"), runtime.labelled("Star")]);
  const before = runtime.batches.length;
  runtime.update({ shareDisabled: false, starLabel: "Favourite" });
  expect(runtime.batches).toHaveLength(before + 2);
  expect(runtime.rows()?.map(({ id: _, ...row }) => row)).toEqual([
    { role: "menuitem", label: "Share", state: undefined, press: true },
    { role: "menuitem", label: "Favourite", state: undefined, press: true },
  ]);
  runtime.press(runtime.rows()?.[0]?.id ?? -1);
  expect(runtime.api.presses.share).toBe(1);
  // A change no row shows (Pin's selection) costs the open menu nothing.
  runtime.overflow([runtime.labelled("Pin")]);
  const settled = runtime.batches.length;
  runtime.update({ pinned: true });
  expect(runtime.batches).toHaveLength(settled + 1);
  expect(runtime.errors).toEqual([]);
});

test("stale, foreign and non-item ids are ignored; with none left nothing opens", () => {
  const runtime = realm();
  const star = runtime.labelled("Star");
  runtime.update({ star: false, other: true });
  const bar = runtime.labelled("Editor");
  const [title] = runtime.children(bar);
  const pin = runtime.labelled("Pin");
  const [pinLabel] = runtime.children(pin);
  const before = runtime.batches.length;
  // A destroyed item, the title (a sibling with no row), a node inside an item, the
  // bar itself, another bar's item and an id nothing ever had.
  const foreign = [
    star,
    title ?? -1,
    pinLabel ?? -1,
    bar,
    runtime.labelled("Elsewhere"),
    99_999,
  ];
  runtime.overflow(foreign);
  expect(runtime.batches).toHaveLength(before);
  expect(runtime.menu()).toBeNull();
  runtime.overflow([...foreign, pin]);
  expect(runtime.rows()?.map((row) => row.label)).toEqual(["Pin"]);
  expect(runtime.errors).toEqual([]);
});

test("toolbar_overflow on a node without the » callback does nothing", () => {
  const runtime = realm();
  const before = runtime.batches.length;
  runtime.overflow([runtime.labelled("Pin")], runtime.labelled("Pin"));
  runtime.overflow([runtime.labelled("Pin")], runtime.labelled("Editor"));
  expect(runtime.batches).toHaveLength(before);
  expect(runtime.errors).toEqual([]);
});
