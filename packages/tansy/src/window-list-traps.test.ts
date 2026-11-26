import { describe, expect, test } from "vitest";
import type { Batch, ListConfig, MenuBar, MenuItem } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// App data that native refuses must not freeze the session:
// a window title or menu label is repaired, a list key or sticky index that only
// development refuses is repaired in production, and a shortcut, which a developer
// writes, is refused at render where a boundary catches it. Each case mounts a value
// and also changes to it from a good one; native's verdict is the batch schema plus
// the apply rules it cannot express, checked here on the recorded batches.
const source = `
import { Component, createElement as h, useState } from "react";
import { List, render, SectionList, Text, useMenuBar, useWindowTitle, View } from "./src/index.ts";
class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? h(Text, null, "fallback") : this.props.children }
}
function Title({ value }) { useWindowTitle(value); return null }
function commands(entries) {
  return entries.map((entry) => "items" in entry
    ? { label: entry.label, items: commands(entry.items) }
    : { ...entry, onSelect() {} });
}
function Menu({ value }) {
  useMenuBar({ menus: [{ label: value.menu ?? "File", items: commands(value.items) }] });
  return null;
}
const row = ({ item }) => h(Text, null, item);
const show = {
  title: (value) => h(Title, { value }),
  menu: (value) => h(Menu, { value }),
  sticky: (value) => h(List, { data: value.data, keyExtractor: String, itemExtent: 20, renderItem: row, stickyHeaderIndices: value.sticky }),
  windowed: (value) => h(List, { data: value, keyExtractor: (item) => item[0], itemExtent: 20, windowed: true, renderItem: row }),
  selectable: (value) => h(List, { data: value, keyExtractor: (item) => item[0], itemExtent: 20, selectionMode: "single", renderItem: row }),
  exact: (value) => h(List, { data: value, keyExtractor: String, itemExtent: 20, windowed: true, renderItem: row }),
  sections: (value) => h(SectionList, { sections: [{ key: "s", data: value }], keyExtractor: (item) => item[0], itemExtent: 20, windowed: true, renderItem: row }),
  selection: (value) => h(List, { data: value, keyExtractor: String, itemExtent: 20, selectionMode: "multiple", selection: ["k1", "k5"], renderItem: row }),
};
let set;
function App({ name, first }) {
  const [value, change] = useState(() => first);
  set = (next) => change(() => next);
  return h(View, null, h(Text, null, "sibling"), h(Boundary, null, value === undefined ? null : show[name](value)));
}
globalThis.api = {
  mount: (name, value) => render(h(App, { name, first: value })),
  set: (value) => set(value),
};`;
const bundles = {
  production: await compile(source, { production: true }),
  development: await compile(source),
};

interface Api {
  mount(name: string, value: unknown): void;
  set(value: unknown): void;
}

type Flavour = keyof typeof bundles;

/**
 * What native checks at apply and the batch schema cannot: a list's mounted runs
 * count its children, and its last metadata row is inside its rows (the logical
 * count of a windowed list, the children of any other), after every batch.
 */
function applyFailures(batches: readonly Batch[]): string[] {
  const failures: string[] = [];
  const parents = new Map<number, number>();
  const logical = new Map<number, number>();
  const metadata = new Map<number, number>();
  for (const { ops } of batches) {
    const rows = new Map<number, number>();
    for (const op of ops) {
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      else if (op.op === "remove") parents.delete(op.child);
      else if (op.op === "destroy") {
        parents.delete(op.id);
        metadata.delete(op.id);
        logical.delete(op.id);
      } else if (op.op === "list_rows") {
        rows.set(
          op.id,
          op.mounted.reduce((sum, run) => sum + run.count, 0),
        );
        logical.set(op.id, op.count);
      } else if (op.op === "create" && "view" in op.kind) {
        const last = op.kind.view.list?.row_metadata?.at(-1);
        if (last) metadata.set(op.id, last.index);
      } else if (op.op === "patch" && typeof op.props.list === "object") {
        const last = op.props.list.set.row_metadata?.at(-1);
        if (last) metadata.set(op.id, last.index);
        else metadata.delete(op.id);
      }
    }
    const children = (list: number) =>
      [...parents.values()].filter((parent) => parent === list).length;
    for (const [list, count] of rows)
      if (count !== children(list)) failures.push(`${list}: list_rows`);
    for (const [list, index] of metadata)
      if (index >= (logical.get(list) ?? children(list)))
        failures.push(`${list}: list_metadata`);
  }
  return failures;
}

