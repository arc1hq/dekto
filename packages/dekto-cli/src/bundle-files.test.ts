import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { basename, join } from "node:path";
import { describe, expect, onTestFinished, test } from "vitest";
import { BundleFiles, CacheError } from "./bundle-files.js";
import type { RefreshBuild } from "./refresh-link.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

const write = (files: BundleFiles, build: number) =>
  files.write(build, Buffer.from(`script ${build}`), "{}");

describe("bundles", () => {
  test("a bundle is a file until it is removed", () => {
    const cache = join(temporaryDirectory(), "not/yet/there");
    const files = new BundleFiles(cache, 7);
    const path = write(files, 3);
    expect(path).toBe(join(cache, "run-7/app.3.js"));
    expect(readFileSync(path, "utf8")).toBe("script 3");
    expect(files.scriptsOf(path).get(path)?.path).toBe(path);
    const other = write(files, 4);
    files.remove(path);
    files.remove(path);
    expect(existsSync(path)).toBe(false);
    expect(existsSync(other)).toBe(true);
    files.clear();
    expect(readdirSync(cache)).toEqual([]);
    expect(files.scriptsOf(other).size).toBe(0);
  });

  test("an error screen is a file without a map until it is removed", () => {
    const files = new BundleFiles(temporaryDirectory(), 7);
    const path = files.writeScreen(3, Buffer.from("screen 3"));
    expect(path).toBe(join(files.directory, "error.3.js"));
    expect(readFileSync(path, "utf8")).toBe("screen 3");
    expect(files.scriptsOf(path).size).toBe(0);
    files.remove(path);
    expect(existsSync(path)).toBe(false);
  });

  test("the maps of the last few removed bundles are kept", () => {
    const files = new BundleFiles(temporaryDirectory(), 7);
    const paths = [1, 2, 3, 4, 5, 6].map((build) => write(files, build));
    const known = () => paths.filter((path) => files.scriptsOf(path).size > 0);
    for (const path of paths.slice(0, 4)) {
      files.remove(path);
      files.remove(path);
    }
    expect(known()).toEqual(paths);
    files.remove(paths[4] ?? "");
    expect(known()).toEqual(paths.slice(1));
    files.remove("/not/a/bundle");
    expect(known()).toEqual(paths.slice(1));
  });

  test("a bundle that cannot be removed is left", () => {
    const files = new BundleFiles(temporaryDirectory(), 7);
    const path = write(files, 1);
    chmodSync(files.directory, 0o555);
    onTestFinished(() => chmodSync(files.directory, 0o755));
    files.remove(path);
    files.clear();
    expect(files.scriptsOf(path).size).toBe(0);
  });
});

/** What the rules read of a build: its number, and which of its modules are of packages. */
const buildOf = (build: number): RefreshBuild => ({
  graph: {
    entry: "a",
    base: build,
    modules: {
      a: { hash: "", imports: {}, app: true },
      b: { hash: "", imports: {}, app: true },
      package: { hash: "", imports: {} },
    },
  },
  surroundings: {},
  modules: new Map(),
  strict: false,
});

/** An engine loaded with the full script of build 1, and what it is given. */
class Run {
  readonly cache = temporaryDirectory();
  readonly files = new BundleFiles(this.cache, 7);
  readonly full = write(this.files, 1);

  /** Writes the patch of a build, which has this code by module. */
  patch(build: number, defined: Readonly<Record<string, string>>): string {
    return this.files.writePatch(buildOf(build), buildOf(1), {
      script: `patch ${build}`,
      map: { version: 3, sections: [] },
      defined: new Map(Object.entries(defined)),
    });
  }

  /** The scripts on disk. */
  get onDisk(): string[] {
    return readdirSync(this.files.directory).sort();
  }

  /** The scripts whose maps a stack of the engine finds. */
  get known(): string[] {
    return [...this.files.scriptsOf(this.full).keys()]
      .map((path) => basename(path))
      .sort();
  }
}

