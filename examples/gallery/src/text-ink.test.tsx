import { expect, test } from "vitest";
import {
  opsOf,
  textAfter,
} from "../../../packages/dekto/src/batch-ops.test-helper.js";
import { drawnColor } from "../../../packages/dekto/src/batch-styles.test-helper.js";
import type {
  Batch,
  ColorValue,
  Props,
} from "../../../packages/dekto/src/protocol.js";
import {
  cardSubtree,
  compileGallery,
  createGalleryRealm,
} from "./gallery.test-helper.js";

const script = await compileGallery();

/**
 * The production gallery's mount batches in a bare realm with `scheme`, then, with
 * `flip`, the batches of a live appearance change to it, then those of a press on
 * each control labelled in `presses`, in order.
 */
function mount(
  scheme: "light" | "dark",
  flip?: "light" | "dark",
  presses: readonly string[] = [],
): Batch[] {
  const realm = createGalleryRealm(script, {
    environment: { color_scheme: scheme },
    services: () => ({
      caught(error) {
        throw error;
      },
    }),
  });
  if (flip !== undefined) {
    if (!realm.listensToEnvironment())
      throw new Error("Gallery never listened");
    realm.publish({ color_scheme: flip });
  }
  for (const label of presses) {
    let node: number | undefined;
    for (const batch of realm.batches)
      for (const op of batch.ops) {
        if (op.op !== "create") continue;
        const props = op.kind.view ?? op.kind.text;
        if (props?.accessibility?.label === label) node = op.id;
      }
    if (node === undefined || !realm.receivesEvents())
      throw new Error(`No ${label}`);
    realm.event({ node, kind: "press", priority: "discrete" });
  }
  return realm.batches;
}

type Rgba = readonly [number, number, number, number];

/** The window fill (DARK-TEXT-2) and unset label ink (v51) native uses per appearance. */
const NATIVE = {
  light: { window: [255, 255, 255, 255], label: [0, 0, 0, 216] },
  dark: { window: [30, 30, 30, 255], label: [255, 255, 255, 216] },
} as const satisfies Record<string, { window: Rgba; label: Rgba }>;

/** `top` over the opaque `bottom`, in 8-bit sRGB. */
function over(top: Rgba, bottom: Rgba): Rgba {
  const alpha = top[3] / 255;
  const mix = (index: 0 | 1 | 2) =>
    top[index] * alpha + bottom[index] * (1 - alpha);
  return [mix(0), mix(1), mix(2), 255];
}

/** WCAG relative luminance of an opaque 8-bit sRGB colour. */
function luminance(color: Rgba): number {
  const channel = (value: number) => {
    const unit = value / 255;
    return unit <= 0.04045 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
  };
  return (
    0.2126 * channel(color[0]) +
    0.7152 * channel(color[1]) +
    0.0722 * channel(color[2])
  );
}

function contrast(first: Rgba, second: Rgba): number {
  const [light, dark] = [luminance(first), luminance(second)].sort(
    (left, right) => right - left,
  );
  return ((light ?? 0) + 0.05) / ((dark ?? 0) + 0.05);
}

