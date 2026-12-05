import { build } from "esbuild";
import { Children, Fragment, isValidElement, type ReactNode } from "react";
import { expect, test } from "vitest";
import {
  governingStickyRow,
  type ListProps,
  listWindowRuns,
  List as PublicList,
  renderIndexedList,
  requestedListWindow,
  stickyBoundaries,
} from "./list.js";
import type { ListRowMetadata } from "./protocol.js";

function List<T>(props: ListProps<T>): ReactNode {
  const boundary = PublicList(props);
  if (!isValidElement<Parameters<typeof renderIndexedList<T>>[0]>(boundary))
    throw new Error("Missing List boundary");
  return renderIndexedList(boundary.props);
}

/** The rows of a List View's children, which sit under one keyed Fragment. */
function listRows(children: ReactNode): ReactNode[] {
  const [rows, ...rest] = Children.toArray(children);
  if (
    rest.length > 0 ||
    !isValidElement<{ children: ReactNode }>(rows) ||
    rows.type !== Fragment
  )
    throw Error("Missing List rows Fragment");
  return Children.toArray(rows.props.children);
}

const props = {
  data: ["a", "b"],
  keyExtractor: (item: string) => item,
  renderItem: ({ item }: { item: string; index: number }) => item,
  itemExtent: 40,
};

test("List reports duplicate keys in development", () => {
  expect(() => List({ ...props, data: ["a", "a"] })).toThrow(
    /duplicate key: a/,
  );
});

for (const value of [0, -1, NaN, Infinity, 16777217]) {
  test(`itemExtent rejects ${value} with its prop name`, () => {
    expect(() => List({ ...props, itemExtent: value })).toThrow(/itemExtent/);
  });
}
for (const value of [-1, NaN, Infinity, 16777217]) {
  test(`overscan rejects ${value} with its prop name`, () => {
    expect(() => List({ ...props, overscan: value })).toThrow(/overscan/);
  });
}
test("List accepts inclusive maxima and zero overscan", () => {
  expect(() =>
    List({ ...props, itemExtent: 16777216, overscan: 0 }),
  ).not.toThrow();
  expect(() =>
    List({ ...props, overscan: 16777216, horizontal: true }),
  ).not.toThrow();
});

test("List wraps every result in a keyed host View and carries viewport props", () => {
  const calls: { item: string; index: number }[] = [];
  const element = List({
    ...props,
    horizontal: true,
    overscan: 24,
    hidden: true,
    accessibilityLabel: "Inbox",
    style: { gap: 2 },
    renderItem(info) {
      calls.push(info);
      return info.index === 0 ? null : [null, null];
    },
  });
  if (
    !isValidElement<{
      list: unknown;
      scroll: string;
      hidden: boolean;
      accessibilityLabel: string;
      style: unknown;
      children: ReactNode;
    }>(element)
  )
    throw Error("Missing list View");
  expect(element.type).toBe("View");
  expect(element.props.list).toEqual({
    axis: "horizontal",
    item_extent: 40,
    overscan: 24,
  });
  expect(element.props.scroll).toBe("none");
  expect(element.props.hidden).toBe(true);
  expect(element.props.accessibilityLabel).toBe("Inbox");
  expect(element.props.style).toEqual({ gap: 2 });
  const rows = listRows(element.props.children);
  expect(rows).toHaveLength(2);
  for (const row of rows) {
    if (!isValidElement(row)) throw Error("Missing row View");
    expect(row.type).toBe("View");
    expect(row.key).toBeTruthy();
  }
  expect(calls).toEqual([
    { item: "a", index: 0, selected: false },
    { item: "b", index: 1, selected: false },
  ]);
});

