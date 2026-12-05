import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { build, type Metafile } from "esbuild";
import { expect, test } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";

const workspace = fileURLToPath(new URL("../../../", import.meta.url));
const SOURCE = "packages/dekto/src/";

/** Production metafile for an app entry, built with the host bundle options. */
async function metafile(
  entry: { stdin: string } | { file: string },
): Promise<Metafile> {
  const result = await build({
    ...("stdin" in entry
      ? {
          stdin: {
            contents: entry.stdin,
            resolveDir: `${workspace}packages/dekto`,
            loader: "tsx" as const,
          },
        }
      : { entryPoints: [`${workspace}${entry.file}`] }),
    absWorkingDir: workspace,
    outfile: "/tmp/dekto-side-effects-test.js",
    bundle: true,
    write: false,
    metafile: true,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    minify: true,
    jsx: "automatic",
    conditions: ["default"],
    define: hostDefines(true),
    plugins: hostPlugins(),
  });
  return result.metafile;
}

/** Package modules the given module reaches through static imports, itself included. */
function reachable(meta: Metafile, from: string): Set<string> {
  const seen = new Set<string>();
  const pending = [from];
  for (let file = pending.pop(); file !== undefined; file = pending.pop()) {
    if (seen.has(file) || !file.startsWith(SOURCE)) continue;
    seen.add(file);
    for (const imported of meta.inputs[file]?.imports ?? [])
      if (imported.kind === "import-statement") pending.push(imported.path);
  }
  return seen;
}

/** Package modules that put at least one byte into the single output. */
function contributing(meta: Metafile): string[] {
  const outputs = Object.values(meta.outputs);
  expect(outputs).toHaveLength(1);
  return Object.entries(outputs[0]?.inputs ?? {})
    .filter(
      ([path, input]) => path.startsWith(SOURCE) && input.bytesInOutput > 0,
    )
    .map(([path]) => path)
    .sort();
}

test("the package is declared free of module side effects", () => {
  const manifest: { sideEffects?: unknown } = JSON.parse(
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
  );
  expect(manifest.sideEffects).toBe(false);
});

// Without `sideEffects: false`, esbuild keeps one `__toESM(require_react())`
// wrapper, and every module-level `StyleSheet.create` or `X.Item = ...`
// statement, for each module the entry re-exports, even when the app never
// names one of its exports. An entry pays for the components, the renderer and
// each host API module it names, here the counter's Storage.
for (const [name, entry, apis] of [
  [
    "a View and Text entry",
    {
      stdin:
        "import {render,View,Text} from './src/index.ts'; import {jsx} from 'react/jsx-runtime'; render(jsx(View,{children:jsx(Text,{children:'hi'})}));",
    },
    [],
  ],
  [
    "the counter example",
    { file: "examples/counter/src/index.tsx" },
    ["storage.ts"],
  ],
] as const) {
  test(`${name} carries no byte from a module that neither the renderer nor a host API it names reaches`, async () => {
    const meta = await metafile(entry);
    const roots = ["components.ts", "renderer.ts", ...apis].map(
      (module) => `${SOURCE}${module}`,
    );
    const needed = new Set(roots.flatMap((root) => [...reachable(meta, root)]));
    const present = contributing(meta);
    for (const root of roots) expect(present).toContain(root);
    expect(present.filter((path) => !needed.has(path))).toEqual([]);
    // The entry still parses the whole package, so the check above covers
    // modules esbuild saw and dropped, not modules it never loaded.
    for (const unused of [
      "toolbar.ts",
      "titlebar.ts",
      "table.ts",
      "menu.ts",
      "date-picker.ts",
      "date-calendar.ts",
      "date-iso.ts",
    ]) {
      expect(meta.inputs).toHaveProperty([`${SOURCE}${unused}`]);
      expect(present).not.toContain(`${SOURCE}${unused}`);
    }
  });
}
