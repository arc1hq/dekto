import { mkdirSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { afterAll, beforeAll, describe, expect, test, vi } from "vitest";
import { ConfigError } from "./config.js";
import { findTansy } from "./tansy-package.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const NEEDS = { protocol: 53, hostInterface: 3 };

/** A package.json like tansy's, with some members replaced. */
const manifest = (changes: object = {}) =>
  JSON.stringify({
    name: "tansy",
    version: "0.4.0",
    exports: "./src/index.ts",
    tansyRunner: NEEDS,
    ...changes,
  });

/** Writes files below a fresh directory. */
function directoryWith(files: Readonly<Record<string, string>>): string {
  const root = realpathSync(temporaryDirectory());
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
}

/** A package of the name `tansy` in `directory`, whose code cannot run. */
const tansyIn = (directory: string, changes?: object) => ({
  [`${directory}/package.json`]: manifest(changes),
  [`${directory}/src/index.ts`]: "throw new Error('it ran')",
});

const APP = { "app/package.json": "{}", "app/src/index.tsx": "" };

const find = (root: string, entry = "app/src/index.tsx") =>
  findTansy({ app: join(root, "app"), entry: join(root, entry) });

// pnpm's shims put this repository's own packages in NODE_PATH, which esbuild follows. Its
// process reads it once, when the first test starts it.
beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

describe("findTansy", () => {
  test("reads what the nearest tansy states, and runs nothing of it", async () => {
    const root = directoryWith({
      ...APP,
      ...tansyIn("node_modules/tansy", { version: "0.1.0" }),
      ...tansyIn("app/node_modules/tansy"),
    });
    expect(await find(root)).toEqual({
      directory: join(root, "app/node_modules/tansy"),
      version: "0.4.0",
      ...NEEDS,
    });
  });

  test("finds none where a build would find none", async () => {
    expect(await find(directoryWith(APP))).toBeNull();
    expect(
      await find(
        directoryWith({
          ...APP,
          ...tansyIn("app/node_modules/tansy", { exports: "./missing.ts" }),
        }),
      ),
    ).toBeNull();
  });

  test("resolves from where the entry really is", async () => {
    const root = directoryWith({
      ...APP,
      ...tansyIn("app/node_modules/tansy", { version: "0.1.0" }),
      "shared/src/index.tsx": "",
      ...tansyIn("shared/node_modules/tansy"),
    });
    symlinkSync(
      join(root, "shared/src/index.tsx"),
      join(root, "app/src/linked.tsx"),
    );
    expect(await find(root, "app/src/linked.tsx")).toMatchObject({
      directory: join(root, "shared/node_modules/tansy"),
    });
  });

  test("follows a linked package, as pnpm installs it", async () => {
    const root = directoryWith({ ...APP, ...tansyIn("store/tansy") });
    mkdirSync(join(root, "app/node_modules"));
    symlinkSync(
      join(root, "store/tansy"),
      join(root, "app/node_modules/tansy"),
    );
    expect(await find(root)).toMatchObject({
      directory: join(root, "store/tansy"),
    });
  });

  test("follows the app's tsconfig paths, as the bundle does", async () => {
    const root = directoryWith({
      ...APP,
      ...tansyIn("app/node_modules/tansy", { version: "0.1.0" }),
      ...tansyIn("elsewhere/tansy"),
      "app/tsconfig.json":
        '{"compilerOptions":{"paths":{"tansy":["../elsewhere/tansy/src/index.ts"]}}}',
    });
    expect(await find(root)).toMatchObject({
      directory: join(root, "elsewhere/tansy"),
    });
  });

  test("resolves under the bundle's conditions", async () => {
    const root = directoryWith({
      ...APP,
      ...tansyIn("app/node_modules/tansy", {
        exports: {
          browser: "./browser/src/index.ts",
          default: "./src/index.ts",
        },
      }),
      ...tansyIn("app/node_modules/tansy/browser", { version: "0.1.0" }),
    });
    expect(await find(root)).toMatchObject({ version: "0.4.0" });
  });

  test.each([
    { tansyRunner: undefined },
    { tansyRunner: 53 },
    { tansyRunner: null },
    { tansyRunner: { protocol: 53 } },
    { tansyRunner: { hostInterface: 3 } },
    { tansyRunner: { protocol: "53", hostInterface: 3 } },
    { tansyRunner: { protocol: 53, hostInterface: 3.5 } },
    { version: undefined },
  ])("a tansy that lacks a version is refused by name: %o", async (changes) => {
    const root = directoryWith({
      ...APP,
      ...tansyIn("app/node_modules/tansy", changes),
    });
    await expect(find(root)).rejects.toThrow(
      new ConfigError(
        `${root}/app/node_modules/tansy/package.json does not say which runner its tansy needs ("tansyRunner"); install tansy and tansy-cli of the same release`,
      ),
    );
  });
});
