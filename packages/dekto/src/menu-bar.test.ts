import { expect, test } from "vitest";
import { readFixture } from "./fixture.test-helper.js";
import { menuShortcut } from "./menu-bar.js";
import { type MenuShortcut, PROTOCOL_VERSION } from "./protocol.js";
import { eventSchema, reasonSchema } from "./protocol.schema.js";
import { isBatch } from "./validate.js";

const command = (item: number, label = "x") => ({ item, label });
const declaration = (app_items: unknown[], menus: unknown[] = []) => ({
  app_items,
  menus,
});
const valid = (menu: unknown) =>
  isBatch({
    version: PROTOCOL_VERSION,
    ops: [{ op: "menu_bar", root: 0, menu }],
  });

test("menu counts, label bytes and combined budget", () => {
  for (const [count, accepted] of [
    [1000, true],
    [1001, false],
    [10000, false],
  ] as const)
    expect(
      valid(
        declaration(
          Array.from({ length: count }, (_, index) => command(index)),
        ),
      ),
    ).toBe(accepted);
  for (const [count, accepted] of [
    [16, true],
    [17, false],
  ] as const)
    expect(
      valid(
        declaration(
          [],
          Array.from({ length: count }, () => ({ standard: "edit" })),
        ),
      ),
    ).toBe(accepted);
  for (const [label, accepted] of [
    ["", false],
    ["x".repeat(256), true],
    ["x".repeat(257), false],
    ["é".repeat(128), true],
    ["é".repeat(129), false],
    ["\ud800", false],
  ] as const)
    expect(valid(declaration([command(1, label)]))).toBe(accepted);
  for (let control = 0; control <= 159; control++)
    if (control <= 31 || control >= 127)
      expect(
        valid(declaration([command(1, `x${String.fromCharCode(control)}`)])),
      ).toBe(false);
  const full = Array.from({ length: 256 }, (_, index) =>
    command(index, "x".repeat(256)),
  );
  expect(valid(declaration(full))).toBe(true);
  expect(valid(declaration([...full, command(256)]))).toBe(false);
});

test("bounded nesting and cyclic input", () => {
  let item: unknown = command(1);
  for (let depth = 1; depth < 4; depth++)
    item = { label: "sub", items: [item] };
  expect(valid(declaration([item]))).toBe(true);
  item = { label: "sub", items: [item] };
  expect(valid(declaration([item]))).toBe(false);
  for (let depth = 4; depth < 50; depth++)
    item = { label: "sub", items: [item] };
  expect(valid(declaration([item]))).toBe(false);
  const cycle: { label: string; items: unknown[] } = {
    label: "cycle",
    items: [],
  };
  cycle.items.push(cycle);
  expect(valid(declaration([cycle]))).toBe(false);
});

test("closed shortcut grammar, modifiers, collisions and tokens", () => {
  for (const key of ["q", "h", "m", "w", "z", "x", "c", "v", "a"])
    expect(
      valid(declaration([{ ...command(1), shortcut: { key, mods: ["cmd"] } }])),
    ).toBe(false);
  for (const [key, mods] of [
    ["h", ["cmd", "alt"]],
    ["z", ["cmd", "shift"]],
  ] as const)
    expect(
      valid(declaration([{ ...command(1), shortcut: { key, mods } }])),
    ).toBe(false);
  for (const [key, mods, accepted] of [
    ["n", ["cmd"], true],
    ["n", ["ctrl", "alt", "shift"], true],
    ["n", [], false],
    ["n", ["alt"], false],
    ["n", ["shift", "cmd"], false],
    ["n", ["cmd", "cmd"], false],
    ["f20", [], true],
    ["f21", [], false],
    ["enter", ["cmd"], false],
    ["tab", ["cmd"], false],
    ["f01", [], false],
    ["🙂", ["cmd"], false],
    ["space", [], false],
  ] as const)
    expect(
      valid(declaration([{ ...command(1), shortcut: { key, mods } }])),
    ).toBe(accepted);
  const shortcut = { key: "n", mods: ["cmd"] };
  expect(
    valid(
      declaration([
        { ...command(1), shortcut },
        { ...command(2), shortcut },
      ]),
    ),
  ).toBe(false);
  expect(valid(declaration([command(1), command(1)]))).toBe(false);
  for (const item of [0.5, -1, Number.MAX_SAFE_INTEGER + 1])
    expect(valid(declaration([command(item)]))).toBe(false);
  expect(valid(declaration([command(Number.MAX_SAFE_INTEGER)]))).toBe(true);
});

test("exact objects, null restore, title and event", () => {
  expect(valid(null)).toBe(true);
  for (const item of [
    { role: "unknown" },
    { role: "quit", label: "Override" },
    { separator: false },
    { label: "x", items: [], disabled: true },
    { ...command(1), shortcut: null },
    { ...command(1), checked: undefined },
    { ...command(1), extra: true },
  ])
    expect(valid(declaration([item]))).toBe(false);
  expect(valid(declaration([], [{ standard: "unknown" }]))).toBe(false);
  for (const [title, accepted] of [
    ["", true],
    ["x".repeat(1024), true],
    ["x".repeat(1025), false],
    ["é".repeat(512), true],
    ["é".repeat(513), false],
    ["bad\n", false],
  ] as const)
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "window", root: 0, title, edited: false }],
      }),
    ).toBe(accepted);
  expect(
    eventSchema.safeParse({
      node: 0,
      kind: "menu_select",
      item: 19,
      priority: "discrete",
    }).success,
  ).toBe(true);
});

