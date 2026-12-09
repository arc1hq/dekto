import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type {
  Batch,
  Op,
  StatusItemDeclaration,
  StatusMenuEntry,
} from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// The real reconciler and emitter run in a bare realm, so these tests see exactly the
// batches native would receive (each schema-checked); selections are posted directly.
const source = `import React, {StrictMode, startTransition} from 'react';
import {render, StatusItem, Text, useMenuBar, View, Window} from './src/index.ts';
import {dispatchServiceCallback} from './src/renderer.ts';
const h = React.createElement;
const log = [];
class Boundary extends React.Component {
  constructor(props) { super(props); this.state = {error: null}; }
  static getDerivedStateFromError(error) { return {error}; }
  componentDidCatch(error) { log.push(['caught', error.name, error.message]); }
  render() { return this.state.error ? null : this.props.children; }
}
function Bar({label}) {
  useMenuBar({appItems: [{label, onSelect: () => log.push(['bar', label])}]});
  return null;
}
const pending = new Promise(() => {});
function Suspend() { throw pending; }
const status = ({key, children, ...props}) =>
  children === undefined ? h(StatusItem, {key, ...props}) : h(StatusItem, {key, ...props}, children);
let boundary = 0;
function page({items = [], bar, window, windowFirst, text = 'main', strict, reset, suspend}) {
  if (reset) boundary++;
  const win = window && h(Window, {key: 'window', title: 'W', width: 100, height: 100, onRequestClose() {}}, h(Text, null, 'in a window'), ...window.map(status));
  const tree = h(Boundary, {key: boundary}, h(View, null, h(Text, null, text)), windowFirst ? win : null, bar === undefined ? null : h(Bar, {label: bar}), ...items.map(status), windowFirst ? null : win, suspend ? h(Suspend) : null);
  return strict ? h(StrictMode, null, tree) : tree;
}
globalThis.api = {
  log,
  render(spec, transition) {
    if (transition) startTransition(() => render(page(spec)));
    else render(page(spec));
  },
  // Each render commits synchronously, in one task: no microtask runs between them.
  commitEach(specs) {
    for (const spec of specs) dispatchServiceCallback(() => render(page(spec)));
  },
};`;

const script = await compile(source);

type Item = Record<string, unknown> & { key: string };
interface Page {
  items?: readonly Item[];
  /** A useMenuBar owner with one app item of this label. */
  bar?: string;
  /** StatusItems rendered inside a `<Window>`. */
  window?: readonly Item[];
  /** Renders the Window before the main window's StatusItems. */
  windowFirst?: boolean;
  /** The main window's text node. */
  text?: string;
  strict?: boolean;
  /** A fresh error boundary, which renders its children again. */
  reset?: boolean;
  /** A child after the items that suspends forever. */
  suspend?: boolean;
}
interface Api {
  readonly log: unknown[][];
  render(page: Page, transition?: boolean): void;
  commitEach(pages: readonly Page[]): void;
}

function realm(code = script) {
  const realm = createRealm(code, { environmentService: true });
  const api = realm.globals.api as Api;
  return {
    ...realm,
    api,
    render(page: Page, transition?: boolean) {
      api.render(page, transition);
      realm.drain();
    },
    select(item: number) {
      realm.event({
        node: 0,
        kind: "menu_select",
        item,
        priority: "discrete",
      });
    },
    /** The `[name, message]` of each error the boundary caught. */
    caught: () =>
      api.log
        .filter((entry) => entry[0] === "caught")
        .map((entry) => [entry[1], entry[2]]),
  };
}

type StatusOp = Extract<Op, { op: "status_items" }>;
const statusOps = (batches: readonly Batch[]): StatusOp[] =>
  batches.flatMap(({ ops }) =>
    ops.filter((op): op is StatusOp => op.op === "status_items"),
  );
const lastItems = (batches: readonly Batch[]) =>
  statusOps(batches).at(-1)?.items;

/** Each command's token in a menu, in document order. */
function tokens(menu: readonly StatusMenuEntry[] | undefined): number[] {
  return (menu ?? []).flatMap((entry) =>
    "item" in entry
      ? [entry.item]
      : "items" in entry
        ? tokens(entry.items)
        : [],
  );
}
const itemTokens = (items: readonly StatusItemDeclaration[] | undefined) =>
  (items ?? []).map((item) => tokens(item.menu));

