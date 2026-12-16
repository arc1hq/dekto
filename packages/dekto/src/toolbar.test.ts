import { readFileSync } from "node:fs";
import type { Plugin } from "esbuild";
import { expect, test } from "vitest";
import { created, drawnIn, withRole } from "./batch-styles.test-helper.js";
import {
  expectUnused,
  expectWithinBudget,
  MINIMAL_APP,
  measure,
} from "./bundle.test-helper.js";
import { expectGolden } from "./fixture.test-helper.js";
import type { Batch, EnvironmentSnapshot, Event } from "./protocol.js";
import { compile, createRealm } from "./realm.test-helper.js";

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
const countToolbarRenders: Plugin = {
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
};
const script = await compile(source, { plugins: [countToolbarRenders] });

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
  let now = 0;
  const realm = createRealm(code, {
    environment: { titlebar, color_scheme: scheme },
    environmentService: true,
    now: () => now,
  });
  const api = realm.globals.api as Api;
  const run =
    <Args extends unknown[]>(call: (...args: Args) => void) =>
    (...args: Args) => {
      call(...args);
      realm.drain();
    };
  return {
    advance(milliseconds: number) {
      now += milliseconds;
    },
    batches: realm.batches,
    errors: realm.errors,
    warnings: realm.warnings,
    page: run(api.page),
    counts: api.counts,
    renderCounts: api.renderCounts,
    environment(change: Partial<EnvironmentSnapshot>) {
      realm.publish(change);
    },
    post(event: Event) {
      realm.event(event);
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

/** The face of a selected item, in Light and then in Dark. */
const FACE = [229, 229, 234, 255, 48, 48, 51, 255];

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
            min_width: { points: 0 },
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
    focusable: "keyboard",
    accessibility: { label: "Bold", state: { checked: true } },
    style: { background: FACE },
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

test("a change of the appearance renders neither the bar nor an item and sends nothing", () => {
  const runtime = realm();
  runtime.page({}, { label: "Share", showsLabel: true, selected: true }, true);
  const renderCounts = { ...runtime.renderCounts };
  runtime.environment({ color_scheme: "dark" });
  expect(runtime.renderCounts).toEqual(renderCounts);
  expect(runtime.batches).toHaveLength(1);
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
    expect(drawnIn(item?.props, scheme)).toMatchObject({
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
    // A fixed space is no overflow member: it stays in the bar.
    expect(runtime.batches[1]?.ops).toContainEqual(
      expect.objectContaining({
        op: "patch",
        props: { toolbar: "reset", style: { set: { width: { points: 8 } } } },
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
    // symbol keeps about 40% of its contrast. The disabled item's opacity (AppKit's
    // disabled control ink over its label ink, 63/216) composes with both, as AppKit's
    // dimmer disabled ink does (218 and 66).
    const label = created(runtime.batches).find(
      (node) => node.props.style?.font_size === 13,
    );
    expect(drawnIn(label?.props.inactive_style, scheme)).toEqual({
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

// An item shrinks to its 30 or 36 pt minimum in a crowded toolbar; its label cuts to
// one line inside it instead of keeping its whole width as a floor and painting past
// the item's sides (pk-1: "Count" ran 3.5 pt past each side of a 30 pt item). A text
// item's 8 pt beside the label are the label's margins, not the item's padding, and its
// maximum is the item's content box, so a squeezed label keeps the item's inner width
// (26 pt of a 30 pt item) where padding would leave it 10; beside an icon it may shrink
// to nothing.
/** The props of the item label's Text, the one 13 pt Text the page creates. */
function labelText(batches: (Batch | undefined)[]) {
  for (const batch of batches)
    for (const op of batch?.ops ?? [])
      if (
        op.op === "create" &&
        "text" in op.kind &&
        op.kind.text.style?.font_size === 13
      )
        return op.kind.text;
  return undefined;
}

test("a text item's label is one line bounded by the item's inner width", () => {
  const runtime = realm();
  runtime.page({}, { label: "Count" });
  const item = withRole(runtime.batches, "button")[0];
  const label = labelText(runtime.batches);
  expect(item?.props.style?.padding).toEqual([0, 0, 0, 0]);
  expect(label?.number_of_lines).toBe(1);
  expect(label?.ellipsize_mode).toBeUndefined();
  expect(label?.style).toMatchObject({
    margin: [0, 8, 0, 8],
    max_width: { percent: 100 },
    text_align: "center",
  });
  expect(label?.style?.min_width).toBeUndefined();
});

test("an icon item's label is one line that may shrink to nothing", () => {
  const runtime = realm();
  runtime.page(
    {},
    { label: "Count", icon: { bundle: "count.png" }, showsLabel: true },
  );
  const item = withRole(runtime.batches, "button")[0];
  const label = labelText(runtime.batches);
  expect(item?.props.style?.padding).toEqual([0, 8, 0, 8]);
  expect(label?.number_of_lines).toBe(1);
  expect(label?.ellipsize_mode).toBeUndefined();
  expect(label?.style?.min_width).toEqual({ points: 0 });
  expect(label?.style?.margin).toBeUndefined();
  expect(label?.style?.max_width).toBeUndefined();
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
  expectGolden("toolbar", runtime.batches);
});

// overflow={false} emits exactly what Toolbar emitted before overflow existed:
// toolbar-squeeze.json holds the pre-overflow toolbar.json's batches (a887104d), but for
// the items' `focusable`, edited by hand to `"keyboard"`, and the colours, edited by hand
// to the pairs whose Light member they were (HUE-1), and this test never rewrites it.
test("overflow={false} emits the pre-overflow toolbar batches unchanged", () => {
  const runtime = realm({ style: "transparent", height: 52, leading: 78 });
  runtime.page(
    { accessibilityLabel: "Editor", overflow: false },
    { label: "Bold", selected: true, visibilityPriority: "high" },
  );
  runtime.page(
    { accessibilityLabel: "Editor", windowDrag: false, overflow: false },
    { label: "Bold", disabled: true, visibilityPriority: "high" },
  );
  expect(runtime.errors).toEqual([]);
  expectGolden("toolbar-squeeze", runtime.batches, { update: false });
});

/** The ordered children of `parent` after every batch so far. */
function childrenOf(batches: (Batch | undefined)[], parent: number): number[] {
  const children: number[] = [];
  for (const batch of batches)
    for (const op of batch?.ops ?? []) {
      if (op.op === "append" && op.parent === parent) children.push(op.child);
      if (op.op === "insert" && op.parent === parent)
        children.splice(children.indexOf(op.before), 0, op.child);
      if (op.op === "remove" && op.parent === parent)
        children.splice(children.indexOf(op.child), 1);
    }
  return children;
}

for (const [titlebar, unified] of [
  [{ style: "transparent", height: 52, leading: 78 }, true],
  [{ style: "standard", height: 0, leading: 0 }, false],
] as const)
  for (const scheme of ["light", "dark"] as const)
    test(`${unified ? "a unified" : "a compact"} ${scheme} bar declares its overflow roles and ends in the » button`, () => {
      const runtime = realm(titlebar, scheme);
      runtime.page({}, { label: "Share" }, true);
      expect(runtime.errors).toEqual([]);
      expect(runtime.batches).toHaveLength(1);
      const nodes = new Map(
        created(runtime.batches).map((node) => [node.id, node.props]),
      );
      const bar = withRole(runtime.batches, "toolbar")[0];
      expect(bar?.props.toolbar).toEqual({ bar: {} });
      // The bar's width never derives from its items, which keep their width.
      expect(bar?.props.style?.min_width).toEqual({ points: 0 });
      const [item, space, button, ...rest] = childrenOf(
        runtime.batches,
        bar?.id ?? -1,
      );
      expect(rest).toEqual([]);
      expect(nodes.get(item ?? -1)?.toolbar).toEqual({ item: {} });
      expect(nodes.get(item ?? -1)?.style?.shrink).toBe(0);
      // A flexible space is a member that keeps 8 pt until its turn (desk-15).
      expect(nodes.get(space ?? -1)).toEqual({
        toolbar: { space: {} },
        style: { grow: 1, min_width: { points: 8 } },
      });
      const hover =
        scheme === "dark" ? [48, 48, 51, 255] : [229, 229, 234, 255];
      const pressed =
        scheme === "dark" ? [85, 85, 88, 255] : [198, 198, 200, 255];
      expect(drawnIn(nodes.get(button ?? -1), scheme)).toEqual({
        toolbar: { overflow: {} },
        press: true,
        focusable: "keyboard",
        accessibility: {
          role: "button",
          label: "more toolbar items",
          state: { expanded: false },
        },
        chevron: {
          direction: "double_right",
          color:
            scheme === "dark" ? [141, 141, 141, 255] : [111, 111, 111, 255],
          // AppKit's » dims while the window is not key, as its items do (desk-16).
          inactive_color:
            scheme === "dark" ? [98, 98, 98, 255] : [181, 181, 181, 255],
        },
        hover_style: { background: hover },
        pressed_style: { background: pressed },
        focus_style: { border_color: [153, 202, 255, 255] },
        style: {
          width: { points: unified ? 38 : 30 },
          height: { points: unified ? 38 : 24 },
          border_radius: unified ? 19 : 12,
          border_width: 2,
          border_color: [0, 0, 0, 0],
          background: [0, 0, 0, 0],
          shrink: 0,
          // The slack before the » while it shows: native holds the spaces (tb-7).
          margin: [0, 0, 0, "auto"],
        },
      });
    });

test("a fixed space stays an ordinary child and overflowLabel names the » button", () => {
  const runtime = realm();
  runtime.page({ overflowLabel: "More tools" }, { label: "Share" }, false);
  const bar = withRole(runtime.batches, "toolbar")[0];
  const [, space, button] = childrenOf(runtime.batches, bar?.id ?? -1);
  const nodes = new Map(
    created(runtime.batches).map((node) => [node.id, node.props]),
  );
  expect(nodes.get(space ?? -1)).toEqual({ style: { width: { points: 8 } } });
  expect(nodes.get(button ?? -1)?.accessibility?.label).toBe("More tools");
});

test("visibilityPriority maps to the item's role and a change patches it", () => {
  const runtime = realm();
  runtime.page({}, { label: "Share", visibilityPriority: "low" });
  const item = withRole(runtime.batches, "button")[0];
  expect(item?.props.toolbar).toEqual({ item: { priority: "low" } });
  runtime.page({}, { label: "Share", visibilityPriority: "high" });
  expect(runtime.batches[1]?.ops).toEqual([
    {
      op: "patch",
      id: item?.id,
      props: { toolbar: { set: { item: { priority: "high" } } } },
    },
  ]);
  // "standard" is the default, which the wire omits.
  runtime.page({}, { label: "Share", visibilityPriority: "standard" });
  expect(runtime.batches[2]?.ops).toEqual([
    { op: "patch", id: item?.id, props: { toolbar: { set: { item: {} } } } },
  ]);
  runtime.page({}, { label: "Share" });
  expect(runtime.batches).toHaveLength(3);
  expect(runtime.errors).toEqual([]);
});

test("an unknown visibilityPriority throws a TypeError at render and sends nothing", () => {
  const runtime = realm();
  runtime.page({}, { label: "Share", visibilityPriority: "medium" });
  expect(runtime.batches).toEqual([]);
  expect(runtime.errors.flat().map(String)).toContain(
    'TypeError: visibilityPriority must be "low", "standard" or "high": medium',
  );
});

test("turning overflow off removes the » and every declaration in one batch", () => {
  const runtime = realm();
  runtime.page({}, { label: "Share", visibilityPriority: "low" }, true);
  const bar = withRole(runtime.batches, "toolbar")[0];
  const [item, space, button] = childrenOf(runtime.batches, bar?.id ?? -1);
  runtime.page({ overflow: false }, { label: "Share" }, true);
  expect(runtime.batches).toHaveLength(2);
  const ops = runtime.batches[1]?.ops ?? [];
  expect(ops).toContainEqual({
    op: "remove",
    parent: bar?.id,
    child: button,
  });
  expect(ops).toContainEqual({ op: "destroy", id: button });
  for (const id of [bar?.id, item, space])
    expect(ops).toContainEqual(
      expect.objectContaining({
        op: "patch",
        id,
        props: expect.objectContaining({ toolbar: "reset" }),
      }),
    );
  expect(childrenOf(runtime.batches, bar?.id ?? -1)).toEqual([item, space]);
  runtime.page({ overflow: false }, { label: "Share" }, true);
  expect(runtime.batches).toHaveLength(2);
  expect(runtime.errors).toEqual([]);
});

test("toolbar forced bundle stays within its gzip budget, leaves 0 B when unused, and imports no new runtime dependency", async () => {
  const full = await measure("export * from './index.ts'", { level: 9 });
  const baseline = await measure("export * from './index.ts'", {
    omit: ["titlebar", "toolbar"],
    level: 9,
  });
  // The barrel loads every package module, so this covers every build below.
  expect(
    full.inputs.filter(
      (path) =>
        path.includes("node_modules/") &&
        !/node_modules\/(react|react-reconciler|scheduler)\//.test(path),
    ),
  ).toEqual([]);
  expect(baseline.code).not.toContain("ToolbarSpacer");
  expectWithinBudget(
    "toolbar",
    full.gzip - baseline.gzip,
    `gzip level 9 full=${full.gzip} without=${baseline.gzip}`,
  );
  // The package is side-effect free, so unused toolbar and titlebar modules
  // leave nothing behind, not even their React import wrappers.
  await expectUnused(full, ["toolbar.ts", "titlebar.ts"], "ToolbarSpacer");
});

// What an app that adds Toolbar pays over the smallest app: the barrel measurement above
// already carries Menu, which a toolbar app without one now loads for the » menu.
test("a toolbar app's gzip cost over the minimal app, Menu included, stays within its budget", async () => {
  const minimal = await measure(MINIMAL_APP, { level: 9 });
  const app = await measure(
    "export { View, render, Toolbar, ToolbarItem, ToolbarSpacer } from './index.ts'",
    { level: 9 },
  );
  expect(app.bytesFrom("menu.ts")).toBeGreaterThan(0);
  expectWithinBudget(
    "toolbarApp",
    app.gzip - minimal.gzip,
    `gzip level 9 app=${app.gzip} minimal=${minimal.gzip}`,
  );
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
  // AppKit's disabled control ink over its label ink (look-1): the #1d1d1f label
  // draws at 189 on white, where desk-1 measured AppKit's disabled toolbar label at 191.
  expect(item?.props.style?.opacity).toBe(0.2917);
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
