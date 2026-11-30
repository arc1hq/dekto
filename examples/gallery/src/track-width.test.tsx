import { expect, test } from "vitest";
import type { Op, Style } from "../../../packages/tansy/src/protocol.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

/**
 * Card 33's track widths, in picker order, each with the gallery window (pt) whose
 * side-by-side card had that content width before gal-1 stacked the columns.
 */
const CHOICES = [
  { label: "283", width: 283, window: 960 },
  { label: "196.5", width: 196.5, window: 700 },
  { label: "150", width: 150, window: 560 },
  { label: "63.5", width: 63.5, window: 300 },
] as const;

/** The production gallery started in a window `width` pt wide. */
function realm(width: number) {
  return createGalleryRealm(script, {
    environment: {
      window: { width, height: 860, scale: 1, font_scale: 1 },
    },
    caught: "errors",
  });
}

type Runtime = ReturnType<typeof realm>;

/**
 * After every batch so far: ordered children, parents, current styles, and each
 * View's accessibility label and role as created.
 */
function shape(runtime: Runtime) {
  const parent = new Map<number, number>();
  const children = new Map<number, number[]>();
  const style = new Map<number, Style | undefined>();
  const label = new Map<number, string>();
  const role = new Map<number, string>();
  const disabled = new Set<number>();
  for (const op of runtime.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") {
      style.set(op.id, op.kind.view?.style);
      const accessibility = op.kind.view?.accessibility;
      if (accessibility?.label !== undefined)
        label.set(op.id, accessibility.label);
      if (accessibility?.role !== undefined)
        role.set(op.id, accessibility.role);
      if (accessibility?.state?.disabled) disabled.add(op.id);
    } else if (op.op === "append" || op.op === "insert") {
      const siblings = children.get(op.parent) ?? [];
      const at = op.op === "insert" ? siblings.indexOf(op.before) : -1;
      siblings.splice(at < 0 ? siblings.length : at, 0, op.child);
      children.set(op.parent, siblings);
      parent.set(op.child, op.parent);
    } else if (op.op === "remove") {
      const siblings = children.get(op.parent) ?? [];
      siblings.splice(siblings.indexOf(op.child), 1);
      parent.delete(op.child);
    } else if (op.op === "patch") {
      const patch = op.props.style;
      if (patch === "reset") style.set(op.id, undefined);
      else if (patch !== undefined && patch !== "keep")
        style.set(op.id, patch.set);
    }
  }
  return { parent, children, style, label, role, disabled };
}

type Shape = ReturnType<typeof shape>;

/** The one View labelled `name` with `role`. */
function labelled(tree: Shape, name: string, role: string): number {
  const ids = [...tree.label]
    .filter(([id, text]) => text === name && tree.role.get(id) === role)
    .map(([id]) => id);
  const [id, ...rest] = ids;
  if (id === undefined || rest.length)
    throw new Error(`expected one ${role} labelled ${name}`);
  return id;
}

/** The labels of `group`'s segments, with "(off)" after a disabled one. */
function segments(tree: Shape, group: number): string[] {
  return (tree.children.get(group) ?? []).map(
    (id) => `${tree.label.get(id)}${tree.disabled.has(id) ? " (off)" : ""}`,
  );
}

/** Presses the segment labelled `text` of the control labelled `name` (role `role`). */
function pick(runtime: Runtime, name: string, role: string, text: string) {
  const tree = shape(runtime);
  const group = labelled(tree, name, role);
  const node = (tree.children.get(group) ?? []).find(
    (id) => tree.label.get(id) === text,
  );
  if (node === undefined) throw new Error(`Missing segment: ${text}`);
  runtime.event({ node, kind: "press", priority: "discrete" });
}

