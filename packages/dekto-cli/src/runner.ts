import { spawn } from "node:child_process";
import { hash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  readFileSync,
  realpathSync,
  statSync,
} from "node:fs";
import { findPackageJSON } from "node:module";
import {
  basename,
  dirname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
} from "node:path";
import { pathToFileURL } from "node:url";
import { errorMessage } from "./fs-errors.js";

// `scripts/build-runner.mjs` runs this file without a build step, so it imports no sibling
// module and uses only types Node can strip.

/** No usable runner binary; the message says what to do about it. */
export class RunnerError extends Error {
  override readonly name = "RunnerError";
}

/** Runs cargo to its end, with its progress on the terminal. */
export type RunCargo = (
  args: readonly string[],
  cwd: string,
) => Promise<{ readonly code: number | null; readonly stdout: string }>;

/** The app's own runner crate, as package.json `"dekto".native.crate` names it. */
export interface AppCrate {
  /** The absolute directory of the app. */
  readonly app: string;
  /** The crate's directory, relative to the app. */
  readonly crate: string;
}

/** Where to look for the runner. */
export interface RunnerSearch {
  /** The value of `--runner`. */
  readonly flag: string | undefined;
  /** The value of `DEKTO_RUNNER`. */
  readonly environment: string | undefined;
  /** The app's own runner crate, which cargo builds when neither of the above is given. */
  readonly native?: AppCrate;
  readonly cwd: string;
  /** Where the runner is to run, as `<process.platform>-<process.arch>`. */
  readonly platform: string;
  /** The directory of the `dekto-cli` package. */
  readonly packageRoot: string;
  readonly runCargo: RunCargo;
  /** The environment cargo runs in, which {@link rustFlagsWarning} reads. */
  readonly cargoEnvironment: CargoEnvironment;
  /** Says which runner this repository's checkout is about to build or use. */
  readonly report: (text: string) => void;
}

/** Environment variables by name, as `process.env` holds them. */
export type CargoEnvironment = Readonly<Record<string, string | undefined>>;

/** What {@link buildRunner} needs of the world. */
export type CargoBuild = Pick<
  RunnerSearch,
  "runCargo" | "cargoEnvironment" | "report"
>;

/**
 * The variables whose value cargo takes in place of every config file's rustflags. Set
 * to the empty string, either still replaces them, with no flags.
 */
const RUST_FLAG_VARIABLES = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] as const;

/**
 * `CARGO_TARGET_<TRIPLE>_RUSTFLAGS`, which sets `target.<triple>.rustflags`: cargo takes
 * it in place of the config's `build.rustflags` when it builds for that triple, but only
 * if it holds a flag (empty or blank, the config's flags stay). `target.<cfg>.rustflags`
 * has no environment form, and `CARGO_BUILD_RUSTFLAGS` adds to the config's list.
 */
const TARGET_RUST_FLAGS = /^CARGO_TARGET_[A-Z0-9_]+_RUSTFLAGS$/;

/**
 * The one line said before cargo builds a runner whose `config` (a `.cargo/config.toml`)
 * sets PF-5's function alignment, when `environment` sets `RUSTFLAGS` or
 * `CARGO_ENCODED_RUSTFLAGS`, which cargo uses instead even when empty, or a
 * `CARGO_TARGET_<TRIPLE>_RUSTFLAGS` that holds a flag, which cargo uses instead when it
 * builds for that triple; `null` otherwise. The line names every such variable. The build
 * goes on with the user's flags.
 */
export function rustFlagsWarning(
  environment: CargoEnvironment,
  config: string,
): string | null {
  const replacing = RUST_FLAG_VARIABLES.filter(
    (name) => environment[name] !== undefined,
  );
  const targets = Object.keys(environment)
    .filter(
      (name) =>
        TARGET_RUST_FLAGS.test(name) && /\S/.test(environment[name] ?? ""),
    )
    .sort();
  const names = [...replacing, ...targets];
  if (names.length === 0) return null;
  const listed = new Intl.ListFormat("en", { type: "conjunction" }).format(
    names,
  );
  const verb = names.length === 1 ? "replaces" : "replace";
  // Only RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS replaces the flags for every target.
  const scope =
    replacing.length > 0
      ? ""
      : names.length === 1
        ? ", for the target it names,"
        : ", for the targets they name,";
  return `${listed} ${verb}${scope} the rustflags of ${config}, which align every function to 64 bytes (PF-5), so the runner may paint slower; building with your flags.`;
}

/** The package that carries the runner of each supported platform. */
const RUNNER_PACKAGES: ReadonlyMap<string, string> = new Map([
  ["darwin-arm64", "dekto-runner-darwin-arm64"],
]);

const CARGO_ARGUMENTS = [
  "build",
  "--release",
  "-p",
  "dekto-runner",
  // Names the binary wherever the target directory is; errors still render as text.
  "--message-format=json-render-diagnostics",
] as const;

/**
 * The absolute path of the runner: `--runner`, `DEKTO_RUNNER`, the app's own runner crate
 * built by cargo, the platform's package, or in this repository what cargo builds. Every
 * failure is a {@link RunnerError}.
 */
