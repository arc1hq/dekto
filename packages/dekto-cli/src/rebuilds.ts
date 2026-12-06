import { hash } from "node:crypto";
import { readdirSync, readFileSync, statSync, watch } from "node:fs";
import { basename, dirname, join, sep } from "node:path";
import { listAssets } from "./assets.js";
import { errorMessage } from "./fs-errors.js";

/** What a build was made of. */
export interface BuildOutcome {
  /** The absolute path of every file it read, also if it failed. */
  readonly read: readonly string[];
  readonly succeeded: boolean;
}

/** Watches one directory, or all of its tree, and names what changed by its path in there. */
export type WatchDirectory = (
  directory: string,
  options: {
    readonly recursive: boolean;
    /** `null` if the platform does not say what it was. */
    readonly changed: (name: string | null) => void;
    readonly failed: (error: unknown) => void;
  },
) => Watch;

interface Watch {
  close(): void;
}

/** How directories are watched. */
export interface Watcher {
  readonly watch: WatchDirectory;
  /**
   * Returns once every open watch hears the changes made from then on. Until then, after a
   * watch has opened or closed, a change may be heard by none, in any watched directory.
   */
  readonly settle: () => void;
}

/** What {@link Rebuilds} needs of the world. */
export interface RebuildOptions {
  /** The absolute directory of the app's package.json. */
  readonly app: string;
  /** Builds once. Never rejects. */
  readonly build: () => Promise<BuildOutcome>;
  /** Called if a directory cannot be watched, or the watches cannot settle. */
  readonly failed: (message: string) => void;
  /** Node's, by default. */
  readonly watcher?: Watcher;
  /**
   * The time now, in milliseconds since the epoch, as the clock that stamps files would
   * read it; whether another write could keep a file's stamp is judged by it. `Date.now`,
   * by default.
   */
  readonly fileClock?: () => number;
}

/** What a file is, as far as a build can tell. */
interface Stamp {
  readonly key: string;
  /** When it became that; a rename counts. */
  readonly time: number;
}

/** Of a file that is not there. Nobody knows since when. */
const GONE: Stamp = { key: "", time: Number.NEGATIVE_INFINITY };

/**
 * How far a file's timestamps may trail the clock. Some kernels stamp files from a coarse
 * clock: on Docker Desktop's Linux 6.10 kernel a file written just after a clock read was
 * stamped before it in 1,999 of 2,000 writes, by up to 1.4 ms, and a rewrite of the same size
 * kept its stamp in 1,862 of 2,000. 20 ms covers one tick of a 100 Hz kernel clock; a volume
 * that keeps whole seconds, such as FAT or HFS+, is not covered.
 */
export const FILE_CLOCK_LAG_MS = 20;

/** What the last build found of a file, or the changes that made it due. */
interface Known {
  readonly key: string;
  /**
   * Its content, while another write could still leave its stamp as it is: a write within
   * the file clock's tick keeps the time, and one of the same size keeps the key.
   */
  readonly digest?: string;
}

/**
 * Builds now, and again when a file the newest build read has changed, or an asset, the app's
 * package.json or its tsconfig.json. While builds fail any file of the app may hold the fix,
 * except below directories whose names start with a dot. There is one build at a time, and
 * changes that arrive meanwhile are one more after it if it can have missed them.
 *
 * The system's events only say where to look. What decides is whether a file is another than
 * the last build found, so an event that comes late or twice builds nothing. Its stamp tells,
 * or its content while the stamp is too recent to (`FILE_CLOCK_LAG_MS`).
 */
export class Rebuilds {
  readonly #options: RebuildOptions;
  readonly #watcher: Watcher;
  readonly #fileClock: () => number;
  readonly #assets: string;
  readonly #configuration: readonly string[];
  /** By directory. */
  readonly #watches = new Map<string, Watch>();
  /** What the newest build read, and while builds fail the last good one too. */
  #read: ReadonlySet<string> = new Set();
  readonly #known = new Map<string, Known>();
  #failing = false;
  #startedAt = 0;
  #building = false;
  #due = false;
  /** A file changed that may be the fix, if the running build fails. */
  #dueOnFailure = false;
  #stopped = false;

