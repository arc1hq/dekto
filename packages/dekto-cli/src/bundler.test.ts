import { readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { type BuildOptions, build, type Plugin } from "esbuild";
import { expect, test } from "vitest";
import * as script from "../../../scripts/bundle.mjs";
import { MINIMAL_APP } from "../../dekto/src/bundle.test-helper.js";
import { createRealm } from "../../dekto/src/realm.test-helper.js";
import * as bundler from "./bundler.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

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
    supported: { "for-await": false },
    sourcemap: "external",
    minify: true,
    jsx: "automatic",
    conditions: ["default"],
    mainFields: ["module", "main"],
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

test("a package without exports is found by its module field, then by its main field", async () => {
  const app = temporaryDirectory();
  writeFiles(app, {
    "index.ts": 'import "only-main"; import "both"; import "main-and-browser";',
    "node_modules/only-main/package.json": '{"main": "lib/code.js"}',
    "node_modules/only-main/lib/code.js": 'log("only-main main");',
    "node_modules/both/package.json":
      '{"main": "main.js", "module": "module.js"}',
    "node_modules/both/main.js": 'log("both main");',
    "node_modules/both/module.js": 'log("both module");',
    "node_modules/main-and-browser/package.json":
      '{"main": "main.js", "browser": "browser.js"}',
    "node_modules/main-and-browser/main.js": 'log("main-and-browser main");',
    "node_modules/main-and-browser/browser.js":
      'log("main-and-browser browser");',
  });
  const { outputFiles } = await bundler.bundle({
    entry: join(app, "index.ts"),
    outfile: join(app, "app.js"),
    write: false,
  });
  const code = outputFiles?.find(({ path }) => path.endsWith(".js"))?.text;
  expect(code?.match(/(?<=log\(")[^"]+/g)).toEqual([
    "only-main main",
    "both module",
    "main-and-browser main",
  ]);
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

/** The entry of each app whose production bytes the line must not change. */
const APPS: Readonly<Record<string, BuildOptions>> = {
  // The app that `minimalApp` in bundle-budgets.json bounds.
  minimalApp: {
    entryPoints: [],
    stdin: {
      contents: MINIMAL_APP,
      resolveDir: fileURLToPath(new URL("../../dekto/src", import.meta.url)),
    },
    format: "esm",
  },
  counter: { entryPoints: [counter] },
  testbench: {
    entryPoints: [
      fileURLToPath(
        new URL("../../../testbench/src/index.tsx", import.meta.url),
      ),
    ],
  },
};

/**
 * `app`'s production script with `renderer` as the text of renderer.ts, minified in every
 * way but the shortening of names, which any edit of a source file can move (HOT-1).
 */
async function productionScript(
  app: BuildOptions,
  renderer: string,
): Promise<Buffer> {
  let replaced = false;
  const { plugins, ...options } = bundler.bundleOptions({
    entry: "",
    outfile: "/out/app.js",
    write: false,
  });
  const { outputFiles = [] } = await build({
    ...options,
    ...app,
    // `minify` would win over `minifyIdentifiers: false`.
    minify: false,
    minifySyntax: true,
    minifyWhitespace: true,
    plugins: [
      ...plugins,
      {
        name: "renderer",
        setup(builder) {
          builder.onLoad({ filter: /[/\\]renderer\.ts$/ }, ({ path }) => {
            if (path !== RENDERER) return undefined;
            replaced = true;
            return { contents: renderer, loader: "ts" };
          });
        },
      },
    ],
  });
  if (!replaced) throw new Error(`the app does not load ${RENDERER}`);
  const script = outputFiles.find(({ path }) => path.endsWith(".js"));
  if (script === undefined) throw new Error("no bundle");
  return Buffer.from(script.contents);
}

// The map is not compared: it holds the text of renderer.ts itself.
test.each(Object.entries(APPS))(
  "the production %s, names kept, is byte for byte what it is without the injectIntoDevTools line",
  async (_, app) => {
    const shipped = readFileSync(RENDERER, "utf8");
    const without = rendererWith("");
    const unguarded = rendererWith("  reconciler.injectIntoDevTools();\n");
    const expected = await productionScript(app, without);
    const same = async (renderer: string) =>
      (await productionScript(app, renderer)).equals(expected);
    expect(await same(shipped), "code of the line is left").toBe(true);
    // Without its guard the line does change the bytes, so the comparison can fail.
    expect(await same(unguarded)).toBe(false);
  },
);

test.each([
  ["minimalApp", true],
  ["counter", true],
  ["testbench", false],
] as const)(
  "writing `for await` out leaves the bundle of %s byte for byte as it was: %s",
  async (name, unchanged) => {
    const script = async (options: BuildOptions) => {
      const { outputFiles = [] } = await build({
        ...options,
        ...APPS[name],
        outfile: "/out/app.js",
      });
      return outputFiles.find(({ path }) => path.endsWith(".js"))?.text;
    };
    const { supported, ...before } = bundler.bundleOptions({
      entry: "",
      outfile: "",
      write: false,
    });
    const loops = await script(before);
    expect(loops?.includes("for await")).toBe(!unchanged);
    const shipped = await script({ ...before, supported });
    expect(shipped === loops).toBe(unchanged);
    expect(shipped).not.toContain("for await");
  },
);
