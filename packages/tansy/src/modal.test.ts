import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "./host.js";
import { createHostConfig } from "./host-config.js";
import { createEmitter } from "./op-emitter.js";
import {
  type Batch,
  type Event,
  type Layer,
  type Op,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import type { RootNode } from "./shadow-tree.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive. Native does not post
// layer events yet (M2/M6), so the tests post them directly.
const source = `import React, {Activity} from 'react';
import {createRoot, Modal, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const modal = ({key, ...props}) => h(Modal, {key, ...props}, h(View, null, h(Text, null, key)));
globalThis.api = {
  page(modals, options = {}) {
    root.render(h(View, null, h(Text, null, 'page'), h(Activity, {mode: options.activity ?? 'visible'}, modals.map(modal))));
  },
  bare(element) { root.render(element) },
  wireLayer(layer) { root.render(h("Layer", {layer})) },
  layerIn(type) { root.render(h(type, null, h('Layer', {layer: {modal: {}}}))) },
  viewLayer(layer) { root.render(h('View', layer ? {layer: {modal: {}}} : null)) },
  unmount() { root.unmount() },
};`;

async function compile(production: boolean, contents: string) {
  const compiled = await build({
    stdin: {
      contents,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    minify: production,
    define: hostDefines(production),
    plugins: hostPlugins(),
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const script = await compile(false, source);

/** One modal, as `api.page` renders it; callbacks are host functions. */
interface Spec {
  key: string;
  visible?: boolean;
  transparent?: boolean;
  animationType?: "none" | "fade" | "slide";
  accessibilityRole?: "dialog" | "alertdialog";
  accessibilityLabel?: string;
  "aria-label"?: string;
  onRequestClose?: () => void;
  onShow?: () => void;
  onDismiss?: () => void;
}
interface Api {
  wireLayer(layer: Layer): void;
  page(modals: Spec[], options?: { activity?: "visible" | "hidden" }): void;
  layerIn(type: string): void;
  viewLayer(layer: boolean): void;
  unmount(): void;
}

function realm(code = script, scheme: "light" | "dark" | null = null) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  // Modal reads the appearance, which a version 3 host serves.
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
      startup: {
        environment: {
          root: 0,
          revision: 0,
          color_scheme: scheme,
          titlebar: { style: "standard" as const, height: 0, leading: 0 },
          locale: enUSLocale,
          window: { width: 800, height: 600, scale: 1, font_scale: 1 },
        },
        version: PROTOCOL_VERSION,
        roots: [0],
      },
      acknowledge() {},
      caught() {},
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
      warn(...args: unknown[]) {
        warnings.push(args);
      },
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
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
  runInContext(code, createContext(globals));
  const api = globals.api as Api;
  /** Runs every queued task: one render becomes at most one committed batch. */
  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      entry[1]();
    }
  }
  return {
    batches,
    errors,
    warnings,
    page(modals: Spec[], options?: { activity?: "visible" | "hidden" }) {
      api.page(modals, options);
      drain();
    },
    layerIn(type: string) {
      api.layerIn(type);
      drain();
    },
    wireLayer(layer: Layer) {
      api.wireLayer(layer);
      drain();
    },
    viewLayer(layer: boolean) {
      api.viewLayer(layer);
      drain();
    },
    unmount() {
      api.unmount();
      drain();
    },
    post(node: number, kind: "request_close" | "show" | "dismiss") {
      const event: Event = { node, kind, priority: "discrete" };
      receivers?.event(event);
      drain();
    },
  };
}

/** Created layer Views of `batch`, in creation order, with their props. */
function layers(batch: Batch | undefined) {
  const found: { id: number; props: Props }[] = [];
  for (const op of batch?.ops ?? [])
    if (op.op === "create" && "view" in op.kind && op.kind.view.layer)
      found.push({ id: op.id, props: op.kind.view });
  return found;
}

function onlyLayer(batch: Batch | undefined) {
  const [layer, ...rest] = layers(batch);
  if (!layer || rest.length) throw new Error("expected exactly one layer");
  return layer;
}

/** Ops that attach `child` anywhere. */
function attachments(batch: Batch | undefined, child: number): Op[] {
  return (batch?.ops ?? []).filter(
    (op) => (op.op === "append" || op.op === "insert") && op.child === child,
  );
}

const WHITE = [255, 255, 255, 255];
const closedPatch = (id: number, animation = "none") => ({
  op: "patch",
  id,
  props: { layer: { set: { modal: { animation, open: false } } } },
});

test("opening sends one batch that creates the layer and appends it to the root", () => {
  const runtime = realm();
  runtime.page([{ key: "a", visible: false, accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(1);
  expect(layers(runtime.batches[0])).toEqual([]);
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(2);
  const opening = runtime.batches[1];
  const layer = onlyLayer(opening);
  expect(layer.props).toEqual({
    style: { background: WHITE },
    accessibility: { role: "dialog", label: "A" },
    layer: { modal: { animation: "none", open: true } },
  });
  // The Modal sits inside a View, yet its layer attaches to the root container.
  expect(attachments(opening, layer.id)).toEqual([
    { op: "append", parent: 0, child: layer.id },
  ]);
  // The content is created and attached in the same batch.
  const ops = opening?.ops ?? [];
  expect(ops.filter((op) => op.op === "create")).toHaveLength(4);
  expect(ops.at(-1)).toEqual({ op: "append", parent: 0, child: layer.id });
  expect(runtime.errors).toEqual([]);
});

// v51: the modal's own Text sends no colour, so native draws it in the system label
// colour, near-white in Dark; the opaque fill is the window colour of the appearance.
test.each(["light", "dark", null] as const)(
  "the opaque fill follows the %s appearance and content text sends no colour",
  (scheme) => {
    const runtime = realm(script, scheme);
    runtime.page([{ key: "a", accessibilityLabel: "A" }]);
    const opening = runtime.batches[0];
    expect(onlyLayer(opening).props.style).toEqual({
      background: scheme === "dark" ? [30, 30, 30, 255] : WHITE,
    });
    const texts = (opening?.ops ?? []).flatMap((op) =>
      op.op === "create" && op.kind.text !== undefined ? [op.kind.text] : [],
    );
    expect(texts.length).toBeGreaterThan(0);
    for (const text of texts) expect(text.style?.color).toBeUndefined();
    const transparent = realm(script, scheme);
    transparent.page([
      { key: "a", transparent: true, accessibilityLabel: "A" },
    ]);
    expect(onlyLayer(transparent.batches[0]).props.style).toBeUndefined();
  },
);

test("a modal open on the first render joins the application's first batch", () => {
  const runtime = realm();
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(1);
  const layer = onlyLayer(runtime.batches[0]);
  expect(attachments(runtime.batches[0], layer.id)).toEqual([
    { op: "append", parent: 0, child: layer.id },
  ]);
});

test("stacked modals append to the root in open order, not tree order", () => {
  const runtime = realm();
  const a = { key: "a", accessibilityLabel: "A" };
  const b = { key: "b", accessibilityLabel: "B" };
  runtime.page([
    { ...a, visible: false },
    { ...b, visible: true },
  ]);
  const second = onlyLayer(runtime.batches[0]);
  runtime.page([a, b]);
  const first = onlyLayer(runtime.batches[1]);
  expect(attachments(runtime.batches[0], second.id)).toEqual([
    { op: "append", parent: 0, child: second.id },
  ]);
  expect(attachments(runtime.batches[1], first.id)).toEqual([
    { op: "append", parent: 0, child: first.id },
  ]);
  expect(first.props.accessibility).toEqual({ role: "dialog", label: "A" });
  expect(second.props.accessibility).toEqual({ role: "dialog", label: "B" });
});

test("modals opened in one commit stack in tree order", () => {
  const runtime = realm();
  runtime.page([
    { key: "a", accessibilityLabel: "A" },
    { key: "b", accessibilityLabel: "B" },
  ]);
  expect(runtime.batches).toHaveLength(1);
  const [a, b] = layers(runtime.batches[0]);
  if (!a || !b) throw new Error("expected two layers");
  const ops = runtime.batches[0]?.ops ?? [];
  const position = (child: number) =>
    ops.findIndex(
      (op) => op.op === "append" && op.parent === 0 && op.child === child,
    );
  expect(position(a.id)).toBeGreaterThan(-1);
  expect(position(b.id)).toBeGreaterThan(position(a.id));
});

test("closing patches open false and keeps the layer mounted", () => {
  const runtime = realm();
  const spec = { key: "a", animationType: "fade" as const };
  runtime.page([spec]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ ...spec, visible: false }]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([closedPatch(layer.id, "fade")]);
  runtime.page([{ ...spec, visible: false }]);
  expect(runtime.batches).toHaveLength(2);
});

test("dismiss removes the layer before calling onDismiss", () => {
  const runtime = realm();
  const seen: unknown[] = [];
  const spec = {
    key: "a",
    onDismiss: () => seen.push(runtime.batches.at(-1)?.ops),
  };
  runtime.page([spec]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ ...spec, visible: false }]);
  expect(seen).toEqual([]);
  runtime.post(layer.id, "dismiss");
  const removal = [
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ];
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual(removal);
  // onDismiss ran once, after the removal batch had been sent.
  expect(seen).toEqual([removal]);
  runtime.post(layer.id, "dismiss");
  expect(seen).toHaveLength(1);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("reopening before dismiss patches open true without a remount", () => {
  const runtime = realm();
  const dismissed: string[] = [];
  const spec = { key: "a", onDismiss: () => dismissed.push("a") };
  runtime.page([spec]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ ...spec, visible: false }]);
  runtime.page([spec]);
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: { layer: { set: { modal: { animation: "none", open: true } } } },
    },
  ]);
  // A dismiss posted before native applied the reopen is stale.
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches).toHaveLength(3);
  expect(dismissed).toEqual([]);
});

