import { build } from "esbuild";
import { describe, expect, test } from "vitest";
import { diffRows, remapRanges } from "./list-diff.js";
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
    expect(forward.identityAt(index)).toBe(source.identityAt(index));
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

  test("an ignored-key callback receives invalid keys and leaves them collapsed", () => {
    const items = [item("a", [item("a1")]), item("b")];
    const ignored: string[] = [];
    const source = OutlineSource.from(items, ["b", "a", "unknown"], (key) =>
      ignored.push(key),
    );
    expect(ignored).toEqual(["b", "unknown"]);
    expect(keys(source)).toEqual(["a", "a1", "b"]);
    expect([...source.expandedKeys()]).toEqual(["a"]);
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
      // Keys, expansion state and exact splices are checked every step; the
      // expensive rank/cursor/metadata cross-check is periodic, independent of load.
      if (operation % 100 === 0 || operation === 2499)
        assertReference(source, roots, expanded);
      else {
        expect(keys(source)).toEqual(
          reference(roots, expanded).map((row) => row.key),
        );
        expect([...source.expandedKeys()].sort()).toEqual([...expanded].sort());
      }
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
    roots[500000] = item(
      "500000",
      Array.from({ length: 10 }, (_, index) => item(`child-${index}`)),
    );
    const source = OutlineSource.from(roots);
    const rankWork = work();
    expect(source.rankOf("999998", rankWork)).toBe(999998);
    expect(rankWork.sequenceNodes).toBeLessThanOrEqual(20);
    const expandWork = work();
    const expanded = source.expand("500000", expandWork);
    expect(expanded.source.count).toBe(1000009);
    expect(expanded.splice).toEqual({
      index: 500001,
      removed: 0,
      inserted: 10,
    });
    expect(expandWork.sequenceNodes).toBeLessThanOrEqual(256 + 1);
    expect(expandWork.expansionNodes).toBeLessThanOrEqual(73);
    const collapseWork = work();
    const collapsed = expanded.source.collapse("500000", collapseWork);
    expect(collapsed.splice).toEqual({
      index: 500001,
      removed: 10,
      inserted: 0,
    });
    expect(collapseWork.sequenceNodes).toBeLessThanOrEqual(256 + 1);
    expect(collapseWork.expansionNodes).toBeLessThanOrEqual(49);
    expect(source.count).toBe(999999);
    expect(source.rankOf("child-0")).toBeUndefined();
    expect(expanded.source.rankOf("child-0")).toBe(500001);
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

test("outline modules reach an app bundle only when it uses OutlineList", async () => {
  // The minified app and the bytes each input contributes; tree-shaken inputs add 0.
  // Both paths come from this file, not vitest's cwd: esbuild resolves the entry from
  // `resolveDir` and keys the metafile relative to `absWorkingDir`.
  const bundleOf = async (app: string) => {
    const result = await build({
      absWorkingDir: new URL("../../..", import.meta.url).pathname,
      stdin: {
        contents: app,
        resolveDir: new URL(".", import.meta.url).pathname,
      },
      bundle: true,
      write: false,
      minify: true,
      metafile: true,
      platform: "neutral",
      external: ["react", "react-reconciler"],
      define: { "process.env.NODE_ENV": '"production"' },
    });
    const output = Object.values(result.metafile?.outputs ?? {})[0];
    return {
      text: result.outputFiles[0]?.text ?? "",
      bytes: (file: string) =>
        output?.inputs[`packages/dekto/src/${file}`]?.bytesInOutput ?? 0,
    };
  };
  const viewOnly = await bundleOf(
    `import {createElement} from 'react'; import {createRoot, View} from './index.ts';
     createRoot(0).render(createElement(View));`,
  );
  const outline = await bundleOf(
    `import {createElement} from 'react'; import {createRoot, OutlineList} from './index.ts';
     createRoot(0).render(createElement(OutlineList, {items: [], itemExtent: 20,
       accessibilityLabel: 'Files', renderItem: () => null}));`,
  );
  expect(viewOnly.bytes("outline-source.ts")).toBe(0);
  expect(outline.bytes("outline-source.ts")).toBeGreaterThan(0);
  // outline-list.ts keeps only its external react import, as every component does.
  for (const code of [
    "OutlineList requires accessibilityLabel",
    "Outline items must be an array",
  ]) {
    expect(viewOnly.text).not.toContain(code);
    expect(outline.text).toContain(code);
  }
});

test("edits preserve AVL balance and physically share untouched branches", () => {
  interface Node {
    readonly left: Node | null;
    readonly right: Node | null;
    readonly positions: Uint32Array;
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
      if (node.positions.length === 0 || node.positions.length > 64)
        throw new Error("Invalid packed chunk length");
      let previous = lower;
      for (const position of node.positions) {
        if (position <= previous || position >= upper)
          throw new Error("Invalid preorder chunk ordering");
        previous = position;
      }
      const first = node.positions[0] as number;
      const last = node.positions[node.positions.length - 1] as number;
      const left = walk(node.left, lower, first);
      const right = walk(node.right, last, upper);
      if (
        Math.abs(left.height - right.height) > 1 ||
        node.height !== 1 + Math.max(left.height, right.height)
      )
        throw new Error("Invalid AVL height or balance");
      if (node.count !== node.positions.length + left.count + right.count)
        throw new Error("Invalid cached visible count");
      if (!Object.isFrozen(node)) throw new Error("Mutable AVL branch");
      return { height: node.height, count: node.count };
    };
    // Tests inspect private storage to check persistence and balancing directly.
    walk((source as unknown as { root: Node | null }).root, -1, Infinity);
    return visited;
  };
  const items = Array.from({ length: 8192 }, (_, index) =>
    item(String(index), [item(`child-${index}`)]),
  );
  let source = OutlineSource.from(items);
  for (const key of ["0", "1023", "512", "128", "900", "700"]) {
    const before = inspect(source);
    const next = source.expand(key).source;
    const after = inspect(next);
    let shared = 0;
    for (const node of after) if (before.has(node)) shared++;
    expect(shared).toBeGreaterThan(before.size - 32);
    source = next;
  }
  for (const key of ["512", "0", "128", "1023", "900", "700"]) {
    source = source.collapse(key).source;
    inspect(source);
  }
});

test("recursive edits change one subtree, including retained hidden expansion", () => {
  const items = [
    item("a", [item("b", [item("c")]), item("d", [item("e")])]),
    item("outside", [item("leaf")]),
  ];
  const initial = OutlineSource.from(items, ["b", "outside"]);
  const edit = initial.expand("a", { recursive: true });
  expect(edit.splice).toEqual({ index: 1, removed: 0, inserted: 4 });
  expect([...edit.source.expandedKeys()]).toEqual(["a", "b", "d", "outside"]);
  expect(edit.source.expand("a", { recursive: true }).source).toBe(edit.source);
  const hidden = edit.source.collapse("a").source;
  const cleared = hidden.collapse("a", { recursive: true });
  expect(cleared.splice).toEqual({ index: 1, removed: 0, inserted: 0 });
  expect([...cleared.source.expandedKeys()]).toEqual(["outside"]);
  expect([...hidden.expandedKeys()]).toEqual(["b", "d", "outside"]);
  expect(keys(cleared.source.expand("a").source)).toEqual([
    "a",
    "b",
    "d",
    "outside",
    "leaf",
  ]);
  expect(cleared.source.collapse("a", { recursive: true }).source).toBe(
    cleared.source,
  );
  expect(cleared.source.expand("b", { recursive: true }).source).toBe(
    cleared.source,
  );
  expect(cleared.source.collapse("unknown", { recursive: true }).source).toBe(
    cleared.source,
  );
});

test("recursive expansion of an open parent exposes closed descendant branches", () => {
  const items = [item("a", [item("b", [item("c")]), item("d")])];
  const initial = OutlineSource.from(items, ["a"]);
  const edit = initial.expand("a", { recursive: true });
  expect(edit.splice).toEqual({ index: 1, removed: 2, inserted: 3 });
  expect(keys(edit.source)).toEqual(["a", "b", "c", "d"]);
  expect(keys(initial)).toEqual(["a", "b", "d"]);
  const collapsed = edit.source.collapse("a", { recursive: true });
  expect(collapsed.splice).toEqual({ index: 1, removed: 3, inserted: 0 });
  expect([...collapsed.source.expandedKeys()]).toEqual([]);
});

test("seeded recursive and ordinary mixes match a reference and preserve snapshots", () => {
  const nodes = Array.from({ length: 300 }, (_, position) => ({
    key: String(position),
    value: position,
    children: [] as Item[],
  }));
  for (let position = 1; position < nodes.length; position++)
    nodes[Math.floor((position - 1) / 4)]?.children.push(
      nodes[position] as Item,
    );
  const roots = [nodes[0] as Item];
  let source = OutlineSource.from(roots);
  const expanded = new Set<string>();
  const historical: {
    source: OutlineSource<number>;
    keys: string[];
    expanded: string[];
  }[] = [];
  let seed = 0x781238;
  const random = (limit: number): number => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed % limit;
  };
  for (let operation = 0; operation < 1500; operation++) {
    const key = String(random(nodes.length));
    const recursive = random(7) < 4;
    const open = random(5) < 3;
    const before = keys(source);
    const entry = source.index.get(key) as NonNullable<
      ReturnType<typeof source.index.get>
    >;
    const rank = source.rankOf(key);
    if (rank !== undefined && entry.expandable) {
      const end = recursive
        ? entry.position + entry.subtreeSize
        : entry.position + 1;
      for (let position = entry.position; position < end; position++) {
        const descendant = source.index.at(position);
        if (descendant.expandable) {
          if (open) expanded.add(descendant.key);
          else expanded.delete(descendant.key);
        }
      }
    }
    const edit = open
      ? source.expand(key, { recursive })
      : source.collapse(key, { recursive });
    source = edit.source;
    if (edit.splice !== null) {
      expect(edit.splice.index).toBe((rank ?? 0) + 1);
      const { index, removed, inserted } = edit.splice;
      before.splice(
        index,
        removed,
        ...keys(source).slice(index, index + inserted),
      );
      expect(before).toEqual(keys(source));
    }
    if (operation % 75 === 0 || operation === 1499)
      assertReference(source, roots, expanded);
    else {
      expect(keys(source)).toEqual(
        reference(roots, expanded).map((row) => row.key),
      );
      expect([...source.expandedKeys()].sort()).toEqual([...expanded].sort());
    }
    if (operation % 150 === 0)
      historical.push({
        source,
        keys: keys(source),
        expanded: [...source.expandedKeys()],
      });
  }
  for (const snapshot of historical) {
    expect(keys(snapshot.source)).toEqual(snapshot.keys);
    expect([...snapshot.source.expandedKeys()]).toEqual(snapshot.expanded);
  }
});

