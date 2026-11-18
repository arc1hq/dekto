import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "./host.js";
import {
  type Batch,
  type Event,
  type Op,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

// The real reconciler and emitter run in a bare realm, as in renderer.test.ts, so
// these tests see exactly the batches native would receive; events are posted directly.
const source = `import React, {Activity} from 'react';
import {createRoot, Sheet, Text, View} from './src/index.ts';
const root = createRoot(0);
const h = React.createElement;
const sheet = ({key, ...props}) => h(Sheet, {key, ...props}, h(View, null, h(Text, null, key)));
globalThis.api = {
  page(sheets, options = {}) {
    root.render(h(View, null, h(Text, null, 'page'), h(Activity, {mode: options.activity ?? 'visible'}, sheets.map(sheet))));
  },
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

/** One sheet, as `api.page` renders it; callbacks are host functions. */
interface Spec {
  key: string;
  visible?: boolean;
  style?: import("./style.js").StyleInput<import("./style.js").ViewStyle>;
  accessibilityRole?: "dialog" | "alertdialog";
  accessibilityLabel?: string;
  "aria-label"?: string;
  onRequestClose?: () => void;
  onShow?: () => void;
  onDismiss?: () => void;
}
interface Api {
  page(sheets: Spec[], options?: { activity?: "visible" | "hidden" }): void;
  unmount(): void;
}

function realm(code = script, scheme: "light" | "dark" | null = null) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let environmentListener:
    | Parameters<ServiceHost["listenEnvironment"]>[0]
    | undefined;
  let snapshot: import("./protocol.js").EnvironmentSnapshot;
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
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
      getEnvironment() {
        return snapshot;
      },
      listenEnvironment(listener) {
        environmentListener = listener;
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
  snapshot = host.startup.environment;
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
    publish(scheme: "light" | "dark") {
      snapshot = {
        ...snapshot,
        revision: snapshot.revision + 1,
        color_scheme: scheme,
      };
      environmentListener?.(snapshot);
      drain();
    },
    errors,
    warnings,
    page(sheets: Spec[], options?: { activity?: "visible" | "hidden" }) {
      api.page(sheets, options);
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

const closedPatch = (id: number) => ({
  op: "patch",
  id,
  props: { layer: { set: { sheet: { open: false } } } },
});
test("a sheet open on the first render joins the application's first batch", () => {
  const runtime = realm();
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(1);
  const layer = onlyLayer(runtime.batches[0]);
  expect(attachments(runtime.batches[0], layer.id)).toEqual([
    { op: "append", parent: 0, child: layer.id },
  ]);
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
      props: { layer: { set: { sheet: { open: true } } } },
    },
  ]);
  // A dismiss posted before native applied the reopen is stale.
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches).toHaveLength(3);
  expect(dismissed).toEqual([]);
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
  // An open layer ignores dismiss, and a callback-free sheet ignores the others.
  runtime.post(layer.id, "dismiss");
  expect(calls).toEqual(["show", "close"]);
  runtime.page([{ key: "a" }]);
  runtime.post(layer.id, "show");
  runtime.post(layer.id, "request_close");
  expect(calls).toEqual(["show", "close"]);
  expect(runtime.batches).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("unmounting a visible sheet destroys its layer without onDismiss", () => {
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
  // Unmounting the whole root while a sheet is closing behaves the same way.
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

test("opening joins one batch with content and a root sheet layer", () => {
  const runtime = realm();
  runtime.page([{ key: "a", visible: false }]);
  expect(runtime.batches).toHaveLength(1);
  expect(layers(runtime.batches[0])).toEqual([]);
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(2);
  const layer = onlyLayer(runtime.batches[1]);
  expect(layer.props.layer).toEqual({ sheet: { open: true } });
  expect(attachments(runtime.batches[1], layer.id)).toEqual([
    { op: "append", parent: 0, child: layer.id },
  ]);
  expect(
    runtime.batches[1]?.ops.filter((op) => op.op === "create"),
  ).toHaveLength(4);
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("closing emits only open:false and waits for dismiss", () => {
  const runtime = realm();
  runtime.page([{ key: "a" }]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.page([{ key: "a", visible: false }]);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([closedPatch(layer.id)]);
  runtime.page([{ key: "a", visible: false }]);
  expect(runtime.batches).toHaveLength(2);
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "remove", parent: 0, child: layer.id },
    { op: "destroy", id: layer.id },
  ]);
});

test.each(["light", "dark", null] as const)(
  "default panel style follows %s appearance",
  (scheme) => {
    const runtime = realm(script, scheme);
    runtime.page([{ key: "a", accessibilityLabel: "A" }]);
    expect(onlyLayer(runtime.batches[0]).props).toEqual({
      layer: { sheet: { open: true } },
      accessibility: { role: "dialog", label: "A" },
      style: {
        background:
          scheme === "dark" ? [43, 43, 43, 255] : [255, 255, 255, 255],
        border_radius: 26,
        padding: [20, 20, 20, 20],
        direction: "column",
      },
    });
    // v51: content Text sends no colour, so native draws it in the system label
    // colour, near-white on the Dark panel and near-black on the Light one.
    const texts = (runtime.batches[0]?.ops ?? []).flatMap((op) =>
      op.op === "create" && op.kind.text !== undefined ? [op.kind.text] : [],
    );
    expect(texts.length).toBeGreaterThan(0);
    for (const text of texts) expect(text.style?.color).toBeUndefined();
    expect(runtime.errors).toEqual([]);
  },
);

test("caller style overrides defaults and aria-label wins", () => {
  const runtime = realm();
  runtime.page([
    {
      key: "a",
      accessibilityRole: "alertdialog",
      accessibilityLabel: "ignored",
      "aria-label": "Delete",
      style: [
        false,
        [
          {
            backgroundColor: "#ff0000",
            borderRadius: 8,
            padding: 4,
            width: 420,
          },
        ],
      ],
    },
  ]);
  const props = onlyLayer(runtime.batches[0]).props;
  expect(props.accessibility).toEqual({ role: "alertdialog", label: "Delete" });
  expect(props.style).toMatchObject({
    background: [255, 0, 0, 255],
    border_radius: 8,
    padding: [4, 4, 4, 4],
    width: { points: 420 },
  });
});

test.each([
  "position",
  "inset",
  "top",
  "left",
  "right",
  "bottom",
  "margin",
  "marginHorizontal",
  "marginTop",
  "flex",
  "flexGrow",
  "flexShrink",
  "flexBasis",
])("ignored %s style warns once per Sheet in development", (key) => {
  const runtime = realm();
  const value = key === "position" ? "absolute" : 1;
  const style = { [key]: value } as Spec["style"];
  runtime.page([{ key: "a", accessibilityLabel: "A" }]);
  expect(runtime.warnings).toEqual([]);
  runtime.page([
    { key: "a", accessibilityLabel: "A", style: [false, [style]] },
  ]);
  runtime.page([
    { key: "a", accessibilityLabel: "A", style: [style, { width: 100 }] },
  ]);
  expect(runtime.warnings).toEqual([
    [
      "Sheet: native ignores position, inset, margin and flex-item style fields",
    ],
  ]);
  expect(runtime.errors).toEqual([]);
});

test.each([
  ["flexDirection", "row"],
  ["width", 420],
  ["gap", 12],
])("panel container style %s does not warn", (key, value) => {
  // The panel lays out its own children, so container fields take effect.
  const runtime = realm();
  const style = { [key]: value } as Spec["style"];
  runtime.page([{ key: "a", accessibilityLabel: "A", style }]);
  expect(runtime.warnings).toEqual([]);
  expect(runtime.errors).toEqual([]);
});

test("a sheet without a label warns once in development with the sheet wording", () => {
  const runtime = realm();
  runtime.page([{ key: "a" }]);
  runtime.page([{ key: "a", style: { width: 300 } }]);
  expect(runtime.warnings).toEqual([
    [
      "Sheet: set accessibilityLabel so assistive technology can name the sheet",
    ],
  ]);
  const labelled = realm();
  labelled.page([{ key: "a", "aria-label": "A" }]);
  labelled.page([{ key: "b", accessibilityLabel: "B" }]);
  expect(labelled.warnings).toEqual([]);
});

test("the sheet missing-label warning is stripped in production", async () => {
  const code = await compile(true, source);
  expect(code).not.toContain("can name the sheet");
  const runtime = realm(code);
  runtime.page([{ key: "a" }]);
  expect(runtime.warnings).toEqual([]);
});

test("ignored-style warnings and detection code are stripped in production", async () => {
  const code = await compile(true, source);
  expect(code).not.toContain("Sheet: native ignores");
  expect(code).not.toContain("^(position|inset");
  const runtime = realm(code);
  runtime.page([
    { key: "a", style: { position: "absolute", margin: 4, flex: 1 } },
  ]);
  expect(runtime.warnings).toEqual([]);
  expect(layers(runtime.batches[0])).toHaveLength(1);
  expect(runtime.errors).toEqual([]);
});

test("golden sheet-open-close", () => {
  const runtime = realm();
  runtime.page([{ key: "a", visible: false, accessibilityLabel: "Rename" }]);
  runtime.page([{ key: "a", accessibilityLabel: "Rename" }]);
  const layer = onlyLayer(runtime.batches[1]);
  runtime.page([{ key: "a", visible: false, accessibilityLabel: "Rename" }]);
  runtime.post(layer.id, "dismiss");
  expect(runtime.batches).toHaveLength(4);
  const golden = {
    scenario: "sheet-open-close",
    roots: [0],
    batches: runtime.batches,
  };
  const path = new URL(
    "../../../fixtures/reconciler/sheet-open-close.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});

test("public package gzip delta and unused Sheet leaves 0 B", async () => {
  const { gzipSync } = await import("node:zlib");
  async function bundle(contents: string, strip: boolean) {
    const result = await build({
      stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      define: hostDefines(true),
      plugins: [
        ...hostPlugins(),
        {
          name: "omit-sheet",
          setup(builder) {
            if (!strip) return;
            builder.onLoad({ filter: /[/\\]index\.ts$/ }, async (args) => {
              const { readFile } = await import("node:fs/promises");
              const source = await readFile(args.path, "utf8");
              return {
                contents: source.replace(
                  /export \{[^}]*\} from "\.\/sheet\.js";\n/g,
                  "",
                ),
                loader: "ts",
              };
            });
          },
        },
      ],
    });
    const code = result.outputFiles[0]?.text;
    if (!code) throw new Error("Missing production bundle");
    return code;
  }
  const full = await bundle("export * from './index.ts'", false);
  const baseline = await bundle("export * from './index.ts'", true);
  console.log(
    `Sheet public entry gzip: full=${gzipSync(full).length}, without=${gzipSync(baseline).length}, added=${gzipSync(full).length - gzipSync(baseline).length}`,
  );
  expect(gzipSync(full).length - gzipSync(baseline).length).toBeLessThanOrEqual(
    350,
  );
  expect(full).toContain("Sheet must be rendered");
  expect(baseline).not.toContain("Sheet must be rendered");
  const unusedEntry = "export { View, render } from './index.ts'";
  const unused = await bundle(unusedEntry, false);
  expect(unused).not.toContain("Sheet must be rendered");
  // Side-effect free package: not even a React import wrapper remains.
  expect(unused).toBe(await bundle(unusedEntry, true));
});

test("appearance changes patch the panel background without reopening it", () => {
  const runtime = realm(script, "light");
  runtime.page([{ key: "a", accessibilityLabel: "A", style: { width: 420 } }]);
  const layer = onlyLayer(runtime.batches[0]);
  runtime.publish("dark");
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: layer.id,
      props: {
        style: {
          set: {
            background: [43, 43, 43, 255],
            border_radius: 26,
            padding: [20, 20, 20, 20],
            direction: "column",
            width: { points: 420 },
          },
        },
      },
    },
  ]);
  runtime.publish("dark");
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.warnings).toEqual([]);
  expect(runtime.errors).toEqual([]);
});