/** The mounted tree with each node's style colours in `scheme` and first raw text. */
function tree(batches: Batch[], scheme: "light" | "dark") {
  const parents = new Map<number, number>();
  const kinds = new Map<number, string>();
  // As declared: card 54 also fills swatches with names no test here reads a value of.
  const backgrounds = new Map<number, ColorValue>();
  const colors = new Map<number, Rgba>();
  const raws = new Map<number, string>();
  const removed = new Set<number>();
  const restyle = (
    id: number,
    style: { background?: ColorValue; color?: ColorValue },
  ) => {
    if (style.background) backgrounds.set(id, style.background);
    else backgrounds.delete(id);
    if (style.color) colors.set(id, drawnColor(style.color, scheme));
    else colors.delete(id);
  };
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op === "append" || op.op === "insert")
        parents.set(op.child, op.parent);
      if (op.op === "remove") removed.add(op.child);
      if (
        op.op === "patch" &&
        op.props.style !== undefined &&
        op.props.style !== "keep"
      )
        restyle(op.id, op.props.style === "reset" ? {} : op.props.style.set);
      if (op.op === "text" || op.op === "append_text")
        raws.set(op.id, textAfter(op, raws.get(op.id)));
      if (op.op !== "create") continue;
      if (op.kind.raw !== undefined) {
        raws.set(op.id, op.kind.raw);
        continue;
      }
      const [kind, value] = Object.entries(op.kind)[0] ?? [];
      if (kind === undefined) continue;
      kinds.set(op.id, kind);
      const style: { background?: ColorValue; color?: ColorValue } | undefined =
        typeof value === "object" && value !== null && "style" in value
          ? value.style
          : undefined;
      restyle(op.id, style ?? {});
    }
  // A removed node takes its subtree out of the tree.
  const live = (node: number) => {
    for (
      let at: number | undefined = node;
      at !== undefined;
      at = parents.get(at)
    )
      if (removed.has(at)) return false;
    return true;
  };
  for (const node of [...kinds.keys()]) if (!live(node)) kinds.delete(node);
  const firstRaw = new Map<number, string>();
  for (const [raw, content] of raws)
    for (let node = parents.get(raw); node !== undefined; ) {
      if (!firstRaw.has(node)) firstRaw.set(node, content);
      node = parents.get(node);
    }
  /** The outermost ancestor of `node` first, `node` itself last. */
  const chainTo = (node: number): number[] => {
    const chain: number[] = [];
    for (
      let at: number | undefined = node;
      at !== undefined;
      at = parents.get(at)
    )
      chain.unshift(at);
    return chain;
  };
  /** What `node` paints over: the window, then every ancestor fill, then its own. */
  const surface = (node: number, window: Rgba): Rgba =>
    chainTo(node).reduce((below, at) => {
      const fill = backgrounds.get(at);
      return fill ? over(drawnColor(fill, scheme), below) : below;
    }, window);
  return { parents, kinds, colors, firstRaw, chainTo, surface };
}

/**
 * Each Text that starts a colour chain (its parent is not a Text), each nested span
 * that declares its own colour, and each TextInput, whose ink (explicit, or the
 * native label ink) reads below 3:1 against what it paints over.
 */
function illegible(batches: Batch[], scheme: "light" | "dark"): string[] {
  const { parents, kinds, colors, firstRaw, surface } = tree(batches, scheme);
  const native = NATIVE[scheme];
  const found: string[] = [];
  for (const [node, kind] of kinds) {
    if (kind !== "text" && kind !== "text_input") continue;
    const parent = parents.get(node);
    const nested =
      kind === "text" && parent !== undefined && kinds.get(parent) === "text";
    const declared = colors.get(node);
    if (nested && declared === undefined) continue;
    const below = surface(node, native.window);
    const ink = over(declared ?? native.label, below);
    if (contrast(ink, below) < 3)
      found.push(`${kind} ${firstRaw.get(node) ?? node}`);
  }
  return found;
}

/** Every numbered card's fill as painted, keyed by its title. */
function cardSurfaces(
  batches: Batch[],
  scheme: "light" | "dark",
): Map<string, Rgba> {
  const { parents, kinds, firstRaw, surface } = tree(batches, scheme);
  const cards = new Map<string, Rgba>();
  for (const [node, kind] of kinds) {
    const title = firstRaw.get(node);
    const card = parents.get(node);
    if (kind !== "text" || card === undefined || !/^\d+ · /.test(title ?? ""))
      continue;
    if (firstRaw.get(card) === title && title !== undefined)
      cards.set(title, surface(card, NATIVE[scheme].window));
  }
  return cards;
}

const mounts = {
  light: mount("light"),
  dark: mount("dark"),
};

test("the page and every card follow the appearance", () => {
  // NSBox's offscreen fill: 249 on the window's 255 in Light, 40 on 30 in Dark. The
  // gallery keeps its white Light cards and takes the Dark box fill.
  for (const [scheme, fill] of [
    ["light", [255, 255, 255, 255]],
    ["dark", [40, 40, 40, 255]],
  ] as const) {
    // The Light page fill; the Dark page leaves the native window fill showing.
    const page =
      JSON.stringify(mounts[scheme]).split('"background":[244,241,234,255]')
        .length - 1;
    expect([scheme, page]).toEqual([scheme, scheme === "light" ? 1 : 0]);
    const cards = cardSurfaces(mounts[scheme], scheme);
    expect(cards.size).toBeGreaterThanOrEqual(42);
    for (const [title, painted] of cards)
      expect([title, painted]).toEqual([title, fill]);
  }
});

