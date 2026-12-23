import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  statSync,
  writeFileSync,
} from "node:fs";
import {
  basename,
  dirname,
  isAbsolute,
  join,
  relative,
  resolve,
} from "node:path";
import type { DektoSource } from "./arguments.js";
import {
  DEFAULT_MODULE_TYPES,
  isObject,
  parseConfig,
  resolveSettings,
} from "./config.js";
import { errorMessage, refuseFailure } from "./fs-errors.js";
import { insideApp } from "./runner.js";

// `dekto native init`: the app's own runner crate, which `dekto dev` and `dekto package`
// build when package.json names it in `"dekto".native`. It is built in a Cargo workspace
// of its own, which does not inherit Dekto's build settings, so it gets copies of them:
// the toolchain pin, PF-5's function alignment and PF-4's codegen units for dekto-gpui.

/** `dekto native init` cannot make the crate; the message says why. */
export class NativeInitError extends Error {
  override readonly name = "NativeInitError";
}

/** The crate's directory when `--crate` is not given, relative to the app. */
export const DEFAULT_CRATE = "native";

/** Dekto's build settings, which the app's runner crate copies. */
export interface BuildSettings {
  /** Dekto's rust-toolchain.toml. */
  readonly toolchain: string;
  /** Dekto's .cargo/config.toml. */
  readonly cargoConfig: string;
  /** Dekto's Cargo.toml, which holds the release settings of dekto-gpui. */
  readonly manifest: string;
}

/**
 * Where build.ts copies Dekto's build settings, byte for byte, relative to the CLI
 * package: a CLI installed outside a checkout of Dekto has no other copy. The files are
 * `rust-toolchain.toml`, `cargo-config.toml` (Dekto's `.cargo/config.toml`) and
 * `Cargo.toml`.
 */
export const BUILT_SETTINGS = "dist/build-settings";

/**
 * Dekto's build settings for the CLI at `packageRoot`: in a checkout of Dekto, which the
 * CLI is part of, the checkout's own files, and else the copies its build holds.
 */
export function readBuildSettings(packageRoot: string): BuildSettings {
  const workspace = resolve(packageRoot, "../..");
  const inCheckout = existsSync(
    join(workspace, "crates/dekto-runner/Cargo.toml"),
  );
  const read = (checkout: string, built: string) => {
    const path = inCheckout
      ? join(workspace, checkout)
      : join(packageRoot, BUILT_SETTINGS, built);
    try {
      return readFileSync(path, "utf8");
    } catch (error) {
      throw new NativeInitError(
        `cannot read Dekto's build settings ${path} (${errorMessage(error)}); reinstall dekto-cli`,
      );
    }
  };
  return {
    toolchain: read("rust-toolchain.toml", "rust-toolchain.toml"),
    cargoConfig: read(".cargo/config.toml", "cargo-config.toml"),
    manifest: read("Cargo.toml", "Cargo.toml"),
  };
}

/** The header of the table in Dekto's Cargo.toml that the app's crate copies. */
const RELEASE_PROFILE = "[profile.release.package.dekto-gpui]";

/**
 * The table {@link RELEASE_PROFILE} of Dekto's Cargo.toml as it is written there: the
 * comment lines right above its header, the header, and its keys up to the next blank
 * line or table.
 */
export function releaseProfile(manifest: string): string {
  const lines = manifest.split("\n");
  const header = lines.indexOf(RELEASE_PROFILE);
  if (header === -1)
    throw new NativeInitError(
      `Dekto's Cargo.toml has no table ${RELEASE_PROFILE}, whose settings the crate copies; reinstall dekto-cli`,
    );
  let start = header;
  while (lines[start - 1]?.startsWith("#") === true) start -= 1;
  let end = header + 1;
  for (let line = lines[end]; line !== undefined; line = lines[end]) {
    if (line === "" || line.startsWith("[")) break;
    end += 1;
  }
  return `${lines.slice(start, end).join("\n")}\n`;
}

/** The module the new crate registers, with its version. */
export const FIRST_MODULE = { name: "greeting", version: 1 } as const;

/**
 * The new crate's src/main.rs: one typed module, registered with Dekto's runner, so the
 * first `dekto dev` writes its types for the app.
 */
const MAIN_RS = `//! The app's own runner: Dekto's runner with the app's native modules, which the app's
//! JavaScript calls through \`NativeModules\` from \`@dekto/core\`.
use std::process::ExitCode;

use dekto_module::{Context, Events, Functions, ModuleError, Typed, TypedModule};
use dekto_runner::Modules;

/// Greets by name: \`hello(name)\` resolves to a greeting.
struct Greeting;

impl Greeting {
    fn hello(&mut self, _context: &Context, name: String) -> Result<String, ModuleError> {
        Ok(format!("Hello, {name}!"))
    }
}

impl TypedModule for Greeting {
    const NAME: &'static str = "${FIRST_MODULE.name}";
    const VERSION: u32 = ${FIRST_MODULE.version};

    fn declare(functions: &mut Functions<Self>, _events: &mut Events) {
        functions.add("hello", ["name"], Self::hello);
    }
}

fn main() -> ExitCode {
    dekto_runner::main(Modules::new().with(Typed::new(Greeting)))
}
`;

