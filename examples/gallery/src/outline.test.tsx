import { expect, test } from "vitest";
import type { Batch, Op } from "../../../packages/dekto/src/protocol.js";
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

/** The Project files outline list's node. */
function outlineList(batch: Batch | undefined): number {
  const node = opsOf(batch, "create").find(
    (op) => op.kind.view?.accessibility?.label === "Project files",
  );
  if (!node?.kind.view?.list?.outline) throw new Error("Missing outline list");
  return node.id;
}

/** The outline's `list_rows` count in a batch. */
function rowCount(batch: Batch | undefined, list: number): number | undefined {
  return opsOf(batch, "list_rows").find((op) => op.id === list)?.count;
}

function texts(batch: Batch | undefined): string[] {
  return opsOf(batch, "create").flatMap((op) =>
    "raw" in op.kind ? [op.kind.raw] : [],
  );
}

/** Every created row declaration in a batch, as level, expandable and expanded. */
function declarations(batch: Batch | undefined): string[] {
  return opsOf(batch, "create").flatMap((op) => {
    const row = op.kind.view?.outline_row;
    return row ? [`${row.level}:${row.expandable}:${row.expanded}`] : [];
  });
}

function press(runtime: ReturnType<typeof realm>, node: number): void {
  runtime.event({ node, kind: "press", priority: "discrete" });
}

test("Outline card mounts collapsed with native row declarations and readout", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  expect(runtime.caught).toEqual([]);
  expect(JSON.stringify(first)).toContain("37 · Outline");
  const list = outlineList(first);
  expect(rowCount(first, list)).toBe(5);
  expect(texts(first)).toEqual(
    expect.arrayContaining([
      "src/",
      "docs/",
      "tests/",
      "package.json",
      "Selected: none · expanded keys: 0",
    ]),
  );
  // Native draws indentation and triangles: the row text carries no glyph.
  expect(texts(first)).not.toContain("▸ src/");
  expect(declarations(first)).toEqual(
    expect.arrayContaining(["1:true:false", "1:false:false"]),
  );
});

test("Expand all reveals the deep items in one batch and Collapse all hides them", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  const list = outlineList(first);
  const before = runtime.batches.length;
  press(runtime, labelled(first, "Expand all"));
  expect(runtime.batches).toHaveLength(before + 1);
  const expanded = runtime.batches.at(-1);
  // 26 items, all visible; the first window reaches the third level.
  expect(rowCount(expanded, list)).toBe(26);
  expect(texts(expanded)).toEqual(
    expect.arrayContaining([
      "components/",
      "Button.tsx",
      "Outline.tsx",
      "hooks/",
    ]),
  );
  expect(JSON.stringify(expanded)).toContain("expanded keys: 9");
  expect(texts(expanded)).not.toContain("▾ components/");
  expect(declarations(expanded)).toEqual(
    expect.arrayContaining(["2:true:true", "3:false:false"]),
  );
  press(runtime, labelled(first, "Collapse all"));
  expect(runtime.batches).toHaveLength(before + 2);
  expect(rowCount(runtime.batches.at(-1), list)).toBe(5);
  expect(runtime.caught).toEqual([]);
});

test("a stale key after removing a folder is ignored and expands it again on restore", () => {
  const runtime = realm();
  const first = runtime.batches[0];
  const list = outlineList(first);
  const removal = labelled(first, "Remove tests/");
  press(runtime, labelled(first, "Expand all"));
  press(runtime, removal);
  expect(runtime.caught).toEqual([]);
  // tests/, unit/, outline.test.ts and smoke.test.ts are gone; their keys stay.
  expect(rowCount(runtime.batches.at(-1), list)).toBe(22);
  expect(JSON.stringify(runtime.batches.at(-1))).toContain("Restore tests/");
  press(runtime, removal);
  expect(runtime.caught).toEqual([]);
  expect(rowCount(runtime.batches.at(-1), list)).toBe(26);
});
