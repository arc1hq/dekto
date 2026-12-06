import {
  chmodSync,
  mkdirSync,
  renameSync,
  rmSync,
  statSync,
  unlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import {
  afterEach,
  beforeEach,
  describe,
  expect,
  onTestFinished,
  test,
  vi,
} from "vitest";
import {
  type BuildOutcome,
  FILE_CLOCK_LAG_MS,
  Rebuilds,
  type WatchDirectory,
  watchWithNode,
} from "./rebuilds.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

// Real files, with the system's events and the builds in the test's hands. That the system
// does send events is tested in dev.test.ts, and below for Node's watcher.

type Watched = Parameters<WatchDirectory>[1] & {
  closed: boolean;
  /** Whether it hears changes. */
  live: boolean;
};

class Bench {
  readonly root = temporaryDirectory();
  readonly app = join(this.root, "app");
  readonly watches = new Map<string, Watched>();
  readonly failures: string[] = [];
  /** Builds that started. */
  builds = 0;
  /** Whether the app was watched, and heard changes, when the first one started. */
  watchedFirst: { readonly watched: boolean; readonly live: boolean } | null =
    null;
  /** Calls of `settle`. */
  settles = 0;
  /** Runs inside `settle`, before the watches hear changes. */
  settling: () => void = () => {};
  /** Events that a watch did not hear. */
  unheard = 0;
  /** What the file clock reads; the real time if `null`. */
  fileNow: number | null = null;
  #version = 0;
  #running: PromiseWithResolvers<BuildOutcome> | null = null;
  readonly rebuilds: Rebuilds;

  constructor(watchDirectory?: WatchDirectory) {
    mkdirSync(this.app);
    this.rebuilds = new Rebuilds({
      app: this.app,
      build: () => {
        this.builds += 1;
        const app = this.watches.get(this.app);
        this.watchedFirst ??= {
          watched: app !== undefined,
          live: app?.live === true,
        };
        this.#running = Promise.withResolvers();
        return this.#running.promise;
      },
      failed: (message) => this.failures.push(message),
      fileClock: () => this.fileNow ?? realNow(),
      watcher: {
        // As on macOS, where one stream of the system serves every watch of a process and
        // starts again when one opens or closes: until then no watch hears anything.
        watch:
          watchDirectory ??
          ((directory, options) => {
            this.#deafen();
            const watched = { ...options, closed: false, live: false };
            this.watches.set(directory, watched);
            return {
              close: () => {
                watched.closed = true;
                this.#deafen();
              },
            };
          }),
        settle: () => {
          this.settles += 1;
          this.settling();
          for (const watched of this.watches.values()) watched.live = true;
        },
      },
    });
    onTestFinished(() => this.rebuilds.stop());
  }

  path(name: string): string {
    return join(this.app, name);
  }

  /** Writes a file of the app, in place. */
  write(name: string, text: string): void {
    mkdirSync(dirname(this.path(name)), { recursive: true });
    writeFileSync(this.path(name), text);
  }

  /** The event for a path in the app, or in another watched directory, if it is heard. */
  async event(name: string | null, directory = this.app): Promise<void> {
    const watched = this.watches.get(directory);
    if (watched === undefined || watched.closed)
      throw new Error(`${directory} is not watched`);
    if (watched.live) watched.changed(name);
    else this.unheard += 1;
    await settled();
  }

  #deafen(): void {
    for (const watched of this.watches.values()) watched.live = false;
  }

  /** Writes and sends the event. */
  async save(name: string, text: string): Promise<void> {
    this.write(name, text);
    await this.event(name);
  }

  /** Ends the running build, which read these files of the app. */
  async end(read: readonly string[], succeeded = true): Promise<void> {
    const running = this.#running;
    if (running === null) throw new Error("no build runs");
    this.#running = null;
    running.resolve({ read: read.map((name) => this.path(name)), succeeded });
    await settled();
  }

  /**
   * Writes these files, ends builds that read them and forgets those builds. Whatever is
   * written next is younger than the last of them.
   */
  async built(...read: readonly string[]): Promise<void> {
    for (const name of read) this.write(name, name);
    buildsStart("after all writes");
    this.rebuilds.start();
    await this.end(read);
    expect(this.builds).toBe(1);
    await this.builtBefore(read);
  }

  /** Ends and forgets one more build, which starts before whatever is written next. */
  async builtBefore(read: readonly string[]): Promise<void> {
    this.builds = 0;
    buildsStart("before all writes");
    await this.save(read[0] ?? "", `version ${this.#version++}`);
    await this.end(read);
    expect(this.builds).toBe(1);
    this.builds = 0;
  }
}