/** Shows `values` in turn; returns the batches, what native would refuse, and the fallback. */
function play(flavour: Flavour, name: string, values: readonly unknown[]) {
  const realm = createRealm(bundles[flavour], { environmentService: true });
  const api = realm.globals.api as Api;
  api.mount(name, values[0]);
  realm.drain();
  for (const value of values.slice(1)) {
    api.set(value);
    realm.drain();
  }
  const sent = JSON.stringify(realm.batches);
  return {
    batches: realm.batches,
    errors: realm.errors,
    fallback: sent.includes('"fallback"'),
    refused: [
      // A commit the host refuses stops the session and says so.
      ...realm.errors
        .map((entry) => String(entry[0]))
        .filter((text) => /commit failed/.test(text)),
      ...applyFailures(realm.batches),
      // A lone surrogate is not a string native can decode, whatever the schema says.
      ...(/\\ud[89a-f][0-9a-f]{2}/i.test(sent) ? ["lone surrogate"] : []),
    ],
  };
}

/** Each case starts from `undefined` (mount) or from `good` (update). */
const moments = [
  ["mount", (_good: unknown, bad: unknown) => [undefined, bad]],
  ["update", (good: unknown, bad: unknown) => [undefined, good, bad]],
] as const;

function lastTitle(batches: readonly Batch[]): unknown {
  for (const op of batches.flatMap((batch) => batch.ops).reverse())
    if (op.op === "window") return op.title;
  return undefined;
}

function lastMenu(batches: readonly Batch[]): MenuBar | null | undefined {
  for (const op of batches.flatMap((batch) => batch.ops).reverse())
    if (op.op === "menu_bar") return op.menu;
  return undefined;
}

/** The list config the last create or set patch of a list declared. */
function lastList(batches: readonly Batch[]): ListConfig | undefined {
  for (const op of batches.flatMap((batch) => batch.ops).reverse()) {
    if (op.op === "create" && "view" in op.kind && op.kind.view.list)
      return op.kind.view.list;
    if (op.op === "patch" && typeof op.props.list === "object")
      return op.props.list.set;
  }
  return undefined;
}

/** Every label of a menu bar in document order, menus before their items. */
function labels(menu: MenuBar | null | undefined): string[] {
  const walk = (items: readonly MenuItem[]): string[] =>
    items.flatMap((item) =>
      "items" in item
        ? [item.label, ...walk(item.items)]
        : "label" in item
          ? [item.label]
          : [],
    );
  return (menu?.menus ?? []).flatMap((entry) =>
    "label" in entry ? [entry.label, ...walk(entry.items)] : [],
  );
}

const LONE = "x\ud83d";
const EMOJI = "\u{1f600}";