const sync = (selected: string[]): Item => ({
  key: "sync",
  icon: { symbol: "arrow.triangle.2.circlepath" },
  title: "3",
  tooltip: "3 files waiting",
  accessibilityLabel: "Sync",
  menu: [
    { label: "Sync Now", onSelect: () => selected.push("sync") },
    {
      label: "Pause Syncing",
      checked: true,
      onSelect: () => selected.push("pause"),
    },
    { type: "separator" },
    {
      label: "Settings…",
      activates: true,
      onSelect: () => selected.push("settings"),
    },
    {
      label: "Recent",
      items: [
        { label: "a.txt", disabled: true, onSelect: () => selected.push("a") },
      ],
    },
    { role: "open" },
    { role: "quit" },
  ],
});
const recorder = (selected: string[]): Item => ({
  key: "rec",
  icon: { bundle: "icons/rec.png", template: false },
  accessibilityLabel: "Recording",
  menu: [{ label: "Stop", onSelect: () => selected.push("stop") }],
});

test("a mounted StatusItem declares the main root's items in one batch with its nodes", () => {
  const runtime = realm();
  const selected: string[] = [];
  runtime.render({ items: [sync(selected)] });
  expect(runtime.batches).toHaveLength(1);
  const ops = runtime.batches[0]?.ops ?? [];
  expect(ops.some((op) => op.op === "create")).toBe(true);
  expect(ops.filter((op) => op.op === "status_items")).toEqual([
    {
      op: "status_items",
      root: 0,
      items: [
        {
          icon: { symbol: "arrow.triangle.2.circlepath" },
          title: "3",
          tooltip: "3 files waiting",
          label: "Sync",
          menu: [
            { item: 0, label: "Sync Now" },
            { item: 1, label: "Pause Syncing", checked: true },
            { separator: true },
            { item: 2, label: "Settings…", activates: true },
            {
              label: "Recent",
              items: [{ item: 3, label: "a.txt", disabled: true }],
            },
            { role: "open" },
            { role: "quit" },
          ],
        },
      ],
    },
  ]);
  for (const token of [3, 0, 2, 1]) runtime.select(token);
  expect(selected).toEqual(["a", "sync", "settings", "pause"]);
  expect(runtime.errors).toEqual([]);
});

test("an app without a StatusItem never declares status items", () => {
  const runtime = realm();
  runtime.render({ bar: "Settings" });
  runtime.render({ bar: "Settings", text: "changed" });
  runtime.render({});
  expect(runtime.batches.length).toBeGreaterThan(0);
  expect(statusOps(runtime.batches)).toEqual([]);
});

test("a chrome change keeps every token; a menu change renews only that item's", () => {
  const runtime = realm();
  const selected: string[] = [];
  runtime.render({ items: [sync(selected), recorder(selected)] });
  const first = itemTokens(lastItems(runtime.batches));
  expect(first).toEqual([[0, 1, 2, 3], [4]]);

  runtime.render({
    items: [{ ...sync(selected), title: "4" }, recorder(selected)],
  });
  expect(runtime.batches).toHaveLength(2);
  expect(lastItems(runtime.batches)?.[0]?.title).toBe("4");
  expect(itemTokens(lastItems(runtime.batches))).toEqual(first);

  const renamed = recorder(selected);
  runtime.render({
    items: [
      { ...sync(selected), title: "4" },
      { ...renamed, menu: [{ label: "Stop now", onSelect: () => {} }] },
    ],
  });
  expect(itemTokens(lastItems(runtime.batches))).toEqual([[0, 1, 2, 3], [5]]);
  // The renewed item's old token is stale; the other item's still select.
  runtime.select(4);
  runtime.select(0);
  expect(selected).toEqual(["sync"]);
});

test("equal data sends nothing, and the latest onSelect runs", () => {
  const runtime = realm();
  const first: string[] = [];
  const second: string[] = [];
  runtime.render({ items: [sync(first)] });
  runtime.render({ items: [sync(second)] });
  expect(statusOps(runtime.batches)).toHaveLength(1);
  runtime.select(0);
  expect(first).toEqual([]);
  expect(second).toEqual(["sync"]);
});

