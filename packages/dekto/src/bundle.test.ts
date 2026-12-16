import { expect, test } from "vitest";
import {
  BUDGET_NAMES,
  budgets,
  expectWithinBudget,
  MINIMAL_APP,
  measure,
  withHeadroom,
} from "./bundle.test-helper.js";

test("bundle-budgets.json has one entry per budget name, each a positive multiple of 10 B", () => {
  expect(Object.keys(budgets).sort()).toEqual([...BUDGET_NAMES].sort());
  for (const [name, bytes] of Object.entries(budgets)) {
    expect(Number.isInteger(bytes), name).toBe(true);
    expect(Number(bytes) % 10, name).toBe(0);
    expect(Number(bytes), name).toBeGreaterThan(0);
  }
});

test("headroom is max(5 %, 128 B), rounded up to a multiple of 10 B", () => {
  expect(withHeadroom(128)).toBe(260);
  expect(withHeadroom(2560)).toBe(2690);
  expect(withHeadroom(2561)).toBe(2690);
  expect(withHeadroom(4208)).toBe(4420);
  expect(withHeadroom(60_000)).toBe(63_000);
});

test("the minimal { View, render } app stays within its total gzip budget", async () => {
  // Shared code (renderer, op emitter, shadow tree) is what every app pays, so its
  // growth is priced here rather than in whichever component sits near its budget.
  const minimal = await measure(MINIMAL_APP);
  expectWithinBudget(
    "minimalApp",
    minimal.gzip,
    `gzip of ${minimal.code.length} bytes`,
  );
  // Helpers that several components share stay out of an app that uses none of them.
  expect(minimal.bytesFrom("placement.ts", "compound-children.ts")).toBe(0);
});

/**
 * Minified `name=<numeric expression>` declarations whose name occurs nowhere else in
 * `code`. esbuild drops an unused numeric literal but keeps an unused arithmetic
 * initialiser such as `32*1024*1024`, so a limit written that way costs every app.
 */
function unreadNumericDeclarations(code: string): string[] {
  const declaration =
    /(?:\bvar |\blet |\bconst |,)([A-Za-z_$][\w$]*)=([0-9][\w.*+/<>() -]*?)(?=[,;])/g;
  const unread: string[] = [];
  for (const [text, name] of code.matchAll(declaration)) {
    if (name === undefined) throw new Error(`no name in ${text}`);
    const uses = code.match(
      new RegExp(`(?<![\\w$])${name.replace(/\$/g, "\\$")}(?![\\w$])`, "g"),
    );
    if (uses?.length === 1) unread.push(text);
  }
  return unread;
}

test("the minimal app carries no numeric constant it never reads", async () => {
  const minimal = await measure(MINIMAL_APP);
  expect(unreadNumericDeclarations(minimal.code)).toEqual([]);
  // The scan sees a declaration esbuild keeps: without this it could pass vacuously.
  expect(unreadNumericDeclarations("var a=1,bb=2*3;f(a);")).toEqual([
    ",bb=2*3",
  ]);
});

test("the AppKit palette inlines at every use and puts no bytes in the package build", async () => {
  // A use esbuild cannot inline (the enum read as a value) would emit the enum object,
  // which every app built with that component would pay for.
  const full = await measure("export * from './index.ts'");
  expect(
    full.inputs.some((path) => path.endsWith("/dekto/src/appkit-palette.ts")),
  ).toBe(true);
  expect(full.bytesFrom("appkit-palette.ts")).toBe(0);
  expect(full.code).toContain('"#ffffff14"');
});

test("an app whose components are all but the date pickers carries no appearance hook", async () => {
  // Their colours are pairs and names that native turns itself (HUE-1), so the hook and
  // the environment store behind it must not come back through one of them.
  const withHook = await measure(
    "export { render, useColorScheme } from './index.ts'",
  );
  expect(withHook.bytesFrom("appearance.ts")).toBeGreaterThan(0);
  for (const [component, module] of [
    ["Button", "controls.ts"],
    ["Checkbox", "controls.ts"],
    ["ComboBox", "combo-box.ts"],
    ["DisclosureGroup", "disclosure.ts"],
    ["Menu", "menu.ts"],
    ["Modal", "modal.ts"],
    ["Picker", "picker.ts"],
    ["Popover", "popover.ts"],
    ["RadioGroup", "radio-group.ts"],
    ["SearchField", "search-field.ts"],
    ["SegmentedControl", "segmented-control.ts"],
    ["Sheet", "sheet.ts"],
    ["Slider", "controls.ts"],
    ["SplitView", "split-view.ts"],
    ["Switch", "controls.ts"],
    ["Table", "table.ts"],
    ["Tabs", "tabs.ts"],
    ["Toolbar", "toolbar.ts"],
  ] as const) {
    const app = await measure(
      `export { render, ${component} } from './index.ts'`,
    );
    expect(app.bytesFrom(module), component).toBeGreaterThan(0);
    expect(app.bytesFrom("appearance.ts"), component).toBe(0);
  }
});
