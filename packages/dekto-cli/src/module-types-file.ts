import { spawnSync } from "node:child_process";
import {
  closeSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import {
  type AppConfig,
  ConfigError,
  DEFAULT_MODULE_TYPES,
  type NativeSettings,
} from "./config.js";
import { errorCode, errorMessage, programFailure } from "./fs-errors.js";
import {
  isGeneratedModuleTypes,
  MAX_MODULE_TYPES_BYTES,
  MODULE_TYPES_RENDERER,
  ModuleTypesError,
  moduleTypesVersions,
  readModuleTypes,
  readModuleTypesHeader,
  renderModuleTypes,
} from "./module-types.js";
import { type ModuleVersions, moduleProblem } from "./native-modules.js";
import { insideApp } from "./runner.js";
import { printable } from "./terminal.js";

// The declaration file of an app's native module types, `"dekto".native.types`: the one
// way the CLI asks the app's runner for its types (`--module-types`, docs/dev.md "Module
// types"), checks them, and writes the file or says it is stale. The file is written only
// from output that passed the validator and the module check `hello` gets, and only over
// a file dekto wrote, so a stock runner or a wrong `--runner` never replaces it.

/** The runner could not give usable module types, or the file cannot be kept; nothing was written. */
export class ModuleTypesFileError extends Error {
  override readonly name = "ModuleTypesFileError";
}

/** What `generateModuleTypes` is to do. */
export interface ModuleTypesRequest {
  /** The absolute path of the declaration file, from {@link moduleTypesPath}. */
  readonly path: string;
  /** The modules the bundle needs, from `"dekto".native.modules`. */
  readonly needs: ModuleVersions;
  /** The absolute path of the runner to ask. */
  readonly runner: string;
  /** Write nothing; say whether the file is missing or stale instead. */
  readonly check: boolean;
}

/** What `generateModuleTypes` found or did. */
export type ModuleTypesOutcome =
  /** The file was missing or stale, and now holds the runner's types. */
  | {
      readonly type: "written";
      readonly path: string;
      readonly modules: ModuleVersions;
    }
  /** The file's header says it holds these types already; it was left as it is. */
  | {
      readonly type: "fresh";
      readonly path: string;
      readonly modules: ModuleVersions;
    }
  /** With `check`: there is no file. */
  | { readonly type: "missing"; readonly path: string }
  /** With `check`: the file holds other types, or was rendered differently. */
  | { readonly type: "stale"; readonly path: string }
  /** The runner is older than `--module-types` (its usage error); nothing was written. */
  | {
      readonly type: "unsupported";
      readonly path: string;
      readonly runner: string;
    };

/** The app's `"dekto".native`, which `dekto native types` needs. */
export function requireNative(config: AppConfig): NativeSettings {
  if (config.native === undefined)
    throw new ConfigError(
      'package.json has no "dekto".native, so the app has no runner of its own to ask for module types; run dekto native init to make one',
    );
  return config.native;
}

/**
 * The absolute path of the app's declaration file, `"dekto".native.types` or the
 * default, refused unless it resolves inside the app with every symbolic link resolved.
 */
export function moduleTypesPath(app: string, native: NativeSettings): string {
  const types = native.types ?? DEFAULT_MODULE_TYPES;
  return insideApp(
    app,
    resolve(app, types),
    `package.json "dekto".native.types (${types})`,
    (message) => new ConfigError(message),
  );
}

/**
 * Asks `runner` for its module types and, unless the request is a check, writes them to
 * the declaration file when it is missing or its header does not state these types. In
 * order: the runner's output is read whole, up to `MAX_MODULE_TYPES_BYTES`; it must pass
 * `readModuleTypes`; its modules must serve `needs` (`moduleProblem`); and a file that
 * exists must start with the generated first line. Any failure throws a
 * {@link ModuleTypesFileError} or `ConfigError` and writes nothing. A runner older than
 * the flag is an outcome, not an error, so each caller decides whether it is fatal.
 */
export function generateModuleTypes(
  request: ModuleTypesRequest,
): ModuleTypesOutcome {
  const { path, needs, runner, check } = request;
  const output = askRunner(runner, path);
  if (output === null) return { type: "unsupported", path, runner };
  let types: ReturnType<typeof readModuleTypes>;
  try {
    types = readModuleTypes(output);
  } catch (error) {
    if (!(error instanceof ModuleTypesError)) throw error;
    throw new ModuleTypesFileError(
      `the runner ${runner} printed module types this dekto-cli refuses: ${error.message}; ${path} is unchanged`,
    );
  }
  const modules = moduleTypesVersions(types);
  const problem = moduleProblem(needs, modules, `the runner ${runner}`);
  if (problem !== null)
    throw new ModuleTypesFileError(`${problem}; ${path} is unchanged`);
  const existing = readExisting(path);
  if (existing !== null) {
    const header = readModuleTypesHeader(existing);
    if (
      header !== null &&
      header.renderer === MODULE_TYPES_RENDERER &&
      header.hash === types.hash
    )
      return { type: "fresh", path, modules };
    if (header === null && !isGeneratedModuleTypes(existing))
      throw new ModuleTypesFileError(
        `${path} does not start with the line dekto writes, so it may be your own file and is left as it is; move it, or name another file in package.json "dekto".native.types`,
      );
  }
  if (check) return { type: existing === null ? "missing" : "stale", path };
  writeReplacing(path, renderModuleTypes(types));
  return { type: "written", path, modules };
}

/** The line `dekto native types` prints for `outcome`, and whether the command failed. */
export function moduleTypesLine(
  cwd: string,
  outcome: ModuleTypesOutcome,
): { readonly failed: boolean; readonly text: string } {
  const shown = printable(relative(cwd, outcome.path) || outcome.path);
  switch (outcome.type) {
    case "written":
      return {
        failed: false,
        text: `Wrote ${shown} with the types of ${modulesText(outcome.modules)}.`,
      };
    case "fresh":
      return {
        failed: false,
        text: `${shown} already holds the types of ${modulesText(outcome.modules)}.`,
      };
    case "missing":
      return {
        failed: true,
        text: `${shown} does not exist; run dekto native types to write it.`,
      };
    case "stale":
      return {
        failed: true,
        text: `${shown} does not hold the runner's module types; run dekto native types to write it again.`,
      };
    case "unsupported":
      return {
        failed: true,
        text: `The runner ${printable(outcome.runner)} does not report module types (it is older than this dekto-cli); ${shown} is unchanged.`,
      };
  }
}

/**
 * The modules in the runner's order, for a message. Each name passed `readModuleTypes`,
 * which holds it to the module name rule, so it carries no control character.
 */
function modulesText(modules: ModuleVersions): string {
  if (modules.size === 0) return "the runner's modules: it has none";
  const named = [...modules].map(([name, version]) => `${name} ${version}`);
  return `the runner's modules: ${named.join(", ")}`;
}

/**
 * The exact bytes `runner --module-types` printed, or `null` when it stopped with status
 * 2, the usage error of a runner older than the flag.
 */
function askRunner(runner: string, path: string): Uint8Array | null {
  const unchanged = `${path} is unchanged`;
  const result = spawnSync(runner, ["--module-types"], {
    stdio: ["ignore", "pipe", "pipe"],
    maxBuffer: MAX_MODULE_TYPES_BYTES,
  });
  if (result.error !== undefined) {
    if (errorCode(result.error) === "ENOBUFS")
      throw new ModuleTypesFileError(
        `the runner ${runner} --module-types wrote more than ${MAX_MODULE_TYPES_BYTES} bytes, the most this dekto-cli reads; ${unchanged}`,
      );
    throw new ModuleTypesFileError(
      `cannot run the runner ${runner} --module-types (${errorMessage(result.error)}); ${unchanged}`,
    );
  }
  if (result.status === 2) return null;
  if (result.status !== 0) {
    const ended =
      result.status === null
        ? `was stopped by ${result.signal}`
        : `exited with ${result.status}`;
    const failure = programFailure(
      Object.assign(new Error(ended), { stderr: result.stderr }),
    );
    throw new ModuleTypesFileError(
      `the runner ${runner} --module-types failed (${failure}); ${unchanged}`,
    );
  }
  // A runner whose stdout is closed prints nothing and still exits 0 (docs/dev.md
  // "Module types"), which is not a document to parse.
  if (result.stdout.byteLength === 0)
    throw new ModuleTypesFileError(
      `the runner ${runner} printed no module types (--module-types wrote nothing and exited 0); ${unchanged}`,
    );
  return result.stdout;
}

/** The text of the file at `path`, or `null` when there is none. */
function readExisting(path: string): string | null {
  try {
    return readFileSync(path, "utf8");
  } catch (error) {
    if (errorCode(error) === "ENOENT") return null;
    throw new ModuleTypesFileError(
      `cannot read ${path} (${errorMessage(error)}); it is unchanged`,
    );
  }
}

/**
 * Writes `text` to `path` through a new file beside it, renamed over it, so the file is
 * never seen half written; the new file is made exclusively, so no link is followed.
 */
function writeReplacing(path: string, text: string): void {
  const directory = dirname(path);
  const temporary = join(directory, `.${basename(path)}.${process.pid}.tmp`);
  let made = false;
  try {
    mkdirSync(directory, { recursive: true });
    const descriptor = openSync(temporary, "wx");
    made = true;
    try {
      writeFileSync(descriptor, text);
    } finally {
      closeSync(descriptor);
    }
    renameSync(temporary, path);
  } catch (error) {
    if (made) rmSync(temporary, { force: true });
    throw new ModuleTypesFileError(
      `cannot write ${path} (${errorMessage(error)}); it is unchanged`,
    );
  }
}
