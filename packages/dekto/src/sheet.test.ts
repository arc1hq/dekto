import { expect, test } from "vitest";
import {
  expectUnused,
  expectWithinBudget,
  measure,
} from "./bundle.test-helper.js";
import { contrast, over, type Rgba } from "./contrast.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, Op, Props } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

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

const script = await compile(source);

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
  const realm = createRealm(code, {
    environment: { color_scheme: scheme },
    environmentService: true,
  });
  const api = realm.globals.api as Api;
  return {
    batches: realm.batches,
    publish(scheme: "light" | "dark") {
      realm.publish({ color_scheme: scheme });
    },
    errors: realm.errors,
    warnings: realm.warnings,
    page(sheets: Spec[], options?: { activity?: "visible" | "hidden" }) {
      api.page(sheets, options);
      realm.drain();
    },
    unmount() {
      api.unmount();
      realm.drain();
    },
    post(node: number, kind: "request_close" | "show" | "dismiss") {
      realm.event({ node, kind, priority: "discrete" });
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
      style:
        scheme === "dark"
          ? {
              background: [30, 30, 30, 255],
              // desk-2: AppKit's Dark sheet has a 1 pt rim at 75 inside its edge. The
              // padding gives up that point, so content sits 20 in from the edge in
              // both appearances.
              border_width: 1,
              border_color: [75, 75, 75, 255],
              border_radius: 26,
              padding: [19, 19, 19, 19],
              direction: "column",
            }
          : {
              background: [255, 255, 255, 255],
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
    // That label colour (black or white at 216/255) reads well over either panel:
    // desk-1 saw 221 on the AppKit sheet's 30 in Dark.
    const panel = (onlyLayer(runtime.batches[0]).props.style?.background ?? [
      0, 0, 0, 0,
    ]) as Rgba;
    const label = scheme === "dark" ? WHITE_LABEL : BLACK_LABEL;
    expect(contrast(over(label, panel), panel)).toBeGreaterThan(7);
    expect(runtime.errors).toEqual([]);
  },
);

const WHITE_LABEL = [255, 255, 255, 216] as const;

const BLACK_LABEL = [0, 0, 0, 216] as const;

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
  const code = await compile(source, { production: true, minify: true });
  expect(code).not.toContain("can name the sheet");
  const runtime = realm(code);
  runtime.page([{ key: "a" }]);
  expect(runtime.warnings).toEqual([]);
});

test("ignored-style warnings and detection code are stripped in production", async () => {
  const code = await compile(source, { production: true, minify: true });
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
  expectGolden("sheet-open-close", runtime.batches);
});

test("public package gzip delta and unused Sheet leaves 0 B", async () => {
  const full = await measure("export * from './index.ts'");
  const baseline = await measure("export * from './index.ts'", {
    omit: ["sheet"],
  });
  expectWithinBudget(
    "sheet",
    full.gzip - baseline.gzip,
    `gzip full=${full.gzip} without=${baseline.gzip}`,
  );
  expect(baseline.code).not.toContain("Sheet must be rendered");
  // Side-effect free package: not a byte of the module remains when unused.
  await expectUnused(full, ["sheet.ts"], "Sheet must be rendered");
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
            background: [30, 30, 30, 255],
            border_width: 1,
            border_color: [75, 75, 75, 255],
            border_radius: 26,
            padding: [19, 19, 19, 19],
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