describe("patches", () => {
  test("a patch is a file that stacks of its full script can name, until the end", () => {
    const run = new Run();
    const other = write(run.files, 2);
    const path = run.patch(2, { a: "2" });
    expect(path).toBe(join(run.files.directory, "patch.2.js"));
    expect(readFileSync(path, "utf8")).toBe("patch 2");
    expect(run.files.scriptsOf(run.full).get(path)?.path).toBe(path);
    expect([...run.files.scriptsOf(other).keys()]).toEqual([other]);
    run.files.clear();
    expect(readdirSync(run.cache)).toEqual([]);
    expect(run.known).toEqual([]);
    // Late news of it changes nothing.
    run.files.patchCounts(path);
  });

  test("a patch stays for as long as a module runs with the code it brought", () => {
    const run = new Run();
    const after = (
      build: number,
      defined: Readonly<Record<string, string>>,
    ) => {
      run.files.patchCounts(run.patch(build, defined));
      return run.onDisk.slice(1);
    };
    expect(after(2, { a: "2" })).toEqual(["patch.2.js"]);
    // The same code again: the engine goes on with that of patch 2.
    expect(after(3, { a: "2", b: "3" })).toEqual(["patch.2.js", "patch.3.js"]);
    expect(after(4, { a: "4", b: "3" })).toEqual(["patch.3.js", "patch.4.js"]);
    // `a` is as in the full script again, and then as it was in patch 4.
    expect(after(5, { b: "3" })).toEqual(["patch.3.js"]);
    expect(after(6, { a: "4", b: "3" })).toEqual(["patch.3.js", "patch.6.js"]);
    expect(after(7, {})).toEqual([]);
    // A package that ran stays in the engine when the app has no use for it.
    expect(after(8, { package: "8" })).toEqual(["patch.8.js"]);
    expect(after(9, {})).toEqual(["patch.8.js"]);
    expect(after(10, { package: "8" })).toEqual(["patch.8.js"]);
    expect(run.onDisk[0]).toBe("app.1.js");
  });

  test("a patch that has not run yet stays when another counts, and one that never will goes", () => {
    const run = new Run();
    const first = run.patch(2, { a: "2" });
    const superseded = run.patch(3, { a: "3" });
    run.patch(4, { a: "4" });
    run.files.patchCounts(first);
    run.files.remove(superseded);
    expect(run.onDisk).toEqual(["app.1.js", "patch.2.js", "patch.4.js"]);
  });

  test("the maps of the last few removed patches are kept, beside those of bundles", () => {
    const run = new Run();
    const bundles = [101, 102, 103, 104].map((build) =>
      write(run.files, build),
    );
    for (const path of bundles) run.files.remove(path);
    for (const build of [2, 3, 4, 5, 6, 7])
      run.files.patchCounts(run.patch(build, { a: `${build}` }));
    expect(run.onDisk).toEqual(["app.1.js", "patch.7.js"]);
    expect(run.known).toEqual([
      "app.1.js",
      ...[3, 4, 5, 6, 7].map((build) => `patch.${build}.js`),
    ]);
    for (const path of bundles) expect(run.files.scriptsOf(path).size).toBe(1);
  });

  test("with a full script go its patches, and their maps with its own", () => {
    const run = new Run();
    const counted = run.patch(2, { a: "2" });
    run.files.patchCounts(counted);
    const waiting = run.patch(3, { b: "3" });
    write(run.files, 4);
    run.files.remove(run.full);
    expect(run.onDisk).toEqual(["app.4.js"]);
    const known = ["app.1.js", "patch.2.js", "patch.3.js"];
    expect(run.known).toEqual(known);
    // The answer, or its absence, comes after the next load.
    run.files.patchCounts(waiting);
    run.files.remove(waiting);
    run.files.remove(counted);
    expect(run.known).toEqual(known);
    for (const build of [5, 6, 7, 8]) run.files.remove(write(run.files, build));
    expect(run.known).toEqual([]);
    // A patch that was made for it meanwhile is only a file.
    const late = run.patch(9, { a: "9" });
    run.files.patchCounts(late);
    expect(run.onDisk).toEqual(["app.4.js", "patch.9.js"]);
    run.files.remove(late);
    expect(run.onDisk).toEqual(["app.4.js"]);
  });

  test("the next run removes what a crash left", () => {
    const run = new Run();
    run.patch(2, { a: "2" });
    new BundleFiles(run.cache, 8, () => false);
    expect(readdirSync(run.cache)).toEqual(["run-8"]);
  });
});

describe("the cache", () => {
  test("a new run removes the directories of runs that have ended and nothing else", () => {
    const cache = temporaryDirectory();
    const ended = ["run-1", "run-30"];
    const kept = ["run-2", "run-", "run-x", "run-03", "run-1.old", "1", "dir"];
    for (const name of [...ended, ...kept]) {
      mkdirSync(join(cache, name));
      writeFileSync(join(cache, name, "app.1.js"), "");
    }
    writeFileSync(join(cache, "notes.txt"), "");
    new BundleFiles(cache, 7, (pid) => pid === 2);
    expect(readdirSync(cache).sort()).toEqual(
      [...kept, "notes.txt", "run-7"].sort(),
    );
    expect(existsSync(join(cache, "run-2/app.1.js"))).toBe(true);
  });

  test("what an earlier process with the same number left is removed", () => {
    const cache = temporaryDirectory();
    mkdirSync(join(cache, "run-7"));
    writeFileSync(join(cache, "run-7/app.1.js"), "");
    const files = new BundleFiles(cache, 7, () => true);
    expect(readdirSync(files.directory)).toEqual([]);
  });

  test("two runs do not touch each other's bundles", () => {
    const cache = temporaryDirectory();
    const first = new BundleFiles(cache, 7, () => true);
    const path = write(first, 1);
    const second = new BundleFiles(cache, 8, () => true);
    write(second, 1);
    second.clear();
    expect(readFileSync(path, "utf8")).toBe("script 1");
    expect(readdirSync(cache)).toEqual(["run-7"]);
  });

  test("a live process owns its directory, an ended one does not", () => {
    const cache = temporaryDirectory();
    const { pid: ended } = spawnSync(process.execPath, ["--version"]);
    for (const pid of [process.pid, ended])
      mkdirSync(join(cache, `run-${pid}`));
    new BundleFiles(cache, 1);
    expect(readdirSync(cache).sort()).toEqual(
      ["run-1", `run-${process.pid}`].sort(),
    );
  });

  test("a process of another user owns its directory", () => {
    const cache = temporaryDirectory();
    // Process 1 is never ours to signal.
    mkdirSync(join(cache, "run-1"));
    new BundleFiles(cache, 7);
    expect(readdirSync(cache).sort()).toEqual(["run-1", "run-7"]);
  });

  test("a cache that cannot be written to is one sentence", () => {
    const directory = temporaryDirectory();
    writeFileSync(join(directory, "file"), "");
    const cache = join(directory, "file/dev");
    expect(() => new BundleFiles(cache, 7)).toThrow(
      new CacheError(
        `cannot create ${cache}/run-7 for the bundles (ENOTDIR); make ${cache} a directory you can write to`,
      ),
    );
  });
});
