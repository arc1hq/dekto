import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import * as script from "../../../scripts/bundle.mjs";
import * as bundler from "./bundler.js";

const counter = fileURLToPath(
  new URL("../../../examples/counter/src/index.tsx", import.meta.url),
);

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