  constructor(options: RebuildOptions) {
    const { app } = options;
    this.#options = options;
    this.#watcher = options.watcher ?? watchWithNode(app);
    this.#fileClock = options.fileClock ?? Date.now;
    this.#assets = join(app, "assets");
    this.#configuration = ["package.json", "tsconfig.json"].map((name) =>
      join(app, name),
    );
  }

  /** Starts the first build. */
  start(): void {
    // First, so that no change falls between what a build reads and what is watched.
    this.#watch(this.#options.app, true);
    this.#settle();
    this.#request();
  }

  /** Starts no more builds. */
  stop(): void {
    this.#stopped = true;
    for (const opened of this.#watches.values()) opened.close();
    this.#watches.clear();
  }

  #request(): void {
    if (this.#building) this.#due = true;
    else void this.#build();
  }

  async #build(): Promise<void> {
    this.#building = true;
    do {
      this.#due = false;
      this.#dueOnFailure = false;
      this.#startedAt = Date.now();
      const { read, succeeded } = await this.#options.build();
      if (this.#stopped) return;
      this.#failing = !succeeded;
      this.#read = new Set(succeeded ? read : [...this.#read, ...read]);
      // Before what was read is looked at, so that a change in between is heard or seen.
      if (this.#watchOutside()) this.#settle();
      if (this.#mayHaveMissed() || (this.#failing && this.#dueOnFailure))
        this.#due = true;
    } while (this.#due);
    this.#building = false;
  }

  /**
   * Watches the directories of the files outside the app that were read, and no others.
   * Says whether a watch opened or closed.
   */
  #watchOutside(): boolean {
    const { app } = this.#options;
    const outside = new Set(
      [...this.#read].filter((path) => !isBelow(path, app)).map(dirname),
    );
    let changed = false;
    for (const [directory, opened] of this.#watches) {
      if (directory === app || outside.has(directory)) continue;
      opened.close();
      this.#watches.delete(directory);
      changed = true;
    }
    for (const directory of outside)
      if (!this.#watches.has(directory)) {
        this.#watch(directory, false);
        changed = true;
      }
    return changed;
  }

  #watch(directory: string, recursive: boolean): void {
    let opened: Watch = { close() {} };
    try {
      opened = this.#watcher.watch(directory, {
        recursive,
        changed: (name) => this.#changed(directory, name),
        failed: (error) => this.#failed(error),
      });
    } catch (error) {
      this.#failed(error);
    }
    this.#watches.set(directory, opened);
  }

  #settle(): void {
    try {
      this.#watcher.settle();
    } catch (error) {
      this.#failed(error);
    }
  }

  #failed(error: unknown): void {
    this.#options.failed(errorMessage(error));
  }

  /** Whether the build that has ended may have read a file before it changed. */
  #mayHaveMissed(): boolean {
    const assets = listAssets(this.#options.app);
    let missed = false;
    for (const path of [
      ...this.#read,
      ...this.#configuration,
      ...(assets?.directories ?? []),
      ...(assets?.files ?? []),
    ]) {
      const stamp = stampOf(path);
      // Removed meanwhile: there is, or will be, an event.
      if (stamp.key === GONE.key || this.#isKnown(path, stamp)) continue;
      this.#remember(path, stamp);
      missed ||= this.#isAfterStart(stamp);
    }
    return missed;
  }

  #changed(directory: string, name: string | null): void {
    if (this.#stopped) return;
    const path = name === null ? directory : join(directory, name);
    const paths = new Set(this.#below(path));
    // A directory that changed itself is named by its own name.
    if (name === basename(directory))
      for (const file of this.#below(directory)) paths.add(file);
    if (path === this.#assets || isBelow(path, this.#assets)) paths.add(path);
    // All of them, and not only up to the first: what is known has to follow each.
    const news = [...paths].filter((file) => this.#isNews(file));
    if (news.length > 0) this.#request();
    const mayBeFix = name !== null && !isHidden(name) && !paths.has(path);
    if (!mayBeFix || !this.#isNew(path)) return;
    if (this.#building) this.#dueOnFailure = true;
    else if (this.#failing) this.#request();
  }

  /** The files builds read that are `path` or below it: a renamed directory is one event. */
  #below(path: string): string[] {
    return [...this.#read, ...this.#configuration].filter(
      (file) => file === path || isBelow(file, path),
    );
  }

  /** Whether `path` became something the last build did not find and this one may miss. */
  #isNews(path: string): boolean {
    const known = this.#known.get(path);
    const stamp = stampOf(path);
    if (this.#isKnown(path, stamp)) return false;
    this.#remember(path, stamp);
    // Nothing is known of some files, so an event for one may be old.
    if (known === undefined) return this.#isNew(path);
    return !this.#building || stamp.key === GONE.key || this.#isNew(path);
  }

  /** Whether `path` became what it is after the last build started. */
  #isNew(path: string): boolean {
    return this.#isAfterStart(stampOf(path));
  }

  /** Whether a file stamped so may have changed after the last build started. */
  #isAfterStart({ time }: Stamp): boolean {
    return time >= this.#startedAt - FILE_CLOCK_LAG_MS;
  }

  /** Whether `path`, stamped so, is what is known of it. */
  #isKnown(path: string, stamp: Stamp): boolean {
    const known = this.#known.get(path);
    if (known === undefined || known.key !== stamp.key) return false;
    if (known.digest === undefined) return true;
    if (known.digest !== digestOf(path)) return false;
    // A write from now on stamps it anew, so the key alone tells from here.
    if (!this.#mayKeepStamp(stamp)) this.#known.set(path, { key: stamp.key });
    return true;
  }

  #remember(path: string, stamp: Stamp): void {
    if (stamp.key === GONE.key || !this.#mayKeepStamp(stamp)) {
      this.#known.set(path, { key: stamp.key });
      return;
    }
    // The content first and the stamp after it, so that a write in between is a stamp
    // filed with older content: one build too many, never one too few.
    const digest = digestOf(path);
    this.#known.set(path, { key: stampOf(path).key, digest });
  }

  /** Whether another write to a file stamped so could leave the stamp as it is. */
  #mayKeepStamp({ time }: Stamp): boolean {
    return time >= this.#fileClock() - FILE_CLOCK_LAG_MS;
  }
}

/** A file's bytes, or a directory's names, as a digest; "" if neither can be read. */
function digestOf(path: string): string {
  try {
    return hash("sha256", readFileSync(path));
  } catch {
    try {
      return hash("sha256", readdirSync(path).sort().join("\0"));
    } catch {
      return "";
    }
  }
}

/** Whether a path has a directory or file whose name starts with a dot. */
function isHidden(path: string): boolean {
  return path.split(sep).some((name) => name.startsWith("."));
}

function stampOf(path: string): Stamp {
  try {
    const { ino, size, mtimeMs, ctimeMs } = statSync(path);
    // A Finder tag or a mode changes `ctimeMs`, so it only dates what else has changed.
    return { key: `${ino} ${size} ${mtimeMs}`, time: ctimeMs };
  } catch {
    return GONE;
  }
}

function isBelow(path: string, directory: string): boolean {
  return path.startsWith(directory + sep);
}

/** Node's watches; `settle` opens and closes one more of `directory`, which has to be one. */
export function watchWithNode(directory: string): Watcher {
  return {
    watch: (watched, { recursive, changed, failed }) => {
      const watcher = watch(watched, { recursive }, (_event, name) =>
        changed(name),
      );
      watcher.on("error", failed);
      return { close: () => watcher.close() };
    },
    // On macOS libuv serves every directory watch of the process with one FSEvents stream.
    // After a watch opens or closes it replaces that stream on another thread, which drops
    // what the old one had not delivered and hears nothing until the new one has started.
    // Closing a watch waits for that, so a watch that opens and closes is a barrier.
    settle: () => watch(directory).close(),
  };
}
