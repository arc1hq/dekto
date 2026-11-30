import { expect, test } from "vitest";
import type { Op, Style } from "../../../packages/tansy/src/protocol.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

/** The first card of each column, top to bottom of the page source. */
const FIRST_CARDS = [
  "1 · Direction, justify, align, gap",
  "4 · Backgrounds, borders, radii",
  "7 · Press targets",
] as const;

/** The production gallery started in a window `width` pt wide. */
function realm(width: number) {
  const realm = createGalleryRealm(script, {
    environment: {
      window: { width, height: 860, scale: 1, font_scale: 1 },
    },
    caught: "errors",
  });
  return {
    realm,
    resize(next: number) {
      realm.publish({
        window: { width: next, height: 860, scale: 1, font_scale: 1 },
      });
    },
  };
}

type Runtime = ReturnType<typeof realm>;

/**
 * Every node's parent, current style and scroll axis after every batch so far, and
 * the ids of raw texts (the first of each text) and of accessibility labels.
 */
function nodes(runtime: Runtime) {
  const parent = new Map<number, number>();
  const style = new Map<number, Style | undefined>();
  const scroll = new Map<number, string>();
  const raw = new Map<string, number>();
  const label = new Map<string, number>();
  for (const op of runtime.realm.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") {
      // The first node with a text: card 23's "Section One" button precedes its list's.
      if (op.kind.raw !== undefined && !raw.has(op.kind.raw))
        raw.set(op.kind.raw, op.id);
      style.set(op.id, op.kind.view?.style ?? op.kind.text?.style);
      if (op.kind.view?.scroll) scroll.set(op.id, op.kind.view.scroll);
      const named = op.kind.view?.accessibility?.label;
      if (named !== undefined) label.set(named, op.id);
    } else if (op.op === "append" || op.op === "insert") {
      parent.set(op.child, op.parent);
    } else if (op.op === "patch") {
      const patch = op.props.style;
      if (patch === "reset") style.set(op.id, undefined);
      else if (patch !== undefined && patch !== "keep")
        style.set(op.id, patch.set);
    }
  }
  return { parent, style, scroll, raw, label };
}

/** The three column Views and the View that lays them out. */
function columns(runtime: Runtime) {
  const { parent, style, raw } = nodes(runtime);
  // title raw text → title Text → Card → column
  const columnOf = (title: string) => {
    const text = parent.get(raw.get(title) ?? -1);
    const column = parent.get(parent.get(text ?? -1) ?? -1);
    if (column === undefined) throw new Error(`Missing gallery card: ${title}`);
    return column;
  };
  const ids = FIRST_CARDS.map(columnOf);
  const holders = new Set(ids.map((id) => parent.get(id)));
  const [holder, ...others] = holders;
  if (holder === undefined || others.length)
    throw new Error("expected one View holding the three columns");
  return {
    holder: style.get(holder),
    columns: ids.map((id) => style.get(id)),
    ids: [holder, ...ids],
  };
}

const SIDE_BY_SIDE = { direction: "row", gap: 10, align: "start" };
const SHARED_WIDTH = {
  grow: 1,
  basis: { points: 0 },
  min_width: { points: 0 },
};

test("the three card columns sit side by side at the gallery's 1280 pt", () => {
  const runtime = realm(1280);
  const { holder, columns: column } = columns(runtime);
  expect(holder).toEqual(SIDE_BY_SIDE);
  for (const declared of column) expect(declared).toMatchObject(SHARED_WIDTH);
  expect(runtime.realm.errors).toEqual([]);
});

test.each([700, 560, 300])(
  "below the breakpoint, at %i pt, the columns stack into one full-width column",
  (width) => {
    const runtime = realm(width);
    const { holder, columns: column } = columns(runtime);
    expect(holder?.direction).toBeUndefined();
    for (const declared of column) {
      expect(declared).not.toHaveProperty("basis");
      expect(declared).not.toHaveProperty("grow");
    }
    expect(runtime.realm.errors).toEqual([]);
  },
);

/** Ops of the batches after the first `from` that touch one of `ids`, by kind. */
function touching(runtime: Runtime, from: number, ids: readonly number[]) {
  const ops: Op[] = runtime.realm.batches
    .slice(from)
    .flatMap((batch) => batch.ops);
  const touches = (op: Op) =>
    "id" in op
      ? ids.includes(op.id)
      : "parent" in op && (ids.includes(op.parent) || ids.includes(op.child));
  return {
    patched: new Set(
      ops
        .filter((op) => op.op === "patch" && touches(op))
        .map((op) => ("id" in op ? op.id : -1)),
    ),
    other: ops.filter((op) => op.op !== "patch" && touches(op)),
    structural: ops.filter((op) =>
      ["create", "append", "insert", "remove", "destroy"].includes(op.op),
    ),
  };
}

