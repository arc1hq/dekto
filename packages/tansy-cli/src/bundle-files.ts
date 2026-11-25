import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BundleMap } from "./bundle-map.js";

/** The directory of one run, named after its process. */
const RUN_DIRECTORY = /^run-([1-9]\d{0,9})$/;

/** How many removed bundles keep their maps, for failures that are reported late. */
const RETIRED_MAPS = 4;

/** Bundles cannot be written; the message says where and why. */
export class CacheError extends Error {
  override readonly name = "CacheError";
}

/**
 * The bundles of one `tansy dev` run: the script on disk, where the runner reads it, and its
 * source map in memory, where only the CLI needs it. Each run has a directory of its own, so
 * two runs of one app never touch each other's bundles.
 */
export class BundleFiles {
  /** The directory that holds this run's files. */
  readonly directory: string;
  readonly #maps = new Map<string, BundleMap>();
  /** Removed bundles that still have a map, oldest first. */
  readonly #retired: string[] = [];

  /**
   * Creates this run's directory in `cache`, and `cache` if needed, and removes the directories
   * of runs whose process is gone.
   */
  constructor(
    cache: string,
    pid: number = process.pid,
    isRunning: (pid: number) => boolean = processIsRunning,
  ) {
    this.directory = join(cache, `run-${pid}`);
    try {
      mkdirSync(cache, { recursive: true });
      for (const name of readdirSync(cache)) {
        const owner = RUN_DIRECTORY.exec(name)?.[1];
        // A directory with this process's number is left from an earlier process.
        if (
          owner !== undefined &&
          (Number(owner) === pid || !isRunning(Number(owner)))
        )
          removeIfPossible(join(cache, name));
      }
      mkdirSync(this.directory);
    } catch (error) {
      throw new CacheError(
        `cannot create ${this.directory} for the bundles (${errorCode(error)}); make ${cache} a directory you can write to`,
      );
    }
  }

  /** Writes the bundle of build number `build` and returns its path. */
  write(build: number, script: Uint8Array, map: string): string {
    const path = join(this.directory, `app.${build}.js`);
    writeFileSync(path, script);
    this.#maps.set(path, new BundleMap(path, script, map));
    return path;
  }

  /** Writes the bundle of error screen number `screen` and returns its path. */
  writeScreen(screen: number, script: Uint8Array): string {
    const path = join(this.directory, `error.${screen}.js`);
    writeFileSync(path, script);
    return path;
  }

  /** The source map of a bundle that has not been removed, or only recently. */
  mapOf(path: string): BundleMap | undefined {
    return this.#maps.get(path);
  }

  /** Removes one bundle; its map goes when several more bundles have been removed. */
  remove(path: string): void {
    removeIfPossible(path);
    if (!this.#maps.has(path) || this.#retired.includes(path)) return;
    this.#retired.push(path);
    if (this.#retired.length <= RETIRED_MAPS) return;
    const oldest = this.#retired.shift();
    if (oldest !== undefined) this.#maps.delete(oldest);
  }

  /** Removes this run's directory and forgets every map. */
  clear(): void {
    this.#maps.clear();
    removeIfPossible(this.directory);
  }
}

/** A file that cannot be removed only takes space; a later run tries again. */
function removeIfPossible(path: string): void {
  try {
    rmSync(path, { recursive: true, force: true });
  } catch {
    // See above.
  }
}

function processIsRunning(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    // Another user's process may not be signalled, but it is there.
    return errorCode(error) === "EPERM";
  }
}

function errorCode(error: unknown): string {
  return error instanceof Error && "code" in error
    ? `${error.code}`
    : `${error}`;
}
