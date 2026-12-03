import { expect, test } from "vitest";
import type {
  EnvironmentSnapshot,
  Op,
  Props,
} from "../../../packages/dekto/src/protocol.js";
import { compileGallery, createGalleryRealm } from "./gallery.test-helper.js";

const script = await compileGallery({ minify: true });

type Titlebar = EnvironmentSnapshot["titlebar"];

const STANDARD: Titlebar = { style: "standard", height: 0, leading: 0 };
/** `--titlebar transparent` beside standard-size traffic lights. */
const TRANSPARENT: Titlebar = { style: "transparent", height: 52, leading: 78 };

/**
 * The production gallery in a bare realm with a live environment listener, in the
 * startup colour scheme unless `colorScheme` names one.
 */
function realm(
  titlebar: Titlebar,
  colorScheme?: EnvironmentSnapshot["color_scheme"],
) {
  let clock = 0;
  const realm = createGalleryRealm(script, {
    environment:
      colorScheme === undefined
        ? { titlebar }
        : { titlebar, color_scheme: colorScheme },
    caught: "errors",
    now: () => (clock += 1_000),
  });
  return {
    batches: realm.batches,
    errors: realm.errors,
    press(node: number) {
      realm.event({ node, kind: "press", priority: "discrete" });
    },
    overflow(node: number, items: number[]) {
      realm.event({
        node,
        kind: "toolbar_overflow",
        items,
        priority: "discrete",
      });
    },
    titlebar(next: Titlebar) {
      realm.publish({ titlebar: next });
    },
  };
}

type Runtime = ReturnType<typeof realm>;

function creates(runtime: Runtime) {
  return runtime.batches.flatMap((batch) =>
    batch.ops.filter(
      (op): op is Extract<Op, { op: "create" }> => op.op === "create",
    ),
  );
}

/** View or Text props of every created node, by id. */
function propsById(runtime: Runtime): Map<number, Props> {
  const props = new Map<number, Props>();
  for (const op of creates(runtime)) {
    const declared =
      "view" in op.kind
        ? op.kind.view
        : "text" in op.kind
          ? op.kind.text
          : undefined;
    if (declared) props.set(op.id, declared);
  }
  return props;
}

/** The raw text node created with `text`; it must be unique. */
function raw(runtime: Runtime, text: string): number {
  const [op, ...rest] = creates(runtime).filter(
    (create) => create.kind.raw === text,
  );
  if (!op || rest.length) throw new Error(`expected one text: ${text}`);
  return op.id;
}

/** Parents and ordered children after every batch so far. */
function shape(runtime: Runtime) {
  const parent = new Map<number, number>();
  const children = new Map<number, number[]>();
  for (const op of runtime.batches.flatMap((batch) => batch.ops)) {
    if (op.op === "append" || op.op === "insert") {
      const siblings = children.get(op.parent) ?? [];
      const at = op.op === "insert" ? siblings.indexOf(op.before) : -1;
      siblings.splice(at < 0 ? siblings.length : at, 0, op.child);
      children.set(op.parent, siblings);
      parent.set(op.child, op.parent);
    } else if (op.op === "remove") {
      const siblings = children.get(op.parent) ?? [];
      siblings.splice(siblings.indexOf(op.child), 1);
      parent.delete(op.child);
    }
  }
  return { parent, children };
}

/**
 * The window toolbar: its id, props and ordered children. Card 28's "Zoom" group is
 * also a toolbar, but the window toolbar is the only one that drags the window.
 */
function toolbar(runtime: Runtime) {
  const props = propsById(runtime);
  const [found, ...rest] = [...props].filter(
    ([, declared]) =>
      declared.accessibility?.role === "toolbar" && declared.window_drag,
  );
  if (!found || rest.length) throw new Error("expected one window toolbar");
  const [id, declared] = found;
  const children = shape(runtime).children.get(id) ?? [];
  return { id, props: declared, children, nodes: props };
}

/** The toolbar child labelled `label` for assistive technology. */
function item(runtime: Runtime, label: string): number {
  const bar = toolbar(runtime);
  const id = bar.children.find(
    (child) => bar.nodes.get(child)?.accessibility?.label === label,
  );
  if (id === undefined) throw new Error(`Missing toolbar item: ${label}`);
  return id;
}

/** The create props of the bar's child `id`. */
function declared(bar: ReturnType<typeof toolbar>, id: number | undefined) {
  const props = bar.nodes.get(id ?? -1);
  if (!props) throw new Error(`Missing toolbar child: ${String(id)}`);
  return props;
}

/** The raw text inside the Text node `id`. */
function textOf(runtime: Runtime, id: number): string | undefined {
  const [child] = shape(runtime).children.get(id) ?? [];
  return creates(runtime).find((op) => op.id === child)?.kind.raw;
}

