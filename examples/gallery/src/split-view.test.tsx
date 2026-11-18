import { expect, test } from "vitest";
import type { Batch, Op } from "../../../packages/tansy/src/protocol.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery();

function realm(now: () => number = () => 0) {
  const realm = createGalleryRealm(script, { now });
  return { batches: realm.batches, caught: realm.caught, event: realm.event };
}

function opsOf<K extends Op["op"]>(
  batch: Batch | undefined,
  kind: K,
): Extract<Op, { op: K }>[] {
  return (batch?.ops ?? []).filter(
    (op): op is Extract<Op, { op: K }> => op.op === kind,
  );
}

function labelled(batch: Batch | undefined, label: string): number {
  const node = opsOf(batch, "create").find(
    (op) => op.kind.view?.accessibility?.label === label,
  );
  if (!node) throw new Error(`Missing gallery node: ${label}`);
  return node.id;
}

/** Ids in the subtree of the card titled `title` (its View holds the title Text). */
function cardSubtree(batch: Batch | undefined, title: string): Set<number> {
  const children = new Map<number, number[]>();
  const parents = new Map<number, number>();
  for (const op of batch?.ops ?? [])
    if (op.op === "append" || op.op === "insert") {
      children.set(op.parent, [...(children.get(op.parent) ?? []), op.child]);
      parents.set(op.child, op.parent);
    }
  const raw = opsOf(batch, "create").find((op) => op.kind.raw === title);
  const card = parents.get(parents.get(raw?.id ?? -1) ?? -1);
  if (card === undefined) throw new Error(`Missing gallery card: ${title}`);
  const ids = new Set<number>();
  const visit = (id: number) => {
    ids.add(id);
    for (const child of children.get(id) ?? []) visit(child);
  };
  visit(card);
  return ids;
}

test("SplitView card mounts nested splits and toggles the sidebar in one batch", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  expect(runtime.caught).toEqual([]);
  expect(JSON.stringify(first)).toContain("36 · SplitView");
  // Card 36's own splits: other cards (the Table header) use splits too.
  const card = cardSubtree(first, "36 · SplitView");
  const splits = opsOf(first, "create").filter(
    (op) => op.kind.view?.split && card.has(op.id),
  );
  expect(splits).toHaveLength(2);
  expect(splits.map((op) => op.kind.view?.split)).toEqual([
    { split_change: true },
    { direction: "column", split_change: true },
  ]);
  const sidebar = opsOf(first, "create").find(
    (op) => op.kind.view?.split_pane?.collapsible,
  );
  if (!sidebar) throw new Error("Missing sidebar");
  expect(sidebar.kind.view?.split_pane).toMatchObject({
    min: 60,
    max: 140,
    default_size: 90,
  });
  const before = runtime.batches.length;
  runtime.event({
    node: labelled(first, "Toggle sidebar"),
    kind: "press",
    priority: "discrete",
  });
  expect(runtime.batches).toHaveLength(before + 1);
  expect(runtime.batches.at(-1)?.ops).toEqual([
    { op: "set_split_pane", id: sidebar.id, collapsed: true },
  ]);
  const outer = splits.find(
    (op) => op.kind.view?.split?.direction !== "column",
  );
  if (!outer) throw new Error("Missing horizontal split");
  // Command echoes skip onCollapsedChange, so the full snapshot updates status too.
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: true }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Sidebar collapsed: true",
  );
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: false }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("sidebar: 90 pt");
  runtime.event({
    node: outer.id,
    kind: "split_change",
    priority: "continuous",
    active: false,
    panes: [{ node: sidebar.id, size: 90, collapsed: true }],
  });
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "Sidebar collapsed: true",
  );
  expect(JSON.stringify(runtime.batches.at(-1))).toContain(
    "sidebar: 90 pt (collapsed)",
  );
  expect(runtime.caught).toEqual([]);
});
