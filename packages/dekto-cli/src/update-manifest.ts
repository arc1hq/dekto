import { createHash } from "node:crypto";
import { APP_ID_RULE, isAppId } from "./app-id.js";
import { isObject } from "./config.js";
import { MAX_MODULES } from "./module-limits.js";
import {
  isMinimumVersion,
  isModuleName,
  type ModuleVersions,
  sortedModules,
} from "./native-modules.js";
import {
  MANIFEST_FORMAT,
  MAX_ASSET_BYTES,
  MAX_BUNDLE_BYTES,
  MAX_FILES,
  MAX_MANIFEST_BYTES,
  MAX_TOTAL_BYTES,
  MODULES_MANIFEST_FORMAT,
} from "./update-limits.js";

// The pure half of update packages: the path rule, the manifest and its one text form.
// docs/ota.md is the format; crates/dekto-updates is the verifier these rules mirror.

/** An update package or source cannot be made or used; the message says what and why. */
export class UpdateError extends Error {
  override readonly name = "UpdateError";
}

/** The `code` of a Node system error, or the error as text. */
export function errorCode(error: unknown): string {
  return error instanceof Error && "code" in error
    ? `${error.code}`
    : `${error}`;
}

/**
 * Runs `step`; a filesystem error (EACCES, ENOSPC, …) becomes an {@link UpdateError} that
 * says what was being done, so the command ends with one line instead of a stack.
 */
export function onDisk<Result>(doing: string, step: () => Result): Result {
  try {
    return step();
  } catch (error) {
    if (error instanceof UpdateError) throw error;
    throw new UpdateError(`${doing} failed (${errorCode(error)})`);
  }
}

/** The bundle's only path in a package. */
export const BUNDLE_PATH = "bundle.js";

/** The directory every other file of a package is under. */
export const ASSETS_DIR = "assets";

/** The signed metadata's file name. */
export const MANIFEST_FILE = "manifest.json";

/** The signature's file name. */
export const SIGNATURE_FILE = "manifest.sig";

/** One listed file: its package path, its exact size and the sha256 of those bytes. */
export interface Entry {
  readonly path: string;
  readonly bytes: number;
  readonly sha256: string;
}

/** The versions of the runner an update is built for. */
export interface RunnerVersions {
  readonly protocol: number;
  readonly hostInterface: number;
}

/**
 * A manifest: format 1, or with `modules` format 2. Its text states the modules sorted by
 * name, whatever order the map holds them in.
 */
export interface Manifest extends RunnerVersions {
  readonly app: string;
  readonly sequence: number;
  readonly bundle: Entry;
  readonly files: readonly Entry[];
  /**
   * The native modules the update needs, each with its minimum version; absent or empty
   * for an update that needs none, which is format 1.
   */
  readonly modules?: ModuleVersions;
}

const SEGMENT = /^[A-Za-z0-9._@+-]+$/;

/** What the path rule allows, for messages. */
export const PATH_RULE =
  "names may use only ASCII letters, digits and . _ - @ +, and may not be . or ..";

/** Whether `name` can be one segment of a package path. */
export function isPathSegment(name: string): boolean {
  return SEGMENT.test(name) && name !== "." && name !== "..";
}

/** Whether `path` obeys the package path rule (docs/ota.md "Paths"). */
export function isPackagePath(path: string): boolean {
  return path !== "" && path.split("/").every(isPathSegment);
}

/** Whether `value` can be a sequence: a positive integer JavaScript holds exactly. */
export function isSequence(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
}