/** Everything that promises had waiting has run. */
const settled = () => new Promise((resolve) => setImmediate(resolve));

/** Waits until the clock is past the last change of a file by more than the file clock's lag. */
async function afterNow(path: string): Promise<void> {
  const { ctimeMs } = statSync(path);
  while (realNow() < ctimeMs + FILE_CLOCK_LAG_MS + 2) await settled();
}

/**
 * Writes a file of the app and stamps it with one fixed time, as a coarse file clock stamps
 * every write within one tick. A whole second survives `utimesSync` exactly.
 */
function writeInOneTick(bench: Bench, name: string, text: string): void {
  const tick = new Date("2026-02-02T10:00:00Z");
  bench.write(name, text);
  utimesSync(bench.path(name), tick, tick);
}

/** Whether builds that start from now on start after or before every write of the test. */
function buildsStart(when: "after all writes" | "before all writes"): void {
  const hour = 3600_000;
  vi.setSystemTime(realNow() + (when === "after all writes" ? hour : -hour));
}

const realNow = () => performance.timeOrigin + performance.now();

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("builds", () => {
  test("start at once, when the app is watched already", () => {
    const bench = new Bench();
    bench.rebuilds.start();
    expect(bench.builds).toBe(1);
    expect(bench.watches.get(bench.app)).toMatchObject({ recursive: true });
    expect(bench.watchedFirst).toEqual({ watched: true, live: true });
  });

  test("follow a change of a file that was read, saved in place", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    await bench.save("src/b.ts", "changed");
    expect(bench.builds).toBe(1);
    await bench.end(["src/a.ts", "src/b.ts"]);
    await bench.save("src/b.ts", "once more");
    expect(bench.builds).toBe(2);
  });

  test("follow a save of the same size that a coarse file clock stamps as the one before", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    writeInOneTick(bench, "src/a.ts", "version 1");
    // Still within the tick that stamped it, however long the test takes.
    bench.fileNow = statSync(bench.path("src/a.ts")).ctimeMs;
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    const stamp = statSync(bench.path("src/a.ts"));
    writeInOneTick(bench, "src/a.ts", "version 2");
    const again = statSync(bench.path("src/a.ts"));
    expect([again.ino, again.size, again.mtimeMs]).toEqual([
      stamp.ino,
      stamp.size,
      stamp.mtimeMs,
    ]);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(2);
    // Twice, or late: the content is known now.
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(2);
  });

  test("read a file's content only while another write could keep its stamp", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    writeInOneTick(bench, "src/a.ts", "version 1");
    const { ctimeMs } = statSync(bench.path("src/a.ts"));
    bench.fileNow = ctimeMs;
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    // Past the file clock's lag, any write stamps the file anew.
    bench.fileNow = ctimeMs + FILE_CLOCK_LAG_MS + 1;
    await bench.event("src/a.ts");
    writeInOneTick(bench, "src/a.ts", "version 2");
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(1);
  });

  test("follow a save that renames another file over it, however old", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    const long = new Date("2020-02-02");
    const { size } = statSync(bench.path("src/a.ts"));
    bench.write("src/.a.ts.tmp", "x".repeat(size));
    for (const name of ["src/a.ts", "src/.a.ts.tmp"])
      utimesSync(bench.path(name), long, long);
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    expect(bench.builds).toBe(1);
    bench.builds = 0;
    renameSync(bench.path("src/.a.ts.tmp"), bench.path("src/a.ts"));
    await bench.event("src/.a.ts.tmp");
    expect(bench.builds).toBe(0);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(1);
  });

  test("do not follow events without a change, or late ones", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.event("src/a.ts");
    chmodSync(bench.path("src/a.ts"), 0o600);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(0);
    await bench.save("src/a.ts", "changed");
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(1);
  });

  test("do not follow files that were not read", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/unused.ts", "new");
    await bench.save("node_modules/.cache/dekto/dev/run-1/app.1.js", "bundle");
    await bench.save("assets.md", "no asset");
    expect(bench.builds).toBe(0);
  });

  test("follow a file that is deleted, and then created again", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    unlinkSync(bench.path("src/b.ts"));
    await bench.event("src/b.ts");
    expect(bench.builds).toBe(1);
    await bench.end(["src/a.ts"], false);
    await bench.event("src/b.ts");
    expect(bench.builds).toBe(1);
    await bench.save("src/b.ts", "again");
    expect(bench.builds).toBe(2);
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("follow a file from the build on that a new import brought in, until it is out again", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/b.ts", "new");
    expect(bench.builds).toBe(0);
    await bench.save("src/a.ts", "imports b");
    buildsStart("after all writes");
    await bench.end(["src/a.ts", "src/b.ts"]);
    // It is not known when that build began to read, so it may have read an older one.
    expect(bench.builds).toBe(2);
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
    await bench.save("src/b.ts", "changed");
    expect(bench.builds).toBe(3);
    await bench.end(["src/a.ts"]);
    await bench.save("src/b.ts", "changed again");
    expect(bench.builds).toBe(3);
  });

  test("follow a directory that is renamed, which is one event", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/cards/b.ts", "src/cards/c.ts");
    renameSync(bench.path("src/cards"), bench.path("src/boxes"));
    await bench.event("src/boxes");
    expect(bench.builds).toBe(0);
    await bench.event("src/cards");
    expect(bench.builds).toBe(1);
    // Nothing is left to be found by a late event for a file in there.
    await bench.end(["src/a.ts"], false);
    await bench.event("src/cards/b.ts");
    await bench.event("src/cards/c.ts");
    expect(bench.builds).toBe(1);
  });

  test.each(["package.json", "tsconfig.json"])(
    "follow the app's %s",
    async (name) => {
      const bench = new Bench();
      await bench.built("src/a.ts");
      await bench.save(`src/${name}`, "{}");
      expect(bench.builds).toBe(0);
      await bench.save(name, "{}");
      expect(bench.builds).toBe(1);
      await bench.end(["src/a.ts"]);
      unlinkSync(bench.path(name));
      await bench.event(name);
      expect(bench.builds).toBe(2);
    },
  );

  test("follow the configuration that was there from the start, also if it is removed", async () => {
    const bench = new Bench();
    bench.write("tsconfig.json", "{}");
    await bench.built("src/a.ts");
    unlinkSync(bench.path("tsconfig.json"));
    await bench.event("tsconfig.json");
    expect(bench.builds).toBe(1);
  });

  test("follow assets that are added, changed, moved and removed", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    const follows = async (name: string) => {
      buildsStart("after all writes");
      await bench.event(name);
      await bench.end(["src/a.ts"]);
      await bench.event(name);
      expect([name, bench.builds]).toEqual([name, 1]);
      await bench.builtBefore(["src/a.ts"]);
    };
    bench.write("assets/icons/a.png", "added");
    await follows("assets");
    bench.write("assets/icons/a.png", "changed");
    await follows("assets/icons/a.png");
    renameSync(bench.path("assets/icons"), bench.path("assets/images"));
    await follows("assets/icons");
    unlinkSync(bench.path("assets/images/a.png"));
    await follows("assets/images/a.png");
    rmSync(bench.path("assets"), { recursive: true });
    await follows("assets");
  });

  test("look at everything when the platform does not say what changed", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.event(null);
    expect(bench.builds).toBe(0);
    bench.write("src/a.ts", "changed");
    await bench.event(null);
    expect(bench.builds).toBe(1);
  });
});