test("dismiss still removes a layer hidden by Activity", () => {
  const runtime = realm();
  runtime.page([{ key: "a" }]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ key: "a", visible: false }], { activity: "hidden" });
  const hidden = runtime.batches.flatMap((batch) => batch.ops);
  expect(hidden).toContainEqual({
    op: "patch",
    id: layer.id,
    props: { hidden: { set: true } },
  });
  expect(hidden).toContainEqual(closedPatch(layer.id));
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "destroy",
    id: layer.id,
  });
});

test("request_close and show call their callbacks", () => {
  const runtime = realm();
  const calls: string[] = [];
  runtime.page([
    {
      key: "a",
      onRequestClose: () => calls.push("close"),
      onShow: () => calls.push("show"),
      onDismiss: () => calls.push("dismiss"),
    },
  ]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.post(layer.id, "show");
  runtime.post(layer.id, "request_close");
  expect(calls).toEqual(["show", "close"]);
  // An open layer ignores dismiss, and a callback-free modal ignores the others.
  runtime.post(layer.id, "dismiss");
  expect(calls).toEqual(["show", "close"]);
  runtime.page([{ key: "a" }]);
  runtime.post(layer.id, "show");
  runtime.post(layer.id, "request_close");
  expect(calls).toEqual(["show", "close"]);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("re-rendering with equal props sends nothing", () => {
  const runtime = realm();
  const spec = {
    key: "a",
    animationType: "slide" as const,
    accessibilityLabel: "A",
  };
  runtime.page([{ ...spec, onRequestClose: () => {} }]);
  runtime.page([{ ...spec, onRequestClose: () => {}, onShow: () => {} }]);
  expect(runtime.batches).toHaveLength(1);
});

test("changed declarations patch only what changed", () => {
  const runtime = realm();
  runtime.page([{ key: "a" }]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ key: "a", animationType: "slide" }]);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: { layer: { set: { modal: { animation: "slide", open: true } } } },
    },
  ]);
  runtime.page([{ key: "a", animationType: "slide", transparent: true }]);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: layer.id, props: { style: "reset" } },
  ]);
  runtime.page([
    {
      key: "a",
      animationType: "slide",
      transparent: true,
      accessibilityRole: "alertdialog",
      accessibilityLabel: "ignored",
      "aria-label": "Delete",
    },
  ]);
  expect(runtime.batches[3]?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: {
        accessibility: { set: { role: "alertdialog", label: "Delete" } },
      },
    },
  ]);
});

