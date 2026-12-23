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
import type { DektoSource } from "./arguments.js";
import { ConfigError, readConfig, resolveSettings } from "./config.js";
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
    "[profile.release.package.dekto-gpui]",
    "codegen-units = 4096",
    "",
    "[profile.release.package.other]",
    "",
  ].join("\n"),
};

const PACKAGE_JSON = `{
  "name": "notes",
  "version": "1.0.0",
  "dekto": {
    "app": "com.example.notes",
    "title": "Notes"
  },
  "dependencies": {
    "@dekto/core": "0.0.0"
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

/** The files that make a directory a checkout of Dekto for `--dekto-path`. */
const CHECKOUT_FILES = [
  "crates/dekto-module/Cargo.toml",
  "crates/dekto-runner/Cargo.toml",
  "Cargo.lock",
];

/** An app `notes` and a checkout of Dekto beside it, both real paths. */
function setUp(packageJson = PACKAGE_JSON) {
  const root = realpathSync(temporaryDirectory());
  const app = join(root, "notes");
  const checkout = join(root, "dekto");
  writeFiles(app, { "package.json": packageJson });
  writeFiles(checkout, {
    ...Object.fromEntries(CHECKOUT_FILES.map((file) => [file, ""])),
    "Cargo.lock": "# the checkout's lock\n",
  });
  return { root, app, checkout };
}

const fromCheckout = (directory: string): DektoSource => ({
  type: "path",
  directory,
});

function cargoToml(dependencies: string): string {
  return `# The app's own runner: Dekto's runner with the app's native modules. dekto dev and
