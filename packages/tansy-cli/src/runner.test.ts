import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { RunnerError, type RunnerSearch, resolveRunner } from "./runner.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** A checkout-like directory with a runner crate, the CLI package and one file. */
function checkout(): { root: string; packageRoot: string } {
  const root = temporaryDirectory();
  mkdirSync(join(root, "crates/tansy-runner"), { recursive: true });
  mkdirSync(join(root, "packages/tansy-cli"), { recursive: true });
  writeFileSync(join(root, "crates/tansy-runner/Cargo.toml"), "");
  writeFileSync(join(root, "runner"), "");
  return { root, packageRoot: join(root, "packages/tansy-cli") };
}

function search(
  at: { root: string; packageRoot: string },
  more: Partial<RunnerSearch> = {},
): RunnerSearch {
  return {
    flag: undefined,
    environment: undefined,
    cwd: at.root,
    packageRoot: at.packageRoot,
    runCargo: () => Promise.reject(new Error("cargo must not run")),
    report: () => {},
    ...more,
  };
}

const artifact = (name: string, executable: string | null) =>
  JSON.stringify({
    reason: "compiler-artifact",
    target: { name, kind: ["bin"] },
    executable,
  });

test("--runner wins over TANSY_RUNNER, which wins over the repository", async () => {
  const at = checkout();
  writeFileSync(join(at.root, "other"), "");
  expect(
    await resolveRunner(search(at, { flag: "runner", environment: "other" })),
  ).toBe(join(at.root, "runner"));
  expect(await resolveRunner(search(at, { environment: "other" }))).toBe(
    join(at.root, "other"),
  );
});

test.each([
  [{ flag: "missing" }, "--runner names"],
  [{ flag: "crates" }, "--runner names"],
  [{ environment: "missing" }, "TANSY_RUNNER names"],
])("%j is refused by name", async (more, message) => {
  const resolving = resolveRunner(search(checkout(), more));
  await expect(resolving).rejects.toThrow(RunnerError);
  await expect(resolving).rejects.toThrow(message);
});

test("in the repository cargo builds the runner and names its path", async () => {
  const at = checkout();
  const calls: { args: readonly string[]; cwd: string }[] = [];
  const reports: string[] = [];
  const path = await resolveRunner(
    search(at, {
      environment: "",
      runCargo: async (args, cwd) => {
        calls.push({ args, cwd });
        return {
          code: 0,
          stdout: [
            artifact("tansy-core", null),
            artifact("build-script-build", "/elsewhere/build-script-build"),
            artifact("tansy_runner", null),
            "not json",
            artifact("tansy-runner", "/elsewhere/release/tansy-runner"),
            '{"reason":"build-finished","success":true}',
            "",
          ].join("\n"),
        };
      },
      report: (text) => reports.push(text),
    }),
  );
  expect(path).toBe("/elsewhere/release/tansy-runner");
  expect(calls).toEqual([
    {
      args: [
        "build",
        "--release",
        "-p",
        "tansy-runner",
        "--message-format=json-render-diagnostics",
      ],
      cwd: at.root,
    },
  ]);
  expect(reports).toHaveLength(1);
});

test.each([
  [{ code: 101, stdout: "" }, "cargo could not build the runner (exit 101)"],
  [
    { code: 0, stdout: artifact("tansy-runner", null) },
    "cargo named no tansy-runner executable",
  ],
])("a cargo run without a runner is refused", async (result, message) => {
  await expect(
    resolveRunner(search(checkout(), { runCargo: async () => result })),
  ).rejects.toThrow(new RunnerError(message));
});

test("outside the repository a runner has to be named", async () => {
  const at = checkout();
  rmSync(join(at.root, "crates"), { recursive: true });
  await expect(resolveRunner(search(at))).rejects.toThrow(
    new RunnerError(
      "no runner found; pass --runner <path> or set TANSY_RUNNER",
    ),
  );
});