test("unmounting keeps the survivors' order and tokens; the last unmount declares none", () => {
  const runtime = realm();
  const selected: string[] = [];
  const third: Item = { key: "third", title: "T" };
  runtime.render({ items: [sync(selected), recorder(selected), third] });
  runtime.render({ items: [recorder(selected), third] });
  expect(lastItems(runtime.batches)).toEqual([
    {
      icon: { bundle: "icons/rec.png", template: false },
      label: "Recording",
      menu: [{ item: 4, label: "Stop" }],
    },
    { title: "T" },
  ]);
  runtime.select(0);
  runtime.select(4);
  expect(selected).toEqual(["stop"]);
  // Mount order is declaration order: a remount goes after the survivors.
  runtime.render({ items: [sync(selected), recorder(selected), third] });
  expect(lastItems(runtime.batches)?.map((item) => item.title)).toEqual([
    undefined,
    "T",
    "3",
  ]);
  runtime.render({});
  expect(statusOps(runtime.batches).at(-1)).toEqual({
    op: "status_items",
    root: 0,
    items: [],
  });
  runtime.render({});
  expect(statusOps(runtime.batches)).toHaveLength(4);
});

test("status items and the menu bar share the token space and route side by side", () => {
  const runtime = realm();
  const selected: string[] = [];
  runtime.render({ bar: "One", items: [recorder(selected)] });
  const ops = runtime.batches[0]?.ops ?? [];
  const bar = ops.find((op) => op.op === "menu_bar");
  const statusToken = tokens(lastItems(runtime.batches)?.[0]?.menu)[0];
  if (bar?.op !== "menu_bar" || statusToken === undefined)
    throw new Error("Missing declarations");
  const barToken = bar.menu?.app_items[0];
  if (!barToken || !("item" in barToken)) throw new Error("Missing bar item");
  expect(barToken.item).not.toBe(statusToken);
  // A menu bar change renews its own tokens and handler map, not the status item's.
  runtime.render({ bar: "Two", items: [recorder(selected)] });
  runtime.select(statusToken);
  runtime.select(barToken.item);
  expect(selected).toEqual(["stop"]);
  expect(runtime.api.log).toEqual([]);
  const renewed = runtime.batches
    .at(-1)
    ?.ops.find((op) => op.op === "menu_bar");
  const current =
    renewed?.op === "menu_bar" ? renewed.menu?.app_items[0] : undefined;
  if (!current || !("item" in current)) throw new Error("Missing bar item");
  runtime.select(current.item);
  expect(runtime.api.log).toEqual([["bar", "Two"]]);
});

test("a StatusItem inside a Window declares on the main root, before or after the Window opened", () => {
  for (const windowFirst of [false, true]) {
    const runtime = realm();
    const selected: string[] = [];
    if (windowFirst) runtime.render({ window: [] });
    runtime.render({
      window: [recorder(selected)],
      items: [{ key: "main", title: "M" }],
      windowFirst,
    });
    expect(runtime.errors).toEqual([]);
    const declared = statusOps(runtime.batches);
    expect(declared).toHaveLength(1);
    expect(declared[0]?.root).toBe(0);
    expect(declared[0]?.items.map((item) => item.label ?? item.title)).toEqual(
      windowFirst ? ["Recording", "M"] : ["M", "Recording"],
    );
    const token = tokens(declared[0]?.items.find((item) => item.menu)?.menu)[0];
    if (token === undefined) throw new Error("Missing token");
    runtime.select(token);
    expect(selected).toEqual(["stop"]);
    // Closing the window removes the items declared in it.
    runtime.render({ items: [{ key: "main", title: "M" }] });
    expect(lastItems(runtime.batches)).toEqual([{ title: "M" }]);
  }
});

