import { beforeAll, expect, test } from "vitest";
import { countHostSiblingSteps } from "./host-sibling-steps.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

// A run of siblings placed in one commit costs one host-sibling search and a hand-over
// per sibling with Dekto's reconciler patch (docs/decisions/RECONCILER-PATCH.md): steps
// grow with n, where React's own commit takes n(n+1)/2. Counted, never timed
// (host-sibling-steps.test-helper.ts).

const SOURCE = `import React from 'react';
import {createRoot, Text, View} from './src/index.ts';
globalThis.hostSiblingSteps = 0;
const root = createRoot(0);
const h = React.createElement;
globalThis.api = {
  show(ids) {
    root.render(h(View, null, h(Text, null, 'head'),
      ids.map(id => h(Text, {key: id}, String(id))), h(Text, null, 'tail')));
  },
};`;

const bundles = new Map<string, string>();
beforeAll(async () => {
  for (const production of [false, true])
    bundles.set(
      production ? "production" : "development",
      await compile(SOURCE, {
        production,
        plugins: [countHostSiblingSteps()],
      }),
    );
  bundles.set(
    "unpatched",
    await compile(SOURCE, {
      production: true,
      plugins: [countHostSiblingSteps({ patched: false })],
    }),
  );
});

/** The steps of the commit that turns rows `from` into rows `to`. */
function steps(bundle: string, from: number[], to: number[]): number {
  const runtime = createRealm(bundles.get(bundle) ?? "");
  const api = runtime.globals.api as { show(ids: number[]): void };
  api.show(from);
  runtime.drain();
  runtime.globals.hostSiblingSteps = 0;
  api.show(to);
  runtime.drain();
  expect(runtime.errors).toEqual([]);
  return runtime.globals.hostSiblingSteps as number;
}

const range = (start: number, end: number) =>
  Array.from({ length: end - start }, (_, index) => start + index);

const N = 1000;
const CASES = {
  append: { from: range(0, N), to: range(0, 2 * N), placed: N },
  middle: {
    from: range(0, N),
    to: [...range(0, N / 2), ...range(N, 2 * N), ...range(N / 2, N)],
    placed: N,
  },
  // React keeps the last row where it is and moves every other one.
  reverse: { from: range(0, N), to: range(0, N).reverse(), placed: N - 1 },
};

for (const [name, { from, to, placed }] of Object.entries(CASES)) {
  for (const mode of ["development", "production"])
    test(`${mode}: ${placed} rows placed by a ${name} cost one step each`, () => {
      expect(steps(mode, from, to)).toBe(placed);
    });

  // React's own commit, which also shows the counter is live.
  test(`unpatched: ${placed} rows placed by a ${name} cost n(n+1)/2 steps`, () => {
    expect(steps("unpatched", from, to)).toBe((placed * (placed + 1)) / 2);
  });
}
