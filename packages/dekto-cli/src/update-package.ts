import type { KeyObject } from "node:crypto";
import {
  closeSync,
  constants,
  fstatSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readSync,
  renameSync,
  rmSync,
  type Stats,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { checkFonts } from "./fonts.js";
import { errorCode, strictLstatOrNull } from "./fs-errors.js";
import type { ModuleVersions } from "./native-modules.js";
import { MAX_SIGNATURE_BYTES, signatureVerifies } from "./update-keys.js";
import {
  MAX_ASSET_BYTES,
  MAX_BUNDLE_BYTES,
  MAX_FILES,
  MAX_MANIFEST_BYTES,
} from "./update-limits.js";
import {
  ASSETS_DIR,
  BUNDLE_PATH,
  checkAssetPaths,
  checkTotal,
  type Entry,
  entryFor,
  isPathSegment,
  MANIFEST_FILE,
  type Manifest,
  manifestBytes,
  onDisk,
  PATH_RULE,
  parseManifest,
  type RunnerVersions,
  SIGNATURE_FILE,
  UpdateError,
} from "./update-manifest.js";

// Update packages on disk: the strict walk of an assets directory, writing a package for
// `dekto build` and checking one for `dekto publish`. Nothing here follows a symlink.

/** A regular file found below an assets directory. */
export interface FoundFile {
  /** Its package path, `assets/…`. */
  readonly path: string;
  /** Its absolute path on disk. */
  readonly source: string;
  /** Its size when it was found. */
  readonly size: number;
}

/**
 * Every file below `directory`, which stands for the package's `assets/`, in bytewise path
 * order, or none when `directory` does not exist. Refuses a name outside the path rule, a
 * symlink, anything but a regular file or directory, a file over {@link MAX_ASSET_BYTES}
 * and more than {@link MAX_FILES} files, so a package can never be partly what is on disk.
 */
export function findAssets(directory: string): FoundFile[] {
  return onDisk(`reading ${directory}`, () => find(directory));
}

function find(directory: string): FoundFile[] {
  const top = strictLstatOrNull(directory);
  if (top === null) return [];
  if (!top.isDirectory() || top.isSymbolicLink())
    throw new UpdateError(
      `${directory} is not a directory; an update ships the files of a directory ${ASSETS_DIR}`,
    );
  const found: FoundFile[] = [];
  const walk = (absolute: string, path: string) => {
    for (const name of readdirSync(absolute)) {
      const child = `${path}/${name}`;
      if (!isPathSegment(name))
        throw new UpdateError(
          `${child} cannot ship in an update: ${PATH_RULE}`,
        );
      const source = join(absolute, name);
      const stats = lstatSync(source);
      if (stats.isSymbolicLink())
        throw new UpdateError(
          `${child} is a symlink; an update ships files, so copy it in`,
        );
      if (stats.isDirectory()) {
        walk(source, child);
        continue;
      }
      if (!stats.isFile())
        throw new UpdateError(`${child} is not a regular file or directory`);
      if (stats.size > MAX_ASSET_BYTES)
        throw new UpdateError(
          `${child} is ${stats.size} bytes, more than an asset may be (${MAX_ASSET_BYTES})`,
        );
      if (found.length === MAX_FILES)
        throw new UpdateError(
          `${ASSETS_DIR} holds more than ${MAX_FILES} files, more than an update may`,
        );
      found.push({ path: child, source, size: stats.size });
    }
  };
  walk(directory, ASSETS_DIR);
  // Every path obeys the path rule by now, so it is ASCII and this is byte order.
  found.sort((left, right) =>
    left.path < right.path ? -1 : left.path > right.path ? 1 : 0,
  );
  checkAssetPaths(found.map(({ path }) => path));
  return found;
}

/** What `dekto build` packages. */
export interface PackageContents {
  readonly app: string;
  readonly sequence: number;
  readonly runner: RunnerVersions;
  readonly bundle: Uint8Array;
  /** The app's assets directory; it need not exist. */
  readonly assets: string;
  /**
   * The native modules the bundle needs, each with its minimum version: with any, the
   * manifest is format 2 and states them; with none, format 1.
   */
  readonly modules?: ModuleVersions;
}

/**
 * Writes an unsigned update package to `out`, which must not exist or be an empty
 * directory. The package is written beside it under another name and renamed into place,
 * so `out` holds either nothing or a whole package. Returns its manifest.
 */
export function writePackage(out: string, contents: PackageContents): Manifest {
  return onDisk(`writing the package ${out}`, () => write(out, contents));
}

function write(out: string, contents: PackageContents): Manifest {
  const existing = strictLstatOrNull(out);
  if (
    existing !== null &&
    !(existing.isDirectory() && readdirSync(out).length === 0)
  )
    throw new UpdateError(
      `${out} already exists and is not an empty directory; remove it or pass another --out`,
    );
  const found = checkContents(contents.bundle, contents.assets);
  mkdirSync(dirname(out), { recursive: true });
  const staging = mkdtempSync(join(dirname(out), `.${basename(out)}-`));
  try {
    const { bundle, files } = writeContents(staging, contents.bundle, found);
    const manifest: Manifest = {
      app: contents.app,
      sequence: contents.sequence,
      protocol: contents.runner.protocol,
      hostInterface: contents.runner.hostInterface,
      bundle,
      files,
      ...(contents.modules === undefined || contents.modules.size === 0
        ? {}
        : { modules: contents.modules }),
    };
    const bytes = manifestBytes(manifest);
    // What publish reads back, so a build never writes a package publish refuses.
    parseManifest(bytes);
    writeFileSync(join(staging, MANIFEST_FILE), bytes);
    // rename(2) replaces an empty directory.
    renameSync(staging, out);
    return manifest;
  } catch (error) {
    rmSync(staging, { recursive: true, force: true });
    throw error;
  }
}

/**
 * The assets below `assets` that a package with `bundle` would carry, once the bundle, each
 * asset and their total are within an update's caps (see {@link findAssets}) and its fonts
 * are what the runner loads (see {@link checkFonts}). Nothing is written, so a refusal
 * leaves no trace.
 */
export function checkContents(bundle: Uint8Array, assets: string): FoundFile[] {
  if (bundle.byteLength > MAX_BUNDLE_BYTES)
    throw new UpdateError(
      `the bundle is ${bundle.byteLength} bytes, more than an update may (${MAX_BUNDLE_BYTES})`,
    );
  const found = findAssets(assets);
  // As found; checked again from the bytes read, which are what a manifest states.
  checkTotal([bundle.byteLength, ...found.map(({ size }) => size)]);
  checkFonts(found);
  return found;
}

/**
 * Writes `bundle` as `bundle.js` and every file {@link checkContents} found under
 * `assets/` into the existing `directory`, and returns their entries. Each asset is written
 * from the bytes read, which are the bytes its entry hashes, so a file that changes now
 * cannot slip past. A filesystem error is thrown as it is: the caller says what it was
 * writing, through {@link onDisk}.
 */
export function writeContents(
  directory: string,
  bundle: Uint8Array,
  found: readonly FoundFile[],
): { readonly bundle: Entry; readonly files: Entry[] } {
  writeFileSync(join(directory, BUNDLE_PATH), bundle);
  const files = found.map(({ path, source }) => {
    const bytes = readRegularFile(
      source,
      path,
      MAX_ASSET_BYTES,
      "more than an asset may be",
    );
    const target = join(directory, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, bytes);
    return entryFor(path, bytes);
  });
  const entry = entryFor(BUNDLE_PATH, bundle);
  checkTotal([entry, ...files].map(({ bytes }) => bytes));
  return { bundle: entry, files };
}

/** An unsigned package whose manifest and file list have been checked. */
export interface CheckedPackage {
  readonly directory: string;
  /** The exact bytes of manifest.json. */
  readonly manifestBytes: Buffer;
  readonly manifest: Manifest;
}

/**
 * Opens the unsigned package `dekto build` wrote at `directory` and checks its manifest by
 * every rule of docs/ota.md, and that the package holds exactly the files it lists. The
 * files' bytes are checked by {@link readListed}.
 */
export function openPackage(directory: string): CheckedPackage {
  return onDisk(`reading the package ${directory}`, () => open(directory));
}

function open(directory: string): CheckedPackage {
  const stats = statOrNull(directory);
  if (stats === null || !stats.isDirectory())
    throw new UpdateError(`${directory} is not a directory`);
  for (const name of readdirSync(directory)) {
    if (name === SIGNATURE_FILE)
      throw new UpdateError(
        `${directory} already holds ${SIGNATURE_FILE}; publish the package dekto build wrote`,
      );
    if (name !== MANIFEST_FILE && name !== BUNDLE_PATH && name !== ASSETS_DIR)
      throw new UpdateError(
        `${join(directory, name)} is not part of an update package; build the package again`,
      );
  }
  const manifestBytes = readRegularFile(
    join(directory, MANIFEST_FILE),
    MANIFEST_FILE,
    MAX_MANIFEST_BYTES,
    "more than an update may hold",
  );
  const manifest = parseManifest(manifestBytes);
  checkListed(directory, manifest, "build the package again");
  return { directory, manifestBytes, manifest };
}

/** Refuses a package whose `assets/` holds other files than `manifest` lists. */
function checkListed(directory: string, manifest: Manifest, fix: string): void {
  const listed = new Set(manifest.files.map(({ path }) => path));
  const found = findAssets(join(directory, ASSETS_DIR));
  for (const { path } of found)
    if (!listed.delete(path))
      throw new UpdateError(
        `${path} is in the package but not in its manifest; ${fix}`,
      );
  for (const path of listed)
    throw new UpdateError(
      `${path} is in the manifest but not in the package; ${fix}`,
    );
}

/** One file of a package and the bytes that were checked. */
export interface PackageFile {
  /** Its package path. */
  readonly path: string;
  readonly bytes: Buffer;
}

/** A signed package whose every byte has been checked, read into memory. */
export interface SignedPackage {
  readonly manifest: Manifest;
  /**
   * Every file of the package with the bytes that were checked: `manifest.json`,
   * `manifest.sig`, then the bundle and each asset in manifest order.
   */
  readonly files: readonly PackageFile[];
}

/**
 * Reads the package `dekto publish` wrote at `directory` and checks it as the runner does
 * before it runs one (docs/ota.md "Verification order"): only `manifest.json`,
 * `manifest.sig`, `bundle.js` and `assets/`; a signature in its one form that verifies the
 * exact manifest bytes under `key`, before the manifest is parsed; the manifest by every
 * rule, in the form `dekto build` writes; exactly the files it lists; and each file's size
 * and sha256. The manifest's app and versions are the caller's to check.
 */
export function openSignedPackage(
  directory: string,
  key: KeyObject,
): SignedPackage {
  return onDisk(`reading the package ${directory}`, () =>
    openSigned(directory, key),
  );
}

function openSigned(directory: string, key: KeyObject): SignedPackage {
  const stats = statOrNull(directory);
  if (stats === null || !stats.isDirectory())
    throw new UpdateError(`${directory} is not a directory`);
  const names = readdirSync(directory);
  for (const name of names)
    if (
      name !== MANIFEST_FILE &&
      name !== SIGNATURE_FILE &&
      name !== BUNDLE_PATH &&
      name !== ASSETS_DIR
    )
      throw new UpdateError(
        `${join(directory, name)} is not part of an update package; embed the directory dekto publish wrote`,
      );
  if (!names.includes(SIGNATURE_FILE))
    throw new UpdateError(
      `${directory} has no ${SIGNATURE_FILE}, so it is not signed; embed the directory dekto publish wrote, not the one dekto build wrote`,
    );
  const manifestBytes = readRegularFile(
    join(directory, MANIFEST_FILE),
    MANIFEST_FILE,
    MAX_MANIFEST_BYTES,
    "more than an update may hold",
  );
  const signatureBytes = readRegularFile(
    join(directory, SIGNATURE_FILE),
    SIGNATURE_FILE,
    MAX_SIGNATURE_BYTES,
    "more than a signature",
  );
  switch (signatureVerifies(manifestBytes, signatureBytes, key)) {
    case "malformed":
      throw new UpdateError(
        `${SIGNATURE_FILE} is not one base64 signature line, as dekto publish writes it`,
      );
    case "does not verify":
      throw new UpdateError(
        `${SIGNATURE_FILE} does not verify with package.json "dekto".updates.key; embed a package dekto publish signed with that key's private key`,
      );
    case "verifies":
      break;
  }
  const manifest = parseManifest(manifestBytes);
  const fix = "embed the directory dekto publish wrote";
  checkListed(directory, manifest, fix);
  const files = [manifest.bundle, ...manifest.files].map((entry) => ({
    path: entry.path,
    bytes: readListed(directory, entry, fix),
  }));
  return {
    manifest,
    files: [
      { path: MANIFEST_FILE, bytes: manifestBytes },
      { path: SIGNATURE_FILE, bytes: signatureBytes },
      ...files,
    ],
  };
}

/**
 * The bytes of one listed file, refused unless they are exactly what `entry` states; `fix`
 * says what to do then.
 */
export function readListed(
  directory: string,
  entry: Entry,
  fix = "build the package again",
): Buffer {
  const bytes = readRegularFile(
    join(directory, entry.path),
    entry.path,
    entry.bytes,
    "more than the manifest says",
  );
  const found = entryFor(entry.path, bytes);
  if (found.bytes !== entry.bytes)
    throw new UpdateError(
      `${entry.path} is ${found.bytes} bytes, but the manifest says ${entry.bytes}; ${fix}`,
    );
  if (found.sha256 !== entry.sha256)
    throw new UpdateError(
      `${entry.path} does not have the sha256 the manifest states; ${fix}`,
    );
  return bytes;
}

/**
 * Reads a regular file without following a symlink at its last segment, and at most one
 * byte past `limit`, which is refused. `name` is how messages call it; `tooLong` says
 * what the limit is.
 */
function readRegularFile(
  path: string,
  name: string,
  limit: number,
  tooLong: string,
): Buffer {
  let descriptor: number;
  try {
    descriptor = openSync(
      path,
      constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
    );
  } catch (error) {
    throw new UpdateError(
      errorCode(error) === "ELOOP"
        ? `${name} is a symlink; an update ships files`
        : `cannot read ${name} (${errorCode(error)})`,
    );
  }
  try {
    if (!fstatSync(descriptor).isFile())
      throw new UpdateError(`${name} is not a regular file`);
    const chunks: Buffer[] = [];
    let total = 0;
    for (;;) {
      const chunk = Buffer.alloc(64 * 1024);
      const read = readSync(descriptor, chunk, 0, chunk.byteLength, null);
      if (read === 0) break;
      total += read;
      if (total > limit)
        throw new UpdateError(
          `${name} is more than ${limit} bytes, ${tooLong}`,
        );
      chunks.push(chunk.subarray(0, read));
    }
    return Buffer.concat(chunks);
  } finally {
    closeSync(descriptor);
  }
}

function statOrNull(path: string): Stats | null {
  return statSync(path, { throwIfNoEntry: false }) ?? null;
}
