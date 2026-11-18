import { readFileSync, writeFileSync } from "node:fs";
import { createContext, runInContext, runInNewContext } from "node:vm";
import { build } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Host, ServiceHost } from "./host.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  type Event,
  PROTOCOL_VERSION,
  type Props,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
import { enUSLocale } from "./locale.test-helper.js";

const source = `import React from 'react';
import {createRoot, Toolbar, ToolbarItem, ToolbarSpacer, Text} from './src/index.ts';
const h = React.createElement;
const root = createRoot(0);
const counts = {app:0, item:0, sibling:0};
function Item(props) { counts.item++; return h(ToolbarItem, props); }
function Sibling() { counts.sibling++; return h(Text, null, 'Sibling'); }
function App({bar, item, flexible}) {
 counts.app++;
 return h(React.Fragment, null, h(Toolbar, bar, h(Item, item), h(ToolbarSpacer, {flexible})), h(Sibling));
}
globalThis.renderCounts = {toolbar:0, toolbarItem:0};
globalThis.api = {counts, renderCounts:globalThis.renderCounts, page(bar, item, flexible) {root.render(h(App, {bar,item,flexible}));}};`;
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
    plugins: [
      ...hostPlugins(),
      {
        name: "count-toolbar-renders",
        setup(builder) {
          builder.onLoad({ filter: /[/\\]toolbar\.ts$/ }, (args) => ({
            contents: readFileSync(args.path, "utf8")
              .replace(
                "const titlebar = useTitlebar();",
                "globalThis.renderCounts.toolbar++; const titlebar = useTitlebar();",
              )
              .replace(
                "const unified = useContext(Unified);",
                "globalThis.renderCounts.toolbarItem++; const unified = useContext(Unified);",
              ),
            loader: "ts",
          }));
        },
      },
    ],
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}
const script = await compile(false, source);

