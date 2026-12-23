import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// What `pnpm pack` takes into each tarball, by the package's own package.json.

const PACKAGES = fileURLToPath(new URL("../..", import.meta.url));

/**
 * The files of the packed package and their modes, for these files next to its manifest,
 * and the manifest as packed.
 */
function packedWithManifest(name: string, files: readonly string[]) {
  const directory = temporaryDirectory();
  const {
    name: _name,
    optionalDependencies: _workspaceOnly,
    // A prepack script builds or checks the real package, not these empty files.
    scripts: _scripts,
    ...manifest
  } = JSON.parse(readFileSync(join(PACKAGES, name, "package.json"), "utf8"));
  writeFileSync(
    join(directory, "package.json"),
    JSON.stringify({ name: "packed", ...manifest }),
  );
  for (const file of files) {
    mkdirSync(dirname(join(directory, file)), { recursive: true });
    writeFileSync(join(directory, file), "");
  }
  execFileSync("pnpm", ["pack"], { cwd: directory, stdio: "pipe" });
  const tarball = `packed-${manifest.version}.tgz`;
  const read = (flags: string, ...members: readonly string[]) =>
    execFileSync("tar", [flags, tarball, ...members], {
      cwd: directory,
      encoding: "utf8",
    });
  const listing = read("-tvzf")
    .trimEnd()
    .split("\n")
    .map((line) => `${line.slice(0, 10)} ${line.split(" package/").at(-1)}`)
    .sort();
  const packedManifest: Record<string, unknown> = JSON.parse(
    read("-xzOf", "package/package.json"),
  );
  return { listing, manifest: packedManifest };
}

/** The files of the packed package and their modes. */
function packed(name: string, files: readonly string[]) {
  return packedWithManifest(name, files).listing;
}

test("a packed dekto is its build, which its exports name, without sources or tests", () => {
  const { listing, manifest } = packedWithManifest("dekto", [
    "build.ts",
    "tsconfig.build.json",
    "src/index.ts",
    "src/list.test.ts",
    "dist/index.js",
    "dist/index.d.ts",
  ]);
  expect(listing).toEqual([
    "-rw-r--r-- dist/index.d.ts",
    "-rw-r--r-- dist/index.js",
    "-rw-r--r-- package.json",
  ]);
  expect(manifest.exports).toEqual({
    ".": { types: "./dist/index.d.ts", default: "./dist/index.js" },
  });
  expect(manifest.types).toBe("./dist/index.d.ts");
  expect(manifest).not.toHaveProperty("publishConfig");
});

test("a packed CLI is its build, with the error screen's sources and the refresh runtime's licence", () => {
  expect(
    packed("dekto-cli", [
      "bin/dekto.mjs",
      "dist/main.js",
      "dist/error-screen/index.tsx",
      "dist/refresh-runtime/runtime.js",
      "dist/refresh-runtime/LICENSE-react-refresh",
      "src/main.ts",
      "src/error-screen/index.tsx",
    ]),
  ).toEqual([
    "-rw-r--r-- dist/error-screen/index.tsx",
    "-rw-r--r-- dist/main.js",
    "-rw-r--r-- dist/refresh-runtime/LICENSE-react-refresh",
    "-rw-r--r-- dist/refresh-runtime/runtime.js",
    "-rw-r--r-- package.json",
    "-rwxr-xr-x bin/dekto.mjs",
  ]);
});

test("a packed runner is its manifest, a binary that can be run and its third-party notices", () => {
  expect(
    packed("runner-darwin-arm64", [
      "bin/dekto-runner",
      "bin/runner.json",
      ".bin-x/dekto-runner",
      "THIRD-PARTY-NOTICES.txt",
    ]),
  ).toEqual([
    "-rw-r--r-- THIRD-PARTY-NOTICES.txt",
    "-rw-r--r-- bin/runner.json",
    "-rw-r--r-- package.json",
    "-rwxr-xr-x bin/dekto-runner",
  ]);
});
