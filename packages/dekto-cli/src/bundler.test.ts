import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "esbuild";
import { expect, test } from "vitest";
import * as script from "../../../scripts/bundle.mjs";
import { MINIMAL_APP, measure } from "../../dekto/src/bundle.test-helper.js";
import { createRealm } from "../../dekto/src/realm.test-helper.js";
import * as bundler from "./bundler.js";

const example = (name: string) =>
  fileURLToPath(
    new URL(`../../../examples/${name}/src/index.tsx`, import.meta.url),
  );
const counter = example("counter");

test("scripts/bundle.mjs re-exports the CLI's bundler", () => {
  expect(script.bundle).toBe(bundler.bundle);
  expect(script.hostDefines).toBe(bundler.hostDefines);
  expect(script.hostPlugins).toBe(bundler.hostPlugins);
  expect(script.patchReconciler).toBe(bundler.patchReconciler);
  expect(script.RECONCILER_PATCH_BASE).toBe(bundler.RECONCILER_PATCH_BASE);
});

test("a development bundle differs from a production one by NODE_ENV and minification only", () => {
  const options = { entry: "in.tsx", outfile: "out.js", write: false };
  const { plugins: _, ...production } = bundler.bundleOptions(options);
  const { plugins: __, ...development } = bundler.bundleOptions({
    ...options,
    production: false,
  });
  expect(development).toEqual({
    ...production,
    minify: false,
    define: { "process.env.NODE_ENV": '"development"' },
  });
  expect(production).toEqual({
    entryPoints: ["in.tsx"],
    outfile: "out.js",
    bundle: true,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    sourcemap: "external",
    minify: true,
    jsx: "automatic",
    conditions: ["default"],
    define: { "process.env.NODE_ENV": '"production"' },
    write: false,
  });
});

test("builds an example into a script and an external map", async () => {
  const result = await bundler.bundle({
    entry: counter,
    outfile: "/out/counter.js",
    write: false,
  });
  expect(result.outputFiles?.map(({ path }) => basename(path)).sort()).toEqual([
    "counter.js",
    "counter.js.map",
  ]);
  expect(
    result.outputFiles?.find(({ path }) => path.endsWith(".js"))?.text,
  ).not.toContain("sourceMappingURL");
});

// The refresh hook (docs/decisions/HOT-1.md).

/** What the reconciler hands a DevTools hook, as far as a refresh uses it. */
interface Internals {
  setRefreshHandler(
    resolve: (type: unknown) => { current: unknown } | undefined,
  ): void;
  scheduleRefresh(
    root: unknown,
    update: {
      readonly staleFamilies: ReadonlySet<unknown>;
      readonly updatedFamilies: ReadonlySet<unknown>;
    },
  ): void;
}

const REFRESHABLE = `
  import { createElement, useState } from "react";
  import { render, Text } from "./src/index.ts";
  const component = (label, initial) => () =>
    createElement(Text, null, label + " " + useState(initial)[0]);
  globalThis.api = { before: component("before", 1), after: component("after", 2) };
  render(createElement(globalThis.api.before));
`;

/**
 * Runs {@link REFRESHABLE}, a development bundle built with `plugins`, in a realm that has
 * one hook under both names a build may read, and records what reaches the hook.
 */
async function runWithHook(plugins: Plugin[]) {
  const { outputFiles = [] } = await build({
    ...bundler.bundleOptions({
      entry: "",
      outfile: "app.js",
      production: false,
      write: false,
    }),
    entryPoints: [],
    stdin: {
      contents: REFRESHABLE,
      resolveDir: fileURLToPath(new URL("../../dekto", import.meta.url)),
    },
    plugins,
  });
  const script = outputFiles.find(({ path }) => path.endsWith(".js"));
  const injected: Internals[] = [];
  const roots = new Set<unknown>();
  let moduleStarts = 0;
  const hook = {
    supportsFiber: true,
    inject: (internals: Internals) => injected.push(internals),
    onCommitFiberRoot: (_renderer: number, root: unknown) => roots.add(root),
    registerInternalModuleStart: () => {
      moduleStarts += 1;
    },
  };
  const realm = createRealm(script?.text ?? "", {
    globals: { __REACT_DEVTOOLS_GLOBAL_HOOK__: hook, __dektoHot: { hook } },
  });
  realm.drain();
  expect(realm.errors).toEqual([]);
  expect(realm.batches).toHaveLength(1);
  return { realm, injected, roots, moduleStarts: () => moduleStarts };
}

