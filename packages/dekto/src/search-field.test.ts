import { expect, test } from "vitest";
import { drawnIn } from "./batch-styles.test-helper.js";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import type { Event, Op } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

// Exercise the public component through the real reconciler and schema-checked batches.
const source = `import React from 'react';
import {createRoot, SearchField} from './src/index.ts';
const root = createRoot(0);
globalThis.api = { page(props) { root.render(React.createElement(SearchField, props)); } };`;

const script = await compile(source);

interface Api {
  page(spec: import("./search-field.js").SearchFieldProps): void;
}

function realm(colorScheme: "light" | "dark" | null = null) {
  const realm = createRealm(script, {
    environment: { color_scheme: colorScheme },
    environmentService: true,
  });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    errors: realm.errors,
    publish(scheme: "light" | "dark") {
      realm.publish({ color_scheme: scheme });
    },
    listensToEnvironment: realm.listensToEnvironment,
    page(spec: import("./search-field.js").SearchFieldProps) {
      api.page(spec);
      realm.drain();
    },
    event(event: Event) {
      realm.event(event);
    },
  };
}

function input(runtime: ReturnType<typeof realm>) {
  for (const batch of runtime.batches)
    for (const op of batch.ops)
      if (op.op === "create" && "text_input" in op.kind)
        return { id: op.id, props: op.kind.text_input };
  throw new Error("Missing search input");
}
function clearButton(runtime: ReturnType<typeof realm>) {
  for (const batch of [...runtime.batches].reverse())
    for (const op of batch.ops)
      if (
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.accessibility?.label === "Clear search"
      )
        return { id: op.id, props: op.kind.view };
  throw new Error("Missing clear button");
}
function pressEscape(runtime: ReturnType<typeof realm>) {
  runtime.event({
    node: input(runtime).id,
    kind: "key_down",
    priority: "discrete",
    key: "escape",
    repeat: false,
    modifiers: {
      shift: false,
      control: false,
      alt: false,
      platform: false,
      function: false,
    },
  });
}
function edit(runtime: ReturnType<typeof realm>, text: string) {
  runtime.event({
    node: input(runtime).id,
    kind: "change_text",
    priority: "discrete",
    text,
    revision: 1,
    selection: { anchor: text.length, head: text.length },
    composing: null,
    sync: false,
  });
}
test("empty search has native role, default placeholder, and a magnifier nothing publishes; Escape does nothing", () => {
  const runtime = realm();
  const changes: string[] = [];
  let clears = 0;
  runtime.page({
    onChangeText: (text) => changes.push(text),
    onClear: () => clears++,
  });
  expect(input(runtime).props).toMatchObject({
    accessibility: { role: "searchbox" },
    placeholder: "Search",
    value: "",
  });
  expect(JSON.stringify(runtime.batches)).not.toContain("Clear search");
  // The mark is drawn by a View that declares only its place besides, so there is no text in
  // the field but its own and nothing for assistive technology to read.
  const ops = runtime.batches.flatMap((batch) => batch.ops);
  expect(ops.filter((op) => op.op === "create" && "text" in op.kind)).toEqual(
    [],
  );
  expect(Object.keys(magnifier(runtime)).sort()).toEqual(["chevron", "style"]);
  pressEscape(runtime);
  expect(changes).toEqual([]);
  expect(clears).toBe(0);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});
