import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BundleMap } from "./bundle-map.js";
import { errorCode } from "./fs-errors.js";
import type {
  IndexSourceMap,
  LoadedBuild,
  RefreshBuild,
  RefreshScript,
} from "./refresh-link.js";

/** The directory of one run, named after its process. */
const RUN_DIRECTORY = /^run-([1-9]\d{0,9})$/;

/**
 * How many removed bundles keep their maps, for failures that are reported late. So do as many
 * removed patches of each bundle: a promise or a handler can still hold their code.
 */
const RETIRED_MAPS = 4;

/** Bundles cannot be written; the message says where and why. */
export class CacheError extends Error {
  override readonly name = "CacheError";
}

/** Where the code of a module is that the engine runs, if it is not in the full script. */
interface Owner {
  readonly patch: string;
  readonly hash: string;
  /** Whether it is the app's own module. One of a package never leaves the engine. */
  readonly app: boolean;
}

/** What one engine can be given: the script it is loaded with, and the patches for that. */
interface Loadable {
  /** The maps by path, also of the last few patches that were removed. */
  readonly scripts: Map<string, BundleMap>;
  /** By module. */
  owners: ReadonlyMap<string, Owner>;
  /** Removed patches that still have a map, oldest first. */
  readonly retired: string[];
}

/** A patch that has not been removed. */
interface Patch {
  readonly loadable: Loadable;
  /** The modules whose code it has. */
  readonly owned: ReadonlyMap<string, Owner>;
}

/**
 * The bundles of one `dekto dev` run: the script on disk, where the runner reads it, and its
 * source map in memory, where only the CLI needs it. Each run has a directory of its own, so
 * two runs of one app never touch each other's bundles.
 *
 * With Fast Refresh a bundle is the full script of a build, and an engine that runs it can be
 * given patches (docs/decisions/HOT-1.md). A patch stays, with its map, for as long as a module
 * runs with the code it brought, so there is at most one for each module that was edited since
 * the full script was loaded.
 */
export class BundleFiles {
  /** The directory that holds this run's files. */
  readonly directory: string;
  /** By the path of the bundle. */
  readonly #bundles = new Map<string, Loadable>();
  /** Removed bundles that still have a map, oldest first. */
  readonly #retired: string[] = [];
  /** By path. */
  readonly #patches = new Map<string, Patch>();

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

  /** Writes the bundle or the full script of build number `build` and returns its path. */
  write(
    build: number,
    script: Uint8Array,
    map: string | IndexSourceMap,
  ): string {
    const path = this.#bundlePath(build);
    writeFileSync(path, script);
    this.#bundles.set(path, {
      scripts: new Map([[path, new BundleMap(path, script, map)]]),
      owners: new Map(),
      retired: [],
    });
    return path;
  }

  /**
   * Writes the patch that brings an engine loaded with the full script of `loaded` to `build`,
   * and returns its path. From now on {@link scriptsOf} that script has it.
   */
  writePatch(
    { graph }: RefreshBuild,
    loaded: LoadedBuild,
    { script, map, defined }: RefreshScript,
  ): string {
    const path = join(this.directory, `patch.${graph.base}.js`);
    const bytes = Buffer.from(script);
    writeFileSync(path, bytes);
    const loadable = this.#bundles.get(this.#bundlePath(loaded.graph.base));
    // A full script that was removed long ago runs nowhere, and neither will its patch.
    if (loadable === undefined) return path;
    loadable.scripts.set(path, new BundleMap(path, bytes, map));
    this.#patches.set(path, {
      loadable,
      owned: new Map(
        [...defined].map(([key, hash]) => [
          key,
          { patch: path, hash, app: graph.modules[key]?.app === true },
        ]),
      ),
    });
    return path;
  }

  /**
   * The engine took over the modules of `patch`: the registry answered `refreshed`. Removes
   * every patch of the same engine that has no module any more, which can be `patch` itself.
   * One that is still to run stays.
   */
  patchCounts(patch: string): void {
    const counted = this.#patches.get(patch);
    // Its full script was removed meanwhile.
    if (counted === undefined) return;
    const { loadable, owned } = counted;
    const before = loadable.owners;
    loadable.owners = ownersAfter(before, owned);
    const live = patchesOf(loadable.owners);
    for (const path of patchesOf(before).add(patch))
      if (!live.has(path)) this.remove(path);
  }

  /** Writes the script that a refresh is settled with and returns its path. */
  writeSettle(script: string): string {
    const path = join(this.directory, "settle.js");
    writeFileSync(path, script);
    return path;
  }

  /** Writes the bundle of error screen number `screen` and returns its path. */
  writeScreen(screen: number, script: Uint8Array): string {
    const path = join(this.directory, `error.${screen}.js`);
    writeFileSync(path, script);
    return path;
  }

  /**
   * Every script that a stack of an engine loaded with `bundle` can name, by its path: the
   * bundle and its patches. Empty if the bundle was removed and several more have been since.
   */
  scriptsOf(bundle: string): ReadonlyMap<string, BundleMap> {
    return this.#bundles.get(bundle)?.scripts ?? new Map();
  }

  /**
   * Removes one bundle with its patches, or one patch that does not run. Its map goes when
   * several more bundles, or patches of the same bundle, have been removed.
   */
  remove(path: string): void {
    removeIfPossible(path);
    const patch = this.#patches.get(path);
    if (patch !== undefined) {
      this.#patches.delete(path);
      const { scripts, retired } = patch.loadable;
      retire(path, retired, scripts);
      return;
    }
    const bundle = this.#bundles.get(path);
    if (bundle === undefined || this.#retired.includes(path)) return;
    for (const [file, { loadable }] of this.#patches)
      if (loadable === bundle) {
        removeIfPossible(file);
        // Its map goes with that of the bundle.
        this.#patches.delete(file);
      }
    retire(path, this.#retired, this.#bundles);
  }

  /** Removes this run's directory and forgets every map. */
  clear(): void {
    this.#bundles.clear();
    this.#patches.clear();
    removeIfPossible(this.directory);
  }

  #bundlePath(build: number): string {
    return join(this.directory, `app.${build}.js`);
  }
}

/**
 * Who owns the modules once a patch counts that has the code `owned`, as the registry decides
 * it (`draftOf` in `refresh-runtime/registry.ts`). A patch has every module that is not as in
 * the full script, so it may bring again what already runs: that stays with the script that
 * brought it first. A module the patch does not have is as in the full script, or gone.
 */
function ownersAfter(
  owners: ReadonlyMap<string, Owner>,
  owned: ReadonlyMap<string, Owner>,
): ReadonlyMap<string, Owner> {
  const after = new Map([...owners].filter(([, { app }]) => !app));
  for (const [key, owner] of owned) {
    const known = owners.get(key);
    after.set(key, known?.hash === owner.hash ? known : owner);
  }
  return after;
}

function patchesOf(owners: ReadonlyMap<string, Owner>): Set<string> {
  return new Set([...owners.values()].map(({ patch }) => patch));
}

/** Has `path` forgotten in `maps` once {@link RETIRED_MAPS} more are in `retired`. */
function retire(
  path: string,
  retired: string[],
  maps: Map<string, unknown>,
): void {
  retired.push(path);
  if (retired.length <= RETIRED_MAPS) return;
  const oldest = retired.shift();
  if (oldest !== undefined) maps.delete(oldest);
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
