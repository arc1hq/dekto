import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { gzipSync } from "node:zlib";
import { build, type Plugin } from "esbuild";
import { expect } from "vitest";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";

/**
 * Bundle-size measurement for the package's budget tests. Dev-only: nothing in the
 * package entry reaches this file.
 *
 * Policy: every budget lives in `bundle-budgets.json` as the measurement it was set
 * from plus `withHeadroom`'s margin, so a change that outgrows the margin has to edit
 * that file and shows in review. A component's cost is the gzip delta an app pays for
 * it. "Unused leaves nothing" is read from the esbuild metafile (the component's
 * modules put 0 bytes in the output) plus the absence of a marker string, never from
 * whole-bundle equality, which depends on esbuild's minified-name assignment.
 */

/** The smallest app: what every app pays before it uses a component. */
export const MINIMAL_APP = "export { View, render } from './index.ts'";

/** One production ESM build of an entry, as an app bundle would carry it. */
export interface Measurement {
  /** The minified output. */
  readonly code: string;
  /** gzip bytes of `code` at the requested level. */
  readonly gzip: number;
  /** Every file esbuild loaded, tree-shaken or not, as metafile paths. */
  readonly inputs: readonly string[];
  /** Bytes the named package modules (file names such as `table.ts`) put in `code`. */
  bytesFrom(...modules: readonly string[]): number;
}

/** How a measured build differs from the production build of its entry. */
export interface MeasureOptions {
  /** Package modules whose `export { … } from "./<module>.js"` statements leave the barrel. */
  readonly omit?: readonly string[];
  /** Entries removed from the barrel's multi-line export lists, such as `type StepperProps`. */
  readonly omitNames?: readonly string[];
  /** Package module file name (such as `menu-bar.ts`) to the source that replaces it. */
  readonly stub?: Readonly<Record<string, string>>;
  /** zlib level of `gzip`; zlib's default when absent. */
  readonly level?: number;
  /** `false` builds with the production define alone, without the host plugins. */
  readonly hostPlugins?: boolean;
}

const SOURCE_DIR = new URL(".", import.meta.url).pathname;

/**
 * esbuild writes metafile paths relative to its working directory. Pinned to the
 * repository root, `inputs` and `bytesFrom` read the same from any vitest cwd.
 */
const REPO_ROOT = new URL("../../..", import.meta.url).pathname;

/** A barrel statement that re-exports values from one package module. */
const EXPORT_STATEMENT = /export \{[^}]*\} from "\.\/([\w-]+)\.js";\n/g;

/** The barrel's source with `options`' exports removed; throws if one is missing. */
function strippedBarrel(source: string, options: MeasureOptions): string {
  const omit = new Set(options.omit);
  const removed = new Set<string>();
  let text = source.replace(EXPORT_STATEMENT, (statement, module: string) => {
    if (!omit.has(module)) return statement;
    removed.add(module);
    return "";
  });
  for (const module of omit)
    if (!removed.has(module))
      throw new Error(`index.ts has no export statement for ./${module}.js`);
  for (const name of options.omitNames ?? []) {
    const entry = `\n  ${name},`;
    if (!text.includes(entry))
      throw new Error(`index.ts has no export list entry ${name}`);
    text = text.replace(entry, "");
  }
  return text;
}

/** The plugin that applies `options`' barrel edits and stubs, if it has any. */
function editPlugin(options: MeasureOptions): Plugin[] {
  const { stub } = options;
  const strips = (options.omit?.length ?? 0) + (options.omitNames?.length ?? 0);
  if (strips === 0 && stub === undefined) return [];
  return [
    {
      name: "dekto-measure-edits",
      setup(builder) {
        if (stub !== undefined)
          builder.onLoad({ filter: /\.ts$/ }, (args) => {
            const contents = stub[basename(args.path)];
            return contents === undefined
              ? undefined
              : { contents, loader: "ts" };
          });
        if (strips > 0)
          builder.onLoad({ filter: /[/\\]index\.ts$/ }, (args) => ({
            contents: strippedBarrel(readFileSync(args.path, "utf8"), options),
            loader: "ts",
          }));
      },
    },
  ];
}

