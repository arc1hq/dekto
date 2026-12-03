import { expect, test } from "vitest";
import type { Op, Style } from "../../../packages/dekto/src/protocol.js";
import {
  compileGallery,
  createGalleryRealm,
  textInputNamed,
} from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

/** The first card of each column, top to bottom of the page source. */
const FIRST_CARDS = [
  "1 · Direction, justify, align, gap",
  "4 · Backgrounds, borders, radii",
  "7 · Press targets",
] as const;

/** The production gallery started in a window `width` pt wide, in `scheme`. */
function realm(width: number, scheme?: "light" | "dark") {
  const realm = createGalleryRealm(script, {
    environment: {
      window: { width, height: 860, scale: 1, font_scale: 1 },
      ...(scheme === undefined ? {} : { color_scheme: scheme }),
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
 * Every node's parent, current style, declared hover style and scroll axis after every
 * batch so far, and the ids of raw texts (the first of each text) and of accessibility
 * labels.
 */
function nodes(runtime: Runtime) {
  const parent = new Map<number, number>();
  const style = new Map<number, Style | undefined>();
  const hover = new Map<number, Style>();
  const scroll = new Map<number, string>();
  const raw = new Map<string, number>();
  const label = new Map<string, number>();
  for (const op of runtime.realm.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "create") {
      // The first node with a text: card 23's "Section One" button precedes its list's.
      if (op.kind.raw !== undefined && !raw.has(op.kind.raw))
        raw.set(op.kind.raw, op.id);
      style.set(
        op.id,
        op.kind.view?.style ?? op.kind.text?.style ?? op.kind.text_input?.style,
      );
      const hovered = op.kind.view?.hover_style ?? op.kind.text?.hover_style;
      if (hovered !== undefined) hover.set(op.id, hovered);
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
  return { parent, style, hover, scroll, raw, label };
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
  ["28 · Segments & radios", 1280, { label: "Alignment" }],
  ["28 · Segments & radios", 300, { label: "Alignment" }],
  ["23 · List scrolling", 1280, { raw: "Section One" }],
  ["23 · List scrolling", 300, { raw: "Section One" }],
  ["37 · Outline", 1280, { raw: "Expand all" }],
  ["37 · Outline", 300, { raw: "Expand all" }],
])(
  "%s at %i pt: a row too wide for a narrow card wraps onto another line, a direct child of its card that nothing scrolls",
  (title, width, row) => {
    const runtime = realm(width);
    const { parent, style, scroll, raw, label } = nodes(runtime);
    const owner = card(runtime, title);
    let id = "label" in row ? label.get(row.label) : raw.get(row.raw);
    expect(id).toBeDefined();
    while (id !== undefined && parent.get(id) !== owner) {
      expect(scroll.get(id)).toBeUndefined();
      id = parent.get(id);
    }
    expect(id).toBeDefined();
    expect(scroll.get(id ?? -1)).toBeUndefined();
    expect(style.get(id ?? -1)).toMatchObject({
      direction: "row",
      flex_wrap: "wrap",
    });
    expect(runtime.realm.errors).toEqual([]);
  },
);

/** The children of `owner`, in the order the batches append them. */
function children(runtime: Runtime, owner: number): number[] {
  return runtime.realm.batches
    .flatMap((batch) => batch.ops)
    .filter((op) => op.op === "append" && op.parent === owner)
    .map((op) => ("child" in op ? op.child : -1));
}

/**
 * The node after the Text whose first raw text is `caption`, among its card's children,
 * or, for a caption that sits `"below"` its demo, the node before it.
 */
function captioned(
  runtime: Runtime,
  title: string,
  caption: string,
  place: "above" | "below" = "above",
) {
  const { parent, style, hover, raw } = nodes(runtime);
  const owner = card(runtime, title);
  const text = parent.get(raw.get(caption) ?? -1);
  expect(parent.get(text ?? -1)).toBe(owner);
  const siblings = children(runtime, owner);
  const demo =
    siblings[siblings.indexOf(text ?? -1) + (place === "above" ? 1 : -1)];
  if (demo === undefined) throw new Error(`No demo beside ${caption}`);
  const stylesBelow = (id: number) =>
    children(runtime, id).map((child) => style.get(child));
  return {
    style: style.get(demo),
    children: stylesBelow(demo),
    /** The demo's children's ids, in order. */
    ids: children(runtime, demo),
    /** The children's styles of the node `id`. */
    stylesBelow,
    /** The hover style the node `id` declared at creation. */
    hoverOf: (id: number) => hover.get(id),
  };
}

/** A declared length in points; throws for a percentage or none. */
function points(length: Style["height"]): number {
  if (typeof length !== "object" || length.points === undefined)
    throw new Error(`expected a length in points, got ${String(length)}`);
  return length.points;
}

const WRAP_CAPTION =
  'flexWrap: "wrap", gap 4: the chips break onto a new line as the card narrows';
const ALIGN_SELF_CAPTION =
  'alignItems: "flex-start"; the last chip alone takes alignSelf: "flex-end"';

test.each([1280, 300])(
  "1 · Flex: eight chips of different widths sit in a wrapping row at %i pt",
  (width) => {
    const runtime = realm(width);
    const demo = captioned(runtime, FIRST_CARDS[0], WRAP_CAPTION);
    expect(demo.style).toMatchObject({
      direction: "row",
      flex_wrap: "wrap",
      gap: 4,
    });
    expect(demo.style?.height ?? "auto").toBe("auto");
    expect(demo.children).toHaveLength(8);
    const widths = demo.children.map((chip) => points(chip?.width));
    expect(new Set(widths).size).toBe(8);
    for (const chip of demo.children) expect(chip).not.toHaveProperty("grow");
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("1 · Flex: one chip overrides its row's alignItems with alignSelf beside a taller sibling", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, FIRST_CARDS[0], ALIGN_SELF_CAPTION);
  expect(demo.style).toMatchObject({ direction: "row", align: "start" });
  expect(demo.style?.height ?? "auto").toBe("auto");
  expect(demo.style).not.toHaveProperty("flex_wrap");
  const [tall, ...chips] = demo.children;
  const tallHeight = points(tall?.height);
  for (const chip of chips)
    expect(tallHeight).toBeGreaterThan(points(chip?.height));
  expect(chips.map((chip) => chip?.align_self)).toEqual([
    undefined,
    undefined,
    "end",
  ]);
  expect(runtime.realm.errors).toEqual([]);
});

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

const BOX_CARD = "2 · Padding, margin, sizes, min/max";
const WIDE_RATIO_CAPTION =
  "aspectRatio: 16 / 9 at half the card's width: the height follows the width";
const TALL_RATIO_CAPTION =
  "aspectRatio: 1 and 3 / 4 in a 48 pt row: the width follows the height";

test.each([1280, 300])(
  "2 · Box: a 16:9 box half the card wide derives its height from its width at %i pt",
  (width) => {
    const runtime = realm(width);
    const demo = captioned(runtime, BOX_CARD, WIDE_RATIO_CAPTION);
    expect(demo.style?.aspect_ratio).toBe(16 / 9);
    expect(demo.style?.width).toEqual({ percent: 50 });
    expect(demo.style?.height ?? "auto").toBe("auto");
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("2 · Box: a square and a 3:4 box derive their widths from a fixed-height row", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, BOX_CARD, TALL_RATIO_CAPTION);
  expect(demo.style).toMatchObject({
    direction: "row",
    height: { points: 48 },
  });
  expect(demo.style).not.toHaveProperty("align");
  expect(demo.children.map((box) => box?.aspect_ratio)).toEqual([1, 3 / 4]);
  for (const box of demo.children) {
    expect(box?.width ?? "auto").toBe("auto");
    expect(box?.height ?? "auto").toBe("auto");
  }
  expect(runtime.realm.errors).toEqual([]);
});

const PUSH_CAPTION = 'marginLeft: "auto" pushes the last box to the row\'s end';
const CENTRE_CAPTION = 'marginHorizontal: "auto" centres an 80 pt box';
const UNSTRETCHED_CAPTION =
  'marginLeft: "auto" in a column: own width, not stretched';

test.each([1280, 300])(
  "2 · Box: the last box of a row declares an auto left margin and no spacer pushes it at %i pt",
  (width) => {
    const runtime = realm(width);
    const demo = captioned(runtime, BOX_CARD, PUSH_CAPTION);
    expect(demo.style).toMatchObject({ direction: "row" });
    expect(demo.style).not.toHaveProperty("justify");
    expect(demo.children).toHaveLength(3);
    const [first, second, pushed] = demo.children;
    for (const box of [first, second]) {
      expect(box).not.toHaveProperty("margin");
      expect(box).not.toHaveProperty("grow");
      expect(points(box?.width)).toBeGreaterThan(0);
    }
    expect(pushed?.margin).toEqual([0, 0, 0, "auto"]);
    expect(points(pushed?.width)).toBeGreaterThan(0);
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("2 · Box: an 80 pt box declares auto horizontal margins and points vertical ones", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, BOX_CARD, CENTRE_CAPTION);
  expect(demo.style?.direction ?? "column").toBe("column");
  expect(demo.children).toHaveLength(1);
  const [centred] = demo.children;
  expect(centred?.margin).toEqual([0, "auto", 0, "auto"]);
  expect(centred?.width).toEqual({ points: 80 });
  expect(runtime.realm.errors).toEqual([]);
});

test("2 · Box: a column child with an auto left margin declares no width in a stretching column", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, BOX_CARD, UNSTRETCHED_CAPTION);
  expect(demo.style?.direction ?? "column").toBe("column");
  expect(demo.style).not.toHaveProperty("align");
  expect(demo.children).toHaveLength(1);
  const [own] = demo.children;
  expect(own?.margin).toEqual([0, 0, 0, "auto"]);
  expect(own?.width ?? "auto").toBe("auto");
  expect(own).not.toHaveProperty("align_self");
  expect(runtime.realm.errors).toEqual([]);
});

const TEXT_CARD = "6 · Text: runs, sizes, wrapping, alignment";
const EMPHASIS_CAPTION =
  "fontStyle and textDecorationLine on spans; the link underlines on hover";
const TABULAR_CAPTION =
  'fontVariant: ["tabular-nums"] gives every digit one width';
const BORDERS_CAPTION = "bottom only · top corners · sides 1, 3, 6, 3 · dashed";
const SHADOWS_CAPTION =
  "overlapping shadows · radius 12, purple shadow · hover to lift, press to pin";

test("6 · Text: one paragraph's spans declare italic, underline, strikethrough, a coloured underline and a link that underlines on hover", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, TEXT_CARD, EMPHASIS_CAPTION);
  // The paragraph itself declares no emphasis, so each span draws only its own.
  expect(demo.style).not.toHaveProperty("font_style");
  expect(demo.style).not.toHaveProperty("text_decoration_line");
  const spans = demo.ids.flatMap((id, index) => {
    const style = demo.children[index];
    return style === undefined ? [] : [{ id, style }];
  });
  expect(
    spans.map(({ style }) => [
      style.font_style,
      style.text_decoration_line,
      style.text_decoration_color,
    ]),
  ).toEqual([
    ["italic", undefined, undefined],
    [undefined, "underline", undefined],
    [undefined, "line_through", undefined],
    [undefined, "underline", [224, 49, 49, 255]],
    [undefined, undefined, undefined],
  ]);
  const link = spans.at(-1);
  expect(link?.style).toMatchObject({ cursor: "pointer" });
  expect(demo.hoverOf(link?.id ?? -1)).toEqual({
    text_decoration_line: "underline",
  });
  for (const { id } of spans.slice(0, -1))
    expect(demo.hoverOf(id)).toBeUndefined();
  expect(runtime.realm.errors).toEqual([]);
});

