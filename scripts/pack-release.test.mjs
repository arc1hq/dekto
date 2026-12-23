import { describe, expect, test } from "vitest";
import { packedProblems, RELEASE_PACKAGES } from "./pack-release.mjs";

const LICENSE = "Apache License\n";
const EXPECTED = {
  version: "1.2.3",
  license: Buffer.from(LICENSE),
  forbidden: ["/Users/someone"],
};
const FILE = 0o100644;
const EXECUTABLE = 0o100755;

const file = (path, contents = "", mode = FILE) => ({
  path,
  mode,
  bytes: Buffer.from(contents),
});
const manifest = (fields) =>
  file("package.json", JSON.stringify({ version: "1.2.3", ...fields }));
const common = [file("LICENSE", LICENSE), file("README.md")];

const DEKTO = [
  manifest({
    name: "@dekto/core",
    exports: {
      ".": { types: "./dist/index.d.ts", default: "./dist/index.js" },
    },
    types: "./dist/index.d.ts",
    dependencies: { react: "19.3.1" },
  }),
  ...common,
  file("dist/index.js"),
  file("dist/index.d.ts"),
  file("dist/list.js"),
];

const CLI_FILES = [
  "dist/main.js",
  "dist/error-screen/index.tsx",
  "dist/error-screen/dekto-error.d.ts",
  "dist/build-settings/rust-toolchain.toml",
  "dist/build-settings/cargo-config.toml",
  "dist/build-settings/Cargo.toml",
  "dist/refresh-runtime/runtime.js",
  "dist/refresh-runtime/LICENSE-react-refresh",
];
const CLI = [
  manifest({
    name: "dekto-cli",
    bin: { dekto: "bin/dekto.mjs" },
    optionalDependencies: { "dekto-runner-darwin-arm64": "1.2.3" },
  }),
  ...common,
  file("bin/dekto.mjs", "#!/usr/bin/env node\n", EXECUTABLE),
  ...CLI_FILES.map((path) => file(path)),
];

const RUNNER = [
  manifest({ name: "dekto-runner-darwin-arm64" }),
  ...common,
  file("bin/dekto-runner", "\xcf\xfa\xed\xfe", EXECUTABLE),
  file("bin/runner.json", JSON.stringify({ version: "1.2.3" })),
  file("THIRD-PARTY-NOTICES.txt", "Third-party notices\n"),
];

const CREATE = [
  manifest({
    name: "create-dekto",
    bin: { "create-dekto": "bin/create-dekto.cjs" },
    devDependencies: {
      "@types/react": "19.2.7",
      dekto: "1.2.3",
      react: "19.3.1",
      typescript: "5.9.3",
    },
  }),
  ...common,
  file("bin/create-dekto.cjs", "#!/usr/bin/env node\n", EXECUTABLE),
  file("src/create.mjs"),
  file("template/gitignore", "node_modules/\n"),
  file("template/tsconfig.json"),
  file("template/src/index.tsx"),
];

/** `files` with `path` replaced by `replacement`, or removed when it is undefined. */
const replaced = (files, path, replacement) =>
  files.flatMap((entry) =>
    entry.path !== path
      ? [entry]
      : replacement === undefined
        ? []
        : [replacement],
  );

test("packs create-dekto last, after the packages the apps it makes depend on", () => {
  expect(RELEASE_PACKAGES.map(({ name }) => name)).toEqual([
    "dekto-runner-darwin-arm64",
    "@dekto/core",
    "dekto-cli",
    "create-dekto",
  ]);
});

