import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { BundleFiles } from "./bundle-files.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";

test("a bundle is a file and a map until it is removed", () => {
  const directory = join(temporaryDirectory(), "not/yet/there");
  const files = new BundleFiles(directory);
  const path = files.write(3, Buffer.from("script"), "map");
  expect(path).toBe(join(directory, "app.3.js"));
  expect(readFileSync(path, "utf8")).toBe("script");
  expect(files.mapOf(path)).toBe("map");
  const other = files.write(4, Buffer.from("other"), "other map");
  files.remove(path);
  files.remove(path);
  expect(existsSync(path)).toBe(false);
  expect(files.mapOf(path)).toBeUndefined();
  expect(files.mapOf(other)).toBe("other map");
  files.clear();
  expect(readdirSync(directory)).toEqual([]);
  expect(files.mapOf(other)).toBeUndefined();
});

test("a new run removes the bundles an earlier one left and nothing else", () => {
  const directory = temporaryDirectory();
  const kept = ["app.js", "app.1.js.map", "app.x.js", "my.app.1.js", "dir"];
  for (const name of [...kept.slice(0, -1), "app.12.js", "error.3.js"])
    writeFileSync(join(directory, name), "");
  mkdirSync(join(directory, "dir"));
  new BundleFiles(directory);
  expect(readdirSync(directory).sort()).toEqual([...kept].sort());
});