test("uncontrolled native edits submit current text and Escape clears once", () => {
  const runtime = realm();
  const changes: string[] = [];
  const submits: string[] = [];
  let clears = 0;
  runtime.page({
    defaultValue: "old",
    onChangeText: (text) => changes.push(text),
    onSubmit: (text) => submits.push(text),
    onClear: () => clears++,
  });
  edit(runtime, "Ada");
  runtime.event({
    node: input(runtime).id,
    kind: "submit",
    priority: "discrete",
  });
  expect(submits).toEqual(["Ada"]);
  pressEscape(runtime);
  pressEscape(runtime);
  expect(changes).toEqual(["Ada", ""]);
  expect(clears).toBe(1);
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({ op: "destroy", id: clearButton(runtime).id }),
  );
  expect(runtime.errors).toEqual([]);
});
test("clear is outside Tab order and clears without replacing input; native pointer focus is tested in Rust", () => {
  const runtime = realm();
  const changes: string[] = [];
  runtime.page({
    defaultValue: "query",
    onChangeText: (text) => changes.push(text),
  });
  const field = input(runtime).id;
  const button = clearButton(runtime);
  expect(button.props.focusable).not.toBe(true);
  expect(button.props.press).toBe(true);
  runtime.event({ node: field, kind: "focus", priority: "discrete" });
  const before = runtime.batches.length;
  runtime.event({ node: button.id, kind: "press", priority: "discrete" });
  expect(changes).toEqual([""]);
  expect(
    runtime.batches.slice(before).flatMap((batch) => batch.ops),
  ).toContainEqual(
    expect.objectContaining({ op: "set_input_state", id: field, text: "" }),
  );
  expect(
    runtime.batches
      .slice(before)
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "destroy" && op.id === field),
  ).toBe(false);
  expect(runtime.errors).toEqual([]);
});
test("controlled clear requests a change and waits for the owner; placeholder and callbacks forward", () => {
  const runtime = realm();
  const changes: string[] = [];
  const submitted: string[] = [];
  const props = {
    value: "query",
    placeholder: "Find names",
    onChangeText: (text: string) => changes.push(text),
    onSubmit: (text: string) => submitted.push(text),
  };
  runtime.page(props);
  pressEscape(runtime);
  pressEscape(runtime);
  expect(changes).toEqual(["", ""]);
  expect(runtime.batches).toHaveLength(1);
  runtime.event({
    node: input(runtime).id,
    kind: "submit",
    priority: "discrete",
  });
  expect(submitted).toEqual(["query"]);
  runtime.page({ ...props, value: "" });
  expect(runtime.batches.at(-1)?.ops).toContainEqual(
    expect.objectContaining({ op: "destroy", id: clearButton(runtime).id }),
  );
  expect(input(runtime).props.placeholder).toBe("Find names");
  expect(runtime.errors).toEqual([]);
});
test("controlled/default conflict and mode changes fail before an invalid commit", () => {
  const runtime = realm();
  runtime.page({ value: "a", defaultValue: "b" });
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors)).toContain(
    "cannot combine value and defaultValue",
  );
});

test("defaultValue is initial only and read-only search has no cancel activation", () => {
  const runtime = realm();
  const changes: string[] = [];
  runtime.page({
    defaultValue: "initial",
    editable: false,
    onChangeText: (text) => changes.push(text),
  });
  runtime.page({
    defaultValue: "ignored",
    editable: false,
    onChangeText: (text) => changes.push(text),
  });
  pressEscape(runtime);
  expect(changes).toEqual([]);
  expect(runtime.batches).toHaveLength(1);
  expect(input(runtime).props.value).toBe("initial");
  expect(JSON.stringify(runtime.batches)).not.toContain("Clear search");
  expect(runtime.errors).toEqual([]);
});

test("changing controlled mode reports an error", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "initial" });
  const before = runtime.batches.length;
  runtime.page({ value: "controlled" });
  expect(String(runtime.errors)).toContain(
    "SearchField mode is fixed at mount",
  );
  expect(
    runtime.batches
      .slice(before)
      .flatMap((batch) => batch.ops)
      .some((op) => op.op === "create"),
  ).toBe(false);
});

test("public package gzip delta and unused SearchField leaves 0 B", async () => {
  const full = await measure("export * from './index.ts'");
  const baseline = await measure("export * from './index.ts'", {
    omit: ["search-field"],
  });
  expectWithinBudget(
    "searchField",
    full.gzip - baseline.gzip,
    `gzip full=${full.gzip} without=${baseline.gzip}`,
  );
  expect(baseline.code).not.toContain("Clear search");
  // Side-effect free package: not a byte of the module remains when unused.
  await expectUnused(full, ["search-field.ts"], "Clear search");
});

test.each([
  ["light", [235, 235, 235, 255], [255, 255, 255, 255]],
  ["dark", [49, 49, 49, 255], [30, 30, 30, 255]],
  [null, [235, 235, 235, 255], [255, 255, 255, 255]],
] as const)(
  "the %s bezel is AppKit's and the text takes the native inks (DARK-POLISH)",
  (scheme, line, fill) => {
    const runtime = realm(scheme);
    runtime.page({});
    // No colour on the input: the value and the placeholder follow the native label
    // and placeholder inks, which flip with the window and no commit.
    expect(input(runtime).props.style).not.toHaveProperty("color");
    const bezels = runtime.batches
      .flatMap((batch) => batch.ops)
      .filter(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.style?.border_width === 1,
      );
    expect(drawnIn(bezels, scheme)).toEqual([
      expect.objectContaining({
        kind: {
          view: expect.objectContaining({
            style: expect.objectContaining({
              border_color: [...line],
              background: [...fill],
            }),
          }),
        },
      }),
    ]);
    expect(runtime.errors).toEqual([]);
  },
);