async function measureUncached(
  entry: string,
  options: MeasureOptions,
): Promise<Measurement> {
  const result = await build({
    absWorkingDir: REPO_ROOT,
    stdin: { contents: entry, resolveDir: SOURCE_DIR },
    bundle: true,
    write: false,
    format: "esm",
    platform: "neutral",
    minify: true,
    metafile: true,
    define: hostDefines(true),
    plugins: [
      ...(options.hostPlugins === false ? [] : hostPlugins()),
      ...editPlugin(options),
    ],
  });
  const code = result.outputFiles[0]?.text;
  if (code === undefined) throw new Error("esbuild produced no bundle");
  const output = Object.values(result.metafile.outputs)[0]?.inputs ?? {};
  return {
    code,
    gzip:
      options.level === undefined
        ? gzipSync(code).length
        : gzipSync(code, { level: options.level }).length,
    inputs: Object.keys(result.metafile.inputs),
    bytesFrom: (...modules) =>
      Object.entries(output)
        .filter(([path]) =>
          modules.some((module) => path.endsWith(`/dekto/src/${module}`)),
        )
        .reduce((total, [, input]) => total + input.bytesInOutput, 0),
  };
}

const measured = new Map<string, Promise<Measurement>>();

/**
 * Builds `entry` (module source resolved from the package's `src/`) for production
 * and measures it. Builds are memoized per test file: the result depends only on
 * the arguments and the sources.
 */
export function measure(
  entry: string,
  options: MeasureOptions = {},
): Promise<Measurement> {
  const key = JSON.stringify([entry, options]);
  let result = measured.get(key);
  if (result === undefined) {
    result = measureUncached(entry, options);
    measured.set(key, result);
  }
  return result;
}

/** Every budget `bundle-budgets.json` holds; the test suite checks the file against it. */
export const BUDGET_NAMES = [
  "comboBox",
  "dateCalendar",
  "datePickerAndCalendar",
  "datePickerField",
  "datePickerOverlay",
  "dialogsFacade",
  "environmentFacades",
  "errorGuard",
  "filesFacade",
  "locale",
  "minimalApp",
  "nativeModulesFacade",
  "notificationsFacade",
  "quitRequest",
  "searchField",
  "serviceFacades",
  "sheet",
  "statusItem",
  "stepper",
  "storageFacade",
  "table",
  "toolbar",
  "toolbarApp",
  "updatesFacade",
  "window",
  "windowHooks",
] as const;

/** The name of one budget in `bundle-budgets.json`. */
export type BudgetName = (typeof BUDGET_NAMES)[number];

/** `bundle-budgets.json` as parsed; its shape is checked by `bundle.test.ts`. */
export const budgets: Readonly<Record<string, unknown>> = JSON.parse(
  readFileSync(new URL("./bundle-budgets.json", import.meta.url), "utf8"),
);

/** The budget a measurement of `bytes` gets: max(5 %, 128 B) more, up to a multiple of 10 B. */
export function withHeadroom(bytes: number): number {
  return Math.ceil((bytes + Math.max(bytes * 0.05, 128)) / 10) * 10;
}

/** The gzip bytes `name` may measure; throws if the file lacks it. */
export function budget(name: BudgetName): number {
  const bytes = budgets[name];
  if (typeof bytes !== "number")
    throw new Error(`bundle-budgets.json has no number for ${name}`);
  return bytes;
}

/** Logs `bytes` (with `detail`) and asserts it is within the budget `name`. */
export function expectWithinBudget(
  name: BudgetName,
  bytes: number,
  detail: string,
): void {
  const limit = budget(name);
  console.log(
    `Bundle budget ${name}: measured=${bytes} budget=${limit} (${detail})`,
  );
  expect(
    bytes,
    `${name} measures ${bytes} B against its ${limit} B budget; if the growth is ` +
      `intended, set it to ${withHeadroom(bytes)} in bundle-budgets.json`,
  ).toBeLessThanOrEqual(limit);
}

/**
 * Asserts that `used`, a build that uses a component, carries its `modules` and
 * `marker`, and that the minimal app carries none of either: the modules put 0 bytes
 * in its output and the marker is absent.
 */
export async function expectUnused(
  used: Measurement,
  modules: readonly string[],
  marker: string,
): Promise<void> {
  // Without these the checks below would pass for a renamed module or marker.
  for (const module of modules)
    expect(used.bytesFrom(module), module).toBeGreaterThan(0);
  expect(used.code).toContain(marker);
  const minimal = await measure(MINIMAL_APP);
  for (const module of modules)
    expect(minimal.bytesFrom(module), module).toBe(0);
  expect(minimal.code).not.toContain(marker);
}
