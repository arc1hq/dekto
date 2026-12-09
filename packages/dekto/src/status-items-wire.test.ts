import { expect, test } from "vitest";
import {
  MAX_MENU_DEPTH,
  MAX_MENU_LABEL_BYTES,
  MAX_STATUS_ICON_PATH_BYTES,
  MAX_STATUS_ITEMS,
  MAX_STATUS_MENU_ITEMS,
  MAX_STATUS_SYMBOL_BYTES,
  MAX_STATUS_TEXT_BYTES,
  MAX_STATUS_TITLE_BYTES,
  MAX_TOTAL_STATUS_LABEL_BYTES,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { reasonSchema } from "./protocol.schema.js";
import { isBatch } from "./validate.js";

// The `status_items` op's wire schema (v68, TRAY-1): every rule apply checks, so a batch
// the schema accepts is one native applies, and hostile input stays bounded.

const command = (item: number, label = "x") => ({ item, label });
const separators = (count: number) =>
  Array.from({ length: count }, () => ({ separator: true }));
const withMenu = (menu: unknown[]) => ({ title: "x", menu });
const valid = (items: unknown, root = 0) =>
  isBatch({
    version: PROTOCOL_VERSION,
    ops: [{ op: "status_items", root, items }],
  });
/** `entry` in the menu list at `level`, where an item's own menu is level 1. */
const nested = (level: number, entry: unknown): unknown[] => {
  let items = [entry];
  for (let depth = 1; depth < level; depth++) items = [{ label: "sub", items }];
  return items;
};

test("the design's declarations and the defaults", () => {
  expect(valid([])).toBe(true);
  expect(
    valid([
      {
        icon: { symbol: "cloud.fill" },
        title: "3",
        tooltip: "3 files waiting",
        label: "Sync",
        menu: [
          { item: 41, label: "Sync Now" },
          { item: 42, label: "Pause Syncing", checked: true },
          { separator: true },
          { item: 43, label: "Settings…", activates: true },
          {
            label: "Recent",
            items: [{ item: 44, label: "a.txt", disabled: true }],
          },
          { role: "open" },
          { role: "quit" },
        ],
      },
    ]),
  ).toBe(true);
  expect(
    valid([
      { icon: { bundle: "icons/rec.png", template: false }, label: "Rec" },
    ]),
  ).toBe(true);
  expect(valid([{ icon: { bundle: "a.png", template: true } }])).toBe(true);
  expect(valid([{ title: "x", menu: [] }])).toBe(true);
});

test("item count and every text bound", () => {
  const titled = (title: string) => ({ title });
  expect(valid(Array(MAX_STATUS_ITEMS).fill(titled("x")))).toBe(true);
  expect(valid(Array(MAX_STATUS_ITEMS + 1).fill(titled("x")))).toBe(false);
  for (const [field, limit] of [
    ["title", MAX_STATUS_TITLE_BYTES],
    ["tooltip", MAX_STATUS_TEXT_BYTES],
    ["label", MAX_STATUS_TEXT_BYTES],
  ] as const)
    for (const [text, accepted] of [
      ["x".repeat(limit), true],
      ["x".repeat(limit + 1), false],
      ["é".repeat(limit / 2), true],
      ["é".repeat(limit / 2 + 1), false],
      ["", false],
      ["a\nb", false],
      ["\u007f", false],
      ["\u0085", false],
      ["\ud800", false],
    ] as const)
      expect(valid([{ title: "t", [field]: text }]), field).toBe(accepted);
  const bundle = (path: string) => [{ icon: { bundle: path } }];
  expect(valid(bundle("p".repeat(MAX_STATUS_ICON_PATH_BYTES)))).toBe(true);
  expect(valid(bundle("p".repeat(MAX_STATUS_ICON_PATH_BYTES + 1)))).toBe(false);
  expect(valid(bundle(""))).toBe(false);
  expect(valid(bundle("a\tb"))).toBe(false);
});

test("the SF Symbols grammar and the content rule", () => {
  const symbol = (name: string) => [{ icon: { symbol: name } }];
  for (const name of ["cloud", "cloud.fill", "0.9.square"])
    expect(valid(symbol(name)), name).toBe(true);
  expect(valid(symbol("a".repeat(MAX_STATUS_SYMBOL_BYTES)))).toBe(true);
  for (const name of [
    "a".repeat(MAX_STATUS_SYMBOL_BYTES + 1),
    "",
    "Cloud",
    ".cloud",
    "cloud.",
    "cloud..fill",
    "cloud fill",
    "é",
  ])
    expect(valid(symbol(name)), name).toBe(false);
  expect(valid([{}])).toBe(false);
  expect(valid([{ tooltip: "t", label: "l", menu: [command(1)] }])).toBe(false);
});

test("menu entries, labels, budget and tokens over the whole declaration", () => {
  const half = MAX_STATUS_MENU_ITEMS / 2;
  expect(valid([withMenu(separators(half)), withMenu(separators(half))])).toBe(
    true,
  );
  expect(
    valid([withMenu(separators(half)), withMenu(separators(half + 1))]),
  ).toBe(false);
  expect(
    valid([
      withMenu([
        { label: "sub", items: separators(MAX_STATUS_MENU_ITEMS - 1) },
      ]),
    ]),
  ).toBe(true);
  expect(
    valid([
      withMenu([{ label: "sub", items: separators(MAX_STATUS_MENU_ITEMS) }]),
    ]),
  ).toBe(false);
  for (const [label, accepted] of [
    ["x".repeat(MAX_MENU_LABEL_BYTES), true],
    ["x".repeat(MAX_MENU_LABEL_BYTES + 1), false],
    ["", false],
    ["a\u009f", false],
  ] as const) {
    expect(valid([withMenu([command(1, label)])])).toBe(accepted);
    expect(valid([withMenu([{ label, items: [] }])])).toBe(accepted);
  }
  const full = "x".repeat(MAX_MENU_LABEL_BYTES);
  const labels = MAX_TOTAL_STATUS_LABEL_BYTES / MAX_MENU_LABEL_BYTES;
  const spent = [
    withMenu(Array.from({ length: labels / 2 }, (_, i) => command(i, full))),
    withMenu(
      Array.from({ length: labels / 2 }, (_, i) =>
        command(labels / 2 + i, full),
      ),
    ),
  ];
  expect(valid(spent)).toBe(true);
  expect(valid([...spent, withMenu([command(labels, "y")])])).toBe(false);
  expect(valid([withMenu([command(1)]), withMenu([command(1)])])).toBe(false);
  expect(
    valid([
      withMenu([{ label: "sub", items: [command(7)] }, command(7, "again")]),
    ]),
  ).toBe(false);
});

test("exact shapes: no null, no unknown key, no shortcut, closed roles", () => {
  for (const item of [
    null,
    [],
    "x",
    { title: null },
    { title: "x", icon: null },
    { title: "x", menu: null },
    { title: "x", badge: 1 },
    { title: "x", tooltip: undefined },
    { icon: "cloud" },
    { icon: {} },
    { icon: { symbol: "a", bundle: "b" } },
    { icon: { symbol: "a", template: true } },
    { icon: { bundle: "b", template: null } },
    { icon: { bundle: "b", template: undefined } },
  ])
    expect(valid([item]), JSON.stringify(item)).toBe(false);
  for (const entry of [
    null,
    { item: 1, label: "x", shortcut: { key: "n", mods: ["cmd"] } },
    { role: "about" },
    { role: "Quit" },
    { role: "quit", label: "x" },
    { separator: false },
    { separator: true, checked: false },
    { item: 1.5, label: "x" },
    { item: -1, label: "x" },
    { item: Number.MAX_SAFE_INTEGER + 1, label: "x" },
    { item: 1, label: "x", checked: null },
    { item: 1, label: "x", activates: 1 },
    { item: 1, label: "x", disabled: undefined },
    { item: 1, label: "x", items: [] },
    { label: "sub", items: [], activates: true },
    { label: "sub", items: null },
    { label: "x" },
    { item: 1 },
  ])
    expect(valid([withMenu([entry])]), JSON.stringify(entry)).toBe(false);
  expect(valid([withMenu([command(Number.MAX_SAFE_INTEGER)])])).toBe(true);
  expect(valid({})).toBe(false);
  expect(valid(null)).toBe(false);
  expect(valid([], -1)).toBe(false);
});

test("bounded nesting, broad arrays and cyclic input", () => {
  expect(valid([withMenu(nested(MAX_MENU_DEPTH, command(1)))])).toBe(true);
  expect(
    valid([withMenu(nested(MAX_MENU_DEPTH, { label: "sub", items: [] }))]),
  ).toBe(false);
  expect(valid([withMenu(nested(50, command(1)))])).toBe(false);
  const cycle: { label: string; items: unknown[] } = {
    label: "cycle",
    items: [],
  };
  cycle.items.push(cycle);
  expect(valid([withMenu([cycle])])).toBe(false);
  const menu: unknown[] = [];
  menu.push({ label: "sub", items: menu });
  expect(valid([withMenu(menu)])).toBe(false);
  expect(valid(new Array(1e9))).toBe(false);
  expect(valid([withMenu(new Array(2 ** 32 - 1))])).toBe(false);
});

test("the status_items apply error and its reasons", () => {
  for (const reason of [
    "count",
    "depth",
    "label",
    "label_budget",
    "text",
    "symbol",
    "path",
    "content",
    "duplicate_item",
  ])
    expect(
      reasonSchema.safeParse({ code: "status_items", root: 0, reason }).success,
    ).toBe(true);
  for (const value of [
    { code: "status_items", root: 0, reason: "shortcut" },
    { code: "status_items", root: 0 },
    { code: "status_items", root: 0, reason: "count", extra: 1 },
  ])
    expect(reasonSchema.safeParse(value).success).toBe(false);
});