test("a mounted SearchField changes appearance with no batch from JS", () => {
  // With a query, so the clear button is there too.
  const runtime = realm("light");
  runtime.page({ defaultValue: "query" });
  runtime.publish("dark");
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.listensToEnvironment()).toBe(false);
  // What it sent holds both appearances' colours, so a Dark window gets the same batch.
  const dark = realm("dark");
  dark.page({ defaultValue: "query" });
  expect(dark.batches).toEqual(runtime.batches);
  const { textStyle, textWith } = tree(runtime);
  const cancel = textStyle(textWith("⊗"));
  expect(drawnIn(cancel, "light").color).toEqual([115, 115, 120, 255]);
  expect(drawnIn(cancel, "dark").color).toEqual([160, 160, 165, 255]);
  // NSSearchField's magnifier as desk-23 read it on the screen: #7f7f7f and #979797.
  const mark = magnifier(runtime).chevron;
  expect(drawnIn(mark, "light")?.color).toEqual([127, 127, 127, 255]);
  expect(drawnIn(mark, "dark")?.color).toEqual([151, 151, 151, 255]);
  expect(runtime.errors).toEqual([]);
});

test("an app's text colour and bezel colours still win in both appearances", () => {
  for (const scheme of ["light", "dark"] as const) {
    const runtime = realm(scheme);
    runtime.page({
      inputStyle: { color: "#102030" },
      style: { backgroundColor: "#fafafa", borderColor: "#808080" },
    });
    expect(input(runtime).props.style?.color).toEqual([16, 32, 48, 255]);
    const bezel = runtime.batches
      .flatMap((batch) => batch.ops)
      .find(
        (op) =>
          op.op === "create" &&
          "view" in op.kind &&
          op.kind.view.style?.border_width === 1,
      );
    expect(bezel).toMatchObject({
      kind: {
        view: {
          style: {
            background: [250, 250, 250, 255],
            border_color: [128, 128, 128, 255],
          },
        },
      },
    });
  }
});
/** The props of the View that draws the magnifier. */
function magnifier(runtime: ReturnType<typeof realm>) {
  const marks = runtime.batches
    .flatMap((batch) => batch.ops)
    .flatMap((op) =>
      op.op === "create" &&
      "view" in op.kind &&
      op.kind.view.chevron?.direction === "search"
        ? [op.kind.view]
        : [],
    );
  const [mark, ...others] = marks;
  if (mark === undefined || others.length > 0)
    throw new Error(`Expected one magnifier, found ${marks.length}`);
  return mark;
}

/** Every create op of every batch, by id, and each child's parent. */
function tree(runtime: ReturnType<typeof realm>) {
  const created = new Map<number, Extract<Op, { op: "create" }>>();
  const parents = new Map<number, number>();
  for (const op of runtime.batches.flatMap((batch) => batch.ops))
    if (op.op === "create") created.set(op.id, op);
    else if (op.op === "append") parents.set(op.child, op.parent);
  const parentOf = (id: number) => {
    const parent = parents.get(id);
    if (parent === undefined) throw new Error(`No parent for ${id}`);
    return parent;
  };
  const viewStyle = (id: number) => {
    const op = created.get(id);
    if (!op || !("view" in op.kind)) throw new Error(`No view ${id}`);
    return op.kind.view.style ?? {};
  };
  const textStyle = (id: number) => {
    const op = created.get(id);
    if (!op || !("text" in op.kind)) throw new Error(`No text ${id}`);
    return op.kind.text.style ?? {};
  };
  const textWith = (raw: string) => {
    for (const [id, op] of created)
      if ("raw" in op.kind && op.kind.raw === raw) return parentOf(id);
    throw new Error(`No text ${raw}`);
  };
  return { parentOf, viewStyle, textStyle, textWith };
}

test("the bezel is AppKit's: drawn 26 pt, 1 pt outside a 24 pt frame, with round ends (C4-7, SF-1, hue-11c)", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "query", style: { width: 200 } });
  const bezels = runtime.batches
    .flatMap((batch) => batch.ops)
    .filter(
      (op) =>
        op.op === "create" &&
        "view" in op.kind &&
        op.kind.view.style?.border_width === 1,
    );
  // The one bordered View is the box the native TI-1 ring surrounds; the ring's
  // outer corner is then 6.375 + 2.75 = 9.125, AppKit's.
  expect(bezels).toHaveLength(1);
  const { parentOf, viewStyle } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  expect(bezels[0]).toMatchObject({ id: bezel });
  const frame = parentOf(bezel);
  expect(parentOf(frame)).toBe(0);
  // NSSearchField's regular frame is 24 pt and its bezel draws 1 pt outside it on
  // every side (JSP-1 offscreen probe, both appearances), as NSComboBox's does. The
  // frame takes the placement keys and no height of its own: Taffy gives it the
  // bezel's 26 less the two -1 margins.
  expect(viewStyle(frame)).toEqual({ width: { points: 200 } });
  expect(viewStyle(bezel)).toMatchObject({
    height: { points: 26 },
    margin: [-1, -1, -1, -1],
    border_width: 1,
    // Half the drawn height. NSSearchField's outer corner fits 13 pt, where a text
    // field's is 6.375.
    border_radius: 13,
  });
  expect(runtime.errors).toEqual([]);
});

