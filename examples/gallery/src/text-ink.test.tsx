import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { ServiceHost } from "../../../packages/tansy/src/host.js";
import {
  type Batch,
  PROTOCOL_VERSION,
} from "../../../packages/tansy/src/protocol.js";
import { batchSchema } from "../../../packages/tansy/src/protocol.schema.js";
import { enUSLocale } from "../../../packages/tansy/src/locale.test-helper.js";

const compiled = await build({
  entryPoints: [new URL("./index.tsx", import.meta.url).pathname],
  bundle: true,
  write: false,
  format: "iife",
  platform: "neutral",
  target: "es2023",
  jsx: "automatic",
  define: hostDefines(true),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing gallery bundle");

/**
 * The production gallery's mount batches in a bare realm with `scheme`, then, with
 * `flip`, the batches of a live appearance change to it.
 */
function mount(scheme: "light" | "dark", flip?: "light" | "dark"): Batch[] {
  const batches: Batch[] = [];
  let environmentListener:
    | ((snapshot: ServiceHost["startup"]["environment"]) => void)
    | undefined;
  const tasks = new Map<number, () => void>();
  let timer = 0;
  const host: Pick<
    ServiceHost,
    | keyof import("../../../packages/tansy/src/host.js").Host
    | "getEnvironment"
    | "listenEnvironment"
  > = {
    startup: {
      environment: {
        root: 0,
        revision: 0,
        color_scheme: scheme,
        titlebar: { style: "standard", height: 0, leading: 0 },
        locale: enUSLocale,
        window: { width: 800, height: 600, scale: 1, font_scale: 1 },
      },
      version: PROTOCOL_VERSION,
      roots: [0],
    },
    getEnvironment: () => host.startup.environment,
    listenEnvironment(listener) {
      environmentListener = listener;
    },
    acknowledge() {},
    caught(error) {
      throw error;
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen() {},
  };
  const schedule = (callback: () => void) => {
    tasks.set(++timer, callback);
    return timer;
  };
  const cancel = (id: number) => tasks.delete(id);
  const globals: Record<string, unknown> = {
    ...runInNewContext(
      "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
    ),
    __tansy: host,
    console: { log() {}, info() {}, warn() {}, debug() {}, error() {} },
    performance: { now: () => 0 },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  const settle = () => {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  };
  runInContext(script, createContext(globals));
  settle();
  if (flip !== undefined) {
    if (!environmentListener) throw new Error("Gallery never listened");
    const flipped = {
      ...host.startup.environment,
      revision: 1,
      color_scheme: flip,
    };
    host.startup.environment = flipped;
    environmentListener(flipped);
    settle();
  }
  return batches;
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

/** The mounted tree with each node's style colours and first raw text. */
function tree(batches: Batch[]) {
  const parents = new Map<number, number>();
  const kinds = new Map<number, string>();
  const backgrounds = new Map<number, Rgba>();
  const colors = new Map<number, Rgba>();
  const raws = new Map<number, string>();
  const removed = new Set<number>();
  const restyle = (id: number, style: { background?: Rgba; color?: Rgba }) => {
    if (style.background) backgrounds.set(id, style.background);
    else backgrounds.delete(id);
    if (style.color) colors.set(id, style.color);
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
      if (op.op === "text") raws.set(op.id, op.text);
      if (op.op !== "create") continue;
      if (op.kind.raw !== undefined) {
        raws.set(op.id, op.kind.raw);
        continue;
      }
      const [kind, value] = Object.entries(op.kind)[0] ?? [];
      if (kind === undefined) continue;
      kinds.set(op.id, kind);
      const style: { background?: Rgba; color?: Rgba } | undefined =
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
  /** What `node` paints over: the window, then every ancestor fill, then its own. */
  const surface = (node: number, window: Rgba): Rgba => {
    const chain: number[] = [];
    for (
      let at = node as number | undefined;
      at !== undefined;
      at = parents.get(at)
    )
      chain.unshift(at);
    return chain.reduce((below, at) => {
      const fill = backgrounds.get(at);
      return fill ? over(fill, below) : below;
    }, window);
  };
  return { parents, kinds, colors, firstRaw, surface };
}

/**
 * Each Text that starts a colour chain (its parent is not a Text), each nested span
 * that declares its own colour, and each TextInput, whose ink (explicit, or the
 * native label ink) reads below 3:1 against what it paints over. DateCalendar's
 * today digit is left out: the package draws NSDatePicker's measured accent on its
 * own box, and which digit it is depends on the clock.
 */
function illegible(batches: Batch[], scheme: "light" | "dark"): string[] {
  const { parents, kinds, colors, firstRaw, surface } = tree(batches);
  const native = NATIVE[scheme];
  const found: string[] = [];
  for (const [node, kind] of kinds) {
    if (kind !== "text" && kind !== "text_input") continue;
    const parent = parents.get(node);
    const nested =
      kind === "text" && parent !== undefined && kinds.get(parent) === "text";
    const declared = colors.get(node);
    if (nested && declared === undefined) continue;
    if (declared?.join() === CALENDAR_TODAY[scheme].join()) continue;
    const below = surface(node, native.window);
    const ink = over(declared ?? native.label, below);
    if (contrast(ink, below) < 3)
      found.push(`${kind} ${firstRaw.get(node) ?? node}`);
  }
  return found;
}

/** DateCalendar's accent ink of each appearance (`date-calendar.ts`). */
const CALENDAR_TODAY = {
  light: [41, 98, 217, 255],
  dark: [36, 88, 202, 255],
} as const satisfies Record<string, Rgba>;

/** Every numbered card's fill as painted, keyed by its title. */
function cardSurfaces(
  batches: Batch[],
  scheme: "light" | "dark",
): Map<string, Rgba> {
  const { parents, kinds, firstRaw, surface } = tree(batches);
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
