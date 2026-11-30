import {
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  symlinkSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, test } from "vitest";
import type { TansySource } from "./arguments.js";
import {
  type BuildSettings,
  initNative,
  NativeInitError,
  packageName,
  readBuildSettings,
  releaseProfile,
} from "./native-init.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

const SETTINGS: BuildSettings = {
  toolchain: '[toolchain]\nchannel = "1.0.0"\n',
  cargoConfig: '[build]\nrustflags = ["-C", "x"]\n',
  manifest: [
    "[workspace]",
    "",
    "# Not this one.",
    "[profile.test.package.x]",
    "opt-level = 2",
    "",
    "# Why it is set,",
    "# in two lines.",
    "[profile.release.package.tansy-gpui]",
    "codegen-units = 4096",
    "",
    "[profile.release.package.other]",
    "",
  ].join("\n"),
};

const PACKAGE_JSON = `{
  "name": "notes",
  "version": "1.0.0",
  "tansy": {
    "app": "com.example.notes",
    "title": "Notes"
  },
  "dependencies": {
    "tansy": "0.0.0"
  }
}
`;

/**
 * Every path below `root`, sorted, with what it holds: a file's text, a link's target.
 * Links are not followed, so a link to an ancestor is listed once.
 */
function snapshot(root: string, below = ""): string[] {
  return readdirSync(join(root, below))
    .sort()
    .flatMap((name) => {
      const path = join(below, name);
      const full = join(root, path);
      const stats = lstatSync(full);
      if (stats.isSymbolicLink()) return [`${path} -> ${readlinkSync(full)}`];
      if (stats.isDirectory()) return [`${path}/`, ...snapshot(root, path)];
      return [`${path}=${readFileSync(full, "utf8")}`];
    });
}

/** The files that make a directory a checkout of Tansy for `--tansy-path`. */
const CHECKOUT_FILES = [
  "crates/tansy-module/Cargo.toml",
  "crates/tansy-runner/Cargo.toml",
  "Cargo.lock",
];

/** An app `notes` and a checkout of Tansy beside it, both real paths. */
function setUp(packageJson = PACKAGE_JSON) {
  const root = realpathSync(temporaryDirectory());
  const app = join(root, "notes");
  const checkout = join(root, "tansy");
  writeFiles(app, { "package.json": packageJson });
  writeFiles(checkout, {
    ...Object.fromEntries(CHECKOUT_FILES.map((file) => [file, ""])),
    "Cargo.lock": "# the checkout's lock\n",
  });
  return { root, app, checkout };
}

const fromCheckout = (directory: string): TansySource => ({
  type: "path",
  directory,
});

function cargoToml(dependencies: string): string {
  return `# The app's own runner: Tansy's runner with the app's native modules. tansy dev and
# tansy package build it with cargo build --release, as package.json "tansy".native says.
[package]
name = "notes-runner"
version = "0.1.0"
edition = "2024"
publish = false

# A workspace of its own, so that no Cargo workspace around the app takes this crate in.
[workspace]

[[bin]]
name = "notes-runner"
path = "src/main.rs"

[dependencies]
${dependencies}
# Tansy's release settings for tansy-gpui, copied from Tansy's Cargo.toml. Without them the
# runner still works, but its paint path may be slower than Tansy's prebuilt runner's.
# Why it is set,
# in two lines.
[profile.release.package.tansy-gpui]
codegen-units = 4096
`;
}

test('writes the crate with path dependencies on the checkout and its Cargo.lock, and adds "tansy".native', () => {
  const { app, checkout } = setUp();
  const made = initNative({
    app,
    crate: "native",
    tansy: fromCheckout(checkout),
    settings: SETTINGS,
  });
  const crate = join(app, "native");
  expect(made).toEqual({
    directory: crate,
    files: [
      "Cargo.toml",
      "Cargo.lock",
      ".cargo/config.toml",
      "rust-toolchain.toml",
      "src/main.rs",
      ".gitignore",
    ],
    native: '{"native":{"crate":"native","modules":{"greeting":1}}}',
    added: true,
  });
  const read = (file: string) => readFileSync(join(crate, file), "utf8");
  expect(read("Cargo.toml")).toBe(
    cargoToml(
      'tansy-module = { path = "../../tansy/crates/tansy-module" }\ntansy-runner = { path = "../../tansy/crates/tansy-runner" }\n',
    ),
  );
  expect(read("Cargo.lock")).toBe("# the checkout's lock\n");
  expect(read(".cargo/config.toml")).toBe(SETTINGS.cargoConfig);
  expect(read("rust-toolchain.toml")).toBe(SETTINGS.toolchain);
  expect(read(".gitignore")).toBe("target/\n");
  const main = read("src/main.rs");
  expect(main).toContain(
    'fn name(&self) -> &\'static str {\n        "greeting"\n    }',
  );
  expect(main).toContain("fn version(&self) -> u32 {\n        1\n    }");
  expect(main).toContain('&["hello"]');
  expect(main).toContain("tansy_runner::main(Modules::new().with(Greeting))");
  expect(readFileSync(join(app, "package.json"), "utf8")).toBe(`{
  "name": "notes",
  "version": "1.0.0",
  "tansy": {
    "app": "com.example.notes",
    "title": "Notes",
    "native": {
      "crate": "native",
      "modules": {
        "greeting": 1
      }
    }
  },
  "dependencies": {
    "tansy": "0.0.0"
  }
}
`);
});

