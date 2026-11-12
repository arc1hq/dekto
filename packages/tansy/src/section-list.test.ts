import { expect, test } from "vitest";
import { IndexedList, List } from "./list.js";
import { diffRows } from "./list-diff.js";
import {
  type Section,
  sectionIndex,
  sectionMetadata,
  sectionSource,
} from "./section-list.js";
import { expectGolden, runtime } from "./section-list.test-helper.js";

const sections = [
  { key: "a", data: ["x", "y"] },
  { key: "empty", data: [] },
  { key: "b", data: ["x"] },
];
const scenarios = {
  "section-list-fixed": { itemExtent: 20 },
  "section-list-estimated": { estimatedItemExtent: 20 },
  "section-list-nonsticky": {
    estimatedItemExtent: 20,
    stickySectionHeadersEnabled: false,
  },
  "section-list-null-header": { estimatedItemExtent: 20, nullHeader: true },
  "section-list-windowed": { estimatedItemExtent: 20, windowed: true },
};
for (const [name, options] of Object.entries(scenarios)) {
  test(`golden ${name}`, () => {
    const app = runtime();
    app.show(sections, options);
    if ("windowed" in options) {
      app.request(12, 15);
      const rows = app.batches.at(-1)?.ops.find((op) => op.op === "list_rows");
      // Header 11 governs row 12, so it is mounted as a pin before the range.
      expect(rows).toMatchObject({
        count: 15,
        mounted: [
          { start: 11, count: 1 },
          { start: 12, count: 3 },
        ],
      });
    }
    expectGolden(name, app.batches);
    const declaration = app.batches[0]?.ops.find(
      (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
    );
    expect(
      declaration?.op === "create" &&
        "view" in declaration.kind &&
        declaration.kind.view.list?.row_metadata,
    ).toEqual([
      { index: 0, kind: "decoration" },
      {
        index: 1,
        kind: "header",
        ...("stickySectionHeadersEnabled" in options ? {} : { sticky: true }),
      },
      { index: 4, kind: "decoration" },
      { index: 5, kind: "decoration" },
      { index: 6, kind: "decoration" },
      {
        index: 7,
        kind: "header",
        ...("stickySectionHeadersEnabled" in options ? {} : { sticky: true }),
      },
      { index: 8, kind: "decoration" },
      { index: 9, kind: "decoration" },
      { index: 10, kind: "decoration" },
      {
        index: 11,
        kind: "header",
        ...("stickySectionHeadersEnabled" in options ? {} : { sticky: true }),
      },
      { index: 13, kind: "decoration" },
      { index: 14, kind: "decoration" },
    ]);
    const before = app.batches.length;
    app.show(sections, options);
    expect(app.batches).toHaveLength(before);
    // Recreated equivalent inputs also use canonical metadata equality.
    app.show(
      sections.map((section) => ({ ...section, data: [...section.data] })),
      options,
    );
    expect(app.batches).toHaveLength(before);
  });
}

test("section keys are checked and composed row keys cannot collide", () => {
  expect(() =>
    sectionIndex(
      [sections[0] as Section<string>, sections[0] as Section<string>],
      true,
      true,
      true,
    ),
  ).toThrow(/duplicate section key/);
  const index = sectionIndex(
    [
      { key: "a", data: ["b:item:c"] },
      { key: "a:item:b", data: ["c"] },
    ],
    true,
    true,
    true,
  );
  const source = sectionSource(index, (item) => item);
  expect(
    new Set(
      Array.from({ length: source.count }, (_, position) =>
        source.keyAt(position),
      ),
    ).size,
  ).toBe(source.count);
});

for (const indices of [[0, 0], [1, 0], [-1], [2], [0.5], [NaN], [Infinity]]) {
  test(`List rejects invalid sticky indices ${indices}`, () => {
    expect(() =>
      List({
        data: ["a", "b"],
        keyExtractor: (item) => item,
        renderItem: () => null,
        itemExtent: 20,
        stickyHeaderIndices: indices,
      }),
    ).toThrow(/stickyHeaderIndices/);
  });
}

test("List sticky indices classify items and preserve canonical equality", () => {
  const element = List({
    data: ["a", "b"],
    keyExtractor: (item) => item,
    renderItem: () => null,
    itemExtent: 20,
    stickyHeaderIndices: [0, 1],
  });
  expect(element).toMatchObject({
    props: {
      list: {
        row_metadata: [
          { index: 0, kind: "item", sticky: true },
          { index: 1, kind: "item", sticky: true },
        ],
      },
    },
  });
});

test("seeded section edits match naive flattening, including raw identity collisions", () => {
  let state = 0x10face;
  const random = (limit: number) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state % limit;
  };
  const current: Section<string>[] = [];
  let serial = 0;
  for (let iteration = 0; iteration < 200; iteration++) {
    const previous = sectionSource(
      sectionIndex(current, true, true, true),
      (item) => item,
    );
    if (random(3) === 0 && current.length)
      current.splice(random(current.length), 1);
    else
      current.splice(random(current.length + 1), 0, {
        key: String(serial++),
        data: Array.from({ length: random(6) }, (_, index) => String(index)),
      });
    if (random(2)) current.reverse();
    if (current.length && random(2)) {
      const position = random(current.length);
      const section = current[position] as Section<string>;
      current[position] = {
        ...section,
        data: random(2)
          ? [...section.data, `new:${serial++}`]
          : section.data.slice(1).reverse(),
      };
    }
    const nextIndex = sectionIndex(current, true, true, true);
    const next = sectionSource(nextIndex, (item) => item);
    const naive = current.flatMap((section) =>
      [
        "leading",
        "header",
        ...section.data.map(() => "item"),
        "footer",
        "trailing",
      ].map((kind) => ({ section: section.key, kind })),
    );
    expect(next.count).toBe(naive.length);
    expect(sectionMetadata(nextIndex, false)).toEqual(
      naive.flatMap((row, index) =>
        row.kind === "item"
          ? []
          : [{ index, kind: row.kind === "header" ? "header" : "decoration" }],
      ),
    );
    const keys = Array.from({ length: previous.count }, (_, index) =>
      previous.keyAt(index),
    );
    for (const splice of diffRows(previous, next))
      keys.splice(
        splice.at,
        splice.remove,
        ...Array.from({ length: splice.insert }, (_, offset) =>
          next.keyAt(splice.at + offset),
        ),
      );
    expect(keys).toEqual(
      Array.from({ length: next.count }, (_, index) => next.keyAt(index)),
    );
    for (const direction of [1, -1]) {
      const reader = next.cursor(direction === 1 ? 0 : next.count - 1);
      for (
        let index = direction === 1 ? 0 : next.count - 1;
        index >= 0 && index < next.count;
        index += direction
      )
        expect(reader.keyAt(index)).toBe(next.keyAt(index));
    }
  }
});

