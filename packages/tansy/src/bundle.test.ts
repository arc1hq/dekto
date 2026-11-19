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

test("the AppKit palette inlines at every use and puts no bytes in the package build", async () => {
  // A use esbuild cannot inline (the enum read as a value) would emit the enum object,
  // which every app built with that component would pay for.
  const full = await measure("export * from './index.ts'");
  expect(
    full.inputs.some((path) => path.endsWith("/tansy/src/appkit-palette.ts")),
  ).toBe(true);
  expect(full.bytesFrom("appkit-palette.ts")).toBe(0);
  expect(full.code).toContain('"#99caff"');
});