/** What `dekto native init` is asked to make. */
export interface InitRequest {
  /** The absolute directory of the app. */
  readonly app: string;
  /** The crate's directory, relative to the app. */
  readonly crate: string;
  /** Where the crate gets Dekto's crates; a checkout's path is absolute. */
  readonly dekto: DektoSource;
  readonly settings: BuildSettings;
}

/** What `dekto native init` made. */
export interface InitResult {
  /** The crate's directory, every symbolic link resolved. */
  readonly directory: string;
  /** The files it wrote, relative to {@link directory}, in the order they were written. */
  readonly files: readonly string[];
  /** The app's `"dekto".native` for the crate, as JSON. */
  readonly native: string;
  /** Whether that was added to package.json, which it is only if package.json had none. */
  readonly added: boolean;
  /** The last line to print: where the module types go, which init does not write. */
  readonly types: string;
}

/**
 * Writes the app's runner crate into `crate`, which must be inside the app, and, if
 * package.json has no `"dekto".native`, adds one that names the crate and its module.
 * Everything is checked before the first file is written: the crate's place, the source
 * of Dekto's crates, package.json, and that none of the crate's files exists. No file is
 * ever replaced; package.json is rewritten last, with its keys in their order and an
 * indent of two spaces.
 */
export function initNative({
  app,
  crate,
  dekto,
  settings,
}: InitRequest): InitResult {
  if (crate.includes("\0") || isAbsolute(crate))
    throw new NativeInitError(
      `--crate ${crate} must be a directory relative to the app, as package.json "dekto".native.crate is`,
    );
  const crateName = relative(app, resolve(app, crate));
  if (crateName === "")
    throw new NativeInitError(
      `--crate ${crate} names the app's own directory; name a directory inside it, such as ${DEFAULT_CRATE}`,
    );
  const refuse = (message: string) => new NativeInitError(message);
  const directory = insideApp(
    app,
    resolve(app, crate),
    `--crate ${crate}`,
    refuse,
  );
  const packagePath = join(app, "package.json");
  const packageText = readText(packagePath);
  const manifest = packageManifest(packageText, packagePath);
  // The config error every other command gives, before anything is written.
  resolveSettings(app, app, parseConfig(manifest.dekto), {});
  // An object or absent: the line above refuses anything else.
  const configured = isObject(manifest.dekto) ? manifest.dekto : undefined;
  const native = {
    crate: crateName,
    modules: { [FIRST_MODULE.name]: FIRST_MODULE.version },
  };
  const added =
    configured === undefined || !Object.hasOwn(configured, "native");
  const source = dektoSource(dekto, directory);
  const name = packageName(app);
  const files: ReadonlyArray<readonly [string, string]> = [
    [
      "Cargo.toml",
      cargoManifest(
        name,
        source.dependencies,
        releaseProfile(settings.manifest),
      ),
    ],
    ...(source.lock === null ? [] : ([["Cargo.lock", source.lock]] as const)),
    [".cargo/config.toml", settings.cargoConfig],
    ["rust-toolchain.toml", settings.toolchain],
    ["src/main.rs", MAIN_RS],
    [".gitignore", "target/\n"],
  ];
  // A link counts as a file, even one whose target is gone: it is not replaced either.
  const existing = files
    .map(([file]) => file)
    .filter(
      (file) =>
        lstatSync(join(directory, file), { throwIfNoEntry: false }) !==
        undefined,
    );
  if (existing.length > 0)
    throw new NativeInitError(
      `${directory} already holds ${existing.join(", ")}; dekto native init never replaces a file: remove ${existing.length === 1 ? "it" : "them"} or pass another --crate`,
    );
  for (const [file] of files)
    insideApp(app, join(directory, file), file, refuse);
  for (const [file, text] of files) {
    const path = join(directory, file);
    onDisk(`writing ${path}`, () => {
      mkdirSync(dirname(path), { recursive: true });
      // `wx`: a file that appeared since the check above is not replaced either.
      writeFileSync(path, text, { flag: "wx" });
    });
  }
  if (added) {
    const updated = { ...manifest, dekto: { ...configured, native } };
    const ending = packageText.endsWith("\n") ? "\n" : "";
    onDisk(`writing ${packagePath}`, () =>
      writeFileSync(
        packagePath,
        `${JSON.stringify(updated, null, 2)}${ending}`,
      ),
    );
  }
  return {
    directory,
    files: files.map(([file]) => file),
    native: JSON.stringify({ native }),
    added,
    types: added
      ? `The first dekto dev builds the runner and writes its module types to ${DEFAULT_MODULE_TYPES}; include that file in tsconfig.json, so NativeModules.get("${FIRST_MODULE.name}") is typed.`
      : `The first dekto dev builds the runner and writes its module types to package.json "dekto".native.types, by default ${DEFAULT_MODULE_TYPES}; include that file in tsconfig.json, so NativeModules.get is typed.`,
  };
}

