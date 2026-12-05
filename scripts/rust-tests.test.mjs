import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, onTestFinished, test } from "vitest";
import {
  describeResult,
  libtestCounts,
  packageOf,
  runTestBinaries,
  testBinaries,
  testSchedule,
} from "./rust-tests.mjs";

function artifact({ name, kind, test, executable, packageId }) {
  return JSON.stringify({
    reason: "compiler-artifact",
    package_id: packageId,
    manifest_path: "/repo/crates/dekto-core/Cargo.toml",
    target: { name, kind: [kind] },
    profile: { test },
    executable,
  });
}

test("only executables built with the test flag are test binaries, each once", () => {
  const packageId = "path+file:///repo/crates/dekto-core#0.0.0";
  const lines = [
    "not json",
    artifact({
      name: "dekto_core",
      kind: "lib",
      test: true,
      executable: "/t/dekto_core-1",
      packageId,
    }),
    artifact({
      name: "dekto_core",
      kind: "lib",
      test: false,
      executable: null,
      packageId,
    }),
    artifact({
      name: "dekto-runner",
      kind: "bin",
      test: false,
      executable: "/t/dekto-runner",
      packageId,
    }),
    artifact({
      name: "integration",
      kind: "test",
      test: true,
      executable: "/t/integration-2",
      packageId,
    }),
    artifact({
      name: "dekto_core",
      kind: "lib",
      test: true,
      executable: "/t/dekto_core-1",
      packageId,
    }),
    JSON.stringify({ reason: "build-finished", success: true }),
  ].join("\n");
  expect(testBinaries(lines)).toEqual([
    {
      name: "dekto_core",
      kind: "lib",
      packageName: "dekto-core",
      packageVersion: "0.0.0",
      manifestPath: "/repo/crates/dekto-core/Cargo.toml",
      executable: "/t/dekto_core-1",
    },
    {
      name: "integration",
      kind: "test",
      packageName: "dekto-core",
      packageVersion: "0.0.0",
      manifestPath: "/repo/crates/dekto-core/Cargo.toml",
      executable: "/t/integration-2",
    },
  ]);
});

test("package IDs give the package's name and version in each of cargo's forms", () => {
  expect(packageOf("path+file:///repo/crates/dekto-js#0.0.0")).toEqual({
    name: "dekto-js",
    version: "0.0.0",
  });
  expect(
    packageOf("path+file:///repo/examples/native/native#native-runner@0.1.0"),
  ).toEqual({ name: "native-runner", version: "0.1.0" });
  expect(
    packageOf(
      "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.228",
    ),
  ).toEqual({ name: "serde", version: "1.0.228" });
  expect(packageOf("dekto-core 0.0.0 (path+file:///repo)")).toEqual({
    name: "dekto-core",
    version: "0.0.0",
  });
});

test("libtest result lines are summed", () => {
  expect(
    libtestCounts(
      [
        "running 3 tests",
        "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 2 filtered out; finished in 0.01s",
        "test result: FAILED. 4 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.00s",
      ].join("\n"),
    ),
  ).toEqual({ passed: 7, failed: 2, ignored: 1, filtered: 2 });
  expect(libtestCounts("no summary")).toEqual({
    passed: 0,
    failed: 0,
    ignored: 0,
    filtered: 0,
  });
});

/** A fake test binary: a shell script in its own package directory. */
function fakeBinary(directory, name, body) {
  const executable = join(directory, name);
  writeFileSync(executable, `#!/bin/sh\n${body}\n`);
  chmodSync(executable, 0o755);
  return {
    name,
    kind: "test",
    packageName: "dekto-fake",
    packageVersion: "1.2.3-pre.1",
    manifestPath: join(directory, "Cargo.toml"),
    executable,
  };
}

test("binaries run in their package directory with cargo's package variables, and every failure is reported", async () => {
  const directory = mkdtempSync(join(tmpdir(), "dekto-rust-tests-"));
  onTestFinished(() => rmSync(directory, { recursive: true, force: true }));
  const passing = fakeBinary(
    directory,
    "passing",
    'echo "cwd=$(pwd -P) dir=$CARGO_MANIFEST_DIR pkg=$CARGO_PKG_NAME patch=$CARGO_PKG_VERSION_PATCH pre=$CARGO_PKG_VERSION_PRE"\necho "test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"',
  );
  const failing = fakeBinary(
    directory,
    "failing",
    'echo "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"\nexit 101',
  );
  // A crash after a clean summary still fails: the exit status decides.
  const crashing = fakeBinary(
    directory,
    "crashing",
    'echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"\nkill -SEGV $$',
  );
  const tracked = [];
  const results = await runTestBinaries([passing, failing, crashing], {
    concurrency: 2,
    slowFirst: ["dekto-fake:test:crashing"],
    alone: ["dekto-fake:test:passing"],
    track: (child) => {
      tracked.push(child.pid);
      return () => {};
    },
  });
  expect(tracked).toHaveLength(3);
  const byName = new Map(results.map((result) => [result.binary.name, result]));
  const real = (await import("node:fs")).realpathSync(directory);
  expect(byName.get("passing")?.ok).toBe(true);
  expect(byName.get("passing")?.output).toContain(
    `cwd=${real} dir=${directory} pkg=dekto-fake patch=3 pre=pre.1`,
  );
  expect(byName.get("passing")?.counts.passed).toBe(5);
  expect(byName.get("failing")?.ok).toBe(false);
  expect(byName.get("crashing")?.ok).toBe(false);
  expect(byName.get("crashing")?.output).toContain("SIGSEGV");
  expect(describeResult(byName.get("failing"))).toMatch(
    /^FAIL dekto-fake test failing: 1 passed, 1 failed, 0 ignored/,
  );
});

test("a binary that cannot start is a failure, not a pass", async () => {
  const results = await runTestBinaries(
    [
      {
        name: "gone",
        kind: "test",
        packageName: "dekto-fake",
        packageVersion: "0.0.0",
        manifestPath: join(tmpdir(), "Cargo.toml"),
        executable: join(tmpdir(), "dekto-no-such-test-binary"),
      },
    ],
    { concurrency: 1, track: () => () => {} },
  );
  expect(results[0]?.ok).toBe(false);
  expect(results[0]?.output).toContain("could not start");
});

test("binaries named alone run after the shared pool, one at a time; slow ones head the pool", () => {
  const binary = (packageName, kind, name) => ({
    name,
    kind,
    packageName,
    packageVersion: "0.0.0",
    manifestPath: `/repo/${packageName}/Cargo.toml`,
    executable: `/t/${name}`,
  });
  const schedule = testSchedule(
    [
      binary("dekto-core", "lib", "dekto_core"),
      binary("dekto-runner", "lib", "dekto_runner"),
      binary("dekto-runner", "bin", "dekto_runner"),
      binary("dekto-gpui", "test", "memory"),
    ],
    {
      slowFirst: ["dekto-gpui:test:memory"],
      alone: ["dekto-runner:lib:dekto_runner"],
    },
  );
  expect(schedule.shared.map((entry) => `${entry.kind}:${entry.name}`)).toEqual(
    ["test:memory", "lib:dekto_core", "bin:dekto_runner"],
  );
  expect(schedule.alone.map((entry) => `${entry.kind}:${entry.name}`)).toEqual([
    "lib:dekto_runner",
  ]);
});