test("production List bundles omit duplicate key checks", async () => {
  const result = await build({
    stdin: {
      contents: 'export { List } from "./list.ts";',
      resolveDir: new URL(".", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "esm",
    platform: "neutral",
    define: { "process.env.NODE_ENV": '"production"' },
    minify: true,
  });
  expect(result.outputFiles[0]?.text).not.toContain("duplicate key");
  // Selection resolution needs a Set in production; only diagnostics are dev-only.
  expect(result.outputFiles[0]?.text).not.toContain("unknown key");
});

test("List accepts a measured sizing hint and emits the exclusive wire shape", () => {
  const { itemExtent: _, ...common } = props;
  const element = List({ ...common, estimatedItemExtent: 56 });
  expect(
    isValidElement<{ list: unknown }>(element) && element.props.list,
  ).toEqual({ axis: "vertical", estimated_item_extent: 56 });
});

for (const value of [0, -1, NaN, Infinity, 16777217, null, undefined]) {
  test(`estimatedItemExtent rejects ${value}`, () => {
    const { itemExtent: _, ...common } = props;
    // Reflect simulates an untyped JavaScript caller without weakening the public type.
    expect(() =>
      Reflect.apply(List, undefined, [
        { ...common, estimatedItemExtent: value },
      ]),
    ).toThrow(/estimatedItemExtent/);
  });
}

test("List rejects both and neither extent even from untyped callers", () => {
  const { itemExtent: _, ...common } = props;
  for (const invalid of [
    common,
    { ...props, estimatedItemExtent: 40 },
    { ...props, estimatedItemExtent: undefined },
  ]) {
    expect(() => Reflect.apply(List, undefined, [invalid])).toThrow(
      /exactly one/,
    );
  }
});

test("getItemAccessibility declares each wrapper row, outside renderItem, and keyExtractor keys win", () => {
  const calls: [string, number][] = [];
  const element = List({
    ...props,
    getItemAccessibility(item, index) {
      calls.push([item, index]);
      // A non-literal result skips excess-property checks, as untyped JS would.
      const declared = { accessibilityLabel: `Row ${item}`, key: "spoofed" };
      return declared;
    },
  });
  if (!isValidElement<{ children: ReactNode }>(element))
    throw Error("Missing list View");
  const rows = listRows(element.props.children);
  expect(
    rows.map((row) =>
      isValidElement<{ accessibilityLabel: string; children: ReactNode }>(row)
        ? [row.key, row.props.accessibilityLabel, row.props.children]
        : undefined,
    ),
  ).toEqual([
    [".$a", "Row a", "a"],
    [".$b", "Row b", "b"],
  ]);
  expect(calls).toEqual([
    ["a", 0],
    ["b", 1],
  ]);
});

for (const value of [-1, 1.5, NaN, Infinity, "2", null]) {
  test(`initialNumToRender rejects ${value}`, () => {
    expect(() =>
      Reflect.apply(List, undefined, [{ ...props, initialNumToRender: value }]),
    ).toThrow(/initialNumToRender/);
  });
}

test("range requests reject stale revisions and identical windows", () => {
  const committed = {
    revision: 3,
    count: 50,
    window: { start: 10, end: 20, focus: null },
  };
  expect(
    requestedListWindow(
      { revision: 2, start: 30, end: 40, focus: null },
      committed,
    ),
  ).toBeUndefined();
  expect(
    requestedListWindow({ revision: 3, ...committed.window }, committed),
  ).toBeUndefined();
  expect(
    requestedListWindow(
      { revision: 3, start: 30, end: 40, focus: 15 },
      committed,
    ),
  ).toEqual({ start: 30, end: 40, focus: 15 });
});

test("range requests outside the committed count are ignored, not clamped", () => {
  const committed = {
    revision: 3,
    count: 50,
    window: { start: 10, end: 20, focus: null },
  };
  for (const request of [
    { start: 40, end: 51, focus: null },
    { start: 60, end: 60, focus: null },
    { start: 30, end: 40, focus: 50 },
    { start: 30, end: 40, focus: 1000 },
  ])
    expect(
      requestedListWindow({ revision: 3, ...request }, committed),
    ).toBeUndefined();
  // The last row and the full extent remain requestable.
  expect(
    requestedListWindow(
      { revision: 3, start: 0, end: 50, focus: 49 },
      committed,
    ),
  ).toEqual({ start: 0, end: 50, focus: 49 });
  expect(
    requestedListWindow(
      { revision: 3, start: 0, end: 0, focus: null },
      { ...committed, count: 0 },
    ),
  ).toEqual({ start: 0, end: 0, focus: null });
});

test("runs include a pin before or after the reservoir exactly once", () => {
  expect(listWindowRuns({ start: 10, end: 20, focus: 2 })).toEqual([
    { start: 2, count: 1 },
    { start: 10, count: 10 },
  ]);
  expect(listWindowRuns({ start: 10, end: 20, focus: 25 })).toEqual([
    { start: 10, count: 10 },
    { start: 25, count: 1 },
  ]);
  expect(listWindowRuns({ start: 10, end: 20, focus: 15 })).toEqual([
    { start: 10, count: 10 },
  ]);
  expect(listWindowRuns({ start: 10, end: 10, focus: 15 })).toEqual([
    { start: 15, count: 1 },
  ]);
});

test("a sticky pin and a focus pin merge into at most three sorted runs", () => {
  const range = { start: 10, end: 20 };
  expect(listWindowRuns({ ...range, focus: 25 }, 4)).toEqual([
    { start: 4, count: 1 },
    { start: 10, count: 10 },
    { start: 25, count: 1 },
  ]);
  // A focus pin before the header pin still sorts first.
  expect(listWindowRuns({ ...range, focus: 2 }, 4)).toEqual([
    { start: 2, count: 1 },
    { start: 4, count: 1 },
    { start: 10, count: 10 },
  ]);
  expect(listWindowRuns({ ...range, focus: 4 }, 4)).toEqual([
    { start: 4, count: 1 },
    { start: 10, count: 10 },
  ]);
  expect(listWindowRuns({ ...range, focus: 15 }, 4)).toEqual([
    { start: 4, count: 1 },
    { start: 10, count: 10 },
  ]);
  expect(listWindowRuns({ ...range, focus: null }, 10)).toEqual([
    { start: 10, count: 10 },
  ]);
});

test("the governing sticky row skips decorations and stops at nonsticky headers", () => {
  const boundaries = stickyBoundaries([
    { index: 2, kind: "header", sticky: true },
    { index: 5, kind: "decoration" },
    { index: 6, kind: "decoration" },
    { index: 9, kind: "header" },
    { index: 12, kind: "item", sticky: true },
  ]);
  expect(boundaries.map((entry) => entry.index)).toEqual([2, 9, 12]);
  const governing = [0, 1, 2, 3, 6, 8, 9, 11, 12, 99].map((row) =>
    governingStickyRow(boundaries, row),
  );
  expect(governing).toEqual([null, null, 2, 2, 2, 2, null, null, 12, 12]);
  expect(governingStickyRow(stickyBoundaries(undefined), 5)).toBeNull();
});

test("a table of boundaries only is its own sticky boundary index, not a copy", () => {
  const headers: ListRowMetadata[] = [
    { index: 0, kind: "header", sticky: true },
    { index: 4, kind: "header" },
    { index: 7, kind: "item", sticky: true },
  ];
  expect(stickyBoundaries(headers)).toBe(headers);
  const decorated: ListRowMetadata[] = [
    ...headers,
    { index: 9, kind: "decoration" },
  ];
  expect(stickyBoundaries(decorated)).not.toBe(decorated);
  expect(stickyBoundaries(decorated)).toEqual(headers);
});

test("windowed Lists reject a logical count above the wire cap before rendering", () => {
  const oversized = new Proxy<string[]>([], {
    get(target, property, receiver) {
      return property === "length"
        ? 16777217
        : Reflect.get(target, property, receiver);
    },
  });
  expect(() => List({ ...props, data: oversized, windowed: true })).toThrow(
    /at most 16777216 rows/,
  );
});
