import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// What `pnpm pack` takes into each tarball, by the package's own package.json.

const PACKAGES = fileURLToPath(new URL("../..", import.meta.url));

/** The files of the packed package and their modes, for these files next to its manifest. */
function packed(name: string, files: readonly string[]) {
  const directory = temporaryDirectory();
  const {
    name: _name,
    optionalDependencies: _workspaceOnly,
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
  const listing = execFileSync("tar", ["-tvzf", "packed-0.0.0.tgz"], {
    cwd: directory,
    encoding: "utf8",
  });
  return listing
    .trimEnd()
    .split("\n")
    .map((line) => `${line.slice(0, 10)} ${line.split(" package/").at(-1)}`)
    .sort();
}

test("a packed CLI is its build and the error screen's sources, without tests", () => {
  expect(
    packed("tansy-cli", [
      "bin/tansy.mjs",
      "dist/main.js",
      "src/main.ts",
      "src/error-screen/index.tsx",
      "src/error-screen/index.test.tsx",
      "src/error-screen/parts/frame.ts",
      "src/error-screen/parts/frame.test.ts",
      "src/error-screen/parts/frame.test-helper.tsx",
    ]),
  ).toEqual([
    "-rw-r--r-- dist/main.js",
    "-rw-r--r-- package.json",
    "-rw-r--r-- src/error-screen/index.tsx",
    "-rw-r--r-- src/error-screen/parts/frame.ts",
    "-rwxr-xr-x bin/tansy.mjs",
  ]);
});

test("a packed runner is its manifest and a binary that can be run", () => {
  expect(
    packed("runner-darwin-arm64", [
      "bin/tansy-runner",
      "bin/runner.json",
      ".bin-x/tansy-runner",
    ]),
  ).toEqual([
    "-rw-r--r-- bin/runner.json",
    "-rw-r--r-- package.json",
    "-rwxr-xr-x bin/tansy-runner",
  ]);
});