describe("changes during a build", () => {
  test("that it finds by itself are not another build: a burst is one", async () => {
    const bench = new Bench();
    const files = Array.from({ length: 20 }, (_, index) => `src/${index}.ts`);
    await bench.built(...files);
    for (const name of files) bench.write(name, "changed");
    buildsStart("after all writes");
    for (const name of files) await bench.event(name);
    await bench.end(files);
    for (const name of files) await bench.event(name);
    expect(bench.builds).toBe(1);
  });

  test("that it may have missed are one more build", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts", "src/c.ts");
    await bench.save("src/a.ts", "changed");
    buildsStart("after all writes");
    await bench.save("src/b.ts", "changed");
    await bench.save("src/c.ts", "changed");
    expect(bench.builds).toBe(1);
    await bench.end(["src/a.ts", "src/b.ts", "src/c.ts"]);
    expect(bench.builds).toBe(2);
    await bench.end(["src/a.ts", "src/b.ts", "src/c.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("count before their event comes, and not again when it does", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    await bench.save("src/a.ts", "changed");
    buildsStart("after all writes");
    bench.write("src/b.ts", "changed");
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
    await bench.event("src/b.ts");
    await bench.end(["src/a.ts", "src/b.ts"]);
    await bench.event("src/b.ts");
    expect(bench.builds).toBe(2);
  });

  test("count if the file is gone, however old it was", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    buildsStart("after all writes");
    await bench.save("src/a.ts", "changed");
    unlinkSync(bench.path("src/b.ts"));
    await bench.event("src/b.ts");
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("count if the file is gone and its event comes after the build", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    buildsStart("after all writes");
    await bench.save("src/a.ts", "changed");
    unlinkSync(bench.path("src/b.ts"));
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(1);
    await bench.event("src/b.ts");
    expect(bench.builds).toBe(2);
  });

  test("count for each file, whatever the next one is", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts", "src/c.ts");
    // Of the changes that no event tells of, one is older than the build and one younger.
    bench.write("src/c.ts", "older");
    await afterNow(bench.path("src/c.ts"));
    vi.setSystemTime(realNow());
    await bench.save("src/a.ts", "changed");
    bench.write("src/b.ts", "younger");
    await bench.end(["src/a.ts", "src/b.ts", "src/c.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("count a change stamped up to the file clock's lag before the build started", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts", "src/b.ts");
    bench.write("src/b.ts", "stamped by a clock that trails");
    vi.setSystemTime(
      statSync(bench.path("src/b.ts")).ctimeMs + FILE_CLOCK_LAG_MS / 2,
    );
    await bench.save("src/a.ts", "changed");
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("are not missed in a file that the build reads for the first time", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    buildsStart("before all writes");
    await bench.save("src/a.ts", "imports b");
    await bench.save("src/b.ts", "changed while it was read");
    buildsStart("after all writes");
    await bench.end(["src/a.ts", "src/b.ts"]);
    expect(bench.builds).toBe(2);
  });

  test("of files from the future do not go on for ever", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    const future = new Date(realNow() + 7200_000);
    bench.write("src/a.ts", "changed");
    utimesSync(bench.path("src/a.ts"), future, future);
    buildsStart("after all writes");
    await bench.event("src/a.ts");
    await bench.end(["src/a.ts"]);
    expect(bench.builds).toBe(1);
  });
});

describe("while builds fail", () => {
  test("any file of the app may be the fix", async () => {
    const bench = new Bench();
    bench.write("src/a.ts", "imports missing b");
    buildsStart("before all writes");
    bench.rebuilds.start();
    await bench.end([], false);
    await bench.save("src/b.ts", "new");
    expect(bench.builds).toBe(2);
    await bench.event("src/b.ts");
    await bench.end([], false);
    await bench.save("src/b.ts", "changed");
    expect(bench.builds).toBe(3);
  });

  test("a fix that is older than its place is one", async () => {
    const bench = new Bench();
    bench.write("src/b.ts.orig", "old");
    utimesSync(bench.path("src/b.ts.orig"), 1, 1);
    await bench.built("src/a.ts");
    await bench.save("src/a.ts", "broken");
    await bench.end(["src/a.ts"], false);
    renameSync(bench.path("src/b.ts.orig"), bench.path("src/b.ts"));
    await bench.event("src/b.ts");
    expect(bench.builds).toBe(2);
  });

  test("a fix may arrive before it is known that the build fails", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/a.ts", "imports missing b");
    await bench.save("src/b.ts", "new");
    buildsStart("after all writes");
    expect(bench.builds).toBe(1);
    await bench.end(["src/a.ts"], false);
    expect(bench.builds).toBe(2);
    // It was for that build alone.
    await bench.end(["src/a.ts"], false);
    expect(bench.builds).toBe(2);
  });

  test("a file that is not read is nothing to a build that succeeds", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/a.ts", "changed");
    await bench.save("src/unused.ts", "new");
    await bench.end(["src/a.ts"]);
    expect(bench.builds).toBe(1);
  });

  test("a file that was read and is the same is not one", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/a.ts", "broken");
    await bench.end(["src/a.ts"], false);
    chmodSync(bench.path("src/a.ts"), 0o600);
    await bench.event("src/a.ts");
    expect(bench.builds).toBe(1);
  });

  test("files below directories with a dot are not", async () => {
    const bench = new Bench();
    buildsStart("before all writes");
    bench.rebuilds.start();
    await bench.end([], false);
    await bench.save("node_modules/.cache/dekto/dev/run-1/error.1.js", "");
    await bench.save(".git/index", "");
    expect(bench.builds).toBe(1);
    await bench.save("node_modules/new/index.js", "");
    expect(bench.builds).toBe(2);
  });

  test("events for what was there before, or is gone, are not either", async () => {
    const bench = new Bench();
    bench.write("src/b.ts", "there before");
    buildsStart("after all writes");
    bench.rebuilds.start();
    await bench.end([], false);
    await bench.event("src/b.ts");
    await bench.event("src/gone.ts");
    expect(bench.builds).toBe(1);
  });

  test("what the last good build read is still followed, wherever it is", async () => {
    const bench = new Bench();
    mkdirSync(join(bench.root, "shared"));
    writeFileSync(join(bench.root, "shared/b.ts"), "b");
    await bench.built("src/a.ts", "../shared/b.ts");
    await bench.save("src/a.ts", "broken");
    await bench.end(["src/a.ts"], false);
    writeFileSync(join(bench.root, "shared/b.ts"), "changed");
    await bench.event("b.ts", join(bench.root, "shared"));
    expect(bench.builds).toBe(2);
  });

  test("what the failing build read is followed, also by the first", async () => {
    const bench = new Bench();
    const shared = join(bench.root, "shared");
    mkdirSync(shared);
    writeFileSync(join(shared, "b.ts"), "broken");
    bench.write("src/a.ts", "a");
    buildsStart("after all writes");
    bench.rebuilds.start();
    await bench.end(["src/a.ts", "../shared/b.ts"], false);
    writeFileSync(join(shared, "b.ts"), "fixed");
    await bench.event("b.ts", shared);
    expect(bench.builds).toBe(2);
  });

  test("and no longer once they succeed", async () => {
    const bench = new Bench();
    await bench.built("src/a.ts");
    await bench.save("src/a.ts", "broken");
    await bench.end(["src/a.ts"], false);
    await bench.save("src/a.ts", "fixed");
    await bench.end(["src/a.ts"]);
    await bench.save("src/unused.ts", "new");
    expect(bench.builds).toBe(2);
  });
});