test("crossing the breakpoint restyles the columns and remounts no card", () => {
  const runtime = realm(1280);
  const { ids } = columns(runtime);
  let from = runtime.realm.batches.length;
  runtime.resize(700);
  expect(touching(runtime, from, ids)).toEqual({
    patched: new Set(ids),
    other: [],
    structural: [],
  });
  expect(columns(runtime).holder?.direction).toBeUndefined();

  // Within one side of the breakpoint a resize leaves the columns alone.
  from = runtime.realm.batches.length;
  runtime.resize(560);
  runtime.resize(300);
  expect(touching(runtime, from, ids).patched).toEqual(new Set());

  from = runtime.realm.batches.length;
  runtime.resize(1280);
  expect(touching(runtime, from, ids)).toEqual({
    patched: new Set(ids),
    other: [],
    structural: [],
  });
  expect(columns(runtime).holder).toEqual(SIDE_BY_SIDE);
  expect(runtime.realm.errors).toEqual([]);
});

/** The card titled `title`: its title Text's parent. */
function card(runtime: Runtime, title: string): number {
  const { parent, raw } = nodes(runtime);
  const found = parent.get(parent.get(raw.get(title) ?? -1) ?? -1);
  if (found === undefined) throw new Error(`Missing gallery card: ${title}`);
  return found;
}

test.each([
  ["28 · Segments & radios", { label: "Alignment" }],
  ["23 · List scrolling", { raw: "Section One" }],
  ["37 · Outline", { raw: "Expand all" }],
])(
  "%s: a row that cannot shrink scrolls sideways, a direct child of its card",
  (title, row) => {
    const runtime = realm(300);
    const { parent, scroll, raw, label } = nodes(runtime);
    let id = "label" in row ? label.get(row.label) : raw.get(row.raw);
    expect(id).toBeDefined();
    while (id !== undefined && scroll.get(id) === undefined)
      id = parent.get(id);
    expect(id === undefined ? undefined : scroll.get(id)).toBe("horizontal");
    expect(parent.get(id ?? -1)).toBe(card(runtime, title));
  },
);

/**
 * The View or Text `levels` above the first raw `text`, checked to lie inside the card
 * titled `title`, and its current style.
 */
function holder(runtime: Runtime, title: string, text: string, levels: number) {
  const { parent, style, raw } = nodes(runtime);
  let id = raw.get(text);
  for (let level = 0; level < levels; level++) id = parent.get(id ?? -1);
  const owner = card(runtime, title);
  let ancestor = id;
  while (ancestor !== undefined && ancestor !== owner)
    ancestor = parent.get(ancestor);
  expect(ancestor).toBe(owner);
  return style.get(id ?? -1);
}

test.each([
  ["1 to 99, stops at the ends", 1280],
  ["1 to 99, stops at the ends", 300],
  ["0 to 59, wraps 59 → 0", 1280],
  ["0 to 59, wraps 59 → 0", 300],
])(
  "39 · Stepper: %j declares no floor at %i pt, so it wraps rather than run past a narrow card",
  (text, width) => {
    const declared = holder(realm(width), "39 · Stepper", text, 1);
    expect(declared).toMatchObject({ min_width: { points: 0 } });
  },
);

test("5 · Opacity stacking: the pill keeps its floor side by side and drops it stacked", () => {
  const pill = "view 0.5 × text 0.6 × ";
  const runtime = realm(1280);
  expect(holder(runtime, "5 · Opacity stacking", pill, 2)).not.toHaveProperty(
    "min_width",
  );
  runtime.resize(300);
  expect(holder(runtime, "5 · Opacity stacking", pill, 2)).toMatchObject({
    min_width: { points: 0 },
  });
  expect(holder(realm(300), "5 · Opacity stacking", pill, 2)).toMatchObject({
    min_width: { points: 0 },
  });
  runtime.resize(1280);
  expect(holder(runtime, "5 · Opacity stacking", pill, 2)).not.toHaveProperty(
    "min_width",
  );
  expect(runtime.realm.errors).toEqual([]);
});
