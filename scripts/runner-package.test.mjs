import { hash } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { describe, expect, onTestFinished, test } from "vitest";
import { readRunnerPackage, runnerRefusal } from "./runner-package.mjs";

const RELEASE = { version: "1.2.3", protocol: 69, hostInterface: 10 };
const BINARY = { bytes: 6, sha256: hash("sha256", "runner") };
const MANIFEST = {
  target: "darwin-arm64",
  protocol: 69,
  hostInterface: 10,
  version: "1.2.3",
  ...BINARY,
};
const REBUILD = "run pnpm build:runner";

describe("runnerRefusal", () => {
  test("packs the runner that build:runner made for this release", () => {
    expect(
      runnerRefusal({ release: RELEASE, manifest: MANIFEST, binary: BINARY }),
    ).toBeNull();
  });

  test("refuses a bin/ without the manifest or the binary", () => {
    expect(
      runnerRefusal({ release: RELEASE, manifest: null, binary: BINARY }),
    ).toBe(`bin/runner.json is missing; ${REBUILD}`);
    expect(
      runnerRefusal({ release: RELEASE, manifest: MANIFEST, binary: null }),
    ).toBe(`bin/dekto-runner is missing; ${REBUILD}`);
    expect(
      runnerRefusal({ release: RELEASE, manifest: [], binary: BINARY }),
    ).toBe(`bin/runner.json is not an object; ${REBUILD}`);
  });

  test("refuses a binary that is not the one the manifest describes", () => {
    for (const binary of [
      { ...BINARY, bytes: 7 },
      { ...BINARY, sha256: hash("sha256", "other") },
    ])
      expect(
        runnerRefusal({ release: RELEASE, manifest: MANIFEST, binary }),
      ).toBe(
        `bin/dekto-runner is not the binary bin/runner.json describes; ${REBUILD}`,
      );
  });

  test("refuses a runner of another version, protocol or platform", () => {
    const refusal = (changes) =>
      runnerRefusal({
        release: RELEASE,
        manifest: { ...MANIFEST, ...changes },
        binary: BINARY,
      });
    expect(refusal({ version: "1.2.2" })).toBe(
      `the runner in bin/ is 1.2.2, the package 1.2.3; ${REBUILD}`,
    );
    expect(refusal({ protocol: 68 })).toBe(
      `the runner in bin/ speaks protocol 68 with host interface 10, but @dekto/core 1.2.3 needs protocol 69 with host interface 10; ${REBUILD}`,
    );
    expect(refusal({ hostInterface: 9 })).toBe(
      `the runner in bin/ speaks protocol 69 with host interface 9, but @dekto/core 1.2.3 needs protocol 69 with host interface 10; ${REBUILD}`,
    );
    expect(refusal({ target: "linux-x64" })).toBe(
      `bin/runner.json is for linux-x64, this package for darwin-arm64; ${REBUILD} on an Apple silicon Mac`,
    );
  });
});

describe("readRunnerPackage", () => {
  /** A packages/ folder with dekto's and the runner's manifests and `bin` files. */
  function packages(bin) {
    const root = mkdtempSync(join(tmpdir(), "dekto-test-"));
    onTestFinished(() => rmSync(root, { recursive: true, force: true }));
    mkdirSync(join(root, "dekto"));
    mkdirSync(join(root, "runner-darwin-arm64/bin"), { recursive: true });
    writeFileSync(
      join(root, "dekto/package.json"),
      JSON.stringify({
        version: "1.2.3",
        dektoRunner: { protocol: 69, hostInterface: 10 },
      }),
    );
    writeFileSync(
      join(root, "runner-darwin-arm64/package.json"),
      JSON.stringify({ version: "1.2.3" }),
    );
    for (const [name, contents] of Object.entries(bin))
      writeFileSync(join(root, "runner-darwin-arm64/bin", name), contents);
    return pathToFileURL(`${root}/`);
  }

  test("reads the release, the manifest and the binary's size and sha256", () => {
    expect(
      readRunnerPackage(
        packages({
          "runner.json": JSON.stringify(MANIFEST),
          "dekto-runner": "runner",
        }),
      ),
    ).toEqual({ release: RELEASE, manifest: MANIFEST, binary: BINARY });
  });

  test("reads a missing file as null, which is refused", () => {
    const found = readRunnerPackage(packages({}));
    expect(found).toEqual({ release: RELEASE, manifest: null, binary: null });
    expect(runnerRefusal(found)).toBe(`bin/runner.json is missing; ${REBUILD}`);
  });
});