test("recursive collapse prunes an indexed range instead of scanning unrelated expansion", () => {
  const items = Array.from({ length: 32768 }, (_, position) =>
    item(String(position), [
      item(`child-${position}`, [item(`leaf-${position}`)]),
    ]),
  );
  const source = OutlineSource.from(
    items,
    items.flatMap((node) => [node.key, `child-${node.key}`]),
  );
  const visits = work();
  const edit = source.collapse("16384", { recursive: true }, visits);
  expect(edit.splice).toEqual({ index: 49153, removed: 2, inserted: 0 });
  expect(edit.source.isExpanded("child-16384")).toBe(false);
  expect(edit.source.isExpanded("child-16385")).toBe(true);
  expect(visits.expansionNodes).toBeLessThanOrEqual(97);
  expect(visits.sequenceNodes).toBeLessThanOrEqual(256);
  console.info("outline recursive range visits", visits);
});

test("recursive expansion traverses only its subtree and supports maximum input depth", () => {
  let nested = item("deep-4095");
  for (let position = 4094; position >= 0; position--)
    nested = item(`deep-${position}`, [nested]);
  const roots = Array.from({ length: 100000 }, (_, position) =>
    item(`root-${position}`),
  );
  roots[50000] = nested;
  const source = OutlineSource.from(roots);
  const visits = work();
  const edit = source.expand("deep-0", { recursive: true }, visits);
  expect(edit.splice).toEqual({ index: 50001, removed: 0, inserted: 4095 });
  expect(visits.sequenceNodes).toBeLessThanOrEqual(256 + 2 * 4096);
  expect(visits.expansionNodes).toBeLessThanOrEqual(49 * 4096);
  expect(edit.source.keyAt(54095)).toBe("deep-4095");
  expect(edit.source.collapse("deep-0", { recursive: true }).source.count).toBe(
    source.count,
  );
  expect(source.count).toBe(100000);
});