# dekto package build it with cargo build --release, as package.json "dekto".native says.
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
# Dekto's release settings for dekto-gpui, copied from Dekto's Cargo.toml. Without them the
# runner still works, but its paint path may be slower than Dekto's prebuilt runner's.
# Why it is set,
# in two lines.
[profile.release.package.dekto-gpui]
codegen-units = 4096
`;
}

test('writes the crate with path dependencies on the checkout and its Cargo.lock, and adds "dekto".native', () => {
  const { app, checkout } = setUp();
  const made = initNative({
    app,
    crate: "native",
    dekto: fromCheckout(checkout),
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
    types:
      'The first dekto dev builds the runner and writes its module types to src/native-modules.d.ts; include that file in tsconfig.json, so NativeModules.get("greeting") is typed.',
  });
  const read = (file: string) => readFileSync(join(crate, file), "utf8");
  expect(read("Cargo.toml")).toBe(
    cargoToml(
      'dekto-module = { path = "../../dekto/crates/dekto-module" }\ndekto-runner = { path = "../../dekto/crates/dekto-runner" }\n',
    ),
  );
  expect(read("Cargo.lock")).toBe("# the checkout's lock\n");
  expect(read(".cargo/config.toml")).toBe(SETTINGS.cargoConfig);
  expect(read("rust-toolchain.toml")).toBe(SETTINGS.toolchain);
  expect(read(".gitignore")).toBe("target/\n");
  // A typed module, so the first dekto dev writes types for hello(name: string): string.
  const main = read("src/main.rs");
  // The package an app imports, not the command or the settings key.
  expect(main).toContain("`NativeModules` from `@dekto/core`.");
  expect(main).not.toContain("from `dekto`");
  expect(main).toContain("impl TypedModule for Greeting {");
  expect(main).toContain(
    'const NAME: &\'static str = "greeting";\n    const VERSION: u32 = 1;',
  );
  expect(main).toContain(
    "fn hello(&mut self, _context: &Context, name: String) -> Result<String, ModuleError> {",
  );
  expect(main).toContain('functions.add("hello", ["name"], Self::hello);');
  expect(main).toContain(
    "dekto_runner::main(Modules::new().with(Typed::new(Greeting)))",
  );
  expect(readFileSync(join(app, "package.json"), "utf8")).toBe(`{
  "name": "notes",
  "version": "1.0.0",
  "dekto": {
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
    "@dekto/core": "0.0.0"
  }
}
`);
});

test("git dependencies name the repository and the commit, as TOML strings, and the crate gets no Cargo.lock", () => {
  const { app } = setUp('{"name":"notes"}');
  const made = initNative({
    app,
    crate: "rust/runner",
    dekto: {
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
    cargoToml(`dekto-module = { ${at} }\ndekto-runner = { ${at} }\n`),
  );
  // A package.json without "dekto" gains it last, and keeps having no final newline.
  expect(readFileSync(join(app, "package.json"), "utf8")).toBe(
    '{\n  "name": "notes",\n  "dekto": {\n    "native": {\n      "crate": "rust/runner",\n      "modules": {\n        "greeting": 1\n      }\n    }\n  }\n}',
  );
});

test('an app that has "dekto".native keeps it, and is told what it would be', () => {
  const packageJson =
    '{ "dekto": { "native": { "crate": "x", "modules": {} } } }\n';
  const { app, checkout } = setUp(packageJson);
  const made = initNative({
    app,
    crate: "native",
    dekto: fromCheckout(checkout),
    settings: SETTINGS,
  });
  expect(made).toMatchObject({
    added: false,
    native: '{"native":{"crate":"native","modules":{"greeting":1}}}',
    types:
      'The first dekto dev builds the runner and writes its module types to package.json "dekto".native.types, by default src/native-modules.d.ts; include that file in tsconfig.json, so NativeModules.get is typed.',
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
        dekto: fromCheckout(checkout),
        settings: SETTINGS,
      },
      `${join(app, "native")} already holds ${file}; dekto native init never replaces a file: remove it or pass another --crate`,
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
        dekto: fromCheckout(checkout),
        settings: SETTINGS,
      },
      `${join(app, "native")} already holds Cargo.toml, src/main.rs, .gitignore; dekto native init never replaces a file: remove them or pass another --crate`,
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
      dekto: fromCheckout(checkout),
      settings: SETTINGS,
    };
    const before = snapshot(root);
    expect(() => initNative(request)).toThrow(NativeInitError);
    expect(() => initNative(request)).toThrow(message);
    expect(snapshot(root)).toEqual(before);
  });

  // The config error every other command gives for the same package.json, before any
  // file is written.
  test.each([
    '{"dekto":[]}',
    '{"dekto":{"app":"not an id"}}',
    '{"dekto":{"widht":800}}',
    '{"dekto":{"native":{"crate":7}}}',
    '{"dekto":{"title":"Notes","width":-1}}',
    '{"dekto":{"width":400,"minWidth":500}}',
  ])("when package.json is %s", (packageJson) => {
    const { root, app, checkout } = setUp(packageJson);
    const request = {
      app,
      crate: "native",
      dekto: fromCheckout(checkout),
      settings: SETTINGS,
    };
    let expected: unknown;
    try {
      resolveSettings(app, app, readConfig(app), {});
    } catch (error) {
      expected = error;
    }
    expect(expected).toBeInstanceOf(ConfigError);
    const before = snapshot(root);
    expect(() => initNative(request)).toThrow(expected as ConfigError);
    expect(() => initNative(request)).toThrow(ConfigError);
    expect(snapshot(root)).toEqual(before);
  });

  test("when the crate would be outside the app, by its path or a link", () => {
    const { root, app, checkout } = setUp();
    const request = (crate: string) => ({
      app,
      crate,
      dekto: fromCheckout(checkout),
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
      '--crate /abs must be a directory relative to the app, as package.json "dekto".native.crate is',
    );
    refused(
      root,
      request("native/.."),
      "--crate native/.. names the app's own directory; name a directory inside it, such as native",
    );
  });

  test.each(CHECKOUT_FILES)("when --dekto-path has no %s", (file) => {
    const { root, app } = setUp();
    const partial = join(root, "partial");
    for (const present of CHECKOUT_FILES)
      if (present !== file) writeFiles(partial, { [present]: "" });
    refused(
      root,
      {
        app,
        crate: "native",
        dekto: fromCheckout(partial),
        settings: SETTINGS,
      },
      `--dekto-path ${partial} is not a checkout of Dekto: it has no ${file}`,
    );
  });

  test("when --dekto-path does not exist", () => {
    const { root, app } = setUp();
    const request = {
      app,
      crate: "native",
      dekto: fromCheckout(join(root, "missing")),
      settings: SETTINGS,
    };
    expect(() => initNative(request)).toThrow(
      `--dekto-path ${join(root, "missing")} cannot be resolved (`,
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
    "# Why it is set,\n# in two lines.\n[profile.release.package.dekto-gpui]\ncodegen-units = 4096\n",
  );
  expect(() => releaseProfile("[workspace]\n")).toThrow(
    new NativeInitError(
      "Dekto's Cargo.toml has no table [profile.release.package.dekto-gpui], whose settings the crate copies; reinstall dekto-cli",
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
    /\n\[profile\.release\.package\.dekto-gpui\]\ncodegen-units = 4096\n$/,
  );
});

test("an installed CLI without its built settings says so", () => {
  const packageRoot = join(realpathSync(temporaryDirectory()), "a/b/dekto-cli");
  mkdirSync(packageRoot, { recursive: true });
  expect(() => readBuildSettings(packageRoot)).toThrow(
    `cannot read Dekto's build settings ${join(packageRoot, "dist/build-settings/rust-toolchain.toml")} (`,
  );
});