test("git dependencies name the repository and the commit, as TOML strings, and the crate gets no Cargo.lock", () => {
  const { app } = setUp('{"name":"notes"}');
  const made = initNative({
    app,
    crate: "rust/runner",
    tansy: {
      type: "git",
      url: 'https://example.com/a "b"\\c',
      rev: "6a0d\t4fbe",
    },
    settings: SETTINGS,
  });
  expect(made.files).not.toContain("Cargo.lock");
  expect(made.native).toBe(
    '{"native":{"crate":"rust/runner","modules":{"greeting":1}}}',
  );
  const at =
    'git = "https://example.com/a \\"b\\"\\\\c", rev = "6a0d\\u00094fbe"';
  expect(readFileSync(join(app, "rust/runner/Cargo.toml"), "utf8")).toBe(
    cargoToml(`tansy-module = { ${at} }\ntansy-runner = { ${at} }\n`),
  );
  // A package.json without "tansy" gains it last, and keeps having no final newline.
  expect(readFileSync(join(app, "package.json"), "utf8")).toBe(
    '{\n  "name": "notes",\n  "tansy": {\n    "native": {\n      "crate": "rust/runner",\n      "modules": {\n        "greeting": 1\n      }\n    }\n  }\n}',
  );
});

test('an app that has "tansy".native keeps it, and is told what it would be', () => {
  const packageJson =
    '{ "tansy": { "native": { "crate": "x", "modules": {} } } }\n';
  const { app, checkout } = setUp(packageJson);
  const made = initNative({
    app,
    crate: "native",
    tansy: fromCheckout(checkout),
    settings: SETTINGS,
  });
  expect(made).toMatchObject({
    added: false,
    native: '{"native":{"crate":"native","modules":{"greeting":1}}}',
  });
  expect(readFileSync(join(app, "package.json"), "utf8")).toBe(packageJson);
  expect(readFileSync(join(app, "native/Cargo.toml"), "utf8")).toContain(
    "[package]",
  );
});