describe("outside the app", () => {
  test("the directories of files that are read are watched, and only as long", async () => {
    const bench = new Bench();
    const [lib, other] = ["lib", "other"].map((name) => join(bench.root, name));
    if (lib === undefined || other === undefined) throw new Error("no path");
    for (const directory of [lib, other]) {
      mkdirSync(directory);
      for (const name of ["1.ts", "2.ts"])
        writeFileSync(join(directory, name), "one");
    }
    await bench.built("src/a.ts", "../lib/1.ts", "../lib/2.ts");
    expect([...bench.watches.keys()]).toEqual([bench.app, lib]);
    expect(bench.watches.get(lib)).toMatchObject({ recursive: false });
    writeFileSync(join(lib, "2.ts"), "changed");
    await bench.event("2.ts", lib);
    expect(bench.builds).toBe(1);
    await bench.end(["src/a.ts", "../other/1.ts"]);
    expect(bench.watches.get(lib)?.closed).toBe(true);
    expect(bench.watches.get(other)?.closed).toBe(false);
    expect(bench.watches.get(bench.app)?.closed).toBe(false);
    await bench.save("src/a.ts", "imports lib again");
    await bench.end(["src/a.ts", "../lib/1.ts"]);
    expect(bench.watches.get(lib)?.closed).toBe(false);
  });

  test("a save while a directory starts to be watched again is one more build, though no watch hears it", async () => {
    const bench = new Bench();
    const shared = join(bench.root, "shared");
    mkdirSync(shared);
    writeFileSync(join(shared, "b.ts"), "b");
    await bench.built("src/a.ts", "../shared/b.ts");
    await bench.save("src/a.ts", "without shared");
    await bench.end(["src/a.ts"]);
    await bench.save("src/a.ts", "with shared again");
    bench.settling = () => writeFileSync(join(shared, "b.ts"), "meanwhile");
    await bench.end(["src/a.ts", "../shared/b.ts"]);
    expect(bench.builds).toBe(3);
    expect(bench.unheard).toBe(0);
  });

  test("a save once a directory is watched is heard, by it and by the app's watch", async () => {
    const bench = new Bench();
    const shared = join(bench.root, "shared");
    mkdirSync(shared);
    writeFileSync(join(shared, "b.ts"), "broken");
    bench.write("src/a.ts", "a");
    buildsStart("before all writes");
    bench.rebuilds.start();
    await bench.end(["src/a.ts", "../shared/b.ts"], false);
    writeFileSync(join(shared, "b.ts"), "fixed");
    await bench.event("b.ts", shared);
    expect(bench.builds).toBe(2);
    await bench.end(["src/a.ts", "../shared/b.ts"], false);
    await bench.save("src/new.ts", "the fix");
    expect(bench.builds).toBe(3);
    expect(bench.unheard).toBe(0);
  });

  test("builds that watch nothing new or less do not wait for the watches", async () => {
    const bench = new Bench();
    const shared = join(bench.root, "shared");
    mkdirSync(shared);
    writeFileSync(join(shared, "b.ts"), "b");
    await bench.built("src/a.ts", "../shared/b.ts");
    expect(bench.settles).toBe(2);
    await bench.save("src/a.ts", "changed");
    await bench.end(["src/a.ts", "../shared/b.ts"]);
    expect(bench.settles).toBe(2);
    await bench.save("src/a.ts", "without shared");
    await bench.end(["src/a.ts"]);
    expect(bench.settles).toBe(3);
  });

  test("a directory that is moved away names itself", async () => {
    const bench = new Bench();
    const lib = join(bench.root, "lib");
    mkdirSync(lib);
    writeFileSync(join(lib, "1.ts"), "one");
    await bench.built("src/a.ts", "../lib/1.ts");
    renameSync(lib, join(bench.root, "gone"));
    await bench.event("lib", lib);
    expect(bench.builds).toBe(1);
  });
});