test("cursors skip adjacent zero-row sections in both directions", () => {
  const source = sectionSource(
    sectionIndex(
      [
        { key: "a", data: ["a"] },
        { key: "e1", data: [] },
        { key: "e2", data: [] },
        { key: "b", data: ["b"] },
      ],
      false,
      false,
      false,
    ),
    (item) => item,
  );
  for (const start of [0, 1]) {
    const cursor = source.cursor(start);
    expect(cursor.keyAt(start)).toBe(source.keyAt(start));
    expect(cursor.keyAt(1 - start)).toBe(source.keyAt(1 - start));
  }
});

test("1M items in 10k sections touch only the mounted reservoir, requested rows and their header", () => {
  let reads = 0;
  let lengths = 0;
  const data = new Proxy(
    Array.from({ length: 100 }, (_, index) => String(index)),
    {
      get(target, property, receiver) {
        if (property === "length") lengths++;
        if (typeof property === "string" && /^\d+$/.test(property)) reads++;
        return Reflect.get(target, property, receiver);
      },
    },
  );
  const large = Array.from({ length: 10_000 }, (_, index) => ({
    key: String(index),
    data,
  }));
  const app = runtime();
  app.show(large, { windowed: true, estimatedItemExtent: 20 });
  expect(reads).toBeLessThanOrEqual(10);
  const before = reads;
  const beforeLengths = lengths;
  app.request(900_000, 900_010);
  expect(reads - before).toBeLessThanOrEqual(60);
  expect(lengths - beforeLengths).toBeLessThanOrEqual(100);
  expect(
    app.batches.at(-1)?.ops.find((op) => op.op === "list_rows"),
  ).toMatchObject({
    count: 1_040_000,
    // Section 8653 starts at 899_912 (104 rows each); its header is the pin.
    mounted: [
      { start: 899_913, count: 1 },
      { start: 900_000, count: 10 },
    ],
  });
});

test("section overrides, item callbacks and wrapper accessibility use section-local indices", () => {
  const app = runtime();
  app.show(sections, { estimatedItemExtent: 20, overrides: true });
  const serialized = JSON.stringify(app.batches);
  expect(serialized).toContain("override:a:0:x");
  expect(serialized).toContain("override:a:1:y");
  expect(serialized).toContain("override-separator:a:x:y");
  expect(serialized).not.toContain("override-separator:a:y:");
  expect(serialized).toContain("b:0:x");
  expect(serialized).toContain("accessible:a:1:y");
  expect(serialized).toContain("accessible:b:0:x");
  expect(serialized).toContain('"role":"header"');
});

test("without optional renderers only item rows remain, and empty sections contribute no rows", () => {
  const app = runtime();
  app.show(sections, {
    itemExtent: 20,
    renderSectionHeader: undefined,
    renderSectionFooter: undefined,
    ItemSeparatorComponent: undefined,
    SectionSeparatorComponent: undefined,
  });
  const declaration = app.batches[0]?.ops.find(
    (op) => op.op === "create" && "view" in op.kind && op.kind.view.list,
  );
  expect(declaration?.op === "create" && declaration.kind).toMatchObject({
    view: { list: { axis: "vertical", item_extent: 20 } },
  });
  expect(JSON.stringify(declaration)).not.toContain("row_metadata");
  expect(JSON.stringify(app.batches)).not.toContain("H:");
  expect(JSON.stringify(app.batches)).not.toContain("F:");
});

test("per-section key extractors win, with development item-key validation scoped to each section", () => {
  const overridden = sectionSource(
    sectionIndex(
      [
        {
          key: "a",
          data: ["same", "same"],
          keyExtractor: (_item, index) => String(index),
        },
      ],
      false,
      false,
      false,
    ),
    () => {
      throw new Error("default extractor used");
    },
  );
  expect(overridden.keyAt(0)).not.toBe(overridden.keyAt(1));
  const duplicate = sectionSource(
    sectionIndex([{ key: "a", data: ["same", "same"] }], false, false, false),
    (item) => item,
  );
  expect(() =>
    IndexedList({ source: duplicate, itemExtent: 20, renderItem: () => null }),
  ).toThrow(/duplicate key/);
  const local = sectionSource(
    sectionIndex(
      [
        { key: "a", data: ["same"] },
        { key: "b", data: ["same"] },
      ],
      false,
      false,
      false,
    ),
    (item) => item,
  );
  expect(() =>
    IndexedList({ source: local, itemExtent: 20, renderItem: () => null }),
  ).not.toThrow();
});
