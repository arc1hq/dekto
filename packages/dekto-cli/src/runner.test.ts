import { createHash } from "node:crypto";
import {
  mkdirSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
import {
  type RunCargo,
  RunnerError,
  type RunnerSearch,
  resolveRunner,
} from "./runner.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

/** A checkout-like directory with a runner crate, the CLI package and one file. */
function checkout(): { root: string; packageRoot: string } {
  const root = temporaryDirectory();
  mkdirSync(join(root, "crates/dekto-runner"), { recursive: true });
  mkdirSync(join(root, "packages/dekto-cli"), { recursive: true });
  writeFileSync(join(root, "crates/dekto-runner/Cargo.toml"), "");
  writeFileSync(join(root, "runner"), "");
  return { root, packageRoot: join(root, "packages/dekto-cli") };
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
    cargoEnvironment: {},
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
    "dekto-runner": BINARY,
    "runner.json": manifestOf(BINARY),
  },
): string {
  const directory = join(packageRoot, "node_modules/dekto-runner-darwin-arm64");
  mkdirSync(directory, { recursive: true });
  writeFileSync(
    join(directory, "package.json"),
    '{"name":"dekto-runner-darwin-arm64"}',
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

test("--runner wins over DEKTO_RUNNER, which wins over the package and the repository", async () => {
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
    "/missing, which is not a file; pass the path of a dekto-runner binary",
  ],
  [{ flag: "crates" }, "--runner names ", "/crates, which is not a file; "],
  [
    { environment: "missing" },
    "DEKTO_RUNNER names ",
    "/missing, which is not a file; set it to the path of a dekto-runner binary, or unset it",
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
  ).toBe(join(directory, "bin/dekto-runner"));
  expect(reports).toEqual([]);
});

test("in the repository a prebuilt runner replaces cargo, and is named", async () => {
  const at = checkout();
  const runner = join(addRunnerPackage(at), "bin/dekto-runner");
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
    "reinstall dekto-runner-darwin-arm64, pass --runner <path> or set DEKTO_RUNNER",
  ],
  ["the repository", checkout, "run pnpm build:runner"],
])("in %s", (_where, prepare, fix) => {
  test.each([
    ["another binary", { "dekto-runner": "tampered" }],
    ["another hash", { "runner.json": manifestOf("another") }],
    ["no hash", { "runner.json": "{}" }],
    ["no object", { "runner.json": "null" }],
  ])(
    "a manifest and a binary that do not match are refused: %s",
    async (_what, change) => {
      const at = prepare();
      const bin = join(
        addRunnerPackage(at, {
          "dekto-runner": BINARY,
          "runner.json": manifestOf(BINARY),
          ...change,
        }),
        "bin",
      );
      await expect(resolveRunner(search(at))).rejects.toThrow(
        new RunnerError(
          `${bin}/dekto-runner is not the binary that ${bin}/runner.json describes; ${fix}`,
        ),
      );
    },
  );

  test.each([
    ["no manifest", { "dekto-runner": BINARY }],
    ["no binary", { "runner.json": manifestOf(BINARY) }],
    ["no JSON", { "dekto-runner": BINARY, "runner.json": "{" }],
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
              artifact("dekto-core", null),
              artifact("build-script-build", "/elsewhere/build-script-build"),
              artifact("dekto_runner", null),
              "not json",
              artifact("dekto-runner", "/elsewhere/release/dekto-runner"),
              '{"reason":"build-finished","success":true}',
              "",
            ].join("\n"),
          };
        },
        report: (text) => reports.push(text),
      }),
    );
    expect(path).toBe("/elsewhere/release/dekto-runner");
    expect(calls).toEqual([
      {
        args: [
          "build",
          "--release",
          "-p",
          "dekto-runner",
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
    { code: 0, stdout: artifact("dekto-runner", null) },
    "cargo named no dekto-runner executable; pass --runner <path>",
  ],
])("a cargo run without a runner is refused", async (result, message) => {
  await expect(
    resolveRunner(search(checkout(), { runCargo: async () => result })),
  ).rejects.toThrow(new RunnerError(message));
});

/** Environments that replace the rustflags of .cargo/config.toml, and what the warning names. */
const REPLACING_FLAGS = [
  [{ RUSTFLAGS: "-C opt-level=1" }, "RUSTFLAGS replaces"],
  // Cargo takes an empty value too, as no flags at all.
  [{ RUSTFLAGS: "" }, "RUSTFLAGS replaces"],
  [
    { CARGO_ENCODED_RUSTFLAGS: "-Copt-level=1" },
    "CARGO_ENCODED_RUSTFLAGS replaces",
  ],
  [{ CARGO_ENCODED_RUSTFLAGS: "" }, "CARGO_ENCODED_RUSTFLAGS replaces"],
  [
    { RUSTFLAGS: "-C x", CARGO_ENCODED_RUSTFLAGS: "-Cx", HOME: "/home" },
    "RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS replace",
  ],
  // target.<triple>.rustflags from the environment: cargo 1.98.1 drops the config's
  // flags for it when it holds a flag.
  [
    { CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "--cfg other" },
    "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS replaces, for the target it names,",
  ],
  [
    {
      CARGO_TARGET_X86_64_APPLE_DARWIN_RUSTFLAGS: "-C x",
      CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "-C x",
    },
    "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS and CARGO_TARGET_X86_64_APPLE_DARWIN_RUSTFLAGS replace, for the targets they name,",
  ],
  [
    {
      CARGO_BUILD_RUSTFLAGS: "-C x",
      CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "-C x",
      RUSTFLAGS: "-C x",
    },
    "RUSTFLAGS and CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS replace",
  ],
  [
    {
      CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "-C x",
      CARGO_ENCODED_RUSTFLAGS: "-Cx",
      RUSTFLAGS: "-C x",
    },
    "RUSTFLAGS, CARGO_ENCODED_RUSTFLAGS, and CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS replace",
  ],
] as const;

/** Environments that leave them, or that this warning does not read. */
const KEEPING_FLAGS = [
  {},
  { HOME: "/home", MY_RUSTFLAGS: "-C x", RUSTDOCFLAGS: "-C x" },
  // Cargo adds this one to the config's list instead of replacing it.
  { CARGO_BUILD_RUSTFLAGS: "-C x" },
  // An empty or blank target.<triple>.rustflags leaves the config's flags in place.
  { CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: "" },
  { CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS: " \t " },
  // Cargo reads neither, nor any other key of a target.
  { cargo_target_aarch64_apple_darwin_rustflags: "-C x" },
  { CARGO_HOST_RUSTFLAGS: "-C x" },
  { CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER: "cc" },
] as const;

const flagsWarning = (config: string, replacing: string) =>
  `${replacing} the rustflags of ${config}, which align every function to 64 bytes (PF-5), so the runner may paint slower; building with your flags.`;

test.each(REPLACING_FLAGS)(
  "in the repository, cargo builds the runner after one line saying that %j replaces PF-5's flags",
  async (cargoEnvironment, replacing) => {
    const at = checkout();
    const reports: string[] = [];
    const calls: (readonly string[])[] = [];
    const path = await resolveRunner(
      search(at, {
        environment: "",
        cargoEnvironment,
        runCargo: async (args) => {
          calls.push(args);
          return {
            code: 0,
            stdout: artifact("dekto-runner", "/r/dekto-runner"),
          };
        },
        report: (text) => reports.push(text),
      }),
    );
    expect(path).toBe("/r/dekto-runner");
    expect(calls).toHaveLength(1);
    expect(reports).toEqual([
      "Building the runner (cargo build --release -p dekto-runner).",
      flagsWarning(join(at.root, ".cargo/config.toml"), replacing),
    ]);
  },
);

test.each(KEEPING_FLAGS)(
  "in the repository, cargo builds the runner without a word of rustflags with %j",
  async (cargoEnvironment) => {
    const at = checkout();
    const reports: string[] = [];
    await resolveRunner(
      search(at, {
        environment: "",
        cargoEnvironment,
        runCargo: async () => ({
          code: 0,
          stdout: artifact("dekto-runner", "/r/dekto-runner"),
        }),
        report: (text) => reports.push(text),
      }),
    );
    expect(reports).toEqual([
      "Building the runner (cargo build --release -p dekto-runner).",
    ]);
  },
);

test("an installed CLI without its platform's package says what to install", async () => {
  await expect(resolveRunner(search(installation()))).rejects.toThrow(
    new RunnerError(
      "no runner found: dekto-runner-darwin-arm64 is not installed; install dekto-cli with its optional dependencies, pass --runner <path> or set DEKTO_RUNNER",
    ),
  );
});

describe("an app with its own runner crate", () => {
  /** An app in a checkout, with `native/Cargo.toml`; every path is real. */
  function appWithCrate() {
    const at = checkout();
    const root = realpathSync(at.root);
    const app = join(root, "app");
    mkdirSync(join(app, "native"), { recursive: true });
    writeFileSync(join(app, "native/Cargo.toml"), "");
    return {
      root,
      packageRoot: join(root, "packages/dekto-cli"),
      app,
      manifest: join(app, "native/Cargo.toml"),
    };
  }

  const binary = (manifest: string, name: string, executable: string) =>
    JSON.stringify({
      reason: "compiler-artifact",
      manifest_path: manifest,
      target: { name, kind: ["bin"] },
      executable,
    });

  /** A cargo that answers with `lines` and records each call. */
  function cargo(lines: readonly string[], code = 0) {
    const calls: { args: readonly string[]; cwd: string }[] = [];
    const runCargo: RunCargo = async (args, cwd) => {
      calls.push({ args, cwd });
      return { code, stdout: `${lines.join("\n")}\n` };
    };
    return { calls, runCargo };
  }

  test("cargo builds it in its directory, after --runner and DEKTO_RUNNER and before the prebuilt runner", async () => {
    const at = appWithCrate();
    addRunnerPackage(at);
    writeFileSync(join(at.root, "other"), "");
    const native = { app: at.app, crate: "native" };
    const { calls, runCargo } = cargo([
      JSON.stringify({
        reason: "compiler-artifact",
        manifest_path: join(at.root, "crates/dekto-runner/Cargo.toml"),
        target: { name: "dekto_runner", kind: ["lib"] },
        executable: null,
      }),
      binary(
        join(at.root, "crates/dekto-runner/Cargo.toml"),
        "dekto-runner",
        "/target/release/dekto-runner",
      ),
      JSON.stringify({
        reason: "compiler-artifact",
        manifest_path: at.manifest,
        target: { name: "build-script-build", kind: ["custom-build"] },
        executable: "/target/release/build/app/build-script-build",
      }),
      binary(at.manifest, "app-runner", "/target/release/app-runner"),
      '{"reason":"build-finished","success":true}',
    ]);
    expect(
      await resolveRunner(
        search(at, { flag: "runner", environment: "other", native, runCargo }),
      ),
    ).toBe(join(at.root, "runner"));
    expect(
      await resolveRunner(
        search(at, { environment: "other", native, runCargo }),
      ),
    ).toBe(join(at.root, "other"));
    expect(calls).toEqual([]);
    const reports: string[] = [];
    expect(
      await resolveRunner(
        search(at, {
          environment: "",
          native,
          runCargo,
          report: (text) => reports.push(text),
        }),
      ),
    ).toBe("/target/release/app-runner");
    expect(calls).toEqual([
      {
        args: [
          "build",
          "--release",
          "--manifest-path",
          at.manifest,
          "--message-format=json-render-diagnostics",
        ],
        cwd: join(at.app, "native"),
      },
    ]);
    expect(reports).toEqual([
      `Building the app's runner (cargo build --release --manifest-path ${at.manifest}).`,
    ]);
  });

  test.each(REPLACING_FLAGS)(
    "cargo builds it after one line saying that %j replaces the crate's PF-5 flags",
    async (cargoEnvironment, replacing) => {
      const at = appWithCrate();
      const { calls, runCargo } = cargo([
        binary(at.manifest, "app-runner", "/target/release/app-runner"),
      ]);
      const reports: string[] = [];
      expect(
        await resolveRunner(
          search(at, {
            native: { app: at.app, crate: "native" },
            runCargo,
            cargoEnvironment,
            report: (text) => reports.push(text),
          }),
        ),
      ).toBe("/target/release/app-runner");
      expect(calls).toHaveLength(1);
      expect(reports).toEqual([
        `Building the app's runner (cargo build --release --manifest-path ${at.manifest}).`,
        flagsWarning(join(at.app, "native/.cargo/config.toml"), replacing),
      ]);
    },
  );

  test.each(KEEPING_FLAGS)(
    "cargo builds it without a word of rustflags with %j",
    async (cargoEnvironment) => {
      const at = appWithCrate();
      const { runCargo } = cargo([
        binary(at.manifest, "app-runner", "/target/release/app-runner"),
      ]);
      const reports: string[] = [];
      await resolveRunner(
        search(at, {
          native: { app: at.app, crate: "native" },
          runCargo,
          cargoEnvironment,
          report: (text) => reports.push(text),
        }),
      );
      expect(reports).toEqual([
        `Building the app's runner (cargo build --release --manifest-path ${at.manifest}).`,
      ]);
    },
  );

  test("an installed CLI builds it too, on any platform", async () => {
    const at = installation();
    const app = realpathSync(at.root);
    mkdirSync(join(app, "runner-crate"));
    const manifest = join(app, "runner-crate/Cargo.toml");
    writeFileSync(manifest, "");
    const { runCargo } = cargo([binary(manifest, "r", "/target/r")]);
    expect(
      await resolveRunner(
        search(at, {
          platform: "linux-x64",
          native: { app, crate: "runner-crate" },
          runCargo,
        }),
      ),
    ).toBe("/target/r");
  });

  test.each([
    [
      "no binary",
      [],
      "cargo built no binary of <manifest>; the app's runner crate needs one [[bin]], whose main calls dekto_runner::main",
    ],
    [
      "only another package's binary",
      ["<other>"],
      "cargo built no binary of <manifest>; the app's runner crate needs one [[bin]], whose main calls dekto_runner::main",
    ],
    [
      "two binaries",
      ["first", "<other>", "second"],
      "the app's runner crate <manifest> has 2 binaries (first, second); keep the one whose main calls dekto_runner::main and remove the others",
    ],
  ])("a crate with %s is refused by name", async (_what, names, message) => {
    const at = appWithCrate();
    const other = join(at.root, "crates/dekto-runner/Cargo.toml");
    const { runCargo } = cargo(
      names.map((name) =>
        name === "<other>"
          ? binary(other, "dekto-runner", "/target/dekto-runner")
          : binary(at.manifest, name, `/target/${name}`),
      ),
    );
    await expect(
      resolveRunner(
        search(at, { native: { app: at.app, crate: "native" }, runCargo }),
      ),
    ).rejects.toThrow(
      new RunnerError(message.replaceAll("<manifest>", at.manifest)),
    );
  });

  test("a crate cargo cannot build is refused with cargo's exit code", async () => {
    const at = appWithCrate();
    const { runCargo } = cargo([], 101);
    await expect(
      resolveRunner(
        search(at, { native: { app: at.app, crate: "native" }, runCargo }),
      ),
    ).rejects.toThrow(
      new RunnerError(
        `cargo could not build the app's runner ${at.manifest} (exit 101); fix what it reports, or pass --runner <path>`,
      ),
    );
  });

  test("a crate outside the app, by its path or a link, is refused before cargo runs", async () => {
    const at = appWithCrate();
    const elsewhere = realpathSync(temporaryDirectory());
    writeFileSync(join(elsewhere, "Cargo.toml"), "");
    symlinkSync(elsewhere, join(at.app, "linked"));
    mkdirSync(join(at.app, "half"));
    symlinkSync(join(elsewhere, "Cargo.toml"), join(at.app, "half/Cargo.toml"));
    const resolving = (crate: string) =>
      resolveRunner(search(at, { native: { app: at.app, crate } }));
    await expect(resolving("../crates")).rejects.toThrow(
      new RunnerError(
        `package.json "dekto".native.crate (../crates) resolves to ${join(at.root, "crates")}, outside the app ${at.app}; it must be inside the app`,
      ),
    );
    await expect(resolving("linked")).rejects.toThrow(
      new RunnerError(
        `package.json "dekto".native.crate (linked) resolves to ${elsewhere}, outside the app ${at.app}; it must be inside the app`,
      ),
    );
    await expect(resolving("linked/missing/deeper")).rejects.toThrow(
      `resolves to ${join(elsewhere, "missing/deeper")}, outside the app`,
    );
    await expect(resolving("half")).rejects.toThrow(
      new RunnerError(
        `${join(at.app, "half/Cargo.toml")} resolves to ${join(elsewhere, "Cargo.toml")}, outside the app ${at.app}; it must be inside the app`,
      ),
    );
  });

  test.each(["missing", "empty"])(
    "a crate directory without a Cargo.toml is refused by name: %s",
    async (crate) => {
      const at = appWithCrate();
      mkdirSync(join(at.app, "empty"));
      await expect(
        resolveRunner(search(at, { native: { app: at.app, crate } })),
      ).rejects.toThrow(
        new RunnerError(
          `package.json "dekto".native.crate (${crate}) names ${join(at.app, crate)}, which holds no Cargo.toml; run dekto native init to make the app's runner crate there, or name the directory that holds it`,
        ),
      );
    },
  );
});