test("every text root and field reads against what it paints over", () => {
  // Light's misses are the gallery's design (white labels on mid-tone demo fills,
  // DateCalendar's dimmed days) and the same nodes miss by the same rule in Dark.
  // Dark may add none.
  const light = illegible(mounts.light, "light");
  const remaining = [...light];
  const added = illegible(mounts.dark, "dark").filter((entry) => {
    const index = remaining.indexOf(entry);
    if (index < 0) return true;
    remaining.splice(index, 1);
    return false;
  });
  expect(added).toEqual([]);
});

/** The fills a pointer, a key or a drag lays over a node's own, by overlay. */
const OVERLAYS = [
  "hover_style",
  "pressed_style",
  "focus_style",
  "selected_style",
  "drop_style",
] as const;

/**
 * How well every text reads in `scheme`, with each opacity on its way: the contrast of its
 * ink at rest, and under each fill an overlay of it or of an ancestor lays down. GPUI
 * multiplies an ancestor's opacity into each colour below it.
 */
function readings(batches: Batch[], scheme: "light" | "dark") {
  const { kinds, colors, firstRaw, chainTo } = tree(batches, scheme);
  const declared = new Map<number, NonNullable<Props["style"]>>();
  const overlays = new Map<string, NonNullable<Props["style"]>>();
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op !== "create") continue;
      const props: Pick<Props, "style" | (typeof OVERLAYS)[number]> =
        op.kind.view ?? op.kind.text ?? {};
      if (props.style) declared.set(op.id, props.style);
      for (const name of OVERLAYS) {
        const style = props[name];
        // A named fill is AppKit's own for the look, and turns with the appearance.
        if (style && typeof style.background !== "string")
          overlays.set(`${op.id} ${name}`, style);
      }
    }
  const found = new Map<string, number>();
  for (const [node, kind] of kinds) {
    if (kind !== "text") continue;
    const chain = chainTo(node);
    const read = (overlay?: { node: number; name: string }) => {
      let opacity = 1;
      let below: Rgba = NATIVE[scheme].window;
      let ink: Rgba = NATIVE[scheme].label;
      for (const at of chain) {
        const laid =
          overlay?.node === at
            ? overlays.get(`${at} ${overlay.name}`)
            : undefined;
        const own = declared.get(at);
        opacity *= laid?.opacity ?? own?.opacity ?? 1;
        const fill = laid?.background ?? own?.background;
        if (fill) below = over(faded(drawnColor(fill, scheme), opacity), below);
        const color = laid?.color
          ? drawnColor(laid.color, scheme)
          : colors.get(at);
        if (color && kinds.get(at) === "text") ink = color;
      }
      return contrast(over(faded(ink, opacity), below), below);
    };
    const name = `${node} ${firstRaw.get(node) ?? ""}`;
    found.set(name, read());
    for (const at of chain)
      for (const overlay of OVERLAYS)
        if (overlays.has(`${at} ${overlay}`))
          found.set(
            `${name} under ${overlay} of ${at}`,
            read({ node: at, name: overlay }),
          );
  }
  return found;
}

/** `color` with `opacity` multiplied into its alpha. */
function faded(color: Rgba, opacity: number): Rgba {
  return [color[0], color[1], color[2], color[3] * opacity];
}

test("no text reads worse in Dark than 3:1 and than in Light, faded, hovered or pressed", () => {
  const light = readings(mounts.light, "light");
  const dark = readings(mounts.dark, "dark");
  const worse = [...dark].filter(
    ([name, ratio]) => ratio < Math.min(3, light.get(name) ?? 3),
  );
  expect(worse).toEqual([]);
});

