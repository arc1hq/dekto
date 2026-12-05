import { readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import type { Plugin } from "esbuild";
import { beforeAll, expect, test } from "vitest";
import { compile, createRealm } from "./realm.test-helper.js";

// How many steps React's commit spends finding where each placed child goes. React's
// getHostSibling skips every later sibling still waiting for placement, so n rows each
// placed alone cost n(n+1)/2 steps; rows placed under one new Fragment cost one search.
// The count comes from the pinned reconciler itself, with one counter added to that loop.

const COUNTED = "?counted";
const SEARCH_LOOP = /function getHostSibling\(fiber\) \{\s*a: for \(;;\) \{/g;

function countHostSiblingSteps(): Plugin {
  return {
    name: "count-host-sibling-steps",
    setup(builder) {
      // The host plugins load every react-reconciler file whose path ends in `.js`, in
      // any namespace; the suffix keeps the production build out of their filter.
      builder.onResolve(
        { filter: /react-reconciler\.production\.js$/ },
        ({ path, resolveDir }) => ({
          path: `${resolve(resolveDir, path)}${COUNTED}`,
          namespace: "counted",
        }),
      );
      builder.onLoad({ filter: /.*/, namespace: "counted" }, async (args) => {
        const path = args.path.slice(0, -COUNTED.length);
        const source = await readFile(path, "utf8");
        // A pattern that stopped matching would make every bound below pass vacuously.
        const matches = source.match(SEARCH_LOOP)?.length ?? 0;
        if (matches !== 1)
          throw new Error(`getHostSibling's loop matched ${matches} times`);
        return {
          contents: source.replace(
            SEARCH_LOOP,
            (loop) => `${loop} globalThis.hostSiblingSteps++;`,
          ),
          loader: "js",
          resolveDir: dirname(path),
        };
      });
    },
  };
}

let code = "";
beforeAll(async () => {
  code = await compile(
    `import React from 'react';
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
};`,
    { production: true, plugins: [countHostSiblingSteps()] },
  );
});

interface PlacementApi {
  list(start: number, end: number, windowed: boolean): void;
}

function realm() {
  const runtime = createRealm(code);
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

// The positive control: rows added beside mounted rows are still placed one by one, so
// the counter is live. If React stops walking pending siblings, this fails, and the
// Fragment in list.ts's renderList can go.
test("List rows appended beside mounted rows still pay React's walk", () => {
  const { render } = realm();
  render(0, ROWS);
  expect(render(0, 2 * ROWS)).toBe((ROWS * (ROWS + 1)) / 2);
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