/** The crate's dependencies on Dekto's crates, and with a checkout, its Cargo.lock. */
interface Source {
  readonly dependencies: string;
  readonly lock: string | null;
}

/**
 * The dependencies of the crate at `directory` on dekto-module and dekto-runner: by
 * path into a checkout of Dekto, relative to the crate, whose Cargo.lock the crate starts
 * from so that it builds with the versions Dekto is tested with; or by git.
 */
function dektoSource(dekto: DektoSource, directory: string): Source {
  if (dekto.type === "git") {
    const at = `git = ${tomlString(dekto.url)}, rev = ${tomlString(dekto.rev)}`;
    return {
      dependencies: `dekto-module = { ${at} }\ndekto-runner = { ${at} }\n`,
      lock: null,
    };
  }
  let checkout: string;
  try {
    checkout = realpathSync(dekto.directory);
  } catch (error) {
    throw new NativeInitError(
      `--dekto-path ${dekto.directory} cannot be resolved (${errorMessage(error)}); name a checkout of Dekto`,
    );
  }
  for (const file of [
    "crates/dekto-module/Cargo.toml",
    "crates/dekto-runner/Cargo.toml",
    "Cargo.lock",
  ])
    if (
      statSync(join(checkout, file), { throwIfNoEntry: false })?.isFile() !==
      true
    )
      throw new NativeInitError(
        `--dekto-path ${checkout} is not a checkout of Dekto: it has no ${file}`,
      );
  const path = (crate: string) =>
    tomlString(relative(directory, join(checkout, "crates", crate)));
  return {
    dependencies: `dekto-module = { path = ${path("dekto-module")} }\ndekto-runner = { path = ${path("dekto-runner")} }\n`,
    lock: readText(join(checkout, "Cargo.lock")),
  };
}

/** The crate's Cargo.toml. */
function cargoManifest(
  name: string,
  dependencies: string,
  profile: string,
): string {
  return `# The app's own runner: Dekto's runner with the app's native modules. dekto dev and
# dekto package build it with cargo build --release, as package.json "dekto".native says.
[package]
name = "${name}"
version = "0.1.0"
edition = "2024"
publish = false

# A workspace of its own, so that no Cargo workspace around the app takes this crate in.
[workspace]

[[bin]]
name = "${name}"
path = "src/main.rs"

[dependencies]
${dependencies}
# Dekto's release settings for dekto-gpui, copied from Dekto's Cargo.toml. Without them the
# runner still works, but its paint path may be slower than Dekto's prebuilt runner's.
${profile}`;
}

/**
 * The crate's package name: the app directory's name, lower case, with each run of
 * characters a package name cannot hold as one `-`, then `-runner`. It starts with a
 * letter, as Cargo requires.
 */
export function packageName(app: string): string {
  const stem = basename(app)
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^[-_]+|[-_]+$/g, "");
  if (stem === "") return "app-runner";
  return /^[a-z]/.test(stem) ? `${stem}-runner` : `app-${stem}-runner`;
}

/** `text` as a TOML basic string. */
function tomlString(text: string): string {
  let quoted = '"';
  for (const character of text) {
    const code = character.codePointAt(0) ?? 0;
    if (character === '"' || character === "\\") quoted += `\\${character}`;
    else if (code < 0x20 || code === 0x7f)
      quoted += `\\u${code.toString(16).padStart(4, "0")}`;
    else quoted += character;
  }
  return `${quoted}"`;
}

/** The members of package.json, refused unless it is a JSON object. */
function packageManifest(text: string, path: string): Record<string, unknown> {
  let manifest: unknown;
  try {
    manifest = JSON.parse(text);
  } catch (error) {
    throw new NativeInitError(
      `${path} is not valid JSON (${errorMessage(error)}), so "dekto".native cannot be added to it`,
    );
  }
  if (!isObject(manifest))
    throw new NativeInitError(`${path} must hold a JSON object`);
  return manifest;
}

function readText(path: string): string {
  return onDisk(`reading ${path}`, () => readFileSync(path, "utf8"));
}

/** Runs `work`, turning a file system failure into a refusal that says what was done. */
function onDisk<T>(doing: string, work: () => T): T {
  return refuseFailure(
    work,
    (error) => new NativeInitError(`failed ${doing}: ${errorMessage(error)}`),
  );
}
