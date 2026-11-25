import { expect, test } from "vitest";
import { expectGolden } from "./fixture.test-helper.js";
import { governingStickyRow, stickyBoundaries } from "./list.js";
import type { ListRowMetadata } from "./protocol.js";
import { type Section, sectionIndex, sectionMetadata } from "./section-list.js";
import { mountedRuns, runtime } from "./section-list.test-helper.js";

// Headers and items only: a header at 0, 5 and 10, items between, 15 rows.
const plain = {
  estimatedItemExtent: 20,
  windowed: true,
  renderSectionFooter: undefined,
  ItemSeparatorComponent: undefined,
  SectionSeparatorComponent: undefined,
};

function section(key: string, length: number): Section<string> {
  return {
    key,
    data: Array.from({ length }, (_, index) => `${key}${index}`),
  };
}

const [a, b, c, z] = [
  section("a", 4),
  section("b", 4),
  section("c", 4),
  section("z", 2),
] as const;

function created(app: ReturnType<typeof runtime>): string[] {
  return (app.batches.at(-1)?.ops ?? []).flatMap((op) =>
    op.op === "create" && "raw" in op.kind ? [op.kind.raw] : [],
  );
}

test("golden section-list-windowed-pin: the governing header joins the range and focus pins", () => {
  const app = runtime();
  app.show([a, b, c], plain);
  expect(mountedRuns(app.batches[0])).toEqual([{ start: 0, count: 3 }]);
  app.request(7, 9);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 5, count: 1 },
    { start: 7, count: 2 },
  ]);
  expect(created(app)).toEqual(["H:b", "b:1:b1", "b:2:b2"]);
  app.request(7, 9, 1);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 1, count: 1 },
    { start: 5, count: 1 },
    { start: 7, count: 2 },
  ]);
  app.request(7, 9, 12);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 5, count: 1 },
    { start: 7, count: 2 },
    { start: 12, count: 1 },
  ]);
  // Focus on the pinned header itself mounts it once.
  app.request(7, 9, 5);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 5, count: 1 },
    { start: 7, count: 2 },
  ]);
  // A new window whose runs equal the committed ones sends nothing.
  const before = app.batches.length;
  app.request(7, 9);
  expect(app.batches).toHaveLength(before);
  // Focus inside the range adds no run.
  app.request(6, 9, 7);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 5, count: 1 },
    { start: 6, count: 3 },
  ]);
  // A range starting at a header needs no pin.
  app.request(10, 13);
  expect(mountedRuns(app.batches.at(-1))).toEqual([{ start: 10, count: 3 }]);
  expectGolden("section-list-windowed-pin", app.batches);
});

test("golden section-list-windowed-unpinned: nonsticky headers are never pinned", () => {
  const app = runtime();
  app.show([a, b, c], { ...plain, stickySectionHeadersEnabled: false });
  app.request(7, 9);
  expect(mountedRuns(app.batches.at(-1))).toEqual([{ start: 7, count: 2 }]);
  expectGolden("section-list-windowed-unpinned", app.batches);
});

test("golden list-windowed-boundary: a nonsticky header ends the sticky interval, decorations do not", () => {
  const app = runtime();
  const rows = Array.from({ length: 15 }, (_, index) => `r${index}`);
  app.indexed(
    rows,
    [
      { index: 0, kind: "header", sticky: true },
      { index: 5, kind: "header" },
      { index: 10, kind: "header", sticky: true },
      { index: 11, kind: "decoration" },
      { index: 12, kind: "decoration" },
    ],
    { estimatedItemExtent: 20, windowed: true },
  );
  app.request(7, 9);
  expect(mountedRuns(app.batches.at(-1))).toEqual([{ start: 7, count: 2 }]);
  app.request(13, 15);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 10, count: 1 },
    { start: 13, count: 2 },
  ]);
  app.request(2, 4);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 0, count: 1 },
    { start: 2, count: 2 },
  ]);
  expectGolden("list-windowed-boundary", app.batches);
});

test("golden list-windowed-sticky: List.stickyHeaderIndices pins the preceding sticky item", () => {
  const app = runtime();
  const data = Array.from({ length: 12 }, (_, index) => `r${index}`);
  app.list(data, {
    estimatedItemExtent: 20,
    windowed: true,
    stickyHeaderIndices: [0, 6],
  });
  app.request(8, 10);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 6, count: 1 },
    { start: 8, count: 2 },
  ]);
  app.request(3, 5);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 0, count: 1 },
    { start: 3, count: 2 },
  ]);
  app.request(6, 8);
  expect(mountedRuns(app.batches.at(-1))).toEqual([{ start: 6, count: 2 }]);
  expectGolden("list-windowed-sticky", app.batches);
});