test("a border that cannot be seen at rest in Light cannot in Dark", () => {
  const seen = (scheme: "light" | "dark") => {
    const { parents, surface } = tree(mounts[scheme], scheme);
    const found = new Set<number>();
    for (const batch of mounts[scheme])
      for (const op of batch.ops) {
        if (op.op !== "create") continue;
        const color = op.kind.view?.style?.border_color;
        // A named colour turns with the appearance.
        if (!color || typeof color === "string") continue;
        const below = surface(
          parents.get(op.id) ?? op.id,
          NATIVE[scheme].window,
        );
        if (contrast(over(drawnColor(color, scheme), below), below) > 1.05)
          found.add(op.id);
      }
    return found;
  };
  const light = seen("light");
  expect([...seen("dark")].filter((node) => !light.has(node))).toEqual([]);
});

test("a live flip to Dark leaves no row or card on its Light ink or fill", () => {
  // Rows built once and reused across renders (list rows, the hover rows) must not
  // keep a Light sheet the card has left.
  const flipped = mount("light", "dark");
  expect(flipped.length).toBeGreaterThan(1);
  expect(cardSurfaces(flipped, "dark")).toEqual(
    cardSurfaces(mounts.dark, "dark"),
  );
  expect(illegible(flipped, "dark")).toEqual(illegible(mounts.dark, "dark"));
});

/**
 * The open Picker's and View menu's popover panels as painted, every chevron's ink
 * against its face, and each menu row's resting ink against its highlight fill.
 */
function openLayers(batches: Batch[], scheme: "light" | "dark") {
  const { parents, kinds, colors, firstRaw, surface } = tree(batches, scheme);
  const native = NATIVE[scheme];
  const panels: Rgba[] = [];
  const chevrons: string[] = [];
  const highlights: string[] = [];
  for (const batch of batches)
    for (const op of batch.ops) {
      if (op.op !== "create" || !kinds.has(op.id)) continue;
      const view = op.kind.view;
      if (view?.layer && "popover" in view.layer && view.accessibility?.label)
        panels.push(surface(op.id, native.window));
      if (view?.chevron) {
        const below = surface(op.id, native.window);
        if (
          contrast(over(drawnColor(view.chevron.color, scheme), below), below) <
          3
        )
          chevrons.push(`chevron ${op.id}`);
      }
      const role = view?.accessibility?.role ?? "";
      const fill = view?.focus_style?.background;
      if (!role.startsWith("menuitem") || !fill) continue;
      const lit = over(drawnColor(fill, scheme), surface(op.id, native.window));
      for (const [node, kind] of kinds) {
        if (kind !== "text" || kinds.get(parents.get(node) ?? -1) === "text")
          continue;
        let at = parents.get(node);
        while (at !== undefined && at !== op.id) at = parents.get(at);
        if (at === undefined) continue;
        const ink = over(colors.get(node) ?? native.label, lit);
        if (contrast(ink, lit) < 3)
          highlights.push(`highlighted ${firstRaw.get(node) ?? node}`);
      }
    }
  return { panels, chevrons, highlights };
}

test("open Picker and Menu layers follow the appearance and read on every fill", () => {
  // The gallery's colour Picker and View menu (a checked item, radio items, a
  // separator), opened by a native press.
  const presses = ["Menu companion colour", "View"] as const;
  const opened = {
    light: mount("light", undefined, presses),
    dark: mount("dark", undefined, presses),
  };
  for (const [scheme, panel] of [
    ["light", [255, 255, 255, 255]],
    // A real NSMenu's Dark panel over the 30 window on macOS 27.2 (POPUP-DARK).
    ["dark", [55, 55, 55, 255]],
  ] as const) {
    const layers = openLayers(opened[scheme], scheme);
    expect([scheme, layers.panels]).toEqual([scheme, [panel, panel]]);
    expect([scheme, layers.chevrons]).toEqual([scheme, []]);
    expect([scheme, layers.highlights]).toEqual([scheme, []]);
  }
  // The rows are mounted, so the text audit covers the panels' text and marks.
  for (const title of ["Green", "Red (unavailable)", "Show sidebar", "✓"])
    expect(JSON.stringify(opened.dark)).toContain(JSON.stringify(title));
  const remaining = illegible(opened.light, "light");
  const added = illegible(opened.dark, "dark").filter((entry) => {
    const index = remaining.indexOf(entry);
    if (index < 0) return true;
    remaining.splice(index, 1);
    return false;
  });
  expect(added).toEqual([]);
  // The Picker's face in Dark is NSPopUpButton's: white at 20/255 over the card.
  const face = tree(opened.dark, "dark").surface(
    (() => {
      for (const batch of opened.dark)
        for (const op of batch.ops)
          if (
            op.op === "create" &&
            op.kind.view?.accessibility?.label === "Menu companion colour"
          )
            return op.id;
      throw new Error("No Picker");
    })(),
    NATIVE.dark.window,
  );
  expect(face.map(Math.round)).toEqual([57, 57, 57, 255]);
});