describe.each(["production", "development"] as const)("%s", (flavour) => {
  describe.each(moments)("on %s", (_, values) => {
    test.each([
      ["1025 ASCII bytes", "a".repeat(1025), "a".repeat(1024)],
      ["1026 two-byte bytes", "\u00e9".repeat(513), "\u00e9".repeat(512)],
      ["1028 emoji bytes", EMOJI.repeat(257), EMOJI.repeat(256)],
      // A cut never splits a pair: 1 + 255 * 4 bytes, one byte short of the next emoji.
      [
        "1025 bytes ending in emoji",
        `a${EMOJI.repeat(256)}`,
        `a${EMOJI.repeat(255)}`,
      ],
      ["a newline", "first line\nsecond", "first line second"],
      ["CRLF", "a\r\nb", "a  b"],
      ["a tab", "a\tb", "a b"],
      ["NUL", "a\0b", "a b"],
      ["DEL", "a\u007fb", "a b"],
      ["C1 NEL", "a\u0085b", "a b"],
      ["C1 APC", "a\u009fb", "a b"],
      ["a lone high surrogate", LONE, "x\ufffd"],
      ["a lone low surrogate", "\udc00x", "\ufffdx"],
      ["the empty string", "", ""],
      ["NBSP and LINE SEPARATOR", "a\u00a0b\u2028c", "a\u00a0b\u2028c"],
    ])("a window title with %s is shown repaired", (_, bad, shown) => {
      const result = play(flavour, "title", values("ok", bad));
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(false);
      expect(lastTitle(result.batches)).toBe(shown);
    });

    test("a BigInt window title is shown as its decimal text", () => {
      const result = play(flavour, "title", values("ok", 10n));
      expect(result.refused).toEqual([]);
      expect(lastTitle(result.batches)).toBe("10");
    });

    test.each([
      ["257 ASCII bytes", "a".repeat(257), "a".repeat(256)],
      ["258 two-byte bytes", "\u00e9".repeat(129), "\u00e9".repeat(128)],
      ["a newline", "two\nlines", "two lines"],
      ["nothing", "", " "],
      ["a lone surrogate", LONE, "x\ufffd"],
      // Through `any`: a BigInt would otherwise throw in JSON.stringify at flush.
      ["a BigInt", 10n, "10"],
    ])("a menu label with %s is shown repaired", (_, bad, shown) => {
      const menu = (label: unknown) => ({
        menu: label,
        items: [
          { label, shortcut: "cmd+o" },
          { label, items: [{ label }] },
        ],
      });
      const result = play(flavour, "menu", values(menu("ok"), menu(bad)));
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(false);
      expect(labels(lastMenu(result.batches))).toEqual([
        shown,
        shown,
        shown,
        shown,
      ]);
    });

    const shortcuts = (...shortcut: string[]) => ({
      items: shortcut.map((each, index) => ({
        label: `c${index}`,
        shortcut: each,
      })),
    });
    // 129 shortcuts none of which is reserved: no plain cmd with a, c, h, m, q, v, w, x or z.
    const keys = "bdefgijklnoprstuy0123456789-=[];',.";
    const many = Array.from(
      { length: 129 },
      (_, index) =>
        `${["cmd", "ctrl", "cmd+ctrl", "cmd+alt"][Math.floor(index / keys.length)]}+${keys[index % keys.length]}`,
    );
    test.each([
      ["reserved cmd+w", ["cmd+w"], /"cmd\+w" is reserved/],
      ["reserved Cmd+Shift+Z", ["Cmd+Shift+Z"], /"Cmd\+Shift\+Z" is reserved/],
      ["cmd+enter", ["cmd+enter"], /"cmd\+enter" has an unknown key/],
      ["cmd+plus", ["cmd+plus"], /"cmd\+plus" has an unknown key/],
      ["cmd+f21", ["cmd+f21"], /"cmd\+f21" has an unknown key/],
      ["an empty one", [""], /"" has an unknown key/],
      ["a bare o", ["o"], /"o" needs cmd or ctrl/],
      ["shift+space", ["shift+space"], /"shift\+space" needs cmd or ctrl/],
      ["cmd+o twice", ["cmd+o", "cmd+o"], /"cmd\+o" is used twice/],
      [
        "cmd+shift+n twice in two orders",
        ["shift+cmd+n", "cmd+shift+n"],
        /"cmd\+shift\+n" is used twice/,
      ],
      ["129 distinct shortcuts", many, /more than 128 shortcuts/],
    ])("a menu with %s is refused at render", (_, bad, message) => {
      const result = play(
        flavour,
        "menu",
        values(shortcuts("cmd+o"), shortcuts(...bad)),
      );
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(true);
      expect(String(result.errors.flat())).toMatch(message);
      // The owner is gone with the boundary's children: native's default menu bar.
      expect(lastMenu(result.batches) ?? null).toBeNull();
    });

    test("shortcuts without cmd or ctrl that native takes are shown", () => {
      const result = play(
        flavour,
        "menu",
        values(shortcuts("cmd+o"), shortcuts("escape", "f5", "shift+up")),
      );
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(false);
    });

    test("labels over 64 KiB in all are refused at render with their count", () => {
      // 300 labels of 240 bytes each: 72,000 bytes, every one within the per-label limit.
      const items = Array.from({ length: 300 }, () => ({
        label: "a".repeat(240),
      }));
      const result = play(
        flavour,
        "menu",
        values({ items: [{ label: "x" }] }, { menu: "File", items }),
      );
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(true);
      expect(String(result.errors.flat())).toMatch(/72004 UTF-8 bytes/);
    });

    test("a controlled selection naming a deleted row is ignored", () => {
      const rows = (count: number) =>
        Array.from({ length: count }, (_, index) => `k${index}`);
      const result = play(flavour, "selection", values(rows(6), rows(3)));
      expect(result.refused).toEqual([]);
      expect(result.fallback).toBe(false);
    });
  });
});