describe("nothing is written", () => {
  /** Expects `initNative` to refuse with `message` and leave every file as it was. */
  function refused(
    root: string,
    request: Parameters<typeof initNative>[0],
    message: string,
  ) {
    const before = snapshot(root);
    expect(() => initNative(request)).toThrow(new NativeInitError(message));
    expect(snapshot(root)).toEqual(before);
  }

  test.each([
    "Cargo.toml",
    "Cargo.lock",
    ".cargo/config.toml",
    "rust-toolchain.toml",
    "src/main.rs",
    ".gitignore",
  ])("when the crate already holds %s", (file) => {
    const { root, app, checkout } = setUp();
    writeFiles(join(app, "native"), { [file]: "mine\n" });
    refused(
      root,
      {
        app,
        crate: "native",
        tansy: fromCheckout(checkout),
        settings: SETTINGS,
      },
      `${join(app, "native")} already holds ${file}; tansy native init never replaces a file: remove it or pass another --crate`,
    );
  });

  test("when it holds several, or a link where one would go, each named", () => {
    const { root, app, checkout } = setUp();
    writeFiles(join(app, "native"), { "Cargo.toml": "", "src/main.rs": "" });
    symlinkSync(join(root, "gone"), join(app, "native/.gitignore"));
    refused(
      root,
      {
        app,
        crate: "native",
        tansy: fromCheckout(checkout),
        settings: SETTINGS,
      },
      `${join(app, "native")} already holds Cargo.toml, src/main.rs, .gitignore; tansy native init never replaces a file: remove them or pass another --crate`,
    );
  });

  test.each([
    ["not JSON", "{", "is not valid JSON ("],
    ["no object", "[]", "must hold a JSON object"],
  ])("when package.json is %s", (_what, packageJson, message) => {
    const { root, app, checkout } = setUp(packageJson);
    const request = {
      app,
      crate: "native",
      tansy: fromCheckout(checkout),
      settings: SETTINGS,
    };
    const before = snapshot(root);
    expect(() => initNative(request)).toThrow(NativeInitError);
    expect(() => initNative(request)).toThrow(message);
    expect(snapshot(root)).toEqual(before);
  });

  test('when package.json "tansy" is not an object', () => {
    const { root, app, checkout } = setUp('{"tansy":[]}');
    refused(
      root,
      {
        app,
        crate: "native",
        tansy: fromCheckout(checkout),
        settings: SETTINGS,
      },
      'package.json "tansy" must be an object, so "tansy".native cannot be added to it',
    );
  });

  test("when the crate would be outside the app, by its path or a link", () => {
    const { root, app, checkout } = setUp();
    const request = (crate: string) => ({
      app,
      crate,
      tansy: fromCheckout(checkout),
      settings: SETTINGS,
    });
    refused(
      root,
      request("../native"),
      `--crate ../native resolves to ${join(root, "native")}, outside the app ${app}; it must be inside the app`,
    );
    symlinkSync(root, join(app, "up"));
    refused(
      root,
      request("up/native"),
      `--crate up/native resolves to ${join(root, "native")}, outside the app ${app}; it must be inside the app`,
    );
    mkdirSync(join(app, "native"));
    symlinkSync(root, join(app, "native/src"));
    refused(
      root,
      request("native"),
      `src/main.rs resolves to ${join(root, "main.rs")}, outside the app ${app}; it must be inside the app`,
    );
    refused(
      root,
      request("/abs"),
      '--crate /abs must be a directory relative to the app, as package.json "tansy".native.crate is',
    );
    refused(
      root,
      request("native/.."),
      "--crate native/.. names the app's own directory; name a directory inside it, such as native",
    );
  });

  test.each(CHECKOUT_FILES)("when --tansy-path has no %s", (file) => {
    const { root, app } = setUp();
    const partial = join(root, "partial");
    for (const present of CHECKOUT_FILES)
      if (present !== file) writeFiles(partial, { [present]: "" });
    refused(
      root,
      {
        app,
        crate: "native",
        tansy: fromCheckout(partial),
        settings: SETTINGS,
      },
      `--tansy-path ${partial} is not a checkout of Tansy: it has no ${file}`,
    );
  });

  test("when --tansy-path does not exist", () => {
    const { root, app } = setUp();
    const request = {
      app,
      crate: "native",
      tansy: fromCheckout(join(root, "missing")),
      settings: SETTINGS,
    };
    expect(() => initNative(request)).toThrow(
      `--tansy-path ${join(root, "missing")} cannot be resolved (`,
    );
    expect(snapshot(app)).toEqual([`package.json=${PACKAGE_JSON}`]);
  });
});

test.each([
  ["notes", "notes-runner"],
  ["My Notes!", "my-notes-runner"],
  ["field_notes", "field_notes-runner"],
  ["2048", "app-2048-runner"],
  ["--", "app-runner"],
  ["Ünïcode app", "n-code-app-runner"],
])("an app in %j gets the package %s", (directory, name) => {
  expect(packageName(`/apps/${directory}`)).toBe(name);
});

test("the release table is copied with the comment above it, up to the next table", () => {
  expect(releaseProfile(SETTINGS.manifest)).toBe(
    "# Why it is set,\n# in two lines.\n[profile.release.package.tansy-gpui]\ncodegen-units = 4096\n",
  );
  expect(() => releaseProfile("[workspace]\n")).toThrow(
    new NativeInitError(
      "Tansy's Cargo.toml has no table [profile.release.package.tansy-gpui], whose settings the crate copies; reinstall tansy-cli",
    ),
  );
});

const REPOSITORY = fileURLToPath(new URL("../../..", import.meta.url));

test("in this checkout, the build settings are the checkout's own files", () => {
  const settings = readBuildSettings(
    fileURLToPath(new URL("..", import.meta.url)),
  );
  expect(settings).toEqual({
    toolchain: readFileSync(join(REPOSITORY, "rust-toolchain.toml"), "utf8"),
    cargoConfig: readFileSync(join(REPOSITORY, ".cargo/config.toml"), "utf8"),
    manifest: readFileSync(join(REPOSITORY, "Cargo.toml"), "utf8"),
  });
  expect(releaseProfile(settings.manifest)).toMatch(
    /\n\[profile\.release\.package\.tansy-gpui\]\ncodegen-units = 4096\n$/,
  );
});

test("an installed CLI without its built settings says so", () => {
  const packageRoot = join(realpathSync(temporaryDirectory()), "a/b/tansy-cli");
  mkdirSync(packageRoot, { recursive: true });
  expect(() => readBuildSettings(packageRoot)).toThrow(
    `cannot read Tansy's build settings ${join(packageRoot, "dist/build-settings/rust-toolchain.toml")} (`,
  );
});
