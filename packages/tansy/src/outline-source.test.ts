import { build } from "esbuild";
import { describe, expect, test } from "vitest";
import {
  OutlineIndex,
  type OutlineItem,
  OutlineSource,
  type OutlineWork,
} from "./outline-source.js";

type Item = OutlineItem<number>;
const item = (key: string, children?: readonly Item[]): Item => ({
  key,
  value: Number(key) || 0,
  ...(children === undefined ? {} : { children }),
});
const malformed = (value: unknown): readonly Item[] => value as readonly Item[];
const work = (): OutlineWork => ({ sequenceNodes: 0, expansionNodes: 0 });
const keys = (source: OutlineSource<number>): string[] => {
  const reader = source.cursor(0);
  return Array.from({ length: source.count }, (_, index) =>
    reader.keyAt(index),
  );
};

function reference(
  items: readonly Item[],
  expanded: ReadonlySet<string>,
): { key: string; level: number; expanded: boolean; expandable: boolean }[] {
  const rows: ReturnType<typeof reference> = [];
  const visit = (children: readonly Item[], level: number): void => {
    for (const child of children) {
      const expandable = (child.children?.length ?? 0) > 0;
      const open = expandable && expanded.has(child.key);
      rows.push({ key: child.key, level, expanded: open, expandable });
      if (open) visit(child.children ?? [], level + 1);
    }
  };
  visit(items, 1);
  return rows;
}

function assertReference(
  source: OutlineSource<number>,
  items: readonly Item[],
  expanded: ReadonlySet<string>,
): void {
  const expected = reference(items, expanded);
  expect(source.count).toBe(expected.length);
  const forward = source.cursor(0);
  const backward = source.cursor(source.count - 1);
  for (let index = 0; index < source.count; index++) {
    const row = source.itemAt(index);
    expect({
      key: row.key,
      level: row.level,
      expanded: row.expanded,
      expandable: row.expandable,
    }).toEqual(expected[index]);
    expect(source.rankOf(row.key)).toBe(index);
    expect(forward.keyAt(index)).toBe(row.key);
    expect(forward.identityAt(index)).toBe(row);
    const reverseIndex = source.count - index - 1;
    expect(backward.keyAt(reverseIndex)).toBe(source.keyAt(reverseIndex));
  }
  expect([...source.expandedKeys()].sort()).toEqual([...expanded].sort());
}

