import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The numbered bundles a development run leaves behind, which the next one replaces. */
const BUNDLE_FILE = /^(?:app|error)\.\d+\.js$/;

/**
 * The bundles of one `tansy dev` run: the script on disk, where the runner reads it, and its
 * source map in memory, where only the CLI needs it.
 */
export class BundleFiles {
  /** The directory that holds the files. */
  readonly directory: string;
  readonly #maps = new Map<string, string>();

  /** Creates `directory` if needed and removes what earlier runs left in it. */
  constructor(directory: string) {
    this.directory = directory;
    mkdirSync(directory, { recursive: true });
    this.clear();
  }

  /** Writes the bundle of build number `build` and returns its path. */
  write(build: number, script: Uint8Array, map: string): string {
    const path = join(this.directory, `app.${build}.js`);
    writeFileSync(path, script);
    this.#maps.set(path, map);
    return path;
  }

  /** The source map of a bundle that has not been removed. */
  mapOf(path: string): string | undefined {
    return this.#maps.get(path);
  }

  /** Removes one bundle and its map. */
  remove(path: string): void {
    this.#maps.delete(path);
    rmSync(path, { force: true });
  }

  /** Removes every bundle, whoever wrote it, and forgets every map. */
  clear(): void {
    this.#maps.clear();
    for (const name of readdirSync(this.directory))
      if (BUNDLE_FILE.test(name))
        rmSync(join(this.directory, name), { force: true });
  }
}