export async function resolveRunner(search: RunnerSearch): Promise<string> {
  const { flag, environment, cwd, platform, packageRoot, report } = search;
  if (flag !== undefined)
    return runnerFile(
      flag,
      cwd,
      "--runner",
      "pass the path of a dekto-runner binary",
    );
  if (environment !== undefined && environment !== "")
    return runnerFile(
      environment,
      cwd,
      "DEKTO_RUNNER",
      "set it to the path of a dekto-runner binary, or unset it",
    );
  if (search.native !== undefined) return buildAppRunner(search.native, search);
  const packageName = RUNNER_PACKAGES.get(platform);
  if (packageName === undefined)
    throw new RunnerError(
      `there is no runner for ${platform}, only for ${[...RUNNER_PACKAGES.keys()].join(", ")}; pass --runner <path> if you have built one`,
    );
  const workspace = resolve(packageRoot, "../..");
  const inRepository = existsSync(
    join(workspace, "crates/dekto-runner/Cargo.toml"),
  );
  const directory = packageDirectory(packageName, packageRoot);
  if (inRepository) {
    // Here the package is always present, but `bin` is not under version control.
    if (directory === null || !existsSync(join(directory, "bin")))
      return buildRunner(workspace, search);
    const runner = packagedRunner(directory, "run pnpm build:runner");
    report(
      `Using the prebuilt runner ${runner}; remove its directory to build one from this checkout.`,
    );
    return runner;
  }
  if (directory === null)
    throw new RunnerError(
      `no runner found: ${packageName} is not installed; install dekto-cli with its optional dependencies, pass --runner <path> or set DEKTO_RUNNER`,
    );
  return packagedRunner(
    directory,
    `reinstall ${packageName}, pass --runner <path> or set DEKTO_RUNNER`,
  );
}

function runnerFile(
  value: string,
  cwd: string,
  source: string,
  fix: string,
): string {
  const path = resolve(cwd, value);
  if (statSync(path, { throwIfNoEntry: false })?.isFile() !== true)
    throw new RunnerError(
      `${source} names ${path}, which is not a file; ${fix}`,
    );
  return path;
}

/** Where the package `name` is installed for the CLI; `null` if it is not. */
function packageDirectory(name: string, packageRoot: string): string | null {
  // Not `require.resolve`: that also looks in NODE_PATH, which pnpm's shims set.
  try {
    const manifest = findPackageJSON(
      name,
      pathToFileURL(join(packageRoot, "package.json")),
    );
    return manifest === undefined ? null : dirname(manifest);
  } catch (error) {
    if (isError(error) && error.code === "ERR_MODULE_NOT_FOUND") return null;
    throw error;
  }
}

/** The binary in a runner package, once its bytes are the ones its manifest names. */
function packagedRunner(directory: string, fix: string): string {
  const path = join(directory, "bin/dekto-runner");
  const manifestPath = join(directory, "bin/runner.json");
  let binary: Buffer;
  let manifest: unknown;
  try {
    binary = readFileSync(path);
    manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  } catch (error) {
    const reason = errorMessage(error);
    throw new RunnerError(
      `cannot read the runner in ${directory} (${reason}); ${fix}`,
    );
  }
  if (hash("sha256", binary) !== manifestSha256(manifest))
    throw new RunnerError(
      `${path} is not the binary that ${manifestPath} describes; ${fix}`,
    );
  return path;
}

function manifestSha256(manifest: unknown): unknown {
  return typeof manifest === "object" &&
    manifest !== null &&
    "sha256" in manifest
    ? manifest.sha256
    : undefined;
}

function isError(error: unknown): error is NodeJS.ErrnoException {
  return error instanceof Error;
}

/** Builds the release runner of the repository at `workspace` and returns its path. */
export async function buildRunner(
  workspace: string,
  { runCargo, cargoEnvironment, report }: CargoBuild,
): Promise<string> {
  report("Building the runner (cargo build --release -p dekto-runner).");
  warnOfRustFlags(
    cargoEnvironment,
    join(workspace, ".cargo/config.toml"),
    report,
  );
  const { code, stdout } = await runCargo(CARGO_ARGUMENTS, workspace);
  if (code !== 0)
    throw new RunnerError(
      `cargo could not build the runner (exit ${code}); fix what it reports, or pass --runner <path>`,
    );
  const executable = runnerExecutable(stdout);
  if (executable === null)
    throw new RunnerError(
      "cargo named no dekto-runner executable; pass --runner <path>",
    );
  return executable;
}

/**
 * Builds the app's own runner crate, which must be inside the app and hold a Cargo.toml,
 * and returns the path of its one binary. Cargo runs in the crate's directory, where it
 * finds the crate's `.cargo/config.toml` and rustup its `rust-toolchain.toml`.
 */