/** The created node `match` picks, by its create op; throws when there is none. */
function createdNode(
  batches: Batch[],
  match: (op: Extract<Batch["ops"][number], { op: "create" }>) => boolean,
): Extract<Batch["ops"][number], { op: "create" }> {
  for (const batch of batches)
    for (const op of batch.ops) if (op.op === "create" && match(op)) return op;
  throw new Error("No such node");
}

test("the open Popover and a dialog take AppKit's panel fills and their fields read as fields", () => {
  // Card 31's popover form and card 18's menu dialog, opened by native presses.
  const presses = ["Rename…", "Open menu dialog"] as const;
  const opened = {
    light: mount("light", undefined, presses),
    dark: mount("dark", undefined, presses),
  };
  for (const [scheme, look] of [
    // Light is unchanged: white panels and the gallery's own warm field.
    [
      "light",
      {
        popover: [255, 255, 255, 255],
        dialog: [255, 255, 255, 255],
        field: [255, 253, 248, 255],
        border: [201, 194, 178, 255],
      },
    ],
    // A real NSPopover's Dark panel over the 30 window on macOS 27.2 (POPUP-DARK: 55); DARK-POLISH
    // offscreen probes: an NSPanel's content fill (30), NSTextField's opaque 30 bezel
    // fill and its line on the 40 card (47).
    [
      "dark",
      {
        popover: [55, 55, 55, 255],
        dialog: [30, 30, 30, 255],
        field: [30, 30, 30, 255],
        border: [47, 47, 47, 255],
      },
    ],
  ] as const) {
    const batches = opened[scheme];
    const { parents, kinds, firstRaw, surface } = tree(batches, scheme);
    const window = NATIVE[scheme].window;
    const popover = createdNode(
      batches,
      (op) =>
        op.kind.view?.layer !== undefined &&
        op.kind.view.accessibility?.label === "Rename",
    );
    const field = createdNode(
      batches,
      (op) => op.kind.text_input?.accessibility?.label === "Name",
    );
    // The form's field sits inside the popover layer.
    let at: number | undefined = field.id;
    while (at !== undefined && at !== popover.id) at = parents.get(at);
    expect(at).toBe(popover.id);
    const heading = [...kinds].find(
      ([node, kind]) =>
        kind === "text" && firstRaw.get(node) === "Menu inside a dialog",
    )?.[0];
    const dialog = heading === undefined ? undefined : parents.get(heading);
    if (dialog === undefined) throw new Error("No dialog panel");
    expect([scheme, surface(popover.id, window)]).toEqual([
      scheme,
      look.popover,
    ]);
    expect([scheme, surface(dialog, window)]).toEqual([scheme, look.dialog]);
    expect([scheme, surface(field.id, window)]).toEqual([scheme, look.field]);
    const line = field.kind.text_input?.style?.border_color;
    expect([scheme, line && drawnColor(line, scheme)]).toEqual([
      scheme,
      look.border,
    ]);
  }
  // C7-3: in Dark the field's fill differs from the popover panel it sits on, as an
  // NSTextField's does inside an NSPopover.
  const dark = tree(opened.dark, "dark");
  const name = createdNode(
    opened.dark,
    (op) => op.kind.text_input?.accessibility?.label === "Name",
  ).id;
  expect(dark.surface(name, NATIVE.dark.window)).not.toEqual(
    dark.surface(dark.parents.get(name) ?? -1, NATIVE.dark.window),
  );
  // Every Dark field with the gallery's 47 border paints NSTextField's opaque 30 fill
  // inside it, so no field is an unfilled outline on the 40 card.
  const bordered: string[] = [];
  for (const batch of opened.dark)
    for (const op of batch.ops) {
      if (op.op !== "create" || op.kind.text_input === undefined) continue;
      const border = op.kind.text_input.style?.border_color;
      if (JSON.stringify(border) !== "[47,47,47,255]") continue;
      const label = op.kind.text_input.accessibility?.label ?? String(op.id);
      bordered.push(label);
      expect([label, dark.surface(op.id, NATIVE.dark.window)]).toEqual([
        label,
        [30, 30, 30, 255],
      ]);
    }
  expect(bordered).toEqual(expect.arrayContaining(["Name", "Minutes field"]));
  // Card 35's SearchField bezel: NSSearchField's opaque 30 fill and 49 line in Dark,
  // 255 and 235 in Light.
  for (const [scheme, fill, line] of [
    ["light", [255, 255, 255, 255], [235, 235, 235, 255]],
    ["dark", [30, 30, 30, 255], [49, 49, 49, 255]],
  ] as const) {
    const batches = opened[scheme];
    const { parents, surface } = tree(batches, scheme);
    const search = createdNode(
      batches,
      (op) => op.kind.text_input?.accessibility?.label === "Search names",
    );
    const bezel = parents.get(search.id);
    if (bezel === undefined) throw new Error("No search bezel");
    expect([scheme, surface(bezel, NATIVE[scheme].window)]).toEqual([
      scheme,
      fill,
    ]);
    const drawn = createdNode(batches, (op) => op.id === bezel).kind.view?.style
      ?.border_color;
    expect([scheme, drawn && drawnColor(drawn, scheme)]).toEqual([
      scheme,
      line,
    ]);
  }
  // Every text and field in the open layers reads at least 3:1; Dark adds no miss.
  const remaining = illegible(opened.light, "light");
  const added = illegible(opened.dark, "dark").filter((entry) => {
    const index = remaining.indexOf(entry);
    if (index < 0) return true;
    remaining.splice(index, 1);
    return false;
  });
  expect(added).toEqual([]);
  for (const text of ["Name", "Menu inside a dialog"])
    expect(JSON.stringify(opened.dark)).toContain(JSON.stringify(text));
});

