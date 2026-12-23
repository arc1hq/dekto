import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { expect, test } from "vitest";
import {
  bundleOptions,
  patchReconciler,
  RECONCILER_PATCH_BASE,
} from "./bundler.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// The guard on Dekto's reconciler patch (docs/decisions/RECONCILER-PATCH.md): it fails
// when a dependency bump or a bundler change would ship the reconciler without it.

const DEKTO = fileURLToPath(
  new URL("../../dekto/package.json", import.meta.url),
);
const COUNTER = fileURLToPath(
  new URL("../../../examples/counter/src/index.tsx", import.meta.url),
);

function manifest(path: string): Record<string, unknown> {
  return JSON.parse(readFileSync(path, "utf8"));
}

/** The react-reconciler an app bundle gets: the one `@dekto/core` itself resolves. */
const RECONCILER = dirname(createRequire(DEKTO).resolve("react-reconciler"));
const BUILDS = ["production", "development", "profiling"].map((build) =>
  join(RECONCILER, `cjs/react-reconciler.${build}.js`),
);

const count = (text: string, part: string) => text.split(part).length - 1;

/** `version` is in `^major.minor.patch`, the only range form the pins use. */
function inCaret(range: string, version: string): boolean {
  const parse = (text: string) => text.split(".").map(Number);
  const [major, minor = 0, patch = 0] = parse(range.replace(/^\^/, ""));
  const [vMajor, vMinor = 0, vPatch = 0] = parse(version);
  return (
    vMajor === major &&
    (vMinor > minor || (vMinor === minor && vPatch >= patch))
  );
}

test("dekto pins the reconciler release the patch is written for, and a react it accepts", () => {
  const { dependencies } = manifest(DEKTO) as {
    dependencies: Record<string, string>;
  };
  expect(dependencies["react-reconciler"]).toBe(RECONCILER_PATCH_BASE);
  const installed = manifest(join(RECONCILER, "package.json")) as {
    version: string;
    peerDependencies: { react: string };
  };
  expect(installed.version).toBe(RECONCILER_PATCH_BASE);
  const react = dependencies.react ?? "";
  expect(inCaret(installed.peerDependencies.react, react)).toBe(true);
});

test.each(BUILDS)("the patch applies to %s, line for line", (path) => {
  const source = readFileSync(path, "utf8");
  const patched = patchReconciler(source);
  expect(patched.split("\n").length).toBe(source.split("\n").length);
  expect(count(patched, "/* Dekto: react/react#38333 */")).toBe(1);
  expect(count(patched, "getHostSibling(finishedWork)")).toBe(0);
  expect(count(patched, "getHostSiblingForPlacement(finishedWork)")).toBe(3);
  expect(
    count(
      patched,
      "resetHostSiblingCache(), commitMutationEffectsOnFiber(finishedWork, root, lanes), resetHostSiblingCache(),",
    ),
  ).toBe(1);
});

test("a build that differs from 0.34.0's is refused, not patched in part", () => {
  const [production = ""] = BUILDS;
  const source = readFileSync(production, "utf8");
  expect(() => patchReconciler(patchReconciler(source))).toThrow(
    `react-reconciler holds "getHostSibling(finishedWork)" 0 times, not 3: Dekto's patch is for react-reconciler ${RECONCILER_PATCH_BASE} (docs/decisions/RECONCILER-PATCH.md)`,
  );
  const twice = source.replace(
    "function insertOrAppendPlacementNodeIntoContainer(",
    "$& node) {} function insertOrAppendPlacementNodeIntoContainer(",
  );
  expect(() => patchReconciler(twice)).toThrow(
    '"function insertOrAppendPlacementNodeIntoContainer(" 2 times, not 1',
  );
});

test("an app bundle that resolves another reconciler release fails to build", async () => {
  const app = temporaryDirectory();
  const reconciler = join(app, "node_modules/react-reconciler");
  mkdirSync(join(reconciler, "cjs"), { recursive: true });
  writeFileSync(
    join(reconciler, "package.json"),
    JSON.stringify({ name: "react-reconciler", version: "0.35.0" }),
  );
  writeFileSync(
    join(reconciler, "cjs/react-reconciler.development.js"),
    "module.exports = {};",
  );
  writeFileSync(
    join(app, "index.js"),
    'require("./node_modules/react-reconciler/cjs/react-reconciler.development.js");',
  );
  await expect(
    build({
      ...bundleOptions({
        entry: join(app, "index.js"),
        outfile: join(app, "out.js"),
        production: false,
        write: false,
      }),
      logLevel: "silent",
    }),
  ).rejects.toThrow(
    "react-reconciler 0.35.0, but Dekto's patch is for 0.34.0; install @dekto/core and dekto-cli of the same release",
  );
});

test.each([false, true])(
  "the bundle an app build emits runs the patched reconciler (production: %s)",
  async (production) => {
    const { outputFiles = [] } = await build({
      ...bundleOptions({
        entry: COUNTER,
        outfile: "/out/counter.js",
        production,
        write: false,
      }),
      // Keeps names readable; the build is otherwise the one `dekto build` makes.
      minify: false,
      minifySyntax: production,
      minifyWhitespace: production,
    });
    const script = outputFiles.find(({ path }) => path.endsWith(".js"));
    const text = script?.text ?? "";
    expect(count(text, "function getHostSiblingForPlacement(")).toBe(1);
    expect(count(text, "getHostSiblingForPlacement(finishedWork)")).toBe(3);
    expect(count(text, "getHostSibling(finishedWork)")).toBe(0);
    expect(count(text, "function resetHostSiblingCache(")).toBe(1);
    expect(count(text, "resetHostSiblingCache(")).toBe(3);
  },
);
