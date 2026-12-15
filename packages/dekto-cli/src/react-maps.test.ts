import { mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { context } from "esbuild";
import { expect, onTestFinished, test } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleMap } from "./bundle-map.js";
import {
  bundle,
  bundleOptions,
  hostPlugins,
  patchReconciler,
} from "./bundler.js";
import { formatError } from "./error-text.js";
import { mapFailure } from "./mapped-error.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { styleFor } from "./terminal.js";

// React's files are rewritten on their way into a bundle (`hostPlugins`), and the map has to
// lead to the files as they are on disk: the same files, at the same line numbers.

const APP = fileURLToPath(
  new URL("../../../examples/counter", import.meta.url),
);
const BUNDLE = join(APP, "node_modules/.cache/dekto/dev/run-1/app.1.js");
const REACT_FILE = /\/(?:react|react-reconciler|scheduler)\/cjs\/[^/]+\.js$/;

/** Counter's bundle, its map, and the React files the map names. */
async function counter(production: boolean) {
  const { outputFiles = [] } = await bundle({
    entry: join(APP, "src/index.tsx"),
    outfile: BUNDLE,
    production,
    write: false,
  });
  const [script, map] = [".js", ".map"].map((end) =>
    outputFiles.find(({ path }) => path.endsWith(end)),
  );
  if (script === undefined || map === undefined) throw new Error("no bundle");
  const named: { sources: string[] } = JSON.parse(map.text);
  return {
    text: script.text,
    map: new BundleMap(BUNDLE, script.contents, map.text),
    react: named.sources
      .map((source) => join(dirname(BUNDLE), source))
      .filter((file) => REACT_FILE.test(file)),
  };
}

/** Where `code` is in `text`, if it is there exactly once; as the engine counts. */
function placeOf(code: string, text: string) {
  const start = text.indexOf(code);
  if (start === -1 || text.includes(code, start + 1)) return null;
  const before = text.slice(0, start);
  const lineStart = before.lastIndexOf("\n") + 1;
  return {
    file: BUNDLE,
    line: before.split("\n").length,
    column: Buffer.byteLength(before.slice(lineStart)) + 1,
  };
}

test.each([true, false])(
  "the map holds React's files as they run, line for line as on disk (production: %s)",
  async (production) => {
    const { map, react } = await counter(production);
    expect(react.length).toBeGreaterThanOrEqual(3);
    // The reconciler build carries Dekto's patch, which keeps every line's number.
    const reconciler = /[/]react-reconciler\.(?:production|development)\.js$/;
    expect(react.filter((file) => reconciler.test(file))).toHaveLength(1);
    for (const file of react) {
      const disk = readFileSync(file, "utf8");
      const ran = reconciler.test(file) ? patchReconciler(disk) : disk;
      const text = map.sourceText(file);
      expect(text === ran).toBe(true);
      expect(text?.split("\n").length).toBe(disk.split("\n").length);
    }
  },
);

test("every function of React's maps to its own line", async () => {
  const { text, map, react } = await counter(false);
  let compared = 0;
  for (const file of react) {
    const source = readFileSync(file, "utf8");
    for (const [code] of source.matchAll(/function \w+\(/g)) {
      const generated = placeOf(code, text);
      const original = placeOf(code, source);
      if (generated === null || original === null) continue;
      // Not the column: esbuild marks expressions less finely than declarations.
      const { file: found, line } = map.locate(generated) ?? {};
      expect([code, found, line]).toEqual([code, file, original.line]);
      compared += 1;
    }
  }
  expect(compared).toBeGreaterThan(500);
});

test("golden output of an error in React's own code", async () => {
  const { text, map, react } = await counter(false);
  // Two of React's packages hold the message; the function is the reconciler's alone.
  const start = text.indexOf("function throwOnInvalidObjectTypeImpl(");
  const end = text.indexOf("function throwOnInvalidObjectType(", start);
  const thrower = text.slice(start, end);
  const place = placeOf(
    thrower.slice(thrower.indexOf('"). If you meant to render')),
    text,
  );
  const error = mapFailure(
    {
      type: "exception",
      session: 1,
      message: "Error: Objects are not valid as a React child",
      stack: `    at throwOnInvalidObjectTypeImpl (${BUNDLE}:${place?.line}:${place?.column})\n`,
      rejection: false,
      truncated: false,
    },
    { scripts: new Map([[BUNDLE, map]]), sources: new AppSources(APP) },
  );
  const reconciler = react.find((file) => file.includes("react-reconciler."));
  const shown = relative(APP, reconciler ?? "");
  expect(shown).toMatch(/react-reconciler\.development\.js$/);
  expect(formatError(error, styleFor(false))).toBe(`\
Uncaught exception: Error: Objects are not valid as a React child

  ${shown}:3887:11
    3886 |             : returnFiber) +
  > 3887 |           "). If you meant to render a collection of children, use an array instead."
         |           ^
    3888 |       );

    at throwOnInvalidObjectTypeImpl (${shown}:3887:11)`);
});

test("a React file is found in any directory, and read again when it changes", async () => {
  // Characters that mean something in a URL.
  const directory = join(realpathSync(temporaryDirectory()), "a (1)+[%20]#?b");
  const file = join(directory, "node_modules/react/cjs/react.js");
  mkdirSync(dirname(file), { recursive: true });
  const write = (text: string) =>
    writeFileSync(file, `exports.text = [typeof window, ${text}];`);
  const entry = join(directory, "index.js");
  writeFileSync(
    entry,
    'console.log(require("./node_modules/react/cjs/react.js").text);',
  );
  write('"first"');
  const builds = await context({
    ...bundleOptions({ entry, outfile: join(directory, "out.js") }),
    minify: false,
    write: false,
    plugins: hostPlugins(),
  });
  onTestFinished(() => builds.dispose());
  const built = async (end = ".js") =>
    (await builds.rebuild()).outputFiles.find(({ path }) => path.endsWith(end))
      ?.text;
  expect(await built()).toContain('"first"');
  const map = new BundleMap(
    join(directory, "out.js"),
    Buffer.from(""),
    (await built(".map")) ?? "",
  );
  expect(map.sourceText(file)).toContain('"first"');
  write('"second"');
  const second = await built();
  expect(second).toContain('"second"');
  expect(second).not.toContain("typeof window");
  expect(await built()).toBe(second);
});