interface Api {
  page(
    bar: Record<string, unknown>,
    item: Record<string, unknown>,
    flexible?: boolean,
  ): void;
  counts: { app: number; item: number; sibling: number };
  renderCounts: { toolbar: number; toolbarItem: number };
}
function realm(
  titlebar: EnvironmentSnapshot["titlebar"] = {
    style: "standard",
    height: 0,
    leading: 0,
  },
  scheme: "light" | "dark" = "light",
  code = script,
) {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const tasks = new Map<number, () => void>();
  let timer = 0;
  let now = 0;
  let receivers: Parameters<Host["listen"]>[0] | undefined;
  let snapshot: EnvironmentSnapshot = {
    root: 0,
    revision: 0,
    titlebar,
    locale: enUSLocale,
    color_scheme: scheme,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
  };
  let listener: ((snapshot: EnvironmentSnapshot) => void) | undefined;
  const host: Host & Pick<ServiceHost, "getEnvironment" | "listenEnvironment"> =
    {
      getEnvironment: () => snapshot,
      listenEnvironment(callback) {
        listener = callback;
      },
      startup: {
        environment: snapshot,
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
    performance: { now: () => now },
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
  const run =
    <Args extends unknown[]>(call: (...args: Args) => void) =>
    (...args: Args) => {
      call(...args);
      drain();
    };
  return {
    advance(milliseconds: number) {
      now += milliseconds;
    },
    batches,
    errors,
    warnings,
    page: run(api.page),
    counts: api.counts,
    renderCounts: api.renderCounts,
    environment(change: Partial<EnvironmentSnapshot>) {
      snapshot = { ...snapshot, ...change, revision: snapshot.revision + 1 };
      listener?.(snapshot);
      drain();
    },
    post(event: Event) {
      receivers?.event(event);
      drain();
    },
    press(node: number) {
      this.post({ node, kind: "press", priority: "discrete" });
    },
    requestClose(node: number) {
      this.post({ node, kind: "request_close", priority: "discrete" });
    },
    contextMenu(node: number, x: number, y: number) {
      this.post({ node, kind: "context_menu", x, y, priority: "discrete" });
    },
  };
}

type Creation = { id: number; props: Props };
/** Every created View or Text of `batches`, in creation order, with its props. */
function created(batches: (Batch | undefined)[]): Creation[] {
  const found: Creation[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op !== "create") continue;
      const props =
        "view" in op.kind
          ? op.kind.view
          : "text" in op.kind
            ? op.kind.text
            : undefined;
      if (props) found.push({ id: op.id, props });
    }
  return found;
}

function withRole(batches: (Batch | undefined)[], role: string) {
  return created(batches).filter(
    (node) => node.props.accessibility?.role === role,
  );
}

for (const style of ["standard", "transparent"] as const)
  for (const height of [40, 52])
    for (const leading of [0, 78])
      test(`${style} ${height}pt leading ${leading} declares native toolbar layout`, () => {
        const runtime = realm({ style, height, leading });
        runtime.page(
          { accessibilityLabel: "Editor", "aria-label": "Tools" },
          { label: "Share", icon: { bundle: "share.png" } },
        );
        expect(runtime.errors).toEqual([]);
        expect(runtime.batches).toHaveLength(1);
        const toolbar = withRole(runtime.batches, "toolbar")[0];
        expect(toolbar?.props).toMatchObject({
          window_drag: true,
          accessibility: { role: "toolbar", label: "Tools" },
          focus_group: {
            orientation: "horizontal",
            wrap: false,
            activation: "manual",
          },
          style: {
            direction: "row",
            align: "center",
            gap: 8,
            min_height: { points: style === "transparent" ? height : 40 },
            padding: [0, 8, 0, Math.max(leading, 8)],
          },
        });
        expect(
          withRole(runtime.batches, "button")[0]?.props.style,
        ).toMatchObject({
          min_width: { points: height >= 52 ? 36 : 30 },
          height: { points: height >= 52 ? 36 : 24 },
          align: "center",
          justify: "center",
        });
        expect(
          runtime.batches
            .flatMap((batch) => batch.ops)
            .filter((op) => op.op === "create" && "image" in op.kind),
        ).toContainEqual(
          expect.objectContaining({
            kind: {
              image: expect.objectContaining({
                accessibility: { hidden: true },
                style: { width: { points: 16 }, height: { points: 16 } },
              }),
            },
          }),
        );
      });

test("drag opt-out resets the retained declaration and equal props send nothing", () => {
  const runtime = realm();
  runtime.page({}, { label: "Share" });
  const toolbar = withRole(runtime.batches, "toolbar")[0];
  runtime.page({ windowDrag: false }, { label: "Share" });
  expect(runtime.batches[1]?.ops).toEqual([
    { op: "patch", id: toolbar?.id, props: { window_drag: "reset" } },
  ]);
  runtime.page({ windowDrag: false }, { label: "Share" });
  expect(runtime.batches).toHaveLength(2);
});

test("leading changes rerender only Toolbar; unrelated environment changes do nothing", () => {
  const runtime = realm({ style: "transparent", height: 52, leading: 78 });
  runtime.page({}, { label: "Share" });
  const counts = { ...runtime.counts };
  const renderCounts = { ...runtime.renderCounts };
  const toolbar = withRole(runtime.batches, "toolbar")[0];
  runtime.environment({
    titlebar: { style: "transparent", height: 52, leading: 0 },
  });
  expect(runtime.counts).toEqual(counts);
  expect(runtime.renderCounts).toEqual({
    ...renderCounts,
    toolbar: renderCounts.toolbar + 1,
  });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: toolbar?.id,
      props: {
        style: {
          set: {
            direction: "row",
            align: "center",
            gap: 8,
            min_height: { points: 52 },
            padding: [0, 8, 0, 8],
          },
        },
      },
    },
  ]);
  runtime.environment({
    window: { width: 900, height: 600, scale: 1, font_scale: 1 },
  });
  expect(runtime.counts).toEqual(counts);
  expect(runtime.renderCounts).toEqual({
    ...renderCounts,
    toolbar: renderCounts.toolbar + 1,
  });
  expect(runtime.batches).toHaveLength(2);
});

test("checked action activates; disabling removes press, focus and interaction overlays", () => {
  const runtime = realm();
  let calls = 0;
  runtime.page({}, { label: "Bold", selected: true, onPress: () => calls++ });
  const item = withRole(runtime.batches, "button")[0];
  expect(item?.props).toMatchObject({
    press: true,
    focusable: true,
    accessibility: { label: "Bold", state: { checked: true } },
    style: { background: [229, 229, 234, 255] },
  });
  runtime.press(item?.id ?? -1);
  expect(calls).toBe(1);
  runtime.page(
    {},
    { label: "Bold", selected: true, disabled: true, onPress: () => calls++ },
  );
  expect(runtime.batches[1]?.ops).toContainEqual(
    expect.objectContaining({
      op: "patch",
      id: item?.id,
      props: expect.objectContaining({
        press: { set: false },
        focusable: { set: false },
        hover_style: "reset",
        pressed_style: "reset",
        focus_style: "reset",
        accessibility: {
          set: {
            role: "button",
            label: "Bold",
            state: { checked: true, disabled: true },
          },
        },
      }),
    }),
  );
  runtime.press(item?.id ?? -1);
  expect(calls).toBe(1);
});