test("rows are lazy and identities include topology and disclosure state", () => {
  const value = { name: "reference" };
  const source = OutlineSource.from([
    { key: "a", value, children: [{ key: "b", value }] },
  ]);
  expect(source.itemAt(0)).not.toBe(source.itemAt(0));
  expect(source.itemAt(0)).toEqual(source.itemAt(0));
  expect(source.itemAt(0).value).toBe(value);
  const reader = source.cursor(0);
  expect(reader.identityAt(0)).toBe(source.identityAt(0));
  expect(reader.identityScopeAt?.(0)).toBe(source.identityScopeAt(0));
  const opened = source.expand("a").source;
  expect(opened.identityAt(0)).not.toBe(source.identityAt(0));
  expect(opened.identityScopeAt(0)).toBe(source.identityScopeAt(0));
  expect(OutlineSource.from([{ key: "a", value }]).identityScopeAt(0)).not.toBe(
    source.identityScopeAt(0),
  );
  for (const invalid of [NaN, 0.5, -1, 2])
    expect(() => source.index.at(invalid)).toThrow(RangeError);
});

test("repeated boundary edits retain packed storage rather than singleton rows", () => {
  const items = Array.from({ length: 2048 }, (_, position) =>
    item(String(position), [item(`child-${position}`)]),
  );
  let source = OutlineSource.from(items);
  const initial = source;
  for (let pass = 0; pass < 3; pass++) {
    for (let position = 0; position < items.length; position++)
      source = source.expand(String(position)).source;
    for (let position = 0; position < items.length; position++)
      source = source.collapse(String(position)).source;
  }
  interface Chunk {
    positions: Uint32Array;
    left: Chunk | null;
    right: Chunk | null;
  }
  const stack = [(source as unknown as { root: Chunk }).root];
  let chunks = 0;
  while (stack.length > 0) {
    const chunk = stack.pop() as Chunk;
    chunks++;
    if (chunk.left !== null) stack.push(chunk.left);
    if (chunk.right !== null) stack.push(chunk.right);
  }
  expect(chunks).toBeLessThanOrEqual(4 * Math.ceil(source.count / 64));
  expect(keys(source)).toEqual(keys(initial));
});