test("text is repaired and cut on a code point; empty text is absent", () => {
  const runtime = realm();
  runtime.render({
    items: [
      {
        key: "a",
        title: `a\nb${"é".repeat(40)}`,
        tooltip: "",
        accessibilityLabel: null,
        menu: [
          { label: "", onSelect: () => {} },
          { label: "x\ud800\u0085y", items: [{ role: "quit" }] },
        ],
      },
      { key: "b", icon: { symbol: "cloud" }, title: "", tooltip: 42 },
    ],
  });
  expect(runtime.errors).toEqual([]);
  expect(lastItems(runtime.batches)).toEqual([
    {
      title: `a b${"é".repeat(30)}`,
      menu: [
        { item: 0, label: " " },
        { label: "x� y", items: [{ role: "quit" }] },
      ],
    },
    { icon: { symbol: "cloud" }, tooltip: "42" },
  ]);
});

test("values at every limit reach native", () => {
  const runtime = realm();
  let nested: Record<string, unknown> = { label: "x", onSelect: () => {} };
  for (let depth = 1; depth < 4; depth++)
    nested = { label: "sub", items: [nested] };
  runtime.render({
    items: [
      {
        key: "a",
        icon: { symbol: `a.${"b".repeat(62)}` },
        title: "t".repeat(64),
        tooltip: "p".repeat(256),
        accessibilityLabel: "l".repeat(256),
        menu: [nested],
      },
      {
        key: "b",
        icon: { bundle: `${"d/".repeat(511)}ab` },
        menu: Array.from({ length: 252 }, (_, index) => ({
          label: index < 120 ? "y".repeat(256) : "z",
          onSelect: () => {},
        })),
      },
    ],
  });
  expect(runtime.errors).toEqual([]);
  expect(runtime.api.log).toEqual([]);
  const items = lastItems(runtime.batches);
  expect(items?.[1]?.icon).toEqual({ bundle: `${"d/".repeat(511)}ab` });
  expect(items?.[1]?.menu).toHaveLength(252);
});

test("values native refuses throw at render", () => {
  const command = { label: "x", onSelect: () => {} };
  let deep: Record<string, unknown> = command;
  for (let depth = 1; depth < 5; depth++)
    deep = { label: "sub", items: [deep] };
  const cases: [Record<string, unknown>, string][] = [
    [{}, "StatusItem needs an icon or a title"],
    [{ title: "", tooltip: "t" }, "StatusItem needs an icon or a title"],
    [{ icon: null, title: null }, "StatusItem needs an icon or a title"],
    [{ icon: "cloud" }, 'Unknown status item icon "cloud"'],
    [{ icon: {} }, "Unknown status item icon [object Object]"],
    [{ icon: { symbol: "Cloud" } }, 'Unknown SF Symbols name "Cloud"'],
    [{ icon: { symbol: "cloud." } }, 'Unknown SF Symbols name "cloud."'],
    [{ icon: { symbol: ".cloud" } }, 'Unknown SF Symbols name ".cloud"'],
    [{ icon: { symbol: "a..b" } }, 'Unknown SF Symbols name "a..b"'],
    [{ icon: { symbol: "" } }, 'Unknown SF Symbols name ""'],
    [{ icon: { symbol: 1 } }, "Unknown SF Symbols name 1"],
    [
      { icon: { symbol: "a".repeat(65) } },
      `Unknown SF Symbols name "${"a".repeat(65)}"`,
    ],
    ...["", "a\nb", "a\u009fb", "\ud800", "x".repeat(1025), 7].map(
      (bundle): [Record<string, unknown>, string] => [
        { icon: { bundle } },
        "Status item icon path must be 1 to 1024 UTF-8 bytes without control characters",
      ],
    ),
    [
      { icon: { bundle: "a.png", template: "no" } },
      "template must be a boolean",
    ],
    [
      { title: "x", menu: [{ ...command, checked: "yes" }] },
      "checked must be a boolean",
    ],
    [
      { title: "x", menu: [{ ...command, disabled: 1 }] },
      "disabled must be a boolean",
    ],
    [
      { title: "x", menu: [{ ...command, activates: "true" }] },
      "activates must be a boolean",
    ],
    [
      { title: "x", menu: [{ label: "x", onSelect: "select" }] },
      "onSelect must be a function",
    ],
    [
      { title: "x", menu: [{ role: "about" }] },
      'Unknown menu item role "about"',
    ],
    [
      { title: "x", menu: [{ role: "constructor" }] },
      'Unknown menu item role "constructor"',
    ],
    [{ title: "x", menu: [deep] }, "Menu nesting exceeds four levels"],
    [
      { title: "x", menu: Array.from({ length: 257 }, () => command) },
      "Menu exceeds 256 items",
    ],
    [
      {
        title: "x",
        menu: Array.from({ length: 129 }, () => ({
          ...command,
          label: "x".repeat(256),
        })),
      },
      "Status menu labels total 33024 UTF-8 bytes; native takes 32768",
    ],
  ];
  for (const [props, message] of cases) {
    const runtime = realm();
    runtime.render({ items: [{ key: "a", ...props }] });
    expect(runtime.caught(), JSON.stringify(props)).toEqual([
      ["TypeError", message],
    ]);
    expect(statusOps(runtime.batches)).toEqual([]);
  }
  // null is absent for every flag.
  const runtime = realm();
  runtime.render({
    items: [
      {
        key: "a",
        icon: { bundle: "a.png", template: null },
        menu: [{ ...command, checked: null, disabled: null, activates: null }],
      },
    ],
  });
  expect(lastItems(runtime.batches)).toEqual([
    { icon: { bundle: "a.png" }, menu: [{ item: 0, label: "x" }] },
  ]);
});

