import { createHash } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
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
    platform: "darwin-arm64",
    packageRoot: at.packageRoot,
    runCargo: () => Promise.reject(new Error("cargo must not run")),
    report: () => {},
    ...more,
  };
}

/** An installed CLI without a checkout around it. */
function installation() {
  const at = checkout();
  rmSync(join(at.root, "crates"), { recursive: true });
  return at;
}

const BINARY = "the binary";

const manifestOf = (binary: string) =>
  JSON.stringify({
    sha256: createHash("sha256").update(binary).digest("hex"),
  });

/** Installs the runner package, with these files in its `bin`, and returns its directory. */
function addRunnerPackage(
  { packageRoot }: { packageRoot: string },
  bin: Readonly<Record<string, string>> | null = {
    "tansy-runner": BINARY,
    "runner.json": manifestOf(BINARY),
  },
): string {
  const directory = join(packageRoot, "node_modules/tansy-runner-darwin-arm64");
  mkdirSync(directory, { recursive: true });
  writeFileSync(
    join(directory, "package.json"),
    '{"name":"tansy-runner-darwin-arm64"}',
  );
  if (bin === null) return directory;
  mkdirSync(join(directory, "bin"));
  for (const [name, text] of Object.entries(bin))
    writeFileSync(join(directory, "bin", name), text);
  return directory;
}

const artifact = (name: string, executable: string | null) =>
  JSON.stringify({
    reason: "compiler-artifact",
    target: { name, kind: ["bin"] },
    executable,
  });

test("--runner wins over TANSY_RUNNER, which wins over the package and the repository", async () => {
  const at = checkout();
  addRunnerPackage(at);
  writeFileSync(join(at.root, "other"), "");
  expect(
    await resolveRunner(search(at, { flag: "runner", environment: "other" })),
  ).toBe(join(at.root, "runner"));
  expect(await resolveRunner(search(at, { environment: "other" }))).toBe(
    join(at.root, "other"),
  );
});

test("a named runner is taken as it is, on any platform", async () => {
  const at = installation();
  const named = { flag: "runner", platform: "linux-x64" };
  expect(await resolveRunner(search(at, named))).toBe(join(at.root, "runner"));
});

test.each([
  [
    { flag: "missing" },
    "--runner names ",
    "/missing, which is not a file; pass the path of a tansy-runner binary",
  ],
  [{ flag: "crates" }, "--runner names ", "/crates, which is not a file; "],
  [
    { environment: "missing" },
    "TANSY_RUNNER names ",
    "/missing, which is not a file; set it to the path of a tansy-runner binary, or unset it",
  ],
])("%j is refused by name", async (more, start, end) => {
  const resolving = resolveRunner(search(checkout(), more));
  await expect(resolving).rejects.toThrow(RunnerError);
  await expect(resolving).rejects.toThrow(start);
  await expect(resolving).rejects.toThrow(end);
});

test("an installed CLI runs the binary of its platform's package", async () => {
  const at = installation();
  const directory = addRunnerPackage(at);
  const reports: string[] = [];
  expect(
    await resolveRunner(
      search(at, { report: (text) => reports.push(text), environment: "" }),
    ),
  ).toBe(join(directory, "bin/tansy-runner"));
  expect(reports).toEqual([]);
});

test("in the repository a prebuilt runner replaces cargo, and is named", async () => {
  const at = checkout();
  const runner = join(addRunnerPackage(at), "bin/tansy-runner");
  const reports: string[] = [];
  expect(
    await resolveRunner(search(at, { report: (text) => reports.push(text) })),
  ).toBe(runner);
  expect(reports).toEqual([
    `Using the prebuilt runner ${runner}; remove its directory to build one from this checkout.`,
  ]);
});

describe.each([
  [
    "an installed package",
    installation,
    "reinstall tansy-runner-darwin-arm64, pass --runner <path> or set TANSY_RUNNER",
  ],
  ["the repository", checkout, "run pnpm build:runner"],
])("in %s", (_where, prepare, fix) => {
  test.each([
    ["another binary", { "tansy-runner": "tampered" }],
    ["another hash", { "runner.json": manifestOf("another") }],
    ["no hash", { "runner.json": "{}" }],
    ["no object", { "runner.json": "null" }],
  ])(
    "a manifest and a binary that do not match are refused: %s",
    async (_what, change) => {
      const at = prepare();
      const bin = join(
        addRunnerPackage(at, {
          "tansy-runner": BINARY,
          "runner.json": manifestOf(BINARY),
          ...change,
        }),
        "bin",
      );
      await expect(resolveRunner(search(at))).rejects.toThrow(
        new RunnerError(
          `${bin}/tansy-runner is not the binary that ${bin}/runner.json describes; ${fix}`,
        ),
      );
    },
  );

  test.each([
    ["no manifest", { "tansy-runner": BINARY }],
    ["no binary", { "runner.json": manifestOf(BINARY) }],
    ["no JSON", { "tansy-runner": BINARY, "runner.json": "{" }],
  ])("a package that cannot be read is refused: %s", async (_what, bin) => {
    const at = prepare();
    const directory = addRunnerPackage(at, bin);
    const resolving = resolveRunner(search(at));
    await expect(resolving).rejects.toThrow(RunnerError);
    await expect(resolving).rejects.toThrow(
      `cannot read the runner in ${directory} (`,
    );
    await expect(resolving).rejects.toThrow(`); ${fix}`);
  });

  test("a platform without a runner is named", async () => {
    const at = prepare();
    addRunnerPackage(at);
    await expect(
      resolveRunner(search(at, { platform: "linux-x64" })),
    ).rejects.toThrow(
      new RunnerError(
        "there is no runner for linux-x64, only for darwin-arm64; pass --runner <path> if you have built one",
      ),
    );
  });
});

test("an installed package without its binaries is refused", async () => {
  const at = installation();
  const directory = addRunnerPackage(at, null);
  await expect(resolveRunner(search(at))).rejects.toThrow(
    `cannot read the runner in ${directory} (ENOENT`,
  );
});

test.each([
  ["without the package", () => {}],
  [
    "with a package that was never filled",
    (at: { packageRoot: string }) => addRunnerPackage(at, null),
  ],
])(
  "in the repository %s, cargo builds the runner and names its path",
  async (_which, prepare) => {
    const at = checkout();
    prepare(at);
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
  },
);

test.each([
  [
    { code: 101, stdout: "" },
    "cargo could not build the runner (exit 101); fix what it reports, or pass --runner <path>",
  ],
  [
    { code: 0, stdout: artifact("tansy-runner", null) },
    "cargo named no tansy-runner executable; pass --runner <path>",
  ],
])("a cargo run without a runner is refused", async (result, message) => {
  await expect(
    resolveRunner(search(checkout(), { runCargo: async () => result })),
  ).rejects.toThrow(new RunnerError(message));
});

test("an installed CLI without its platform's package says what to install", async () => {
  await expect(resolveRunner(search(installation()))).rejects.toThrow(
    new RunnerError(
      "no runner found: tansy-runner-darwin-arm64 is not installed; install tansy-cli with its optional dependencies, pass --runner <path> or set TANSY_RUNNER",
    ),
  );
});