test("lazy identity scopes preserve diffs across topology replacement and disclosure", () => {
  const value = { version: 1 };
  const source = OutlineSource.from([
    { key: "a", value, children: [{ key: "b", value }] },
  ]);
  const replacement = OutlineSource.from([
    { key: "a", value: { version: 2 }, children: [{ key: "b", value }] },
  ]);
  expect(source.identityScopeAt(0)).not.toBe(replacement.identityScopeAt(0));
  expect(replacement.itemAt(0).value).toEqual({ version: 2 });
  expect(diffRows(source, replacement)).toEqual([]);
  const expanded = source.expand("a").source;
  expect(diffRows(source, expanded)).toEqual([{ at: 1, remove: 0, insert: 1 }]);
  expect(diffRows(source, expanded.collapse("a").source)).toEqual([]);
});

test("index retains packed columns and references, never per-item entries", () => {
  const items = Array.from({ length: 10000 }, (_, position) =>
    item(String(position)),
  );
  const index = OutlineIndex.from(items);
  const storage = index as unknown as {
    keys: readonly string[];
    values: readonly number[];
    positions: ReadonlyMap<string, number>;
    columns: readonly {
      parents: Int32Array;
      levels: Uint16Array;
      sizes: Uint32Array;
    }[];
  };
  expect(storage.keys).toHaveLength(items.length);
  expect(storage.values).toHaveLength(items.length);
  expect(storage.positions.get("9999")).toBe(9999);
  expect(storage.columns).toHaveLength(Math.ceil(items.length / 4096));
  let bytes = 0;
  for (const column of storage.columns) {
    expect(column.parents).toBeInstanceOf(Int32Array);
    expect(column.levels).toBeInstanceOf(Uint16Array);
    expect(column.sizes).toBeInstanceOf(Uint32Array);
    bytes +=
      column.parents.byteLength +
      column.levels.byteLength +
      column.sizes.byteLength;
  }
  expect(bytes).toBe(10 * 4096 * Math.ceil(items.length / 4096));
  expect(index.get("9999")).not.toBe(index.get("9999"));
});

