import {
  cpSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { PIXEL_PNG, testSigningKey, writeFiles } from "./update.test-helper.js";
import { publicKeyText } from "./update-keys.js";
import { writePackage } from "./update-package.js";
import { publish } from "./update-source.js";

// fixtures/updates/hello is a package as `dekto build` and `dekto publish` write it, signed
// with the test-only key, and fixtures/updates/hello-modules the same package needing the
// native module echo at version 1 or newer (format 2); crates/dekto-updates/tests/fixture.rs
// verifies both with the Rust verifier. DEKTO_UPDATE_GOLDENS=1 writes them again, as after
// a dektoRunner bump.

const FIXTURES = fileURLToPath(
  new URL("../../../fixtures/updates/", import.meta.url),
);
const FIXTURE = join(FIXTURES, "hello");
const MODULES_FIXTURE = join(FIXTURES, "hello-modules");
const PUBLIC_KEY = join(FIXTURES, "test-key.pub");

/** The modules hello-modules needs. */
const MODULES: ReadonlyMap<string, number> = new Map([["echo", 1]]);

const APP_ID = "dev.dekto.test";

/** A bundle whose bytes biome leaves alone, since the fixture's bytes are signed. */
const BUNDLE = 'globalThis.message = "hello";\n';

function dektoRunner(): { protocol: number; hostInterface: number } {
  const path = new URL("../../dekto/package.json", import.meta.url);
  return JSON.parse(readFileSync(path, "utf8")).dektoRunner;
}

/** Every file below `directory`, by its relative path; text as text. */
function tree(directory: string): Record<string, string> {
  const files: Record<string, string> = {};
  for (const entry of readdirSync(directory, {
    recursive: true,
    withFileTypes: true,
  })) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    const bytes = readFileSync(path);
    files[relative(directory, path)] = /\.(json|sig|js)$/.test(entry.name)
      ? bytes.toString("utf8")
      : `base64:${bytes.toString("base64")}`;
  }
  return Object.fromEntries(Object.entries(files).sort());
}

/** The fixture as `dekto build` and `dekto publish` write it, needing `modules` if any. */
function publishFixture(modules?: ReadonlyMap<string, number>): string {
  const root = temporaryDirectory();
  writeFiles(root, { "app/assets/pixel.png": PIXEL_PNG });
  writePackage(join(root, "package"), {
    app: APP_ID,
    sequence: 1,
    runner: dektoRunner(),
    bundle: Buffer.from(BUNDLE),
    assets: join(root, "app/assets"),
    ...(modules === undefined ? {} : { modules }),
  });
  const { directory } = publish(
    join(root, "package"),
    testSigningKey(),
    join(root, "source"),
  );
  return directory;
}

test("fixtures/updates/hello is what dekto build and dekto publish write with the test key", () => {
  const published = publishFixture();
  const publicKey = publicKeyText(testSigningKey());
  if (process.env.DEKTO_UPDATE_GOLDENS === "1") {
    rmSync(FIXTURE, { recursive: true, force: true });
    cpSync(published, FIXTURE, { recursive: true });
    // No newline: the file is exactly the text the runner's --update-key takes.
    writeFileSync(PUBLIC_KEY, publicKey);
  }
  expect(tree(FIXTURE)).toEqual(tree(published));
  expect(readFileSync(PUBLIC_KEY, "utf8")).toBe(publicKey);
});

test("fixtures/updates/hello-modules is the same package needing echo 1, which dekto build writes as format 2", () => {
  const published = publishFixture(MODULES);
  if (process.env.DEKTO_UPDATE_GOLDENS === "1") {
    rmSync(MODULES_FIXTURE, { recursive: true, force: true });
    cpSync(published, MODULES_FIXTURE, { recursive: true });
  }
  expect(tree(MODULES_FIXTURE)).toEqual(tree(published));
  const plain = readFileSync(join(FIXTURE, "manifest.json"), "utf8");
  expect(readFileSync(join(MODULES_FIXTURE, "manifest.json"), "utf8")).toBe(
    plain
      .replace('"format": 1', '"format": 2')
      .replace(
        /\n {2}\]\n\}\n$/,
        '\n  ],\n  "modules": {\n    "echo": 1\n  }\n}\n',
      ),
  );
});

test("the fixtures are built for the runner packages/dekto needs, so a bump regenerates them", () => {
  for (const fixture of [FIXTURE, MODULES_FIXTURE]) {
    const manifest = JSON.parse(
      readFileSync(join(fixture, "manifest.json"), "utf8"),
    );
    expect(
      {
        protocol: manifest.protocol,
        hostInterface: manifest.hostInterface,
      },
      "run this test with DEKTO_UPDATE_GOLDENS=1 to write fixtures/updates again",
    ).toEqual(dektoRunner());
  }
});
