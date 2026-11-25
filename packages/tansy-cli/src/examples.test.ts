import { existsSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import {
  readConfig,
  readManifest,
  resolveSettings,
  runnerArguments,
} from "./config.js";

// The examples run with `tansy dev` in their directories and from the root.

const ROOT = fileURLToPath(new URL("../../..", import.meta.url));

/** The window arguments `tansy dev` gives the runner in an example. */
const WINDOWS = {
  counter: ["--title", "Counter"],
  stall: ["--title", "Stall"],
  gallery: ["--title", "Tansy gallery", "--width", "1280", "--height", "860"],
};

const scriptsOf = (directory: string) =>
  readManifest(join(directory, "package.json")).scripts;

test.each(Object.entries(WINDOWS))("%s", (name, window) => {
  const app = join(ROOT, "examples", name);
  expect(scriptsOf(app)).toMatchObject({ dev: "tansy dev" });
  expect(existsSync(join(app, "node_modules/.bin/tansy"))).toBe(true);
  const settings = resolveSettings(app, app, readConfig(app), {});
  expect(existsSync(settings.entry)).toBe(true);
  expect(runnerArguments(settings)).toEqual(["--dev", ...window]);
  expect(scriptsOf(ROOT)).toMatchObject({
    [`dev:${name}`]: `pnpm --filter tansy-cli build && pnpm --dir examples/${name} dev`,
    // The production run has no development bundle and no reload.
    [name]: expect.stringMatching(
      new RegExp(
        `^pnpm build && .* examples/${name}/dist/${name}\\.js(?: --title|$)`,
      ),
    ),
  });
});

test("the gallery has the same window in production", () => {
  expect(scriptsOf(ROOT)).toMatchObject({
    gallery: expect.stringContaining(
      ' --title "Tansy gallery" --width 1280 --height 860',
    ),
  });
});