test("a transparent modal has no background", () => {
  const runtime = realm();
  runtime.page([{ key: "a", transparent: true, accessibilityLabel: "A" }]);
  expect(onlyLayer(runtime.batches[0]).props).toEqual({
    accessibility: { role: "dialog", label: "A" },
    layer: { modal: { animation: "none", open: true } },
  });
});

test("unmounting a visible modal destroys its layer without onDismiss", () => {
  const runtime = realm();
  const dismissed: string[] = [];
  runtime.page([{ key: "a", onDismiss: () => dismissed.push("a") }]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ]);
  expect(dismissed).toEqual([]);
  // Unmounting the whole root while a modal is closing behaves the same way.
  runtime.page([{ key: "b", onDismiss: () => dismissed.push("b") }]);
  const closing = onlyLayer(runtime.batches[2]);
  runtime.page([{ key: "b", visible: false }]);
  runtime.unmount();
  expect(runtime.batches.at(-1)?.ops).toContainEqual({
    op: "destroy",
    id: closing.id,
  });
  runtime.post(closing.id, "dismiss");
  expect(dismissed).toEqual([]);
});

test("a modal without a label warns once in development", () => {
  const runtime = realm();
  runtime.page([{ key: "a" }]);
  runtime.page([{ key: "a", animationType: "fade" }]);
  expect(runtime.warnings).toEqual([
    [
      "Modal: set accessibilityLabel so assistive technology can name the dialog",
    ],
  ]);
  const labelled = realm();
  labelled.page([{ key: "a", "aria-label": "A" }]);
  labelled.page([{ key: "b", accessibilityLabel: "B" }]);
  expect(labelled.warnings).toEqual([]);
});

