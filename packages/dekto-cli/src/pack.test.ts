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

test("a packed runner is its manifest and a binary that can be run", () => {
  expect(
    packed("runner-darwin-arm64", [
      "bin/dekto-runner",
      "bin/runner.json",
      ".bin-x/dekto-runner",
    ]),
  ).toEqual([
    "-rw-r--r-- bin/runner.json",
    "-rw-r--r-- package.json",
    "-rwxr-xr-x bin/dekto-runner",
  ]);
});