test("Node's watches hear every change made once they have settled", async () => {
  // On macOS one FSEvents stream serves them all and starts again on another thread when a
  // watch opens: without `settle`, a save at once is lost now and then, more often under load.
  // A lost one leaves its wait to the test timeout.
  const root = temporaryDirectory();
  const watcher = watchWithNode(root);
  const waiting = new Map<string, () => void>();
  const failure = Promise.withResolvers<never>();
  const watches: { close(): void }[] = [];
  onTestFinished(() => {
    for (const opened of watches) opened.close();
  });
  const directories: string[] = [];
  for (let round = 0; round < 8; round += 1) {
    const directory = join(root, `${round}`);
    mkdirSync(directory);
    directories.push(directory);
    watches.push(
      watcher.watch(directory, {
        recursive: round === 0,
        changed: (name) => waiting.get(join(directory, name ?? ""))?.(),
        failed: (error) => failure.reject(error),
      }),
    );
    watcher.settle();
    const heard = directories.map((each) => {
      const path = join(each, `saved in round ${round}`);
      const { promise, resolve } = Promise.withResolvers<void>();
      waiting.set(path, resolve);
      writeFileSync(path, "");
      return promise;
    });
    await Promise.race([Promise.all(heard), failure.promise]);
  }
});

test("a directory that cannot be watched is reported, and builds go on", async () => {
  const bench = new Bench((directory, { failed }) => {
    if (directory.endsWith("lib")) throw new Error("EMFILE");
    failed(new Error("ENOSPC"));
    return { close() {} };
  });
  mkdirSync(join(bench.root, "lib"));
  writeFileSync(join(bench.root, "lib/1.ts"), "one");
  bench.write("src/a.ts", "a");
  buildsStart("before all writes");
  bench.rebuilds.start();
  await bench.end(["src/a.ts", "../lib/1.ts"]);
  expect(bench.builds).toBe(2);
  await bench.end(["src/a.ts", "../lib/1.ts"]);
  expect(bench.failures).toEqual(["ENOSPC", "EMFILE"]);
});

test("an event after the end builds nothing", async () => {
  const bench = new Bench();
  await bench.built("src/a.ts");
  const watched = bench.watches.get(bench.app);
  bench.rebuilds.stop();
  bench.write("src/a.ts", "changed");
  watched?.changed("src/a.ts");
  await settled();
  expect(bench.builds).toBe(0);
});

test("a build that runs at the end is the last", async () => {
  const bench = new Bench();
  await bench.built("src/a.ts");
  const watched = bench.watches.get(bench.app);
  await bench.save("src/a.ts", "changed");
  bench.write("src/a.ts", "changed again");
  bench.rebuilds.stop();
  expect(watched?.closed).toBe(true);
  watched?.changed("src/a.ts");
  await bench.end(["src/a.ts"]);
  expect(bench.builds).toBe(1);
});