describe("outline validation", () => {
  test.each([
    ["non-array items", {}],
    ["non-object item", [null]],
    ["sparse items", new Array(1)],
    ["duplicate keys", [item("a"), item("a")]],
    ["non-string key", [{ key: 5, value: 0 }]],
    ["empty key", [item("")]],
    ["non-array children", [{ key: "a", value: 0, children: {} }]],
    ["null children", [{ key: "a", value: 0, children: null }]],
  ])("rejects %s", (_, input) => {
    expect(() => OutlineIndex.from(malformed(input))).toThrow(TypeError);
  });

  test("rejects aliases and cycles", () => {
    const shared = item("shared");
    expect(() =>
      OutlineIndex.from([item("a", [shared]), item("b", [shared])]),
    ).toThrow(/shared-node/);
    const children: Item[] = [];
    const cyclic = item("cycle", children);
    children.push(cyclic);
    expect(() => OutlineIndex.from([cyclic])).toThrow(/cycle/);
  });

  test("rejects excessive counts before reading descendant slots", () => {
    const excessive = new Array<Item>(2 ** 24 + 1);
    Object.defineProperty(excessive, 0, {
      get() {
        throw new Error("must not read");
      },
    });
    expect(() => OutlineIndex.from(excessive)).toThrow(/count exceeds/);
    const descendants = new Array<Item>(2 ** 24);
    Object.defineProperty(descendants, 0, {
      get() {
        throw new Error("must not read");
      },
    });
    expect(() => OutlineIndex.from([item("root", descendants)])).toThrow(
      /count exceeds/,
    );
  });

  test("100k hostile depth fails with a RangeError rather than stack overflow", () => {
    let nested = item("99999");
    for (let index = 99998; index >= 0; index--)
      nested = item(String(index), [nested]);
    expect(() => OutlineIndex.from([nested])).toThrow(
      new RangeError("Outline depth exceeds 4096"),
    );
  });

  test("accepts the exact depth limit and caches immutable topology", () => {
    let nested = item("4095");
    for (let index = 4094; index >= 0; index--)
      nested = item(String(index), [nested]);
    const items = [nested];
    const index = OutlineIndex.from(items);
    expect(index.count).toBe(4096);
    expect(index.get("4095")?.level).toBe(4096);
    expect(OutlineIndex.from(items)).toBe(index);
    expect(OutlineIndex.from([...items])).not.toBe(index);
    expect(Object.isFrozen(index.get("0"))).toBe(true);
    const allOpen = OutlineSource.from(
      items,
      Array.from({ length: 4095 }, (_, position) => String(position)),
    );
    expect(allOpen.count).toBe(4096);
    expect(allOpen.keyAt(4095)).toBe("4095");
    expect(allOpen.collapse("0").splice).toEqual({
      index: 1,
      removed: 4095,
      inserted: 0,
    });
  });

  test("records full preorder, parents, levels and subtree boundaries", () => {
    const index = OutlineIndex.from([
      item("a", [item("b", [item("c")]), item("d")]),
      item("e"),
    ]);
    expect(
      Array.from({ length: index.count }, (_, position) => index.at(position)),
    ).toEqual([
      {
        key: "a",
        value: 0,
        parent: null,
        level: 1,
        position: 0,
        subtreeSize: 4,
        expandable: true,
      },
      {
        key: "b",
        value: 0,
        parent: "a",
        level: 2,
        position: 1,
        subtreeSize: 2,
        expandable: true,
      },
      {
        key: "c",
        value: 0,
        parent: "b",
        level: 3,
        position: 2,
        subtreeSize: 1,
        expandable: false,
      },
      {
        key: "d",
        value: 0,
        parent: "a",
        level: 2,
        position: 3,
        subtreeSize: 1,
        expandable: false,
      },
      {
        key: "e",
        value: 0,
        parent: null,
        level: 1,
        position: 4,
        subtreeSize: 1,
        expandable: false,
      },
    ]);
    expect(() => index.at(-1)).toThrow(RangeError);
    expect(() => index.at(5)).toThrow(RangeError);
  });
});

