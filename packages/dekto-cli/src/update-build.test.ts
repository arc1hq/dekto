import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { ConfigError } from "./config.js";
import { findDekto } from "./dekto-package.js";
import { dektoFiles } from "./dev-run.test-helper.js";
import type { NativeConfig } from "./native-modules.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { testSigningKey, writeFiles } from "./update.test-helper.js";
import { buildUpdate, mapPath } from "./update-build.js";
import { openPackage } from "./update-package.js";
import { publish } from "./update-source.js";

const ENTRY = `import "dekto";
if (process.env.NODE_ENV !== "production") globalThis.developmentOnly = true;
const greeting: string = "hello from the update";
globalThis.greeting = greeting;
`;

/** An app that imports a `dekto` with this repository's package.json. */
function app(files: Readonly<Record<string, string>> = {}): string {
  const root = realpathSync(temporaryDirectory());
  writeFiles(root, {
    "package.json": JSON.stringify({ dekto: { app: "com.example.notes" } }),
    "src/index.tsx": ENTRY,
    "assets/logo.png": "logo",
    ...dektoFiles(),
    ...files,
  });
  return root;
}

async function buildApp(
  root: string,
  appId: string | null = "com.example.notes",
  native?: NativeConfig,
) {
  const settings = {
    app: root,
    entry: join(root, "src/index.tsx"),
    ...(appId === null ? {} : { appId }),
    ...(native === undefined ? {} : { native }),
  };
  return buildUpdate(settings, await findDekto(settings), {
    sequence: 7,
    out: join(root, "dist/update"),
  });
}

function runnerOfThisRepository(): { protocol: number; hostInterface: number } {
  const path = new URL("../../dekto/package.json", import.meta.url);
  return JSON.parse(readFileSync(path, "utf8")).dektoRunner;
}

// As in dekto-package.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

test("builds a minified production bundle and the assets into a package, the map beside it", async () => {
  const root = app();
  const result = await buildApp(root);
  const out = join(root, "dist/update");
  expect(result).toMatchObject({
    type: "built",
    out,
    map: join(root, "dist/update.map/bundle.js.map"),
    warnings: [],
  });
  expect(mapPath(out)).toBe(join(root, "dist/update.map/bundle.js.map"));
  expect(readdirSync(out, { recursive: true }).sort()).toEqual([
    "assets",
    "assets/logo.png",
    "bundle.js",
    "manifest.json",
  ]);
  const bundle = readFileSync(join(out, "bundle.js"), "utf8");
  expect(bundle).toContain('"hello from the update"');
  expect(bundle).not.toContain("developmentOnly");
  expect(bundle).not.toContain("sourceMappingURL");
  // Minified: one statement line and a final newline.
  expect(bundle.trimEnd().split("\n")).toHaveLength(1);
  const map = JSON.parse(readFileSync(mapPath(out), "utf8"));
  expect(map.sources).toContain("../../src/index.tsx");
  const { manifest } = openPackage(out);
  expect(manifest).toMatchObject({
    app: "com.example.notes",
    sequence: 7,
    ...runnerOfThisRepository(),
  });
  expect(manifest.files.map(({ path }) => path)).toEqual(["assets/logo.png"]);
  expect(publish(out, testSigningKey(), join(root, "source")).sequence).toBe(7);
});

test("an app without an id is refused before anything is bundled", async () => {
  const root = app();
  await expect(buildApp(root, null)).rejects.toThrow(
    new ConfigError(
      'an update names its app: set package.json "dekto".app, for example "com.example.notes"',
    ),
  );
  expect(existsSync(join(root, "dist"))).toBe(false);
});

test("an app where no dekto resolves is refused", async () => {
  const root = realpathSync(temporaryDirectory());
  writeFiles(root, {
    "package.json": "{}",
    "src/index.tsx": "globalThis.ok = 1;\n",
  });
  await expect(buildApp(root)).rejects.toThrow(
    "no dekto resolves from the app's entry, so the runner an update needs is unknown; install dekto",
  );
});

test("a build error writes nothing and says where", async () => {
  const root = app({ "src/index.tsx": 'import "dekto";\nconst = 1;\n' });
  const result = await buildApp(root);
  expect(result.type).toBe("failed");
  if (result.type !== "failed") return;
  expect(result.errors[0]).toMatchObject({
    kind: "build",
    frames: [
      expect.objectContaining({
        location: expect.objectContaining({ line: 2 }),
      }),
    ],
  });
  expect(existsSync(join(root, "dist"))).toBe(false);
});

test("an asset the package cannot carry fails the build by name", async () => {
  const root = app({ "assets/my logo.png": "x" });
  await expect(buildApp(root)).rejects.toThrow(
    "assets/my logo.png cannot ship in an update",
  );
  expect(existsSync(join(root, "dist/update"))).toBe(false);
});

test("an app that needs native modules gets a format 2 manifest stating them sorted, and one that needs none format 1 as before", async () => {
  const manifestOf = async (native?: NativeConfig) => {
    const root = app();
    await buildApp(root, "com.example.notes", native);
    const out = join(root, "dist/update");
    return {
      text: readFileSync(join(out, "manifest.json"), "utf8"),
      published: () => publish(out, testSigningKey(), join(root, "source")),
    };
  };
  const without = await manifestOf();
  expect(JSON.parse(without.text)).toMatchObject({ format: 1 });
  expect(without.text).not.toContain("modules");
  const none = await manifestOf({ crate: "native", modules: new Map() });
  expect(none.text).toBe(without.text);
  const needing = await manifestOf({
    crate: "native",
    modules: new Map([
      ["zip", 3],
      ["echo", 1],
    ]),
  });
  expect(needing.text).toBe(
    without.text
      .replace('"format": 1', '"format": 2')
      .replace(
        /\n {2}\]\n\}\n$/,
        '\n  ],\n  "modules": {\n    "echo": 1,\n    "zip": 3\n  }\n}\n',
      ),
  );
  // dekto publish signs either format.
  expect(without.published().sequence).toBe(7);
  expect(needing.published().sequence).toBe(7);
});