test("every closed key and modifier combination", () => {
  const keys = [
    ..."abcdefghijklmnopqrstuvwxyz0123456789-=[]\\;',./`",
    ...Array.from({ length: 20 }, (_, index) => `f${index + 1}`),
    ..."up down left right home end pageup pagedown escape space backspace delete".split(
      " ",
    ),
  ];
  const reserved = new Set([
    "q:cmd",
    "h:cmd",
    "h:cmd,alt",
    "m:cmd",
    "w:cmd",
    "z:cmd",
    "z:cmd,shift",
    "x:cmd",
    "c:cmd",
    "v:cmd",
    "a:cmd",
  ]);
  for (const key of keys)
    for (let mask = 0; mask < 16; mask++) {
      const mods = ["cmd", "ctrl", "alt", "shift"].filter(
        (_, index) => (mask & (1 << index)) !== 0,
      );
      const accepted =
        ((key.length !== 1 && key !== "space") || (mask & 3) !== 0) &&
        !reserved.has(`${key}:${mods.join(",")}`);
      expect(
        valid(declaration([{ ...command(1), shortcut: { key, mods } }])),
        `${key}/${mask}`,
      ).toBe(accepted);
    }
});

test("null title requires false edited, and an explicit title is still required", () => {
  for (const [fields, accepted] of [
    [{ title: null, edited: false }, true],
    [{ title: null, edited: true }, false],
    [{ title: null }, false],
    [{ edited: false }, false],
    [{ title: null, edited: null }, false],
    [{ title: null, edited: undefined }, false],
    [{ title: 0, edited: false }, false],
  ] as const) {
    expect(
      isBatch({
        version: PROTOCOL_VERSION,
        ops: [{ op: "window", root: 0, ...fields }],
      }),
    ).toBe(accepted);
  }
});

test("at most 128 shortcuts across app items and nested menus", () => {
  for (const count of [128, 129]) {
    const items = Array.from({ length: count }, (_, item) => ({
      ...command(item),
      shortcut: {
        key: String.fromCharCode(97 + (item % 26)),
        mods: [
          ...(Math.floor(item / 26) & 4 ? ["cmd"] : []),
          "ctrl",
          ...(Math.floor(item / 26) & 1 ? ["alt"] : []),
          ...(Math.floor(item / 26) & 2 ? ["shift"] : []),
        ],
      },
    }));
    expect(
      valid(
        declaration(items.slice(0, 64), [
          {
            label: "File",
            items: [{ label: "Nested", items: items.slice(64) }],
          },
        ]),
      ),
    ).toBe(count === 128);
  }
  expect(
    reasonSchema.parse({ code: "menu_bar", root: 0, reason: "shortcut_count" }),
  ).toEqual({ code: "menu_bar", root: 0, reason: "shortcut_count" });
});

test("the hook refuses exactly the shortcuts native refuses (shared fixture)", () => {
  // dekto-core's menu_bar test reads the same file and checks native's side.
  const fixture = readFixture<{
    keys: { command: string[]; other: string[] };
    reserved: MenuShortcut[];
    refused: MenuShortcut[];
  }>("protocol/menu-shortcuts.json");
  const text = ({ key, mods }: MenuShortcut) => [...mods, key].join("+");
  const accepts = (shortcut: string) => {
    try {
      return menuShortcut(shortcut, new Set());
    } catch (error) {
      expect(error).toBeInstanceOf(TypeError);
      return undefined;
    }
  };
  const reserved = new Set(fixture.reserved.map(text));
  const modifiers = ["cmd", "ctrl", "alt", "shift"] as const;
  for (const [keys, needsCommand] of [
    [fixture.keys.command, true],
    [fixture.keys.other, false],
  ] as const)
    for (const key of keys)
      for (let mask = 0; mask < 16; mask++) {
        const mods = modifiers.filter((_, index) => mask & (1 << index));
        const shortcut = { key, mods };
        const refused =
          reserved.has(text(shortcut)) || (needsCommand && !(mask & 3));
        const parsed = accepts(text(shortcut));
        expect(parsed, text(shortcut)).toEqual(refused ? undefined : shortcut);
        if (parsed)
          expect(
            valid(declaration([{ ...command(1), shortcut: parsed }])),
          ).toBe(true);
      }
  for (const shortcut of fixture.refused)
    expect(accepts(text(shortcut)), text(shortcut)).toBeUndefined();
  // The printable half is complete; the hook lowercases, so "cmd+A" is cmd+a.
  for (let code = 0x20; code < 0x7f; code++) {
    const character = String.fromCharCode(code);
    expect(accepts(`cmd+${character}`) !== undefined, character).toBe(
      fixture.keys.command.includes(character.toLowerCase()) &&
        !reserved.has(`cmd+${character.toLowerCase()}`),
    );
  }
  // Modifiers in any order and case name one binding, so the second is used twice.
  const used = new Set<string>();
  expect(menuShortcut("Shift+Cmd+N", used)).toEqual({
    key: "n",
    mods: ["cmd", "shift"],
  });
  expect(() => menuShortcut("cmd+shift+n", used)).toThrow(
    '"cmd+shift+n" is used twice',
  );
});
