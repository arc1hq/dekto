import type { KeyObject } from "node:crypto";
import {
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { isObject } from "./config.js";
import { errorCode } from "./fs-errors.js";
import { publicKeyText, signatureText } from "./update-keys.js";
import {
  isPackagePath,
  isSequence,
  MANIFEST_FILE,
  onDisk,
  SIGNATURE_FILE,
  UpdateError,
} from "./update-manifest.js";
import { openPackage, readListed } from "./update-package.js";

// An update source is a directory of signed packages, one per sequence, and `latest.json`,
// which names the newest (docs/ota.md "Update source").

/** The `latest.json` format this dekto writes and reads. */
export const SOURCE_FORMAT = 1;

/** The file of an update source that names its newest package. */
export const LATEST_FILE = "latest.json";

/** What `latest.json` says. */
export interface Latest {
  readonly sequence: number;
  /** The package directory, relative to the source. */
  readonly path: string;
}

/** The one text form of `latest.json`: compact JSON and a final newline. */
export function latestText({ sequence, path }: Latest): string {
  return `${JSON.stringify({ format: SOURCE_FORMAT, sequence, path })}\n`;
}

/**
 * Reads `latest.json` text, refused unless it is exactly what {@link latestText} writes for
 * a valid sequence and path, so a file `dekto publish` did not write is never built on.
 */
export function parseLatest(text: string): Latest {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new UpdateError(`${LATEST_FILE} is not JSON`);
  }
  const { sequence, path } = isObject(value) ? value : {};
  if (
    !isSequence(sequence) ||
    typeof path !== "string" ||
    !isPackagePath(path) ||
    latestText({ sequence, path }) !== text
  )
    throw new UpdateError(
      `${LATEST_FILE} is not one dekto publish wrote (${latestText({ sequence: 1, path: "1" }).trimEnd()} and so on)`,
    );
  return { sequence, path };
}

/** What one publish did. */
export interface Published {
  readonly sequence: number;
  /** The new package's directory. */
  readonly directory: string;
  /** The public key its signature verifies under. */
  readonly publicKey: string;
}

/**
 * Checks the unsigned package at `packageDirectory`, signs its manifest with `key` and adds
 * it to the update source `source` as `<sequence>/`, then points `latest.json` at it.
 * Refuses a sequence that is not above the source's latest, or whose directory exists.
 * Every file is checked before anything is signed, and the source changes only by two
 * renames: the whole package into place, then `latest.json`.
 */
export function publish(
  packageDirectory: string,
  key: KeyObject,
  source: string,
): Published {
  return onDisk(`publishing into ${source}`, () =>
    publishInto(packageDirectory, key, source),
  );
}

function publishInto(
  packageDirectory: string,
  key: KeyObject,
  source: string,
): Published {
  const checked = openPackage(packageDirectory);
  const { sequence } = checked.manifest;
  const latest = readLatest(source);
  if (latest !== null && sequence <= latest.sequence)
    throw new UpdateError(
      `the package is sequence ${sequence}, but ${join(source, LATEST_FILE)} is at ${latest.sequence} already; build with a higher --sequence`,
    );
  const path = `${sequence}`;
  const directory = join(source, path);
  if (lstatSync(directory, { throwIfNoEntry: false }) !== undefined)
    throw new UpdateError(
      `${directory} already exists; a sequence is published once`,
    );
  try {
    mkdirSync(source, { recursive: true });
  } catch (error) {
    throw new UpdateError(`cannot create ${source} (${errorCode(error)})`);
  }
  const staging = mkdtempSync(join(source, `.${path}-`));
  try {
    const { manifest } = checked;
    for (const entry of [manifest.bundle, ...manifest.files]) {
      // The bytes checked are the bytes written.
      const bytes = readListed(packageDirectory, entry);
      const target = join(staging, entry.path);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, bytes);
    }
    writeFileSync(join(staging, MANIFEST_FILE), checked.manifestBytes);
    writeFileSync(
      join(staging, SIGNATURE_FILE),
      signatureText(checked.manifestBytes, key),
    );
    renameSync(staging, directory);
  } catch (error) {
    rmSync(staging, { recursive: true, force: true });
    throw error;
  }
  // The package is in place by now; if this fails, nothing names it yet.
  writeAtomically(join(source, LATEST_FILE), latestText({ sequence, path }));
  return { sequence, directory, publicKey: publicKeyText(key) };
}

function readLatest(source: string): Latest | null {
  let text: string;
  try {
    text = readFileSync(join(source, LATEST_FILE), "utf8");
  } catch (error) {
    if (errorCode(error) === "ENOENT") return null;
    throw new UpdateError(
      `cannot read ${join(source, LATEST_FILE)} (${errorCode(error)})`,
    );
  }
  return parseLatest(text);
}

/** Writes `text` beside `path` and renames it over `path`, so readers see old or new. */
function writeAtomically(path: string, text: string): void {
  const temporary = `${path}.${process.pid}.tmp`;
  try {
    writeFileSync(temporary, text);
    renameSync(temporary, path);
  } catch (error) {
    rmSync(temporary, { force: true });
    throw new UpdateError(`cannot write ${path} (${errorCode(error)})`);
  }
}