test("menu entries and label bytes are counted over the app's mounted items", () => {
  const command = { label: "x".repeat(200), onSelect: () => {} };
  const runtime = realm();
  const first = {
    key: "a",
    title: "a",
    menu: Array.from({ length: 150 }, () => command),
  };
  runtime.render({ items: [first] });
  runtime.render({
    items: [
      first,
      {
        key: "b",
        title: "b",
        menu: Array.from({ length: 107 }, () => command),
      },
    ],
  });
  expect(runtime.caught()).toEqual([
    ["TypeError", "Status menus total 257 entries; native takes 256"],
  ]);
  const labels = realm();
  labels.render({ items: [first] });
  labels.render({
    items: [
      first,
      { key: "b", title: "b", menu: Array.from({ length: 14 }, () => command) },
    ],
  });
  expect(labels.caught()).toEqual([
    [
      "TypeError",
      "Status menu labels total 32800 UTF-8 bytes; native takes 32768",
    ],
  ]);
  // An item's own entries are not counted twice when it renders again.
  const again = realm();
  again.render({ items: [first] });
  again.render({ items: [{ ...first, title: "again" }] });
  expect(again.caught()).toEqual([]);

  // Items that mount in one commit count each other, as an app's first render does.
  const menu = (length: number) => Array.from({ length }, () => command);
  const together = realm();
  together.render({
    items: [first, { key: "b", title: "b", menu: menu(107) }],
  });
  expect(together.caught()).toEqual([
    ["TypeError", "Status menus total 257 entries; native takes 256"],
  ]);
  expect(statusOps(together.batches)).toEqual([]);
  const labelsTogether = realm();
  labelsTogether.render({
    items: [first, { key: "b", title: "b", menu: menu(14) }],
  });
  expect(labelsTogether.caught()).toEqual([
    [
      "TypeError",
      "Status menu labels total 32800 UTF-8 bytes; native takes 32768",
    ],
  ]);
  // An item rendered again in the same commit counts as it renders now.
  const grown = realm();
  grown.render({ items: [{ ...first, menu: menu(100) }] });
  grown.render({
    items: [first, { key: "b", title: "b", menu: menu(107) }],
  });
  expect(grown.caught()).toEqual([
    ["TypeError", "Status menus total 257 entries; native takes 256"],
  ]);
  // Exactly the limit in one commit, under StrictMode's double render, is accepted.
  const short = { label: "x", onSelect: () => {} };
  const strict = realm();
  strict.render({
    items: ["a", "b"].map((key) => ({
      key,
      title: key,
      menu: Array.from({ length: 128 }, () => short),
    })),
    strict: true,
  });
  expect(strict.caught()).toEqual([]);
  expect(lastItems(strict.batches)?.map((item) => item.menu?.length)).toEqual([
    128, 128,
  ]);
});