test("card 10's tile labels read at 4.5:1 on their own tiles in both appearances", () => {
  // desk-14: white labels on the pale tiles were hard to read. The tiles keep their
  // fills (the clipped stripes reuse them); black reads on tiles 1–8, white on 9–12.
  const black = [0, 0, 0, 255] as const;
  const white = [255, 255, 255, 255] as const;
  for (const scheme of ["light", "dark"] as const) {
    const { kinds, colors, firstRaw, surface } = tree(mounts[scheme], scheme);
    const labels = [...kinds]
      .filter(
        ([node, kind]) =>
          kind === "text" && /^tile \d+$/.test(firstRaw.get(node) ?? ""),
      )
      .map(([node]) => {
        const ink = colors.get(node) ?? NATIVE[scheme].label;
        const below = surface(node, NATIVE[scheme].window);
        return {
          label: firstRaw.get(node),
          ink,
          readable: contrast(over(ink, below), below) >= 4.5,
        };
      });
    expect([scheme, labels]).toEqual([
      scheme,
      Array.from({ length: 12 }, (_, index) => ({
        label: `tile ${index + 1}`,
        ink: index < 8 ? black : white,
        readable: true,
      })),
    ]);
  }
});

test("card 27's square is seen on its card in both appearances", () => {
  // desk-23: in Dark its fill was all but the card's.
  for (const scheme of ["light", "dark"] as const) {
    const [batch] = mounts[scheme];
    const card = cardSubtree(batch, "27 · Host APIs");
    const { parents, surface } = tree(mounts[scheme], scheme);
    const squares = opsOf(batch, "create").filter(({ id, kind }) => {
      const width = kind.view?.style?.width;
      return card.has(id) && typeof width === "object" && width.points === 18;
    });
    expect(squares).toHaveLength(1);
    for (const { id } of squares) {
      const { window } = NATIVE[scheme];
      const below = surface(parents.get(id) ?? id, window);
      expect(contrast(surface(id, window), below)).toBeGreaterThan(1.25);
    }
  }
});