describe("packedProblems", () => {
  test("accepts each package as the release packs it", () => {
    expect(packedProblems("@dekto/core", DEKTO, EXPECTED)).toEqual([]);
    expect(packedProblems("dekto-cli", CLI, EXPECTED)).toEqual([]);
    expect(
      packedProblems("dekto-runner-darwin-arm64", RUNNER, EXPECTED),
    ).toEqual([]);
    expect(packedProblems("create-dekto", CREATE, EXPECTED)).toEqual([]);
  });

  test("refuses a create-dekto that needs a dependency, names a version loosely or lacks its template", () => {
    expect(
      packedProblems(
        "create-dekto",
        [
          ...replaced(
            CREATE,
            "package.json",
            manifest({
              name: "create-dekto",
              dependencies: { kleur: "4.1.5" },
              devDependencies: { react: "^19.3.1" },
            }),
          ).filter(({ path }) => path !== "template/gitignore"),
          file("template/.gitignore"),
          file("src/create.test.ts"),
        ],
        EXPECTED,
      ),
    ).toEqual([
      "template/gitignore is missing",
      "template/.gitignore is not a file this package ships",
      "src/create.test.ts is a test file",
      "package.json has dependencies, and create-dekto runs without any",
      'create-dekto\'s package.json gives react as "^19.3.1", not an exact version',
    ]);
    expect(
      packedProblems(
        "create-dekto",
        replaced(
          CREATE,
          "bin/create-dekto.cjs",
          file("bin/create-dekto.cjs", "", FILE),
        ),
        EXPECTED,
      ),
    ).toEqual(["bin/create-dekto.cjs is not executable (mode 644)"]);
  });

  test("refuses tests, sources and files of no package", () => {
    expect(
      packedProblems(
        "@dekto/core",
        [
          ...DEKTO,
          file("dist/list.test.js"),
          file("dist/list.test-helper.d.ts"),
          file("dist/style.typecheck.js"),
          file("src/index.ts"),
          file("dist/index.js.map", '{"sources":["../src/index.ts"]}'),
        ],
        EXPECTED,
      ),
    ).toEqual([
      "dist/list.test.js is a test file",
      "dist/list.test-helper.d.ts is a test file",
      "dist/style.typecheck.js is a test file",
      "src/index.ts is not a file this package ships",
      "dist/index.js.map is not a file this package ships",
    ]);
    expect(packedProblems("other", DEKTO, EXPECTED)).toEqual([
      "other is not a package of this release",
    ]);
  });

  test("refuses what is missing: the licence, the readme, the build, an export", () => {
    const without = DEKTO.filter(
      ({ path }) =>
        path !== "LICENSE" &&
        path !== "README.md" &&
        path !== "dist/index.d.ts",
    );
    expect(packedProblems("@dekto/core", without, EXPECTED)).toEqual([
      "LICENSE is missing",
      "README.md is missing",
      "dist/index.d.ts is missing",
      "package.json exports dist/index.d.ts, which is not packed",
    ]);
    expect(
      packedProblems("dekto-cli", replaced(CLI, "dist/main.js"), EXPECTED),
    ).toEqual(["dist/main.js is missing"]);
    expect(
      packedProblems(
        "dekto-runner-darwin-arm64",
        replaced(RUNNER, "THIRD-PARTY-NOTICES.txt"),
        EXPECTED,
      ),
    ).toEqual(["THIRD-PARTY-NOTICES.txt is missing"]);
    expect(
      packedProblems(
        "dekto-cli",
        replaced(CLI, "LICENSE", file("LICENSE", "MIT License\n")),
        EXPECTED,
      ),
    ).toEqual(["LICENSE is not the repository's LICENSE"]);
  });

  test("refuses a runner or a command that cannot be run, and an executable that should not be one", () => {
    const binary = file("bin/dekto-runner", "", FILE);
    expect(
      packedProblems(
        "dekto-runner-darwin-arm64",
        replaced(RUNNER, "bin/dekto-runner", binary),
        EXPECTED,
      ),
    ).toEqual(["bin/dekto-runner is not executable (mode 644)"]);
    expect(
      packedProblems(
        "dekto-cli",
        replaced(CLI, "bin/dekto.mjs", file("bin/dekto.mjs", "", FILE)),
        EXPECTED,
      ),
    ).toEqual(["bin/dekto.mjs is not executable (mode 644)"]);
    expect(
      packedProblems(
        "@dekto/core",
        replaced(DEKTO, "dist/list.js", file("dist/list.js", "", EXECUTABLE)),
        EXPECTED,
      ),
    ).toEqual(["dist/list.js is executable (mode 755)"]);
  });

  test("refuses this machine's paths in any file, the binary too", () => {
    expect(
      packedProblems(
        "dekto-runner-darwin-arm64",
        replaced(
          RUNNER,
          "bin/dekto-runner",
          file(
            "bin/dekto-runner",
            "\0/Users/someone/.cargo/registry\0",
            EXECUTABLE,
          ),
        ),
        EXPECTED,
      ),
    ).toEqual([
      "bin/dekto-runner holds /Users/someone, a path of the machine that packed it",
    ]);
  });

  test("refuses source maps that name sources by absolute paths", () => {
    const shape = {
      ...EXPECTED,
      forbidden: [],
    };
    const map = (sources) =>
      file("dist/main.js.map", JSON.stringify({ version: 3, sources }));
    expect(
      packedProblems(
        "dekto-cli",
        [
          ...CLI,
          map(["/opt/build/src/main.ts", "file:///x.ts", "../src/ok.ts"]),
        ],
        shape,
      ),
    ).toEqual([
      "dist/main.js.map is not a file this package ships",
      "dist/main.js.map names the source /opt/build/src/main.ts by an absolute path",
      "dist/main.js.map names the source file:///x.ts by an absolute path",
    ]);
  });

  test("refuses another version, a workspace range and a runner that is not exactly the release", () => {
    expect(
      packedProblems(
        "dekto-cli",
        replaced(
          CLI,
          "package.json",
          manifest({
            name: "dekto-cli",
            version: "1.2.4",
            dependencies: { "@dekto/core": "workspace:*" },
            optionalDependencies: { "dekto-runner-darwin-arm64": "^1.2.3" },
          }),
        ),
        EXPECTED,
      ),
    ).toEqual([
      "package.json says 1.2.4, the release is 1.2.3",
      "package.json dependencies.@dekto/core is workspace:*, which no registry resolves",
      "package.json optionalDependencies.dekto-runner-darwin-arm64 is ^1.2.3, not exactly 1.2.3",
    ]);
    expect(
      packedProblems(
        "dekto-runner-darwin-arm64",
        replaced(
          RUNNER,
          "bin/runner.json",
          file("bin/runner.json", JSON.stringify({ version: "1.2.2" })),
        ),
        EXPECTED,
      ),
    ).toEqual(["bin/runner.json says 1.2.2, the release is 1.2.3"]);
    expect(
      packedProblems(
        "@dekto/core",
        replaced(
          DEKTO,
          "package.json",
          manifest({ name: "dekto2", exports: "./dist/index.js" }),
        ),
        EXPECTED,
      ),
    ).toEqual(["package.json names dekto2, not @dekto/core"]);
  });
});
