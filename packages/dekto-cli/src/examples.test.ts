import {
  cpSync,
  existsSync,
  readFileSync,
  realpathSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, onTestFinished, test, vi } from "vitest";
import {
  isObject,
  readConfig,
  readManifest,
  resolveSettings,
  runnerArguments,
} from "./config.js";
import { findDekto } from "./dekto-package.js";
import {
  MODULE_TYPES_RENDERER,
  type ModuleTypes,
  moduleTypesVersions,
  readModuleTypes,
  readModuleTypesHeader,
  renderModuleTypes,
} from "./module-types.js";
import { moduleTypesPath } from "./module-types-file.js";
import {
  fakeRun,
  packageAt,
  RUNNER,
  versionsWithLaunch,
  WINDOW_KEYS,
} from "./package.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { buildUpdate } from "./update-build.js";

// The examples run with `dekto dev` in their directories and from the root.

const ROOT = fileURLToPath(new URL("../../..", import.meta.url));

/** The arguments after `--dev` that `dekto dev` gives the runner in an example. */
const WINDOWS = {
  counter: ["--app", "dev.dekto.example.counter", "--title", "Counter"],
  stall: ["--title", "Stall"],
  testbench: [
    "--title",
    "Dekto test bench",
    "--width",
    "1280",
    "--height",
    "860",
    "--min-width",
    "300",
    "--min-height",
    "240",
  ],
  chat: [
    "--app",
    "dev.dekto.example.chat",
    "--title",
    "Chat",
    "--width",
    "960",
    "--height",
    "680",
    "--min-width",
    "560",
    "--min-height",
    "360",
  ],
  gallery: [
    "--app",
    "dev.dekto.example.gallery",
    "--title",
    "Gallery",
    "--width",
    "960",
    "--height",
    "640",
    "--min-width",
    "640",
    "--min-height",
    "440",
    "--titlebar",
    "transparent",
  ],
  "menu-bar": [
    "--app",
    "dev.dekto.example.menu-bar",
    "--title",
    "Focus Timer",
    "--width",
    "320",
    "--height",
    "220",
    "--menu-bar-app",
  ],
};

const scriptsOf = (directory: string) =>
  readManifest(join(directory, "package.json")).scripts;

const NATIVE = join(ROOT, "examples/native");

/**
 * What native's runner prints for `--module-types`. Its crate commits the line laid out by
 * biome as module-types.json, and its test compares that file with what the runner prints;
 * `JSON.stringify` gives the line back byte for byte, so the hash is the runner's.
 */
function nativeModuleTypes(): ModuleTypes {
  const laidOut = readFileSync(
    join(NATIVE, "native/module-types.json"),
    "utf8",
  );
  return readModuleTypes(
    new TextEncoder().encode(`${JSON.stringify(JSON.parse(laidOut))}\n`),
  );
}

/** The folder of the app `name`: the test bench, or one of `examples/`. */
const folderOf = (name: string) =>
  name === "testbench" ? name : `examples/${name}`;

test.each(Object.entries(WINDOWS))("%s", (name, window) => {
  const app = join(ROOT, folderOf(name));
  expect(scriptsOf(app)).toMatchObject({ dev: "dekto dev" });
  expect(existsSync(join(app, "node_modules/.bin/dekto"))).toBe(true);
  const settings = resolveSettings(app, app, readConfig(app), {});
  expect(existsSync(settings.entry)).toBe(true);
  expect(runnerArguments(settings)).toEqual(["--dev", ...window]);
  expect(scriptsOf(ROOT)).toMatchObject({
    [`dev:${name}`]: `pnpm --filter dekto-cli build && pnpm --dir ${folderOf(name)} dev`,
    // The production run has no development bundle and no reload.
    [name]: expect.stringMatching(
      new RegExp(
        `^pnpm build && .* ${folderOf(name)}/dist/${name}\\.js(?: --|$)`,
      ),
    ),
  });
  // The production run keeps its stored data under the app id `dekto dev` passes.
  if (settings.appId !== undefined)
    expect(scriptsOf(ROOT)).toMatchObject({
      [name]: expect.stringContaining(` --app ${settings.appId}`),
    });
});

test("the test bench has the same window in production", () => {
  expect(scriptsOf(ROOT)).toMatchObject({
    testbench: expect.stringContaining(
      ' --title "Dekto test bench" --width 1280 --height 860 --min-width 300 --min-height 240',
    ),
  });
});