/** Card 33's frame: the View holding the narrow Tabs and SegmentedControl. */
function frame(runtime: Runtime) {
  const tree = shape(runtime);
  const bar = labelled(tree, "Narrow tabs", "tablist");
  const tabs = tree.parent.get(bar);
  const id = tree.parent.get(tabs ?? -1);
  if (tabs === undefined || id === undefined)
    throw new Error("Missing narrow Tabs frame");
  return {
    id,
    style: tree.style.get(id),
    children: tree.children.get(id) ?? [],
    tabs,
    bar: segments(tree, bar),
    density: labelled(tree, "Narrow density", "radiogroup"),
    tree,
  };
}

/** Every id in the subtree of `root`. */
function subtree(tree: Shape, root: number): Set<number> {
  const ids = new Set<number>();
  const pending = [root];
  for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
    ids.add(id);
    for (const child of tree.children.get(id) ?? []) pending.push(child);
  }
  return ids;
}

test("33 · Tabs: the width picker names every track width, the 560 pt case first selected", () => {
  const runtime = realm(1280);
  const tree = shape(runtime);
  const picker = labelled(tree, "Track width", "radiogroup");
  expect(segments(tree, picker)).toEqual(CHOICES.map(({ label }) => label));
  expect(frame(runtime).style).toMatchObject({ width: { points: 150 } });
  expect(runtime.errors).toEqual([]);
});

test.each(
  CHOICES.flatMap((choice) =>
    [1280, 300].map((window) => ({ choice, window })),
  ),
)(
  "33 · Tabs: picking $choice.width pt (a card in a $choice.window pt window) frames the narrow Tabs and SegmentedControl at that width, in a $window pt window",
  ({ choice, window }) => {
    const runtime = realm(window);
    pick(runtime, "Track width", "radiogroup", choice.label);
    const declared = frame(runtime);
    // A width over the card's (283 pt in a 300 pt window's 254 pt card) is held to it.
    expect(declared.style).toEqual({
      width: { points: choice.width },
      max_width: { percent: 100 },
      gap: 6,
    });
    expect(declared.children).toEqual([declared.tabs, declared.density]);
    expect(declared.bar).toEqual(["Draft", "Preview", "Settings"]);
    // Every density segment can be selected, the last included.
    expect(segments(declared.tree, declared.density)).toEqual([
      "Tight",
      "Regular",
      "Roomy",
      "Spacious",
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("33 · Tabs: a new width patches the frame alone, so both controls keep their selection", () => {
  const runtime = realm(1280);
  const { id, tree } = frame(runtime);
  const inside = subtree(tree, id);
  /** The ops of the batches from `from` on that touch the frame's subtree. */
  const touched = (from: number): Op[] =>
    runtime.batches
      .slice(from)
      .flatMap((batch) => batch.ops)
      .filter((op) =>
        "id" in op
          ? inside.has(op.id)
          : "parent" in op && (inside.has(op.parent) || inside.has(op.child)),
      );
  const before = runtime.batches.length;
  pick(runtime, "Narrow tabs", "tablist", "Settings");
  pick(runtime, "Narrow density", "radiogroup", "Spacious");
  // Selecting repainted segments inside the frame, so a remount would show.
  const selection = touched(before);
  expect(selection.length).toBeGreaterThan(0);

  // From 150 pt, each choice differs from the one before it.
  for (const { label, width } of CHOICES) {
    const from = runtime.batches.length;
    pick(runtime, "Track width", "radiogroup", label);
    expect(touched(from)).toEqual([
      {
        op: "patch",
        id,
        props: {
          style: {
            set: {
              width: { points: width },
              max_width: { percent: 100 },
              gap: 6,
            },
          },
        },
      },
    ]);
    expect(
      runtime.batches
        .slice(from)
        .flatMap((batch) => batch.ops)
        .filter((op) =>
          ["create", "append", "insert", "remove", "destroy"].includes(op.op),
        ),
    ).toEqual([]);
  }
  expect(subtree(shape(runtime), id)).toEqual(inside);
  expect(runtime.errors).toEqual([]);
});