describe("persistent visible outline", () => {
  test("handles empty sources, invalid ranks and no-op toggles", () => {
    const empty = OutlineSource.from<number>([]);
    expect(empty.count).toBe(0);
    expect(empty.cursor(-1)).toBeDefined();
    expect(empty.rankOf("unknown")).toBeUndefined();
    expect(empty.expand("unknown")).toEqual({ source: empty, splice: null });
    expect(() => empty.itemAt(0)).toThrow(RangeError);
    const source = OutlineSource.from([item("a"), item("b", [item("c")])]);
    expect(source.expand("a").source).toBe(source);
    expect(source.collapse("b").source).toBe(source);
    expect(source.expand("c").source).toBe(source);
    for (const invalid of [-1, 2, 0.5, Number.NaN]) {
      expect(() => source.itemAt(invalid)).toThrow(RangeError);
      expect(() => source.cursor(0).keyAt(invalid)).toThrow(RangeError);
    }
    expect(() => OutlineSource.from([item("a")], ["a"])).toThrow(TypeError);
    expect(() => OutlineSource.from([item("a")], ["unknown"])).toThrow(
      TypeError,
    );
  });

  test("retains hidden expansion and old row identities and snapshots", () => {
    const items = [item("a", [item("b", [item("c")])]), item("d")];
    const initial = OutlineSource.from(items, ["a", "b"]);
    const collapsed = initial.collapse("a");
    expect(collapsed.splice).toEqual({ index: 1, removed: 2, inserted: 0 });
    expect(collapsed.source.isExpanded("b")).toBe(true);
    expect(collapsed.source.rankOf("b")).toBeUndefined();
    expect(collapsed.source.expand("b").source).toBe(collapsed.source);
    const reopened = collapsed.source.expand("a");
    expect(reopened.splice).toEqual({ index: 1, removed: 0, inserted: 2 });
    expect(keys(initial)).toEqual(["a", "b", "c", "d"]);
    expect(keys(collapsed.source)).toEqual(["a", "d"]);
    expect(keys(reopened.source)).toEqual(keys(initial));
    expect(reopened.source.snapshot).not.toBe(initial.snapshot);
    expect(reopened.source.identityAt(3)).toBe(initial.identityAt(3));
    expect(initial.isExpanded("a")).toBe(true);
    expect(collapsed.source.isExpanded("unknown")).toBe(false);
  });

  test("matches naive preorder and exact splices through 2500 seeded edits", () => {
    let seed = 0x812342;
    const random = (limit: number): number => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed % limit;
    };
    const nodes: { key: string; value: number; children: Item[] }[] = [];
    const roots: Item[] = [];
    for (let index = 0; index < 240; index++) {
      const node = { key: String(index), value: index, children: [] };
      const parent = nodes[random(nodes.length + 15)];
      if (parent === undefined) roots.push(node);
      else parent.children.push(node);
      nodes.push(node);
    }
    let source = OutlineSource.from(roots);
    const expanded = new Set<string>();
    const historical: { source: OutlineSource<number>; keys: string[] }[] = [];
    for (let operation = 0; operation < 2500; operation++) {
      const before = keys(source);
      const key = String(random(nodes.length));
      const expand = random(3) !== 0;
      const rank = source.rankOf(key);
      const entry = source.index.get(key);
      const changes =
        rank !== undefined && entry?.expandable && expanded.has(key) !== expand;
      const edit = expand ? source.expand(key) : source.collapse(key);
      if (changes) {
        if (expand) expanded.add(key);
        else expanded.delete(key);
        expect(edit.splice?.index).toBe((rank ?? 0) + 1);
      } else expect(edit).toEqual({ source, splice: null });
      source = edit.source;
      if (edit.splice !== null) {
        const { index, removed, inserted } = edit.splice;
        before.splice(
          index,
          removed,
          ...keys(source).slice(index, index + inserted),
        );
        expect(before).toEqual(keys(source));
      }
      assertReference(source, roots, expanded);
      if (operation % 250 === 0)
        historical.push({ source, keys: keys(source) });
    }
    for (const snapshot of historical)
      expect(keys(snapshot.source)).toEqual(snapshot.keys);
  });

  test("million-item small toggle and rank visit logarithmic paths only", () => {
    const roots: Item[] = Array.from({ length: 999999 }, (_, index) =>
      item(String(index)),
    );
    roots[500000] = item("500000", [item("child")]);
    const source = OutlineSource.from(roots);
    const rankWork = work();
    expect(source.rankOf("999998", rankWork)).toBe(999998);
    expect(rankWork.sequenceNodes).toBeLessThanOrEqual(20);
    const expandWork = work();
    const expanded = source.expand("500000", expandWork);
    expect(expanded.source.count).toBe(1000000);
    expect(expanded.splice).toEqual({ index: 500001, removed: 0, inserted: 1 });
    expect(expandWork.sequenceNodes).toBeLessThanOrEqual(256 + 1);
    expect(expandWork.expansionNodes).toBeLessThanOrEqual(73);
    const collapseWork = work();
    const collapsed = expanded.source.collapse("500000", collapseWork);
    expect(collapsed.splice).toEqual({
      index: 500001,
      removed: 1,
      inserted: 0,
    });
    expect(collapseWork.sequenceNodes).toBeLessThanOrEqual(256 + 1);
    expect(collapseWork.expansionNodes).toBeLessThanOrEqual(49);
    expect(source.count).toBe(999999);
    expect(source.rankOf("child")).toBeUndefined();
    expect(expanded.source.rankOf("child")).toBe(500001);
    const cursorWork = work();
    const reader = expanded.source.cursor(499990, cursorWork);
    for (let index = 499990; index < 500030; index++)
      expect(reader.keyAt(index)).toBe(expanded.source.keyAt(index));
    expect(cursorWork.sequenceNodes).toBeLessThanOrEqual(2 * 20 + 3 * 40);
    console.info("outline million-item visits", {
      cursor: cursorWork,
      rank: rankWork,
      expand: expandWork,
      collapse: collapseWork,
    });
  });
});