test("the toolbar is the root's first child, directly above the card scroller", () => {
  const runtime = realm(STANDARD);
  const bar = toolbar(runtime);
  // No hairline View between them: the bar's bottom border is the line.
  const [first, page, ...rest] = shape(runtime).children.get(0) ?? [];
  expect(first).toBe(bar.id);
  expect(bar.nodes.get(page ?? -1)?.style).toMatchObject({ grow: 1 });
  expect(rest).toEqual([]);
  expect(raw(runtime, "Dekto gallery")).toBeGreaterThan(0);
  expect(runtime.errors).toEqual([]);
});

// The hairline under the bar is the bar's own bottom border, one point under a floor
// one point above Toolbar's, so the content box, the items and the line keep the
// heights and places a separate 1 pt View below the bar gave them.
test.each([
  ["light", "standard", [216, 210, 196, 255], 41],
  ["dark", "standard", [69, 67, 61, 255], 41],
  ["light", "transparent", [216, 210, 196, 255], 53],
] as const)(
  "in %s with a %s titlebar, the bar's bottom edge is its own 1 pt hairline under a floor one point taller",
  (scheme, titlebar, colour, floor) => {
    const runtime = realm(
      titlebar === "standard" ? STANDARD : TRANSPARENT,
      scheme,
    );
    const style = toolbar(runtime).props.style;
    expect(style).toMatchObject({
      border_width: [0, 0, 1, 0],
      border_color: colour,
      min_height: { points: floor },
    });
    expect(style).not.toHaveProperty("border_radius");
    expect(style).not.toHaveProperty("border_style");
    expect(runtime.errors).toEqual([]);
  },
);