test("the missing-label warning is stripped from production bundles", async () => {
  const production = await compile(true, source);
  expect(production).not.toContain("assistive technology can name");
  const runtime = realm(production);
  runtime.page([{ key: "a" }]);
  expect(runtime.warnings).toEqual([]);
  expect(layers(runtime.batches[0])).toHaveLength(1);
});

function hostConfig() {
  // Modal reads the appearance, which a version 3 host serves.
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
      getEnvironment: () => host.startup.environment,
      listenEnvironment() {},
      startup: {
        environment: {
          root: 0,
          revision: 0,
          color_scheme: null,
          titlebar: { style: "standard" as const, height: 0, leading: 0 },
          locale: enUSLocale,
          window: { width: 800, height: 600, scale: 1, font_scale: 1 },
        },
        version: PROTOCOL_VERSION,
        roots: [0],
      },
      acknowledge() {},
      caught() {},
      commit() {},
      listen() {},
    };
  const emitter = createEmitter(
    host,
    (error) => {
      throw error;
    },
    () => false,
  );
  return createHostConfig(emitter, { current: 0 });
}
const container: RootNode = { type: "Root", id: 0, first: null, last: null };

test("Layer outside the root host context throws TypeError", () => {
  const config = hostConfig();
  const props = { layer: { modal: {} } };
  for (const context of ["View", "Text", "Modal", "TextInput"])
    expect(() =>
      config.createInstance("Layer", props, container, context),
    ).toThrow(TypeError);
  expect(
    config.createInstance("Layer", props, container, "Root"),
  ).toMatchObject({ type: "View", props });
  expect(() => config.createInstance("Layer", {}, container, "Root")).toThrow(
    TypeError,
  );
  // No other host type may carry a layer.
  for (const type of ["View", "Text", "Image"])
    expect(() => config.createInstance(type, props, container, "Root")).toThrow(
      /cannot carry layer/,
    );
});