test("a toggle preserves a large retained expansion value without traversing it", () => {
  const items = Array.from({ length: 32768 }, (_, index) =>
    item(String(index), [item(`child-${index}`)]),
  );
  const source = OutlineSource.from(
    items,
    items.map((entry) => entry.key),
  );
  const toggleWork = work();
  const collapsed = source.collapse("16384", toggleWork).source;
  expect(toggleWork.sequenceNodes).toBeLessThanOrEqual(256);
  expect(toggleWork.expansionNodes).toBe(49);
  expect([...collapsed.expandedKeys()]).toHaveLength(32767);
  expect(source.isExpanded("16384")).toBe(true);
  expect(collapsed.isExpanded("16384")).toBe(false);
  expect(collapsed.isExpanded("32767")).toBe(true);
  expect(collapsed.expand("16384").source.count).toBe(source.count);
});

test("wide expansion visits only exposed rows and keeps unrelated structure shared", () => {
  const children = Array.from({ length: 10000 }, (_, index) =>
    item(`child-${index}`),
  );
  const items = Array.from({ length: 10000 }, (_, index) =>
    item(String(index)),
  );
  items[5000] = item("5000", children);
  const source = OutlineSource.from(items);
  const toggleWork = work();
  const edit = source.expand("5000", toggleWork);
  expect(edit.splice).toEqual({ index: 5001, removed: 0, inserted: 10000 });
  expect(toggleWork.sequenceNodes).toBeLessThanOrEqual(256 + children.length);
  expect(toggleWork.expansionNodes).toBeLessThanOrEqual(
    49 + 24 * children.length,
  );
  const hidden = edit.source.collapse("5000").source;
  expect(hidden.count).toBe(source.count);
  const changed = edit.source.cursor(5001);
  expect(changed.keyAt(5001)).toBe("child-0");
  expect(changed.keyAt(15000)).toBe("child-9999");
  expect(changed.keyAt(5)).toBe("5");
  expect(source.identityAt(9999)).toBe(hidden.identityAt(9999));
});

test("the private outline source is absent from the package bundle", async () => {
  const result = await build({
    entryPoints: ["packages/tansy/src/index.ts"],
    bundle: true,
    write: false,
    metafile: true,
    platform: "neutral",
    external: ["react", "react-reconciler"],
    define: { "process.env.NODE_ENV": '"production"' },
  });
  expect(Object.keys(result.metafile?.inputs ?? {})).not.toContain(
    "packages/tansy/src/outline-source.ts",
  );
});

test("edits preserve AVL balance and physically share untouched branches", () => {
  interface Node {
    readonly left: Node | null;
    readonly right: Node | null;
    readonly row: { readonly position: number };
    readonly height: number;
    readonly count: number;
  }
  const inspect = (source: OutlineSource<number>): Set<Node> => {
    const visited = new Set<Node>();
    const walk = (
      node: Node | null,
      lower: number,
      upper: number,
    ): { height: number; count: number } => {
      if (node === null) return { height: 0, count: 0 };
      visited.add(node);
      expect(node.row.position).toBeGreaterThan(lower);
      expect(node.row.position).toBeLessThan(upper);
      const left = walk(node.left, lower, node.row.position);
      const right = walk(node.right, node.row.position, upper);
      expect(Math.abs(left.height - right.height)).toBeLessThanOrEqual(1);
      expect(node.height).toBe(1 + Math.max(left.height, right.height));
      expect(node.count).toBe(1 + left.count + right.count);
      expect(Object.isFrozen(node)).toBe(true);
      return { height: node.height, count: node.count };
    };
    // Tests inspect private storage to check persistence and balancing directly.
    walk((source as unknown as { root: Node | null }).root, -1, Infinity);
    return visited;
  };
  const items = Array.from({ length: 1024 }, (_, index) =>
    item(String(index), [item(`child-${index}`)]),
  );
  let source = OutlineSource.from(items);
  for (const key of ["0", "1023", "512", "128", "900", "700"]) {
    const before = inspect(source);
    const next = source.expand(key).source;
    const after = inspect(next);
    let shared = 0;
    for (const node of after) if (before.has(node)) shared++;
    expect(shared).toBeGreaterThan(source.count - 80);
    source = next;
  }
  for (const key of ["512", "0", "128", "1023", "900", "700"]) {
    source = source.collapse(key).source;
    inspect(source);
  }
});
