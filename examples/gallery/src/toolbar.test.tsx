import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "../../../packages/tansy/src/host.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  type Op,
  PROTOCOL_VERSION,
  type Props,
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
  minify: true,
  define: hostDefines(true),
  plugins: hostPlugins(),
});
const script = compiled.outputFiles[0]?.text ?? "";
if (!script) throw new Error("Missing gallery bundle");

type Titlebar = EnvironmentSnapshot["titlebar"];

const STANDARD: Titlebar = { style: "standard", height: 0, leading: 0 };
/** `--titlebar transparent` beside standard-size traffic lights. */
const TRANSPARENT: Titlebar = { style: "transparent", height: 52, leading: 78 };

/** The production gallery in a bare realm with a live environment listener. */
function realm(titlebar: Titlebar) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let clock = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let snapshot: EnvironmentSnapshot = {
    root: 0,
    revision: 0,
    color_scheme: null,
    titlebar,
    locale: enUSLocale,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
  };
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
      getEnvironment: () => snapshot,
      listenEnvironment(callback) {
        listener = callback;
      },
      startup: { environment: snapshot, version: PROTOCOL_VERSION, roots: [0] },
      acknowledge() {},
      caught(error) {
        errors.push([error]);
      },
      commit(batch) {
        batchSchema.parse(batch);
        batches.push(JSON.parse(JSON.stringify(batch)));
      },
      listen(handlers) {
        receivers = handlers;
      },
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
    console: {
      log() {},
      info() {},
      warn() {},
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    performance: { now: () => (clock += 1_000) },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
  };
  globals.globalThis = globals;
  runInContext(script, createContext(globals));
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  drain();
  return {
    batches,
    errors,
    press(node: number) {
      receivers?.event({ node, kind: "press", priority: "discrete" });
      drain();
    },
    titlebar(next: Titlebar) {
      snapshot = {
        ...snapshot,
        titlebar: next,
        revision: snapshot.revision + 1,
      };
      listener?.(snapshot);
      drain();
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

/** The raw text inside the Text node `id`. */
function textOf(runtime: Runtime, id: number): string | undefined {
  const [child] = shape(runtime).children.get(id) ?? [];
  return creates(runtime).find((op) => op.id === child)?.kind.raw;
}

test("the toolbar is the root's first child, above the card scroller", () => {
  const runtime = realm(STANDARD);
  const bar = toolbar(runtime);
  const [first, hairline, page, ...rest] = shape(runtime).children.get(0) ?? [];
  expect(first).toBe(bar.id);
  expect(bar.nodes.get(hairline ?? -1)?.style).toMatchObject({
    height: { points: 1 },
  });
  expect(bar.nodes.get(page ?? -1)?.style).toMatchObject({ grow: 1 });
  expect(rest).toEqual([]);
  expect(raw(runtime, "Tansy gallery")).toBeGreaterThan(0);
  expect(runtime.errors).toEqual([]);
});

test("the specimen publishes one horizontal toolbar with its items in order", () => {
  const runtime = realm(STANDARD);
  const bar = toolbar(runtime);
  expect(bar.props).toMatchObject({
    window_drag: true,
    accessibility: { role: "toolbar", label: "Gallery toolbar" },
    focus_group: { orientation: "horizontal", wrap: false },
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
  expect(bar.nodes.get(spacer ?? -1)).toEqual({ style: { grow: 1 } });
  expect(
    items.map((id) => {
      const declared = bar.nodes.get(id);
      return {
        role: declared?.accessibility?.role,
        label: declared?.accessibility?.label,
        state: declared?.accessibility?.state,
        press: declared?.press ?? false,
        focusable: declared?.focusable ?? false,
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
    },
    {
      role: "button",
      label: "Pin the gallery toolbar",
      state: { checked: false },
      press: true,
      focusable: true,
    },
    {
      role: "button",
      label: "Share gallery",
      state: { disabled: true },
      press: false,
      focusable: false,
    },
  ]);
  expect(runtime.errors).toEqual([]);
});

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
  expect(layout(STANDARD)).toEqual({
    bar: { min_height: { points: 40 }, padding: [0, 8, 0, 8] },
    item: { points: 24 },
  });
  expect(layout(TRANSPARENT)).toEqual({
    bar: { min_height: { points: 52 }, padding: [0, 8, 0, 78] },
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
            min_height: { points: 52 },
            padding: [0, 8, 0, 8],
          }),
        },
      },
    },
  ]);
  expect(runtime.errors).toEqual([]);
});