describe.each(moments)("on %s", (_, values) => {
  // Production repairs; development keeps its throw at render, so a boundary shows.
  test.each([
    [[0, 5], [0]],
    [
      [2, 1],
      [1, 2],
    ],
    [[-1], []],
    [[1.5, 2], [2]],
    [[1, 1], [1]],
    [[Number.NaN, 0], [0]],
  ])("stickyHeaderIndices %j are sent as %j", (bad, sent) => {
    const good = { data: ["a", "b", "c"], sticky: [0] };
    const value = { data: ["a", "b", "c"], sticky: bad };
    const production = play("production", "sticky", values(good, value));
    expect(production.refused).toEqual([]);
    expect(production.fallback).toBe(false);
    const metadata = lastList(production.batches)?.row_metadata ?? [];
    expect(metadata.map((entry) => entry.index)).toEqual(sent);
    expect(play("development", "sticky", values(good, value)).fallback).toBe(
      true,
    );
  });

  test("stickyHeaderIndices past data that shrinks are dropped", () => {
    const sticky = [0, 5];
    const result = play(
      "production",
      "sticky",
      values(
        { data: ["a", "b", "c", "d", "e", "f"], sticky },
        { data: ["a", "b", "c"], sticky },
      ),
    );
    expect(result.refused).toEqual([]);
    expect(result.fallback).toBe(false);
  });

  // Keys are each item's first letter: "a" and "a!" share one.
  const before = ["a", "b", "c", "d", "a!", "b!"];
  const after = ["n", "b!", "a!", "d", "c", "b", "a"];
  test.each(["windowed", "selectable", "sections"])(
    "a %s list with repeated keys keeps native's rows",
    (name) => {
      for (const edit of [after, before.slice(2), [...before].reverse()]) {
        const production = play("production", name, values(before, edit));
        expect(production.refused).toEqual([]);
        expect(production.fallback).toBe(false);
      }
      expect(play("development", name, values(before, after)).fallback).toBe(
        true,
      );
    },
  );

  test("a repeated key stays unique when another row's own key looks repaired", () => {
    // Row 1 repeats "a" and becomes "a\0" + "1", which row 2 has as its own key.
    const keys = ["a", "a", "a\u{0}1", "b"];
    // Row 2 repeats "a", but row 1 already has "a\0" + "2", so it lengthens; row 4
    // has that longer key as its own.
    const edited = ["a", "a\u{0}2", "a", "b", "a\u{0}2\u{0}", "n"];
    // React keeps or drops the wrong rows only when a later edit moves them.
    const reversed = [...edited].reverse();
    for (const edit of [reversed, edited.slice(1), ["m", ...reversed]]) {
      const production = play("production", "exact", [
        ...values(keys, edited),
        edit,
      ]);
      expect(production.refused).toEqual([]);
      expect(production.fallback).toBe(false);
    }
  });
});