test("a refresh through the hook a build names swaps a component and keeps its state, in one batch", async () => {
  const { realm, injected, roots, moduleStarts } = await runWithHook(
    bundler.hostPlugins("__dektoHot.hook"),
  );
  const [internals] = injected;
  const [root] = roots;
  if (internals === undefined) throw new Error("nothing reached the hook");
  expect([injected.length, roots.size]).toEqual([1, 1]);
  // React and the scheduler would report their own start to a hook they could see.
  expect(moduleStarts()).toBe(0);

  const { before, after } = realm.globals.api as Record<string, unknown>;
  const family = { current: before };
  internals.setRefreshHandler((type) =>
    type === before || type === after ? family : undefined,
  );
  family.current = after;
  internals.scheduleRefresh(root, {
    staleFamilies: new Set(),
    updatedFamilies: new Set([family]),
  });
  // Not drained: the refresh commits before it returns.
  expect(realm.batches.slice(1).map(({ ops }) => ops)).toEqual([
    [{ op: "text", id: expect.any(Number), text: "after 1" }],
  ]);
  realm.drain();
  expect(realm.batches).toHaveLength(2);
  expect(realm.errors).toEqual([]);
});

test("a build that names no hook reaches none, even when the realm has one", async () => {
  const { injected, roots, moduleStarts } = await runWithHook(
    bundler.hostPlugins(),
  );
  expect([injected.length, roots.size, moduleStarts()]).toEqual([0, 0, 0]);
});

const RENDERER = fileURLToPath(
  new URL("../../dekto/src/renderer.ts", import.meta.url),
);

/**
 * renderer.ts with the statement that calls `injectIntoDevTools`, whatever guards it,
 * replaced by `statement`. Throws unless there is exactly one, so that a reworded or
 * second call cannot leave the comparison below with nothing to compare.
 */
function rendererWith(statement: string): string {
  const source = readFileSync(RENDERER, "utf8");
  const parts = source.split(
    /^ *(?:if \(.*\)\s*)?reconciler\.injectIntoDevTools\(\);\n/m,
  );
  if (parts.length !== 2 || source.split("injectIntoDevTools").length !== 2)
    throw new Error(
      "renderer.ts does not call injectIntoDevTools exactly once",
    );
  return parts.join(statement);
}

/** One app's production script; `renderer` replaces the text of renderer.ts. */
type Script = (renderer?: string) => Promise<Buffer>;

const exampleScript =
  (name: string): Script =>
  async (renderer) => {
    let replaced = renderer === undefined;
    const options = bundler.bundleOptions({
      entry: example(name),
      outfile: `/out/${name}.js`,
      write: false,
    });
    const { outputFiles = [] } = await build({
      ...options,
      plugins: [
        ...options.plugins,
        {
          name: "renderer",
          setup(builder) {
            if (renderer === undefined) return;
            builder.onLoad({ filter: /[/\\]renderer\.ts$/ }, ({ path }) => {
              if (path !== RENDERER) return undefined;
              replaced = true;
              return { contents: renderer, loader: "ts" };
            });
          },
        },
      ],
    });
    if (!replaced) throw new Error(`${name} does not load ${RENDERER}`);
    const script = outputFiles.find(({ path }) => path.endsWith(".js"));
    if (script === undefined) throw new Error("no bundle");
    return Buffer.from(script.contents);
  };

/** The app whose bytes `minimalApp` in bundle-budgets.json bounds. */
const minimalScript: Script = async (renderer) => {
  const { code } = await measure(
    MINIMAL_APP,
    renderer === undefined ? {} : { stub: { "renderer.ts": renderer } },
  );
  return Buffer.from(code);
};

// The map is not compared: it holds the text of renderer.ts itself.
test.each<[string, Script]>([
  ["minimalApp", minimalScript],
  ["counter", exampleScript("counter")],
  ["gallery", exampleScript("gallery")],
])(
  "the production %s is byte for byte what it is without the injectIntoDevTools line",
  async (_, script) => {
    const without = await script(rendererWith(""));
    expect((await script()).equals(without)).toBe(true);
    // The same line without its guard does change the bytes, so the comparison can fail.
    const unguarded = await script(
      rendererWith("  reconciler.injectIntoDevTools();\n"),
    );
    expect(unguarded.equals(without)).toBe(false);
  },
);