/** Lowercase hex sha256 of `bytes`. */
export function sha256(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

/** The entry that describes `bytes` at `path`. */
export function entryFor(path: string, bytes: Uint8Array): Entry {
  return { path, bytes: bytes.byteLength, sha256: sha256(bytes) };
}

/**
 * Refuses a list of asset paths the manifest rules forbid: two that one case-insensitive
 * filesystem stores as one file, or one that is a directory of another.
 */
export function checkAssetPaths(paths: readonly string[]): void {
  const folded = new Map<string, string>();
  for (const path of paths) {
    const key = path.toLowerCase();
    const earlier = folded.get(key);
    if (earlier !== undefined)
      throw new UpdateError(
        `${path} and ${earlier} are one file on a case-insensitive disk; rename one`,
      );
    folded.set(key, path);
  }
  for (const path of paths) {
    const segments = path.toLowerCase().split("/");
    for (let end = 1; end < segments.length; end += 1) {
      const directory = folded.get(segments.slice(0, end).join("/"));
      if (directory !== undefined)
        throw new UpdateError(
          `${directory} is a file and also the directory of ${path} on a case-insensitive disk; rename one`,
        );
    }
  }
}

/** Refuses a package whose files' sizes, the bundle's included, exceed {@link MAX_TOTAL_BYTES}. */
export function checkTotal(sizes: readonly number[]): void {
  const total = sizes.reduce((sum, bytes) => sum + bytes, 0);
  if (total > MAX_TOTAL_BYTES)
    throw new UpdateError(
      `the package holds ${total} bytes, more than an update may (${MAX_TOTAL_BYTES})`,
    );
}

/**
 * The one text form of a manifest: two-space JSON with its keys in the order of
 * docs/ota.md, and a final newline. An update that needs native modules is format 2, with
 * `modules` last and its members sorted by name; any other is format 1, without `modules`.
 * `dekto publish` signs only a manifest in this form.
 */
export function manifestText(manifest: Manifest): string {
  const entry = ({ path, bytes, sha256 }: Entry) => ({ path, bytes, sha256 });
  const modules = sortedModules(manifest.modules ?? new Map());
  const ordered = {
    format: modules.length === 0 ? MANIFEST_FORMAT : MODULES_MANIFEST_FORMAT,
    app: manifest.app,
    sequence: manifest.sequence,
    protocol: manifest.protocol,
    hostInterface: manifest.hostInterface,
    bundle: entry(manifest.bundle),
    files: manifest.files.map(entry),
    // A name starts with a letter, so no member is an index JSON.stringify would reorder.
    ...(modules.length === 0 ? {} : { modules: Object.fromEntries(modules) }),
  };
  return `${JSON.stringify(ordered, null, 2)}\n`;
}

/** {@link manifestText} as bytes, refused if it exceeds {@link MAX_MANIFEST_BYTES}. */
export function manifestBytes(manifest: Manifest): Buffer {
  const bytes = Buffer.from(manifestText(manifest));
  if (bytes.byteLength > MAX_MANIFEST_BYTES)
    throw new UpdateError(
      `manifest.json would be ${bytes.byteLength} bytes, more than an update may (${MAX_MANIFEST_BYTES}); ship fewer assets or shorter names`,
    );
  return bytes;
}

/**
 * Reads manifest bytes back, by every rule of docs/ota.md, and only if they are exactly
 * the text {@link manifestText} writes. That refuses duplicate keys, other number
 * spellings and other layouts that `JSON.parse` would hide.
 */
export function parseManifest(bytes: Uint8Array): Manifest {
  if (bytes.byteLength > MAX_MANIFEST_BYTES)
    throw new UpdateError(
      `manifest.json exceeds ${MAX_MANIFEST_BYTES} bytes, more than an update may`,
    );
  const text = Buffer.from(bytes).toString("utf8");
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new UpdateError("manifest.json is not JSON");
  }
  if (!isObject(value))
    throw new UpdateError("manifest.json the manifest must be an object");
  // Format first: which keys the manifest may have depends on it.
  const { format } = value;
  if (format !== MANIFEST_FORMAT && format !== MODULES_MANIFEST_FORMAT)
    throw new UpdateError(
      `manifest.json is not format ${MANIFEST_FORMAT} or ${MODULES_MANIFEST_FORMAT}, the ones this dekto writes`,
    );
  const root = object(value, "the manifest", format, [
    "format",
    "app",
    "sequence",
    "protocol",
    "hostInterface",
    "bundle",
    "files",
    ...(format === MODULES_MANIFEST_FORMAT ? ["modules"] : []),
  ]);
  if (typeof root.app !== "string" || !isAppId(root.app))
    throw new UpdateError(`manifest.json app must be ${APP_ID_RULE}`);
  if (!isSequence(root.sequence))
    throw new UpdateError(
      "manifest.json sequence must be a positive whole number below 2^53",
    );
  const bundle = entry(root.bundle, "bundle", format, MAX_BUNDLE_BYTES);
  if (bundle.path !== BUNDLE_PATH)
    throw new UpdateError(`manifest.json bundle.path must be ${BUNDLE_PATH}`);
  if (!Array.isArray(root.files))
    throw new UpdateError("manifest.json files must be an array");
  if (root.files.length > MAX_FILES)
    throw new UpdateError(
      `manifest.json lists more than ${MAX_FILES} files, more than an update may`,
    );
  const files = root.files.map((file: unknown, index) => {
    const name = `files[${index}]`;
    const listed = entry(file, name, format, MAX_ASSET_BYTES);
    const [first, ...rest] = listed.path.split("/");
    if (first !== ASSETS_DIR || rest.length === 0)
      throw new UpdateError(
        `manifest.json ${name}.path is not under ${ASSETS_DIR}/`,
      );
    return listed;
  });
  checkAssetPaths(files.map(({ path }) => path));
  checkTotal([bundle, ...files].map(({ bytes }) => bytes));
  const manifest: Manifest = {
    app: root.app,
    sequence: root.sequence,
    protocol: version(root.protocol, "protocol"),
    hostInterface: version(root.hostInterface, "hostInterface"),
    bundle,
    files,
    ...(format === MODULES_MANIFEST_FORMAT
      ? { modules: requirements(root.modules) }
      : {}),
  };
  if (manifestText(manifest) !== text)
    throw new UpdateError(
      "manifest.json is not in the form dekto build writes; build the package again",
    );
  return manifest;
}

