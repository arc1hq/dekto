import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, onTestFinished, test, vi } from "vitest";
import {
  readConfig,
  readManifest,
  resolveSettings,
  runnerArguments,
} from "./config.js";
import { findDekto } from "./dekto-package.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { buildUpdate } from "./update-build.js";

// The examples run with `dekto dev` in their directories and from the root.

const ROOT = fileURLToPath(new URL("../../..", import.meta.url));

/** The arguments after `--dev` that `dekto dev` gives the runner in an example. */
const WINDOWS = {
  counter: ["--app", "dev.dekto.example.counter", "--title", "Counter"],
  stall: ["--title", "Stall"],
  gallery: [
    "--title",
    "Dekto gallery",
    "--width",
    "1280",
    "--height",
    "860",
    "--min-width",
    "300",
    "--min-height",
    "240",
  ],
};

const scriptsOf = (directory: string) =>
  readManifest(join(directory, "package.json")).scripts;

test.each(Object.entries(WINDOWS))("%s", (name, window) => {
  const app = join(ROOT, "examples", name);
  expect(scriptsOf(app)).toMatchObject({ dev: "dekto dev" });
  expect(existsSync(join(app, "node_modules/.bin/dekto"))).toBe(true);
  const settings = resolveSettings(app, app, readConfig(app), {});
  expect(existsSync(settings.entry)).toBe(true);
  expect(runnerArguments(settings)).toEqual(["--dev", ...window]);
  expect(scriptsOf(ROOT)).toMatchObject({
    [`dev:${name}`]: `pnpm --filter dekto-cli build && pnpm --dir examples/${name} dev`,
    // The production run has no development bundle and no reload.
    [name]: expect.stringMatching(
      new RegExp(
        `^pnpm build && .* examples/${name}/dist/${name}\\.js(?: --|$)`,
      ),
    ),
  });
  // The production run keeps its stored data under the app id `dekto dev` passes.
  if (settings.appId !== undefined)
    expect(scriptsOf(ROOT)).toMatchObject({
      [name]: expect.stringContaining(` --app ${settings.appId}`),
    });
});

test("the gallery has the same window in production", () => {
  expect(scriptsOf(ROOT)).toMatchObject({
    gallery: expect.stringContaining(
      ' --title "Dekto gallery" --width 1280 --height 860 --min-width 300 --min-height 240',
    ),
  });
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
  const app = join(ROOT, "examples/native");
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
  // The crate registers what package.json declares: each module's name and version.
  const sources = ["main.rs", "ticker.rs"]
    .map((file) => readFileSync(join(app, "native/src", file), "utf8"))
    .join("\n");
  for (const [name, version] of settings.native?.modules ?? [])
    expect(sources).toMatch(
      new RegExp(
        `fn name\\(&self\\) -> &'static str \\{\\s*"${name}"\\s*\\}\\s*fn version\\(&self\\) -> u32 \\{\\s*${version}\\s*\\}`,
      ),
    );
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

test("dekto build makes native a format 2 update that needs both modules", async () => {
  // As in update-build.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
  vi.stubEnv("NODE_PATH", "");
  onTestFinished(() => void vi.unstubAllEnvs());
  const app = join(ROOT, "examples/native");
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