for (const scheme of ["light", "dark"] as const)
  test(`${scheme} palette, optional labels, and fixed/flexible space`, () => {
    const runtime = realm(undefined, scheme);
    runtime.page(
      {},
      {
        label: "Share",
        accessibilityLabel: "Share document",
        icon: { bundle: "share.png" },
        showsLabel: true,
        selected: true,
      },
      true,
    );
    const item = withRole(runtime.batches, "button")[0];
    expect(item?.props).toMatchObject({
      accessibility: { label: "Share document" },
      style: {
        background:
          scheme === "dark" ? [48, 48, 51, 255] : [229, 229, 234, 255],
      },
      hover_style: {
        background:
          scheme === "dark" ? [48, 48, 51, 255] : [229, 229, 234, 255],
      },
      pressed_style: {
        background:
          scheme === "dark" ? [85, 85, 88, 255] : [198, 198, 200, 255],
      },
      focus_style: { border_color: [153, 202, 255, 255] },
    });
    expect(
      created(runtime.batches).some((node) => node.props.style?.grow === 1),
    ).toBe(true);
    runtime.page({}, { label: "Share" }, false);
    expect(runtime.batches[1]?.ops).toContainEqual(
      expect.objectContaining({
        op: "patch",
        props: { style: { set: { width: { points: 8 } } } },
      }),
    );
  });

for (const scheme of ["light", "dark"] as const)
  test(`${scheme} items dim natively while the window is not key (TL-5)`, () => {
    const runtime = realm(undefined, scheme);
    runtime.page(
      {},
      {
        label: "Share",
        icon: { bundle: "share.png" },
        showsLabel: true,
        disabled: true,
      },
    );
    // NSToolbar item text in an inactive window: 178 Light, 110 Dark; the bordered
    // symbol keeps about 40% of its contrast. The disabled item's 0.5 opacity
    // composes with both, as AppKit's dimmer disabled ink does (218 and 66).
    const label = created(runtime.batches).find(
      (node) => node.props.style?.font_size === 13,
    );
    expect(label?.props.inactive_style).toEqual({
      color: scheme === "dark" ? [110, 110, 110, 255] : [178, 178, 178, 255],
    });
    const icon = runtime.batches
      .flatMap((batch) => batch?.ops ?? [])
      .find((op) => op.op === "create" && "image" in op.kind);
    expect(icon).toMatchObject({
      kind: { image: { inactive_style: { opacity: 0.4 } } },
    });
    // The bar and the item box declare none: their faces do not change.
    for (const role of ["toolbar", "button"])
      expect(withRole(runtime.batches, role)[0]?.props.inactive_style).toBe(
        undefined,
      );
  });

test("toolbar reconciler golden", () => {
  const runtime = realm({ style: "transparent", height: 52, leading: 78 });
  runtime.page(
    { accessibilityLabel: "Editor" },
    { label: "Bold", selected: true },
  );
  runtime.page(
    { accessibilityLabel: "Editor", windowDrag: false },
    { label: "Bold", disabled: true },
  );
  expect(runtime.errors).toEqual([]);
  const golden = { scenario: "toolbar", roots: [0], batches: runtime.batches };
  const path = new URL(
    "../../../fixtures/reconciler/toolbar.json",
    import.meta.url,
  );
  if (process.env.TANSY_UPDATE_GOLDENS === "1")
    writeFileSync(path, `${JSON.stringify(golden, null, 2)}\n`);
  expect(golden).toEqual(JSON.parse(readFileSync(path, "utf8")));
});