test("a fifth StatusItem throws a RangeError, counting items rendered in the same task", () => {
  const four = ["a", "b", "c", "d"].map((key) => ({ key, title: key }));
  const runtime = realm();
  runtime.render({ items: four });
  runtime.render({ items: [...four, { key: "e", title: "e" }] });
  expect(runtime.caught()).toEqual([
    ["RangeError", "Dekto shows at most 4 status items"],
  ]);

  // Five rendered in one commit: the fifth throws.
  const together = realm();
  together.render({ items: [...four, { key: "e", title: "e" }] });
  expect(together.caught()).toEqual([
    ["RangeError", "Dekto shows at most 4 status items"],
  ]);
  expect(statusOps(together.batches)).toEqual([]);

  // Four under StrictMode, which renders each twice, mount in order.
  const strict = realm();
  strict.render({ items: four, strict: true });
  expect(strict.caught()).toEqual([]);
  expect(lastItems(strict.batches)?.map((item) => item.title)).toEqual([
    "a",
    "b",
    "c",
    "d",
  ]);

  // Replacing one of four in one commit throws: the new one renders before the old
  // one unmounts.
  const swap = realm();
  swap.render({ items: four });
  swap.render({ items: [...four.slice(0, 3), { key: "e", title: "e" }] });
  expect(swap.caught()).toEqual([
    ["RangeError", "Dekto shows at most 4 status items"],
  ]);

  // A transition that suspends commits nothing; its items do not count against a
  // later task's.
  const abandoned = realm();
  abandoned.render({ items: four.slice(0, 2) });
  abandoned.render(
    { items: [...four.slice(0, 3), { key: "x", title: "x" }], suspend: true },
    true,
  );
  expect(abandoned.batches).toHaveLength(1);
  abandoned.render({ items: four });
  expect(abandoned.caught()).toEqual([]);
  // A count gone wrong would throw once, and React's retry would recover and report it.
  expect(abandoned.errors).toEqual([]);
  expect(lastItems(abandoned.batches)).toHaveLength(4);

  // A commit clears its claims, even when the next commit runs in the same task.
  const remount = realm();
  remount.api.commitEach([
    { items: four },
    { items: four.slice(0, 2) },
    {
      items: [
        ...four.slice(0, 2),
        { key: "x", title: "x" },
        { key: "y", title: "y" },
      ],
    },
  ]);
  remount.drain();
  expect(remount.caught()).toEqual([]);
  // A count gone wrong would throw once, and React's retry would recover and report it.
  expect(remount.errors).toEqual([]);
  expect(lastItems(remount.batches)?.map((item) => item.title)).toEqual([
    "a",
    "b",
    "x",
    "y",
  ]);
});

test("children are ignored with one development warning per item", () => {
  const runtime = realm();
  runtime.render({ items: [{ key: "a", title: "a", children: "popover" }] });
  runtime.render({ items: [{ key: "a", title: "b", children: "popover" }] });
  expect(runtime.warnings).toEqual([
    [
      "StatusItem: children are ignored; declare the item's menu with the menu prop",
    ],
  ]);
  expect(lastItems(runtime.batches)).toEqual([{ title: "b" }]);
});

test("reconciler golden: status items through mount, chrome, menu and unmount", () => {
  const runtime = realm();
  const selected: string[] = [];
  runtime.render({ items: [sync(selected)] });
  runtime.render({ items: [sync(selected), recorder(selected)] });
  runtime.render({
    items: [{ ...sync(selected), title: "4" }, recorder(selected)],
  });
  runtime.render({
    items: [
      { ...sync(selected), title: "4", menu: [{ role: "quit" }] },
      recorder(selected),
    ],
    text: "changed",
  });
  runtime.render({ items: [recorder(selected)], text: "changed" });
  runtime.render({ text: "changed" });
  expect(runtime.errors).toEqual([]);
  expect(runtime.batches).toHaveLength(6);
  expectGolden("status-items", runtime.batches);
});

test("public package gzip delta and unused StatusItem leaves 0 B", async () => {
  const full = await measure("export * from './index.ts'");
  const baseline = await measure("export * from './index.ts'", {
    omit: ["status-item"],
  });
  expectWithinBudget(
    "statusItem",
    full.gzip - baseline.gzip,
    `gzip full=${full.gzip} without=${baseline.gzip}`,
  );
  expect(full.code).not.toContain("children are ignored");
  await expectUnused(
    full,
    ["status-item.ts"],
    "StatusItem needs an icon or a title",
  );
});
