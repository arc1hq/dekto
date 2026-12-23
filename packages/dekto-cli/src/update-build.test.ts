import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
} from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { ConfigError, type NativeSettings } from "./config.js";
import { findDekto } from "./dekto-package.js";
import { dektoFiles } from "./dev-run.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { testSigningKey, writeFiles } from "./update.test-helper.js";
import { buildUpdate, mapPath } from "./update-build.js";
import { openPackage } from "./update-package.js";
import { publish } from "./update-source.js";

const ENTRY = `import "@dekto/core";
if (process.env.NODE_ENV !== "production") globalThis.developmentOnly = true;
const greeting: string = "hello from the update";
globalThis.greeting = greeting;
`;

/** An app that imports a `@dekto/core` with this repository's package.json. */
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
  native?: NativeSettings,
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

test("a directory above the app with a * in its name changes nothing", async () => {
  const bundleAt = async (root: string) => {
    expect(await buildApp(root)).toMatchObject({ type: "built" });
    return readFileSync(join(root, "dist/update/bundle.js"), "utf8");
  };
  const plain = app();
  const starred = join(realpathSync(temporaryDirectory()), "a *b/app");
  cpSync(plain, starred, { recursive: true });
  expect(await bundleAt(starred)).toBe(await bundleAt(plain));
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
    "no @dekto/core resolves from the app's entry, so the runner an update needs is unknown; install @dekto/core",
  );
});

test("a build error writes nothing and says where", async () => {
  const root = app({ "src/index.tsx": 'import "@dekto/core";\nconst = 1;\n' });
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
  const manifestOf = async (native?: NativeSettings) => {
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

/** A declaration file dekto wrote; its header states files 2, settings 1 and legacy 3. */
const GENERATED_TYPES = readFileSync(
  new URL(
    "../../../fixtures/module-types/example.d.ts.golden",
    import.meta.url,
  ),
  "utf8",
);

/** `"dekto".native` needing files 1, legacy 2 and settings 1, with `types` if given. */
function needing(types?: string): NativeSettings {
  return {
    crate: "native",
    modules: new Map([
      ["settings", 1],
      ["legacy", 2],
      ["files", 1],
    ]),
    ...(types === undefined ? {} : { types }),
  };
}

/** The warning for a module the types state at `version`, newer than the `needed` one. */
function newer(name: string, version: number, needed: number, types: string) {
  return {
    kind: "warning",
    title: "A native module is newer than the app needs",
    message: `The app's runner has ${name} ${version}, but package.json "dekto".native needs only ${name} ${needed}; the types in ${types} are ${name} ${version}'s, so a bundle that uses what ${name} ${version} added fails on a runner with ${name} ${needed}. Raise "dekto".native.modules.${name} to ${version}, or use only what ${name} ${needed} has.`,
    frames: [],
    excerpt: null,
    componentStack: [],
    truncated: false,
  };
}

test("each module the types file's header states newer than package.json needs is a warning, by name", async () => {
  const root = app({ "src/native-modules.d.ts": GENERATED_TYPES });
  const result = await buildApp(root, "com.example.notes", needing());
  expect(result).toMatchObject({
    type: "built",
    warnings: [
      newer("files", 2, 1, "src/native-modules.d.ts"),
      newer("legacy", 3, 2, "src/native-modules.d.ts"),
    ],
  });
  // The minimum is what the update states; the warning changes nothing it signs.
  const { manifest } = openPackage(join(root, "dist/update"));
  expect(manifest.modules).toEqual(
    new Map([
      ["files", 1],
      ["legacy", 2],
      ["settings", 1],
    ]),
  );
  const elsewhere = app({ "types/native.d.ts": GENERATED_TYPES });
  const named = await buildApp(
    elsewhere,
    "com.example.notes",
    needing("types/native.d.ts"),
  );
  expect(named).toMatchObject({
    warnings: [
      newer("files", 2, 1, "types/native.d.ts"),
      newer("legacy", 3, 2, "types/native.d.ts"),
    ],
  });
});

test.each([
  ["there is no types file", {}],
  [
    "the types file has no header dekto wrote",
    { "src/native-modules.d.ts": "// files@9\nexport {};\n" },
  ],
])(
  "without a header to read, as when %s, nothing is said",
  async (_, files) => {
    const result = await buildApp(app(files), "com.example.notes", needing());
    expect(result).toMatchObject({ type: "built", warnings: [] });
  },
);

test("a types file that cannot be read is a warning, and the update is built", async () => {
  const root = app();
  mkdirSync(join(root, "src/native-modules.d.ts"));
  const result = await buildApp(root, "com.example.notes", needing());
  expect(result).toMatchObject({
    type: "built",
    warnings: [
      {
        kind: "warning",
        title: "The module types were not read",
        message: expect.stringMatching(
          /^cannot read src\/native-modules\.d\.ts \(.*EISDIR.*\), so the module versions its types are of were not compared with package.json "dekto".native$/,
        ),
      },
    ],
  });
});

test("a types file outside the app is refused before anything is bundled", async () => {
  const root = app();
  await expect(
    buildApp(root, "com.example.notes", needing("../outside.d.ts")),
  ).rejects.toThrow(ConfigError);
  expect(existsSync(join(root, "dist"))).toBe(false);
});
