import { hash } from "node:crypto";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// The runner package's prepack: `pnpm pack` stops here unless bin/ holds the runner that
// `pnpm build:runner` made for this release, speaking what this release's dekto needs.

const PACKAGES = new URL("../packages/", import.meta.url);
const TARGET = "darwin-arm64";
const REBUILD = "run pnpm build:runner";

/**
 * @typedef {{ version: string, protocol: number, hostInterface: number }} Release
 * @typedef {{ bytes: number, sha256: string }} Binary
 */

/**
 * Why the runner package must not be packed, or `null` if it may.
 *
 * @param {{ release: Release, manifest: unknown, binary: Binary | null }} found
 *   `release` is the package's version and what its dekto needs; `manifest` is
 *   bin/runner.json as parsed (`null` when missing); `binary` is bin/dekto-runner.
 * @returns {string | null}
 */
export function runnerRefusal({ release, manifest, binary }) {
  if (manifest === null) return `bin/runner.json is missing; ${REBUILD}`;
  if (binary === null) return `bin/dekto-runner is missing; ${REBUILD}`;
  if (typeof manifest !== "object" || Array.isArray(manifest))
    return `bin/runner.json is not an object; ${REBUILD}`;
  const { target, version, protocol, hostInterface, bytes, sha256 } = manifest;
  if (bytes !== binary.bytes || sha256 !== binary.sha256)
    return `bin/dekto-runner is not the binary bin/runner.json describes; ${REBUILD}`;
  if (target !== TARGET)
    return `bin/runner.json is for ${target}, this package for ${TARGET}; ${REBUILD} on an Apple silicon Mac`;
  if (version !== release.version)
    return `the runner in bin/ is ${version}, the package ${release.version}; ${REBUILD}`;
  if (protocol !== release.protocol || hostInterface !== release.hostInterface)
    return `the runner in bin/ speaks protocol ${protocol} with host interface ${hostInterface}, but @dekto/core ${release.version} needs protocol ${release.protocol} with host interface ${release.hostInterface}; ${REBUILD}`;
  return null;
}

/** `path` parsed, or `null` if there is no such file. */
function readIfThere(path, parse) {
  try {
    return parse(readFileSync(path));
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}

/** What the repository holds: this release's versions and the runner package's bin/. */
export function readRunnerPackage(packages = PACKAGES) {
  const json = (path) =>
    JSON.parse(readFileSync(new URL(path, packages), "utf8"));
  const { version } = json("runner-darwin-arm64/package.json");
  const { dektoRunner } = json("dekto/package.json");
  const bin = new URL("runner-darwin-arm64/bin/", packages);
  return {
    release: { version, ...dektoRunner },
    manifest: readIfThere(new URL("runner.json", bin), (bytes) =>
      JSON.parse(bytes.toString("utf8")),
    ),
    binary: readIfThere(new URL("dekto-runner", bin), (bytes) => ({
      bytes: bytes.length,
      sha256: hash("sha256", bytes),
    })),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const refusal = runnerRefusal(readRunnerPackage());
  if (refusal !== null) {
    console.error(`dekto-runner-darwin-arm64 is not packed: ${refusal}`);
    process.exitCode = 1;
  }
}