test("recursive range deletion prunes a large unaligned subtree in bounded work", () => {
  const descendants = Array.from({ length: 10000 }, (_, position) =>
    item(`branch-${position}`, [item(`leaf-${position}`)]),
  );
  const items = [
    item("prefix", [item("prefix-leaf")]),
    item("target", descendants),
    item("suffix", [item("suffix-leaf")]),
  ];
  const initial = OutlineSource.from(items, [
    "prefix",
    "target",
    ...descendants.map((entry) => entry.key),
    "suffix",
  ]);
  const visits = work();
  const edit = initial.collapse("target", { recursive: true }, visits);
  expect(edit.splice).toEqual({ index: 3, removed: 20000, inserted: 0 });
  expect([...edit.source.expandedKeys()]).toEqual(["prefix", "suffix"]);
  expect([...initial.expandedKeys()]).toHaveLength(10003);
  expect(visits.expansionNodes).toBeLessThanOrEqual(97);
  expect(visits.sequenceNodes).toBeLessThanOrEqual(256);
  console.info("outline large subtree clear visits", visits);
});

test.each([10_000, 100_000])(
  "%i siblings initialise with one linear input pass",
  (count) => {
    let slotReads = 0;
    const children = new Proxy(
      Array.from({ length: count }, (_, index) => item(`wide-${index}`)),
      {
        get(target, property, receiver) {
          if (typeof property === "string" && /^\d+$/.test(property))
            slotReads++;
          return Reflect.get(target, property, receiver);
        },
      },
    );
    const roots = [item("root", children)];
    const index = OutlineIndex.from(roots);
    expect(index.count).toBe(count + 1);
    expect(slotReads).toBe(count);
    expect(index.at(count).parent).toBe("root");
    expect(index.at(0).subtreeSize).toBe(count + 1);
    const source = OutlineSource.from(roots, ["root"]);
    expect(source.count).toBe(count + 1);
    expect(source.keyAt(count)).toBe(`wide-${count - 1}`);
    // Range and toggle work reuse the validated topology, without input revalidation.
    source.collapse("root").source.expand("root");
    expect(slotReads).toBe(count);
  },
);

test("collapsing a million selected rows reads ranges once rather than enumerating rows", () => {
  let reads = 0;
  const range = {
    get start() {
      reads++;
      return 0;
    },
    get count() {
      reads++;
      return 1_000_002;
    },
  };
  expect(
    remapRanges([range], [{ at: 1, remove: 1_000_000, insert: 0 }]),
  ).toEqual([{ start: 0, count: 2 }]);
  expect(reads).toBeLessThanOrEqual(4);
});