test.each([1280, 300])(
  "6 · Text: of two right-aligned columns of the same figures only the second declares tabular digits, beside a tabular field, at %i pt",
  (width) => {
    const runtime = realm(width);
    const demo = captioned(runtime, TEXT_CARD, TABULAR_CAPTION);
    expect(demo.style).toMatchObject({ direction: "row" });
    expect(demo.ids).toHaveLength(3);
    const [proportional, tabular] = demo.ids;
    expect(demo.children.slice(0, 2)).toEqual([
      expect.objectContaining({ align: "end" }),
      expect.objectContaining({ align: "end" }),
    ]);
    const [proportionalHeader, ...proportionalFigures] = demo.stylesBelow(
      proportional ?? -1,
    );
    const [tabularHeader, ...tabularFigures] = demo.stylesBelow(tabular ?? -1);
    expect(proportionalFigures).toHaveLength(3);
    expect(tabularFigures).toHaveLength(3);
    for (const plain of [
      proportionalHeader,
      tabularHeader,
      ...proportionalFigures,
    ])
      expect(plain).not.toHaveProperty("font_numeric_spacing");
    for (const figure of tabularFigures)
      expect(figure?.font_numeric_spacing).toBe("tabular");
    // The third child is a TextInput, whose typed digits are tabular too.
    expect(demo.ids[2]).toBe(
      textInputNamed(runtime.realm.batches, "Tabular amount"),
    );
    expect(demo.children[2]?.font_numeric_spacing).toBe("tabular");
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("4 · Paint: a row declares a bottom-only border, top-only corners, unequal sides on a rounded box and a dashed border", () => {
  const runtime = realm(1280);
  const demo = captioned(runtime, FIRST_CARDS[1], BORDERS_CAPTION, "below");
  expect(demo.style).toMatchObject({ direction: "row" });
  const [separator, tab, keycap, dropZone, ...rest] = demo.children;
  expect(rest).toEqual([]);
  expect(separator?.border_width).toEqual([0, 0, 2, 0]);
  expect(separator).not.toHaveProperty("border_radius");
  expect(tab?.border_radius).toEqual([14, 14, 0, 0]);
  expect(tab).not.toHaveProperty("border_width");
  expect(keycap?.border_width).toEqual([1, 3, 6, 3]);
  expect(keycap?.border_radius).toBe(10);
  expect(dropZone?.border_width).toBe(2);
  expect(dropZone?.border_style).toBe("dashed");
  for (const solid of [separator, tab, keycap])
    expect(solid).not.toHaveProperty("border_style");
  expect(runtime.realm.errors).toEqual([]);
});

test.each([
  ["light", { rest: 64, lift: 89, glow: 102 }],
  ["dark", { rest: 140, lift: 191, glow: 153 }],
] as const)(
  "4 · Paint: in %s, a card overlapping another, a rounded card and a card that lifts on hover declare drop shadows",
  (scheme, alpha) => {
    const runtime = realm(1280, scheme);
    const demo = captioned(runtime, FIRST_CARDS[1], SHADOWS_CAPTION, "below");
    expect(demo.style).toMatchObject({ direction: "row", align: "start" });
    const [pair, rounded, lifting, ...rest] = demo.ids;
    expect(rest).toEqual([]);
    // shadowOpacity is folded into the black's alpha; offset and radius pass through.
    const soft = {
      color: [0, 0, 0, alpha.rest],
      offset_x: 0,
      offset_y: 2,
      blur: 6,
    };

    // The second card is drawn later and pulled back over the first, so its shadow
    // falls on the first card's fill.
    const [under, over, ...more] = demo.stylesBelow(pair ?? -1);
    expect(more).toEqual([]);
    expect(demo.children[0]).toMatchObject({ direction: "row" });
    expect(under?.shadow).toEqual(soft);
    expect(over?.shadow).toEqual(soft);
    const [top, , , left] = over?.margin ?? [];
    expect(top).toBeGreaterThan(0);
    expect(-Number(left)).toBeGreaterThan(0);
    expect(-Number(left)).toBeLessThan(points(under?.width));

    const [, roundedStyle, liftingStyle] = demo.children;
    expect(roundedStyle?.border_radius).toBe(12);
    expect(roundedStyle?.shadow).toEqual({
      color: [156, 54, 181, alpha.glow],
      offset_x: 0,
      offset_y: 3,
      blur: 8,
    });
    expect(demo.hoverOf(rounded ?? -1)).toBeUndefined();

    // The hover overlay declares opacity, offset and radius only; its shadow is
    // completed with the base's black.
    const raised = {
      color: [0, 0, 0, alpha.lift],
      offset_x: 0,
      offset_y: 6,
      blur: 12,
    };
    expect(liftingStyle).toMatchObject({ cursor: "pointer", shadow: soft });
    expect(demo.hoverOf(lifting ?? -1)).toEqual({ shadow: raised });

    // A press pins the raised shadow into the base style; the next one drops it.
    const created = runtime.realm.batches
      .flatMap((batch) => batch.ops)
      .find((op) => op.op === "create" && op.id === lifting);
    expect(created?.op === "create" && created.kind.view?.press).toBe(true);
    const press = () =>
      runtime.realm.event({
        node: lifting ?? -1,
        kind: "press",
        priority: "discrete",
      });
    const shadowNow = () => nodes(runtime).style.get(lifting ?? -1)?.shadow;
    press();
    expect(shadowNow()).toEqual(raised);
    press();
    expect(shadowNow()).toEqual(soft);
    expect(runtime.realm.errors).toEqual([]);
  },
);

test("29 · File drop: the preview Image declares its width and a 16:10 ratio, no height", () => {
  const runtime = realm(1280);
  const zone = nodes(runtime).label.get("Outer file drop zone");
  if (zone === undefined) throw new Error("Missing the outer file drop zone");
  runtime.realm.event({
    node: zone,
    kind: "drop_files",
    priority: "discrete",
    x: 10,
    y: 10,
    total: 1,
    files: [{ name: "photo.png", handle: 7, path: null }],
  });
  const images = runtime.realm.batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) =>
      op.op === "create" && op.kind.image ? [op.kind.image] : [],
    );
  expect(images).toHaveLength(1);
  expect(images[0]?.source.value).toEqual({ dropped: 7 });
  expect(images[0]?.style).toEqual({
    width: { points: 160 },
    aspect_ratio: 16 / 10,
  });
  expect(runtime.realm.errors).toEqual([]);
});
