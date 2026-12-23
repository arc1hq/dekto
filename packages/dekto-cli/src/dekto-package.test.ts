import { mkdirSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { afterAll, beforeAll, describe, expect, test, vi } from "vitest";
import { ConfigError } from "./config.js";
import { findDekto } from "./dekto-package.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const NEEDS = { protocol: 53, hostInterface: 3 };

/** A package.json like dekto's, with some members replaced. */
const manifest = (changes: object = {}) =>
  JSON.stringify({
    name: "@dekto/core",
    version: "0.4.0",
    exports: "./src/index.ts",
    dektoRunner: NEEDS,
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

/** A package of the name `@dekto/core` in `directory`, whose code cannot run. */
const dektoIn = (directory: string, changes?: object) => ({
  [`${directory}/package.json`]: manifest(changes),
  [`${directory}/src/index.ts`]: "throw new Error('it ran')",
});

const APP = { "app/package.json": "{}", "app/src/index.tsx": "" };

const find = (root: string, entry = "app/src/index.tsx") =>
  findDekto({ app: join(root, "app"), entry: join(root, entry) });

// pnpm's shims put this repository's own packages in NODE_PATH, which esbuild follows. Its
// process reads it once, when the first test starts it.
beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

describe("findDekto", () => {
  test("reads what the nearest dekto states, and runs nothing of it", async () => {
    const root = directoryWith({
      ...APP,
      ...dektoIn("node_modules/@dekto/core", { version: "0.1.0" }),
      ...dektoIn("app/node_modules/@dekto/core"),
    });
    expect(await find(root)).toEqual({
      directory: join(root, "app/node_modules/@dekto/core"),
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
          ...dektoIn("app/node_modules/@dekto/core", {
            exports: "./missing.ts",
          }),
        }),
      ),
    ).toBeNull();
  });

  test("resolves from where the entry really is", async () => {
    const root = directoryWith({
      ...APP,
      ...dektoIn("app/node_modules/@dekto/core", { version: "0.1.0" }),
      "shared/src/index.tsx": "",
      ...dektoIn("shared/node_modules/@dekto/core"),
    });
    symlinkSync(
      join(root, "shared/src/index.tsx"),
      join(root, "app/src/linked.tsx"),
    );
    expect(await find(root, "app/src/linked.tsx")).toMatchObject({
      directory: join(root, "shared/node_modules/@dekto/core"),
    });
  });

  test("follows a linked package, as pnpm installs it", async () => {
    const root = directoryWith({ ...APP, ...dektoIn("store/dekto") });
    mkdirSync(join(root, "app/node_modules/@dekto"), { recursive: true });
    symlinkSync(
      join(root, "store/dekto"),
      join(root, "app/node_modules/@dekto/core"),
    );
    expect(await find(root)).toMatchObject({
      directory: join(root, "store/dekto"),
    });
  });

  test("follows the app's tsconfig paths, as the bundle does", async () => {
    const root = directoryWith({
      ...APP,
      ...dektoIn("app/node_modules/@dekto/core", { version: "0.1.0" }),
      ...dektoIn("elsewhere/dekto"),
      "app/tsconfig.json":
        '{"compilerOptions":{"paths":{"@dekto/core":["../elsewhere/dekto/src/index.ts"]}}}',
    });
    expect(await find(root)).toMatchObject({
      directory: join(root, "elsewhere/dekto"),
    });
  });

  test("resolves under the bundle's conditions", async () => {
    const root = directoryWith({
      ...APP,
      ...dektoIn("app/node_modules/@dekto/core", {
        exports: {
          browser: "./browser/src/index.ts",
          default: "./src/index.ts",
        },
      }),
      ...dektoIn("app/node_modules/@dekto/core/browser", { version: "0.1.0" }),
    });
    expect(await find(root)).toMatchObject({ version: "0.4.0" });
  });

  test.each([
    { dektoRunner: undefined },
    { dektoRunner: 53 },
    { dektoRunner: null },
    { dektoRunner: { protocol: 53 } },
    { dektoRunner: { hostInterface: 3 } },
    { dektoRunner: { protocol: "53", hostInterface: 3 } },
    { dektoRunner: { protocol: 53, hostInterface: 3.5 } },
    { version: undefined },
  ])("a dekto that lacks a version is refused by name: %o", async (changes) => {
    const root = directoryWith({
      ...APP,
      ...dektoIn("app/node_modules/@dekto/core", changes),
    });
    await expect(find(root)).rejects.toThrow(
      new ConfigError(
        `${root}/app/node_modules/@dekto/core/package.json does not say which runner its @dekto/core needs ("dektoRunner"); install @dekto/core and dekto-cli of the same release`,
      ),
    );
  });
});
