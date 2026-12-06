import { beforeAll, expect, test } from "vitest";
import { countHostSiblingSteps } from "./host-sibling-steps.test-helper.js";
import { compile, createRealm } from "./realm.test-helper.js";

// How many steps React's commit spends finding where each placed child goes
// (host-sibling-steps.test-helper.ts). Rows placed under one new Fragment cost one
// search; rows placed one by one cost one search plus a hand-over each with Dekto's
// reconciler patch, and n(n+1)/2 steps without it.

const SOURCE = `import React from 'react';
import {createRoot, List, Text} from './src/index.ts';
globalThis.hostSiblingSteps = 0;
const root = createRoot(0);
const h = React.createElement;
const range = (start, end) => Array.from({length: end - start}, (_, index) => start + index);
globalThis.api = {
  list(start, end, windowed) {
    root.render(h(List, {data: range(start, end), keyExtractor: String, itemExtent: 20,
      renderItem: ({item}) => h(Text, null, String(item)),
      ...(windowed ? {windowed: true, initialNumToRender: end - start} : {})}));
  },
};`;

let code = "";
let unpatched = "";
beforeAll(async () => {
  code = await compile(SOURCE, {
    production: true,
    plugins: [countHostSiblingSteps()],
  });
  unpatched = await compile(SOURCE, {
    production: true,
    plugins: [countHostSiblingSteps({ patched: false })],
  });
});

interface PlacementApi {
  list(start: number, end: number, windowed: boolean): void;
}

function realm(bundle = code) {
  const runtime = createRealm(bundle);
  const api = runtime.globals.api as PlacementApi;
  /** Renders rows [start, end), drains, and returns the search steps it took. */
  const render = (start: number, end: number, windowed = false): number => {
    runtime.globals.hostSiblingSteps = 0;
    api.list(start, end, windowed);
    runtime.drain();
    return runtime.globals.hostSiblingSteps as number;
  };
  return { runtime, render };
}

const ROWS = 1000;

for (const windowed of [false, true]) {
  const mode = windowed ? "windowed" : "plain";

  test(`${mode} List rows arriving into an empty mounted list cost one sibling search`, () => {
    const { runtime, render } = realm();
    render(0, 0, windowed);
    expect(render(0, ROWS, windowed)).toBeLessThanOrEqual(1);
    expect(runtime.batches).toHaveLength(2);
    expect(runtime.errors).toEqual([]);
  });

  test(`${mode} List rows remounted into an emptied list cost one sibling search`, () => {
    const { runtime, render } = realm();
    render(0, ROWS, windowed);
    render(0, 0, windowed);
    expect(render(0, ROWS, windowed)).toBeLessThanOrEqual(1);
    expect(runtime.batches).toHaveLength(3);
    expect(runtime.errors).toEqual([]);
  });
}

// Rows added beside mounted rows are still placed one by one. The patched reconciler
// searches once and hands the result along the run; React's own walks every later new
// row from each one, which also shows the counter is live.
test("List rows appended beside mounted rows cost one search across the run", () => {
  const { render } = realm();
  render(0, ROWS);
  expect(render(0, 2 * ROWS)).toBeLessThanOrEqual(ROWS);
  const { render: unpatchedRender } = realm(unpatched);
  unpatchedRender(0, ROWS);
  expect(unpatchedRender(0, 2 * ROWS)).toBe((ROWS * (ROWS + 1)) / 2);
});

test("rows arriving into an empty List emit what they emitted before the Fragment", () => {
  const { runtime, render } = realm();
  render(0, 0);
  render(0, 2);
  // Captured from 4d5d2c21, before rows moved under the Fragment: each row is built
  // bottom up and appended to the list (65536) in row order.
  const row = (view: number, raw: string) => [
    { op: "create", id: view, kind: { view: {} } },
    { op: "create", id: view + 1, kind: { text: {} } },
    { op: "create", id: view + 2, kind: { raw } },
    { op: "append", parent: view + 1, child: view + 2 },
    { op: "append", parent: view, child: view + 1 },
    { op: "append", parent: 65536, child: view },
  ];
  expect(runtime.batches[1]?.ops).toEqual([
    ...row(65537, "0"),
    ...row(65540, "1"),
  ]);
});