test("a Layer rendered under a View fails in JS before native sees it", () => {
  const runtime = realm();
  runtime.layerIn("View");
  expect(runtime.batches).toEqual([]);
  expect(String(runtime.errors[0]?.[1])).toMatch(
    /TypeError: Layer must be a direct child of a root/,
  );
});

test("an existing View cannot gain a layer", () => {
  const runtime = realm();
  runtime.viewLayer(false);
  expect(runtime.batches).toHaveLength(1);
  runtime.viewLayer(true);
  expect(runtime.batches.flatMap((batch) => batch.ops)).not.toContainEqual(
    expect.objectContaining({ op: "patch" }),
  );
  expect(String(runtime.errors[0]?.[1])).toMatch(
    /TypeError: View cannot carry layer/,
  );
});

test("modal content reports Modal, not Layer, in its errors", () => {
  const config = hostConfig();
  expect(config.getChildHostContext("Root", "Layer")).toBe("Modal");
  expect(() => config.createTextInstance("text", container, "Modal")).toThrow(
    /^Modal cannot contain raw text/,
  );
});

function scenario(
  name: string,
  run: (runtime: ReturnType<typeof realm>) => void,
) {
  test(`golden ${name}`, () => {
    const runtime = realm();
    run(runtime);
    const golden = { scenario: name, roots: [0], batches: runtime.batches };
    const path = new URL(
      `../../../fixtures/reconciler/${name}.json`,
      import.meta.url,
    );
    if (process.env.TANSY_UPDATE_GOLDENS === "1")
      writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
    expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
  });
}

scenario("modal-open", (runtime) => {
  runtime.page([{ key: "a", visible: false, accessibilityLabel: "A" }]);
  runtime.page([{ key: "a", animationType: "fade", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(2);
});

scenario("modal-close", (runtime) => {
  const spec = { key: "a", accessibilityLabel: "A" };
  runtime.page([spec]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ ...spec, visible: false }]);
  runtime.page([spec]);
  runtime.page([{ ...spec, visible: false }]);
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches).toHaveLength(5);
});

scenario("modal-stacked", (runtime) => {
  const a = { key: "a", accessibilityLabel: "A" };
  const b = { key: "b", transparent: true, accessibilityLabel: "B" };
  runtime.page([a, { ...b, visible: false }]);
  runtime.page([a, b]);
  const top = onlyLayer(runtime.batches[1]);
  runtime.page([a, { ...b, visible: false }]);
  runtime.post(top.id, "dismiss");
  runtime.page([]);
  expect(runtime.batches).toHaveLength(5);
});

test("popover host updates compare all fields and anchor values", () => {
  const base: Layer = { popover: { anchor: { node: 42 } } };
  const declarations: Layer[] = [
    { popover: { anchor: { node: 43 } } },
    { popover: { anchor: { point: [1, 2] } } },
    { popover: { anchor: { node: 42 }, side: "top" } },
    { popover: { anchor: { node: 42 }, align: "end" } },
    { popover: { anchor: { node: 42 }, offset: 4 } },
    { popover: { anchor: { node: 42 }, match_width: true } },
    { popover: { anchor: { node: 42 }, navigation: "menu" } },
    { modal: {} },
  ];
  const point: Layer = { popover: { anchor: { point: [1, 2] } } };
  const cases: { previous: Layer; next: Layer }[] = [
    ...declarations.map((next) => ({ previous: base, next })),
    { previous: point, next: { popover: { anchor: { point: [1, 3] } } } },
    { previous: point, next: { popover: { anchor: { point: [2, 2] } } } },
    { previous: point, next: base },
  ];
  for (const { previous, next } of cases) {
    const runtime = realm();
    runtime.wireLayer(previous);
    runtime.wireLayer(JSON.parse(JSON.stringify(previous)));
    expect(runtime.batches).toHaveLength(1);
    runtime.wireLayer(next);
    expect(runtime.batches).toHaveLength(2);
    expect(runtime.batches.at(-1)?.ops).toContainEqual(
      expect.objectContaining({
        op: "patch",
        props: expect.objectContaining({ layer: { set: next } }),
      }),
    );
    expect(runtime.errors).toEqual([]);
  }
});