test("golden section-list-windowed-edits: section edits in the range answer's commit re-derive the pin", () => {
  const app = runtime();
  app.show([a, b, c], plain);
  // Rows: z 0..2, a 3..7, b 8..12, c 13..17. The range [7,9) maps to [10,12).
  let before = app.batches.length;
  app.post(7, 9);
  app.render([z, a, b, c], plain);
  app.drain();
  expect(app.batches).toHaveLength(before + 1);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 8, count: 1 },
    { start: 10, count: 2 },
  ]);
  // Deleting b, which holds the pinned header, removes most of [10,15). Native keeps
  // c's header (old row 13, three rows below the edge) still, so its viewport starts
  // at row 5: the window refills to [5,10) under a's pinned header.
  before = app.batches.length;
  app.post(10, 15);
  app.render([z, a, c], plain);
  app.drain();
  expect(app.batches).toHaveLength(before + 1);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 3, count: 1 },
    { start: 5, count: 5 },
  ]);
  expect(JSON.stringify(app.batches.at(-1))).not.toContain("H:b");
  // Reordering to z, c, a moves a's header from 3 to 8 with the range [4,6).
  before = app.batches.length;
  app.post(4, 6);
  app.render([z, c, a], plain);
  app.drain();
  expect(app.batches).toHaveLength(before + 1);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 8, count: 1 },
    { start: 9, count: 2 },
  ]);
  // Turning stickiness off in the same commit drops the pin with the table patch.
  before = app.batches.length;
  app.post(10, 12);
  app.render([z, c, a], { ...plain, stickySectionHeadersEnabled: false });
  app.drain();
  expect(app.batches).toHaveLength(before + 1);
  expect(mountedRuns(app.batches.at(-1))).toEqual([{ start: 10, count: 2 }]);
  expect(
    app.batches.at(-1)?.ops.some((op) => op.op === "patch" && op.props.list),
  ).toBe(true);
  // A table change alone, without a request, re-derives the pin too.
  app.show([z, c, a], plain);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 8, count: 1 },
    { start: 10, count: 2 },
  ]);
  // Unchanged inputs and a stale request send nothing.
  before = app.batches.length;
  app.show([z, c, a], plain);
  app.post(0, 3, null, app.revision - 1);
  app.drain();
  expect(app.batches).toHaveLength(before);
  expectGolden("section-list-windowed-edits", app.batches);
});

test("a hidden SectionList still answers requests with its header pin", () => {
  const app = runtime();
  app.show([a, b, c], { ...plain, hidden: true });
  app.request(7, 9);
  expect(mountedRuns(app.batches.at(-1))).toEqual([
    { start: 5, count: 1 },
    { start: 7, count: 2 },
  ]);
});

test("an empty range mounts no header pin", () => {
  const app = runtime();
  app.show([a, b, c], { ...plain, initialNumToRender: 0 });
  expect(mountedRuns(app.batches[0])).toEqual([]);
  app.request(7, 9);
  app.request(7, 7);
  expect(mountedRuns(app.batches.at(-1))).toEqual([]);
});

test("at 1M items in 10k sections the pin reads O(log H) boundaries", () => {
  const large = Array.from({ length: 10_000 }, (_, index) => ({
    key: String(index),
    data: { length: 100 } as readonly string[],
  }));
  const sticky = sectionMetadata(sectionIndex(large, true, true, true), true);
  let reads = 0;
  const boundaries = new Proxy(stickyBoundaries(sticky), {
    get(target, property, receiver) {
      if (typeof property === "string" && /^\d+$/.test(property)) reads++;
      return Reflect.get(target, property, receiver);
    },
  });
  expect(boundaries).toHaveLength(10_000);
  const limit = Math.ceil(Math.log2(boundaries.length + 1)) + 1;
  for (const row of [0, 1, 104, 899_999, 900_000, 1_039_999]) {
    reads = 0;
    const pin = governingStickyRow(boundaries, row);
    expect(reads).toBeLessThanOrEqual(limit);
    // 104 rows per section with the header after the leading separator, which
    // still belongs to the previous section's interval.
    const offset = row % 104;
    const header = row - offset + 1 - (offset === 0 ? 104 : 0);
    expect(pin).toBe(header >= 0 ? header : null);
  }
});

for (const decorated of [false, true])
  test(`a range request never scans the table${decorated ? " past decorations" : ""}: the boundary index is built once per table`, () => {
    const app = runtime();
    const rows = Array.from({ length: 1_000_000 }, (_, index) => `r${index}`);
    let reads = 0;
    const table: ListRowMetadata[] = Array.from(
      { length: 10_000 },
      (_, index): ListRowMetadata[] => [
        { index: index * 100, kind: "header", sticky: true },
        ...(decorated
          ? [{ index: index * 100 + 99, kind: "decoration" as const }]
          : []),
      ],
    ).flat();
    const metadata = new Proxy(table, {
      get(target, property, receiver) {
        if (typeof property === "string" && /^\d+$/.test(property)) reads++;
        return Reflect.get(target, property, receiver);
      },
    });
    app.indexed(rows, metadata, { estimatedItemExtent: 20, windowed: true });
    reads = 0;
    app.request(900_050, 900_060);
    // A table of boundaries only is the boundary index itself, so the pin's binary
    // search reads it; with decorations the index is a copy and reads none of it.
    expect(reads).toBeLessThanOrEqual(
      decorated ? 0 : Math.ceil(Math.log2(table.length + 1)) + 1,
    );
    expect(mountedRuns(app.batches.at(-1))).toEqual([
      { start: 900_000, count: 1 },
      { start: 900_050, count: 10 },
    ]);
  });