const MAX_U32 = 0xffff_ffff;

function version(value: unknown, name: string): number {
  if (!Number.isSafeInteger(value) || typeof value !== "number" || value < 0)
    throw new UpdateError(
      `manifest.json ${name} must be a whole number from 0`,
    );
  if (value > MAX_U32)
    throw new UpdateError(`manifest.json ${name} must be at most ${MAX_U32}`);
  return value;
}

/** Format 2's `modules`: from 1 to {@link MAX_MODULES} names, each with a minimum version. */
function requirements(value: unknown): ModuleVersions {
  if (!isObject(value))
    throw new UpdateError("manifest.json modules must be an object");
  const members = Object.entries(value);
  if (members.length === 0)
    throw new UpdateError(
      `manifest.json modules is empty; an update that needs no module is format ${MANIFEST_FORMAT}`,
    );
  if (members.length > MAX_MODULES)
    throw new UpdateError(
      `manifest.json modules names more than ${MAX_MODULES} modules, more than a runner registers`,
    );
  const modules = new Map<string, number>();
  for (const [index, [name, version]] of members.entries()) {
    if (!isModuleName(name))
      throw new UpdateError(
        `manifest.json modules member ${index} is not a module name`,
      );
    if (!isMinimumVersion(version))
      throw new UpdateError(
        `manifest.json modules.${name} must be a whole number from 1 to ${MAX_U32}`,
      );
    modules.set(name, version);
  }
  return modules;
}

function entry(
  value: unknown,
  name: string,
  format: number,
  limit: number,
): Entry {
  const member = object(value, name, format, ["path", "bytes", "sha256"]);
  const { path, bytes, sha256: digest } = member;
  if (typeof path !== "string" || !isPackagePath(path))
    throw new UpdateError(`manifest.json ${name}.path breaks the path rule`);
  if (typeof bytes !== "number" || !Number.isSafeInteger(bytes) || bytes < 0)
    throw new UpdateError(
      `manifest.json ${name}.bytes must be a whole number from 0`,
    );
  if (bytes > limit)
    throw new UpdateError(
      `manifest.json ${name} is ${bytes} bytes, more than an update may (${limit})`,
    );
  if (typeof digest !== "string" || !/^[0-9a-f]{64}$/.test(digest))
    throw new UpdateError(
      `manifest.json ${name}.sha256 must be 64 lowercase hex digits`,
    );
  return { path, bytes, sha256: digest };
}

function object(
  value: unknown,
  name: string,
  format: number,
  keys: readonly string[],
): Record<string, unknown> {
  if (!isObject(value))
    throw new UpdateError(`manifest.json ${name} must be an object`);
  const present = Object.keys(value);
  const unknown = present.find((key) => !keys.includes(key));
  if (unknown !== undefined)
    throw new UpdateError(
      `manifest.json ${name} has a key format ${format} does not define`,
    );
  const missing = keys.find((key) => !present.includes(key));
  if (missing !== undefined)
    throw new UpdateError(`manifest.json ${name} has no ${missing}`);
  return value;
}