export async function buildAppRunner(
  { app, crate }: AppCrate,
  { runCargo, cargoEnvironment, report }: CargoBuild,
): Promise<string> {
  const name = `package.json "dekto".native.crate (${crate})`;
  const refuse = (message: string) => new RunnerError(message);
  const directory = insideApp(app, resolve(app, crate), name, refuse);
  const manifest = join(directory, "Cargo.toml");
  if (statSync(manifest, { throwIfNoEntry: false })?.isFile() !== true)
    throw new RunnerError(
      `${name} names ${directory}, which holds no Cargo.toml; run dekto native init to make the app's runner crate there, or name the directory that holds it`,
    );
  insideApp(app, manifest, manifest, refuse);
  report(
    `Building the app's runner (cargo build --release --manifest-path ${manifest}).`,
  );
  warnOfRustFlags(
    cargoEnvironment,
    join(directory, ".cargo/config.toml"),
    report,
  );
  const { code, stdout } = await runCargo(
    [
      "build",
      "--release",
      "--manifest-path",
      manifest,
      "--message-format=json-render-diagnostics",
    ],
    directory,
  );
  if (code !== 0)
    throw new RunnerError(
      `cargo could not build the app's runner ${manifest} (exit ${code}); fix what it reports, or pass --runner <path>`,
    );
  const [binary, ...others] = binariesOf(stdout, manifest);
  if (binary === undefined)
    throw new RunnerError(
      `cargo built no binary of ${manifest}; the app's runner crate needs one [[bin]], whose main calls dekto_runner::main`,
    );
  if (others.length > 0)
    throw new RunnerError(
      `the app's runner crate ${manifest} has ${others.length + 1} binaries (${[binary, ...others].map(({ name }) => name).join(", ")}); keep the one whose main calls dekto_runner::main and remove the others`,
    );
  return binary.executable;
}

function warnOfRustFlags(
  environment: CargoEnvironment,
  config: string,
  report: (text: string) => void,
): void {
  const warning = rustFlagsWarning(environment, config);
  if (warning !== null) report(warning);
}

/** A binary cargo built: its target's name and its path. */
interface Binary {
  readonly name: string;
  readonly executable: string;
}

/** The binaries of the package whose manifest is `manifest`, in cargo's JSON messages. */
function binariesOf(messages: string, manifest: string): Binary[] {
  const binaries: Binary[] = [];
  for (const line of messages.split("\n")) {
    if (!line.startsWith("{")) continue;
    const message: {
      reason?: unknown;
      manifest_path?: unknown;
      target?: { name?: unknown; kind?: unknown };
      executable?: unknown;
    } = JSON.parse(line);
    const { name, kind } = message.target ?? {};
    if (
      message.reason === "compiler-artifact" &&
      message.manifest_path === manifest &&
      Array.isArray(kind) &&
      kind.includes("bin") &&
      typeof name === "string" &&
      typeof message.executable === "string"
    )
      binaries.push({ name, executable: message.executable });
  }
  return binaries;
}

/**
 * `path` with every symbolic link resolved, refused unless it is in the app directory
 * `app` or below it: its nearest existing ancestor is resolved by `realpath` and the
 * missing rest appended, so a link anywhere on the way that leaves the app is refused.
 * `name` names the path in a refusal, which `failure` makes.
 */
export function insideApp(
  app: string,
  path: string,
  name: string,
  failure: (message: string) => Error,
): string {
  const missing: string[] = [];
  let existing = path;
  while (
    lstatSync(existing, { throwIfNoEntry: false }) === undefined &&
    dirname(existing) !== existing
  ) {
    missing.unshift(basename(existing));
    existing = dirname(existing);
  }
  const real = (target: string, what: string) => {
    try {
      return realpathSync(target);
    } catch (error) {
      const reason = isError(error)
        ? (error.code ?? error.message)
        : `${error}`;
      throw failure(`cannot resolve ${what} ${target} (${reason})`);
    }
  };
  const root = real(app, "the app directory");
  const resolved = join(real(existing, name), ...missing);
  const inside = relative(root, resolved);
  if (inside.split(sep)[0] === ".." || isAbsolute(inside))
    throw failure(
      `${name} resolves to ${resolved}, outside the app ${root}; it must be inside the app`,
    );
  return resolved;
}

/** The runner's path in cargo's JSON messages. */
function runnerExecutable(messages: string): string | null {
  for (const line of messages.split("\n")) {
    if (!line.startsWith("{")) continue;
    const message: {
      reason?: unknown;
      target?: { name?: unknown };
      executable?: unknown;
    } = JSON.parse(line);
    if (
      message.reason === "compiler-artifact" &&
      message.target?.name === "dekto-runner" &&
      typeof message.executable === "string"
    )
      return message.executable;
  }
  return null;
}

/** Runs the cargo on `PATH`. */
export const runCargo: RunCargo = (args, cwd) =>
  new Promise((settle, fail) => {
    const child = spawn("cargo", args, {
      cwd,
      stdio: ["ignore", "pipe", "inherit"],
    });
    const chunks: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => chunks.push(chunk));
    child.on("error", (error) =>
      fail(
        new RunnerError(
          `cannot run cargo (${error.message}); pass --runner <path> or set DEKTO_RUNNER`,
        ),
      ),
    );
    child.on("close", (code) =>
      settle({ code, stdout: Buffer.concat(chunks).toString("utf8") }),
    );
  });