test("menu-bar runs from the menu bar in production too, and dekto package makes a menu-bar-only app of it", async () => {
  expect(scriptsOf(ROOT)).toMatchObject({
    "menu-bar": expect.stringContaining(
      ' --title "Focus Timer" --width 320 --height 220 --menu-bar-app',
    ),
  });
  // As in package.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
  vi.stubEnv("NODE_PATH", "");
  onTestFinished(() => void vi.unstubAllEnvs());
  const example = join(ROOT, "examples/menu-bar");
  const { scripts, dekto, version } = readManifest(
    join(example, "package.json"),
  );
  expect(scripts).toMatchObject({ package: "dekto package" });
  if (!isObject(dekto)) throw new Error("menu-bar has no configuration");
  // A copy, since the command writes only inside the app.
  const root = realpathSync(temporaryDirectory());
  cpSync(join(example, "src"), join(root, "src"), { recursive: true });
  symlinkSync(join(example, "node_modules"), join(root, "node_modules"));
  const { run } = fakeRun(
    undefined,
    undefined,
    versionsWithLaunch({ window: WINDOW_KEYS, menuBarApp: true }),
  );
  const runner = join(root, "dekto-runner");
  writeFileSync(runner, RUNNER);
  const result = await packageAt({ root, runner }, { dekto, version, run });
  expect(result).toMatchObject({
    type: "packaged",
    name: "Focus Timer",
    version: "0.1.0",
    warnings: [],
  });
  const contents = join(root, "dist/Focus Timer.app/Contents");
  const launch = readFileSync(
    join(contents, "Resources/dekto/launch.json"),
    "utf8",
  );
  expect(JSON.parse(launch)).toEqual({
    format: 1,
    app: "dev.dekto.example.menu-bar",
    name: "Focus Timer",
    menuBarApp: true,
    window: { title: "Focus Timer", width: 320, height: 220 },
  });
  expect(readFileSync(join(contents, "Info.plist"), "utf8")).toContain(
    "\t<key>LSUIElement</key>\n\t<true/>\n",
  );
  const bundle = join(contents, "Resources/dekto/package/bundle.js");
  expect(readFileSync(bundle, "utf8")).toContain("Take a break.");
});

test("updates runs with dekto dev, and its production script sets up the update demo and runs the runner on it", () => {
  const app = join(ROOT, "examples/updates");
  expect(scriptsOf(app)).toMatchObject({ dev: "dekto dev" });
  expect(existsSync(join(app, "node_modules/.bin/dekto"))).toBe(true);
  const settings = resolveSettings(app, app, readConfig(app), {});
  expect(existsSync(settings.entry)).toBe(true);
  expect(settings.appId).toBe("dev.dekto.example.updates");
  expect(runnerArguments(settings)).toEqual([
    "--dev",
    "--app",
    "dev.dekto.example.updates",
    "--title",
    "Updates",
  ]);
  expect(scriptsOf(ROOT)).toMatchObject({
    "dev:updates":
      "pnpm --filter dekto-cli build && pnpm --dir examples/updates dev",
    // Its production run is a signed package with update settings, not dist/updates.js.
    updates: "pnpm build && node examples/updates/demo.mjs run",
  });
});

test("native runs with dekto dev, which builds its own runner crate, and declares both modules that crate registers", () => {
  const app = NATIVE;
  expect(scriptsOf(app)).toMatchObject({
    dev: "dekto dev",
    package: "dekto package",
  });
  expect(existsSync(join(app, "node_modules/.bin/dekto"))).toBe(true);
  const settings = resolveSettings(app, app, readConfig(app), {});
  expect(existsSync(settings.entry)).toBe(true);
  expect(settings.appId).toBe("dev.dekto.example.native");
  expect(settings.native?.crate).toBe("native");
  expect(existsSync(join(app, "native/Cargo.toml"))).toBe(true);
  expect(existsSync(join(app, "native/Cargo.lock"))).toBe(true);
  expect([...(settings.native?.modules ?? [])]).toEqual([
    ["greeting", 1],
    ["ticker", 1],
  ]);
  // The crate registers what package.json declares, each module's name and version, as
  // the types its runner prints say.
  expect([...moduleTypesVersions(nativeModuleTypes())]).toEqual([
    ...(settings.native?.modules ?? []),
  ]);
  expect(runnerArguments(settings)).toEqual([
    "--dev",
    "--app",
    "dev.dekto.example.native",
    "--title",
    "Native modules",
  ]);
  expect(scriptsOf(ROOT)).toMatchObject({
    "dev:native":
      "pnpm --filter dekto-cli build && pnpm --dir examples/native dev",
  });
});

test("native's declaration file is what dekto native types renders from its runner's module types, and its tsconfig includes it", () => {
  const settings = resolveSettings(NATIVE, NATIVE, readConfig(NATIVE), {});
  if (settings.native === undefined)
    throw new Error("native has no runner crate");
  const path = moduleTypesPath(NATIVE, settings.native);
  expect(path).toBe(join(NATIVE, "src/native-modules.d.ts"));
  const types = nativeModuleTypes();
  const declarations = readFileSync(path, "utf8");
  expect(readModuleTypesHeader(declarations)).toEqual({
    renderer: MODULE_TYPES_RENDERER,
    hash: types.hash,
    modules: moduleTypesVersions(types),
  });
  // biome leaves the renderer's text as it is, so the file is that text exactly.
  expect(declarations).toBe(renderModuleTypes(types));
  const tsconfig = JSON.parse(
    readFileSync(join(NATIVE, "tsconfig.json"), "utf8"),
  );
  expect(tsconfig.include).toContain("src/**/*.d.ts");
});

test("dekto build makes native a format 2 update that needs both modules", async () => {
  // As in update-build.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
  vi.stubEnv("NODE_PATH", "");
  onTestFinished(() => void vi.unstubAllEnvs());
  const app = NATIVE;
  const settings = resolveSettings(app, app, readConfig(app), {});
  const out = join(temporaryDirectory(), "update");
  const result = await buildUpdate(settings, await findDekto(settings), {
    sequence: 1,
    out,
  });
  expect(result.type).toBe("built");
  const manifest = JSON.parse(readFileSync(join(out, "manifest.json"), "utf8"));
  expect(manifest).toMatchObject({
    format: 2,
    app: "dev.dekto.example.native",
    sequence: 1,
    modules: { greeting: 1, ticker: 1 },
  });
  expect(Object.keys(manifest.modules)).toEqual(["greeting", "ticker"]);
});