test("toolbar forced bundle adds at most 600 B gzip, leaves 0 B when unused, and imports no new runtime dependency", async () => {
  const { gzipSync } = await import("node:zlib");
  async function bundle(contents: string, strip: boolean) {
    const result = await build({
      stdin: { contents, resolveDir: new URL(".", import.meta.url).pathname },
      bundle: true,
      write: false,
      format: "esm",
      platform: "neutral",
      minify: true,
      metafile: true,
      define: hostDefines(true),
      plugins: [
        ...hostPlugins(),
        {
          name: "omit-toolbar",
          setup(builder) {
            if (!strip) return;
            builder.onLoad({ filter: /[/\\]index\.ts$/ }, (args) => ({
              contents: readFileSync(args.path, "utf8")
                .replace(
                  /export \{ useTitlebar \} from "\.\/titlebar\.js";\n/g,
                  "",
                )
                .replace(/export \{[^}]*\} from "\.\/toolbar\.js";\n/g, ""),
              loader: "ts",
            }));
          },
        },
      ],
    });
    const code = result.outputFiles[0]?.text;
    if (!code) throw new Error("Missing bundle");
    const dependencies = Object.keys(result.metafile.inputs).filter(
      (path) =>
        path.includes("node_modules/") &&
        !/node_modules\/(react|react-reconciler|scheduler)\//.test(path),
    );
    expect(dependencies).toEqual([]);
    return code;
  }
  const full = await bundle("export * from './index.ts'", false);
  const baseline = await bundle("export * from './index.ts'", true);
  const added =
    gzipSync(full, { level: 9 }).length -
    gzipSync(baseline, { level: 9 }).length;
  console.log(
    `Toolbar gzip level 9: full=${gzipSync(full, { level: 9 }).length}, without=${gzipSync(baseline, { level: 9 }).length}, added=${added}`,
  );
  expect(full).toContain("ToolbarSpacer");
  expect(baseline).not.toContain("ToolbarSpacer");
  expect(added).toBeLessThanOrEqual(600);
  const unused = "export {View,render} from './index.ts'";
  const unusedFull = await bundle(unused, false);
  const unusedBaseline = await bundle(unused, true);
  console.log(
    `Toolbar unused: raw delta=${unusedFull.length - unusedBaseline.length}, gzip delta=${gzipSync(unusedFull, { level: 9 }).length - gzipSync(unusedBaseline, { level: 9 }).length}`,
  );
  expect(unusedFull).not.toContain("ToolbarSpacer");
  // The package is side-effect free, so unused toolbar and titlebar modules
  // leave nothing behind, not even their React import wrappers.
  expect(unusedFull).toBe(unusedBaseline);
});

test("height changes update item sizing without rerendering app siblings", () => {
  const runtime = realm({ style: "transparent", height: 52, leading: 78 });
  runtime.page({}, { label: "Share" });
  const counts = { ...runtime.counts };
  const item = withRole(runtime.batches, "button")[0];
  runtime.environment({
    titlebar: { style: "transparent", height: 40, leading: 78 },
  });
  expect(runtime.counts).toEqual(counts);
  expect(runtime.renderCounts).toEqual({ toolbar: 2, toolbarItem: 2 });
  expect(runtime.batches[1]?.ops).toContainEqual(
    expect.objectContaining({
      op: "patch",
      id: item?.id,
      props: expect.objectContaining({
        style: {
          set: expect.objectContaining({
            height: { points: 24 },
            min_width: { points: 30 },
          }),
        },
      }),
    }),
  );
});

test("only a toggle item (selected given) declares a checked state", () => {
  const plain = realm();
  plain.page({}, { label: "Count" });
  expect(
    withRole(plain.batches, "button")[0]?.props.accessibility?.state,
  ).toBeUndefined();
  const toggle = realm();
  toggle.page({}, { label: "Pin", selected: false });
  expect(
    withRole(toggle.batches, "button")[0]?.props.accessibility?.state,
  ).toEqual({ checked: false });
});

test("disabled mount exposes disabled semantics with no native interaction", () => {
  const runtime = realm();
  let calls = 0;
  runtime.page(
    { style: { minHeight: 60, paddingLeft: 100 } },
    { label: "Bold", disabled: true, onPress: () => calls++ },
  );
  const item = withRole(runtime.batches, "button")[0];
  expect(item?.props.accessibility?.state).toEqual({ disabled: true });
  expect(item?.props.press).toBeUndefined();
  expect(item?.props.focusable).toBeUndefined();
  expect(item?.props.hover_style).toBeUndefined();
  expect(item?.props.pressed_style).toBeUndefined();
  expect(item?.props.focus_style).toBeUndefined();
  runtime.press(item?.id ?? -1);
  expect(calls).toBe(0);
  expect(withRole(runtime.batches, "toolbar")[0]?.props.style).toMatchObject({
    min_height: { points: 60 },
    padding: [0, 8, 0, 100],
  });
});