test("the specimen publishes one horizontal toolbar with its items in order", () => {
  const runtime = realm(STANDARD);
  const bar = toolbar(runtime);
  expect(bar.props).toMatchObject({
    window_drag: true,
    accessibility: { role: "toolbar", label: "Gallery toolbar" },
    focus_group: { orientation: "horizontal", wrap: false },
    // The defaults: the bar overflows as NSToolbar does.
    toolbar: { bar: {} },
    style: { min_width: { points: 0 } },
  });
  const [title, counter, spacer, ...items] = bar.children;
  expect(textOf(runtime, title ?? -1)).toBe("Gallery");
  expect(textOf(runtime, counter ?? -1)).toBe("Toolbar presses: 0");
  // Drag passes through the title and counter: plain Text takes no press,
  // focus or selection, so the bar's window_drag claims under them.
  for (const text of [title, counter]) {
    const declared = bar.nodes.get(text ?? -1);
    expect(declared).toBeDefined();
    for (const key of ["press", "focusable", "selectable", "context_menu"])
      expect(declared).not.toHaveProperty(key);
  }
  // The title and counter never leave; the flexible space keeps 8 pt until its turn.
  expect(declared(bar, title).toolbar).toBeUndefined();
  expect(declared(bar, counter).toolbar).toBeUndefined();
  expect(bar.nodes.get(spacer ?? -1)).toEqual({
    toolbar: { space: {} },
    style: { grow: 1, min_width: { points: 8 } },
  });
  expect(
    items.map((id) => {
      const declared = bar.nodes.get(id);
      return {
        role: declared?.accessibility?.role,
        label: declared?.accessibility?.label,
        state: declared?.accessibility?.state,
        press: declared?.press ?? false,
        focusable: declared?.focusable ?? false,
        toolbar: declared?.toolbar,
        shrink: declared?.style?.shrink,
      };
    }),
  ).toEqual([
    {
      role: "button",
      label: "Count a toolbar press",
      // A plain item is a button, not a checkbox: no checked state.
      state: undefined,
      press: true,
      focusable: true,
      toolbar: { item: {} },
      shrink: 0,
    },
    {
      role: "button",
      label: "Pin the gallery toolbar",
      state: { checked: false },
      press: true,
      focusable: true,
      toolbar: { item: {} },
      shrink: 0,
    },
    {
      role: "button",
      label: "Share gallery",
      state: { disabled: true },
      press: false,
      focusable: false,
      toolbar: { item: {} },
      shrink: 0,
    },
    // Last, the » button native shows while an item is hidden.
    {
      role: "button",
      label: "more toolbar items",
      state: { expanded: false },
      press: true,
      focusable: true,
      toolbar: { overflow: {} },
      shrink: 0,
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

// AppKit dims the window title while the window is not key (TL-5: 183 in Light, 86 in
// Dark). The title and counter are app-owned Text, so they declare that ink themselves,
// as ToolbarItem labels declare theirs; native applies it with no commit.
test.each(["light", "dark"] as const)(
  "the title and counter dim to the %s inactive title ink",
  (scheme) => {
    const runtime = realm(STANDARD, scheme);
    const bar = toolbar(runtime);
    const [title, counter] = bar.children;
    const ink = scheme === "dark" ? [86, 86, 86, 255] : [183, 183, 183, 255];
    for (const text of [title, counter])
      expect(bar.nodes.get(text ?? -1)?.inactive_style).toEqual({
        color: ink,
      });
    expect(runtime.errors).toEqual([]);
  },
);

test("Count updates the bar's counter text in one batch", () => {
  const runtime = realm(STANDARD);
  const counter = raw(runtime, "Toolbar presses: 0");
  for (const presses of [1, 2]) {
    const before = runtime.batches.length;
    runtime.press(item(runtime, "Count a toolbar press"));
    expect(runtime.batches).toHaveLength(before + 1);
    expect(runtime.batches.at(-1)?.ops).toEqual([
      { op: "text", id: counter, text: `Toolbar presses: ${presses}` },
    ]);
  }
  expect(runtime.errors).toEqual([]);
});

test("Pin toggles its checked state and selected background in one batch", () => {
  const runtime = realm(STANDARD);
  const pin = item(runtime, "Pin the gallery toolbar");
  const before = runtime.batches.length;
  runtime.press(pin);
  expect(runtime.batches).toHaveLength(before + 1);
  const ops = runtime.batches.at(-1)?.ops ?? [];
  expect(ops).toHaveLength(1);
  expect(ops[0]).toMatchObject({
    op: "patch",
    id: pin,
    props: {
      accessibility: {
        set: { state: { checked: true } },
      },
      style: { set: { background: [229, 229, 234, 255] } },
    },
  });
  expect(runtime.errors).toEqual([]);
});

test("the disabled Share item does not respond to a press", () => {
  const runtime = realm(STANDARD);
  const before = runtime.batches.length;
  runtime.press(item(runtime, "Share gallery"));
  expect(runtime.batches).toHaveLength(before);
  expect(runtime.errors).toEqual([]);
});

test("the titlebar environment sets the bar's height, inset and item size", () => {
  const layout = (titlebar: Titlebar) => {
    const runtime = realm(titlebar);
    const bar = toolbar(runtime);
    const count = bar.nodes.get(item(runtime, "Count a toolbar press"));
    expect(runtime.errors).toEqual([]);
    return {
      bar: {
        min_height: bar.props.style?.min_height,
        padding: bar.props.style?.padding,
      },
      item: count?.style?.height,
    };
  };
  // Toolbar's floor (40 pt, or the titlebar's height) plus the gallery's 1 pt bottom
  // border, so the content box keeps the floor's height.
  expect(layout(STANDARD)).toEqual({
    bar: { min_height: { points: 41 }, padding: [0, 8, 0, 8] },
    item: { points: 24 },
  });
  expect(layout(TRANSPARENT)).toEqual({
    bar: { min_height: { points: 53 }, padding: [0, 8, 0, 78] },
    item: { points: 36 },
  });
});

test("full screen drops the leading inset in one batch that touches only the bar", () => {
  const runtime = realm(TRANSPARENT);
  const bar = toolbar(runtime);
  const before = runtime.batches.length;
  runtime.titlebar({ ...TRANSPARENT, leading: 0 });
  expect(runtime.batches).toHaveLength(before + 1);
  const ops = runtime.batches.at(-1)?.ops ?? [];
  expect(ops).toEqual([
    {
      op: "patch",
      id: bar.id,
      props: {
        style: {
          set: expect.objectContaining({
            min_height: { points: 53 },
            padding: [0, 8, 0, 8],
          }),
        },
      },
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

// Native hides items and posts `toolbar_overflow` to the »; the gallery uses Toolbar's
// defaults, so its » opens a Menu of the hidden items, and a row acts as the item does.
test("the » menu lists hidden items and Count from it updates the counter in one batch", () => {
  const runtime = realm(STANDARD);
  const button = item(runtime, "more toolbar items");
  const hidden = [
    "Count a toolbar press",
    "Pin the gallery toolbar",
    "Share gallery",
  ];
  const before = runtime.batches.length;
  runtime.overflow(
    button,
    hidden.map((label) => item(runtime, label)),
  );
  expect(runtime.batches).toHaveLength(before + 1);
  const rows = creates(runtime)
    .flatMap((op) =>
      "view" in op.kind ? [{ id: op.id, ...op.kind.view }] : [],
    )
    .filter((row) => row.accessibility?.role?.startsWith("menuitem"));
  // Pin is selected-able, but its row shows no checkmark, as NSToolbar's does not.
  expect(
    rows.map((row) => [row.accessibility?.role, row.accessibility?.label]),
  ).toEqual([
    ["menuitem", "Count a toolbar press"],
    ["menuitem", "Pin the gallery toolbar"],
    ["menuitem", "Share gallery"],
  ]);
  expect(rows.map((row) => row.press ?? false)).toEqual([true, true, false]);
  const counter = raw(runtime, "Toolbar presses: 0");
  runtime.press(rows[0]?.id ?? -1);
  expect(runtime.batches).toHaveLength(before + 2);
  const ops = runtime.batches.at(-1)?.ops ?? [];
  expect(ops).toContainEqual({
    op: "text",
    id: counter,
    text: "Toolbar presses: 1",
  });
  expect(ops).toContainEqual(
    expect.objectContaining({
      op: "patch",
      id: button,
      props: {
        accessibility: {
          set: expect.objectContaining({ state: { expanded: false } }),
        },
      },
    }),
  );
  expect(runtime.errors).toEqual([]);
});
