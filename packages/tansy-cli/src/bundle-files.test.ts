import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, onTestFinished, test } from "vitest";
import { BundleFiles, CacheError } from "./bundle-files.js";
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
    expect(files.mapOf(path)?.path).toBe(path);
    const other = write(files, 4);
    files.remove(path);
    files.remove(path);
    expect(existsSync(path)).toBe(false);
    expect(existsSync(other)).toBe(true);
    files.clear();
    expect(readdirSync(cache)).toEqual([]);
    expect(files.mapOf(other)).toBeUndefined();
  });

  test("an error screen is a file without a map until it is removed", () => {
    const files = new BundleFiles(temporaryDirectory(), 7);
    const path = files.writeScreen(3, Buffer.from("screen 3"));
    expect(path).toBe(join(files.directory, "error.3.js"));
    expect(readFileSync(path, "utf8")).toBe("screen 3");
    expect(files.mapOf(path)).toBeUndefined();
    files.remove(path);
    expect(existsSync(path)).toBe(false);
  });

  test("the maps of the last few removed bundles are kept", () => {
    const files = new BundleFiles(temporaryDirectory(), 7);
    const paths = [1, 2, 3, 4, 5, 6].map((build) => write(files, build));
    const known = () => paths.filter((path) => files.mapOf(path) !== undefined);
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
    expect(files.mapOf(path)).toBeUndefined();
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