test("magnifier, text and cancel sit at NSSearchField's insets (SF-1, hue-11c)", () => {
  const runtime = realm();
  runtime.page({ defaultValue: "query" });
  const { parentOf, viewStyle, textStyle, textWith } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  // From the drawn left edge, AppKit's magnifier ink starts at 8.5 and its text
  // pen at 25. The magnifier's View declares no size, so native gives it the mark's
  // 12.5 pt ink box (retained/chevron/tests.rs): 1 + 7.5 = 8.5 and
  // 1 + 7.5 + 12.5 + 4 = 25.
  expect(viewStyle(bezel)).toMatchObject({
    direction: "row",
    align: "center",
    gap: 4,
    padding: [0, 4, 0, 7.5],
  });
  expect(magnifier(runtime)).toEqual({
    chevron: {
      direction: "search",
      color: [127, 127, 127, 255, 151, 151, 151, 255],
    },
    style: { margin: [0.5, 0, 0, 0] },
  });
  // It starts 6 pt down the 24 pt frame, as AppKit's does: the row inside the 1 pt line is
  // as tall as the frame and centres the 12.5 pt mark with its margin. Without the margin
  // that is 5.75, which a 2x screen rounds to 5.5.
  expect(viewStyle(bezel)).toMatchObject({
    height: { points: 26 },
    border_width: 1,
  });
  const above = magnifier(runtime).style?.margin?.[0];
  if (typeof above !== "number") throw new Error("The mark has no margin");
  expect((26 - 2 - 12.5 - above) / 2 + above).toBe(6);
  // AppKit's cancel ink is 13 pt and ends 6.5 pt inside the drawn right edge: the
  // 16 pt glyph's 12.75 pt ink ends 1.5 pt inside the 16 pt button, which ends
  // 1 + 4 pt inside that edge.
  const cancel = clearButton(runtime).id;
  expect(viewStyle(cancel)).toMatchObject({
    width: { points: 16 },
    height: { points: 20 },
  });
  expect(textStyle(textWith("⊗"))).toMatchObject({ font_size: 16 });
  expect(parentOf(cancel)).toBe(bezel);
  // Half a point below centre, where AppKit's text sits in its bezel, as ComboBox's.
  expect(input(runtime).props.style).toMatchObject({
    inset: [{ points: 0.5 }, "auto", "auto", "auto"],
  });
  expect(runtime.errors).toEqual([]);
});

test("the input inside the bezel never asks for the native text-field frame, whatever inputStyle sets (HUE-1)", () => {
  for (const props of [{}, { inputStyle: { fontSize: 15 } }]) {
    const runtime = realm();
    runtime.page(props);
    expect(input(runtime).props.frame).toBeUndefined();
  }
});

test("placement keys size the frame, every other key styles the bezel, hidden hides the frame", () => {
  const runtime = realm();
  runtime.page({
    hidden: true,
    style: [
      { flexGrow: 1, marginTop: 8, maxWidth: 300, alignSelf: "center" },
      { height: 30, backgroundColor: "#ff0000" },
    ],
  });
  const { parentOf, viewStyle } = tree(runtime);
  const bezel = parentOf(input(runtime).id);
  const frame = parentOf(bezel);
  const ops = runtime.batches.flatMap((batch) => batch.ops);
  expect(ops).toContainEqual(
    expect.objectContaining({
      op: "create",
      id: frame,
      kind: { view: expect.objectContaining({ hidden: true }) },
    }),
  );
  expect(viewStyle(frame)).toEqual({
    grow: 1,
    margin: [8, 0, 0, 0],
    max_width: { points: 300 },
    align_self: "center",
  });
  // A height is the drawn bezel's, so the frame is 2 pt shorter, as ComboBox's.
  expect(viewStyle(bezel)).toMatchObject({
    height: { points: 30 },
    background: [255, 0, 0, 255],
    margin: [-1, -1, -1, -1],
  });
  expect(runtime.errors).toEqual([]);
});

test("Escape during IME composition keeps the query; after commit it clears", () => {
  const runtime = realm();
  const changes: string[] = [];
  let clears = 0;
  runtime.page({
    defaultValue: "query",
    onChangeText: (text) => changes.push(text),
    onClear: () => clears++,
  });
  runtime.event({
    node: input(runtime).id,
    kind: "change_text",
    priority: "discrete",
    text: "queryあ",
    revision: 1,
    selection: { anchor: 6, head: 6 },
    composing: { start: 5, end: 6 },
    sync: false,
  });
  pressEscape(runtime);
  expect(changes).toEqual(["queryあ"]);
  expect(clears).toBe(0);
  edit(runtime, "queryあ");
  pressEscape(runtime);
  expect(changes).toEqual(["queryあ", "queryあ", ""]);
  expect(clears).toBe(1);
  expect(runtime.errors).toEqual([]);
});
