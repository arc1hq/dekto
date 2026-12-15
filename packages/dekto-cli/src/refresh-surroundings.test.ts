import { mkdirSync, realpathSync, rmSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { assetsOf, configurationOf } from "./refresh-surroundings.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

/** A directory with `files`, and what edits of them change. */
function directoryWith(files: Readonly<Record<string, string>>) {
  const root = realpathSync(temporaryDirectory());
  writeFiles(root, files);
  return {
    root,
    write: (path: string, text: string) => writeFiles(root, { [path]: text }),
  };
}

const keys = (found: Readonly<Record<string, string>>) =>
  Object.keys(found).sort();

test("the configuration is the nearest package.json and tsconfig.json of each module", () => {
  const { root, write } = directoryWith({
    "app/package.json": "{}",
    "app/src/forms/tsconfig.json": "{}",
    "shared/package.json": "{}",
    "tsconfig.json": "{}",
    "app/node_modules/installed/package.json": "{}",
    "app/unused/tsconfig.json": "{}",
  });
  const app = join(root, "app");
  const modules = [
    "app/src/index.tsx",
    "app/src/forms/field.tsx",
    "shared/src/index.ts",
    "app/node_modules/installed/index.js",
  ].map((path) => join(root, path));
  const before = configurationOf(app, modules);
  expect(keys(before)).toEqual([
    "../shared/package.json",
    "../tsconfig.json",
    "package.json",
    "src/forms/tsconfig.json",
  ]);
  write("app/node_modules/installed/package.json", '{ "name": "edited" }');
  expect(configurationOf(app, modules)).toEqual(before);
  write("shared/package.json", '{ "name": "edited" }');
  const { "../shared/package.json": digest, ...others } = configurationOf(
    app,
    modules,
  );
  expect(digest).not.toBe(before["../shared/package.json"]);
  expect(before).toMatchObject(others);
  // A nearer one takes the place of another.
  write("app/tsconfig.json", "{}");
  expect(keys(configurationOf(app, modules.slice(0, 1)))).toEqual([
    "package.json",
    "tsconfig.json",
  ]);
});

test.each([
  ["a path", '"extends": "./base.json"', ["base.json"]],
  ["a path without its end", '"extends": "./base"', ["base.json"]],
  [
    "several",
    '"extends": ["./base", "./other.json"]',
    ["base.json", "other.json"],
  ],
  ["a directory", '"extends": ".."', ["../tsconfig.json"]],
  [
    "a package",
    '"extends": "shared/strict.json"',
    ["node_modules/shared/strict.json"],
  ],
  ["among comments", '/* one */ "extends": "./base" // two\n', ["base.json"]],
  ["one that is not there", '"extends": "./gone"', []],
  ["text that is no string", '"extends": "\\x"', []],
])("what a tsconfig.json extends counts too: %s", (_, text, expected) => {
  const { root } = directoryWith({
    "tsconfig.json": "{}",
    "app/package.json": "{}",
    "app/tsconfig.json": `{ // It has comments.\n ${text} }`,
    "app/base.json": "{}",
    "app/other.json": "{}",
    "app/node_modules/shared/package.json": "{}",
    "app/node_modules/shared/strict.json": "{}",
  });
  expect(keys(configurationOf(join(root, "app"), []))).toEqual(
    ["package.json", "tsconfig.json", ...expected].sort(),
  );
});

test("files that extend each other are read once", () => {
  const { root } = directoryWith({
    "tsconfig.json": '{ "extends": "./a.json" }',
    "a.json": '{ "extends": "./tsconfig.json" }',
  });
  expect(keys(configurationOf(root, []))).toEqual(["a.json", "tsconfig.json"]);
});

test("a package that is linked into node_modules counts by where it is", () => {
  const { root } = directoryWith({
    "app/package.json": "{}",
    "linked/package.json": "{}",
    "linked/index.ts": "",
  });
  const app = join(root, "app");
  mkdirSync(join(app, "node_modules"));
  symlinkSync(join(root, "linked"), join(app, "node_modules/linked"));
  // esbuild names a module by its real path.
  expect(keys(configurationOf(app, [join(root, "linked/index.ts")]))).toEqual([
    "../linked/package.json",
    "package.json",
  ]);
});

test("an asset that is added, written again or removed is another state", () => {
  const { root, write } = directoryWith({ "src/index.tsx": "" });
  expect(assetsOf(root)).toEqual({});
  write("assets/logo.png", "one");
  const first = assetsOf(root);
  expect(keys(first)).toEqual(["assets", "assets/logo.png"]);
  expect(assetsOf(root)).toEqual(first);
  write("assets/logo.png", "longer");
  const second = assetsOf(root);
  expect(keys(second)).toEqual(keys(first));
  expect(second).not.toEqual(first);
  write("assets/fonts/a.ttf", "");
  expect(keys(assetsOf(root))).toEqual([
    "assets",
    "assets/fonts/a.ttf",
    "assets/logo.png",
  ]);
  rmSync(join(root, "assets/logo.png"));
  expect(keys(assetsOf(root))).toEqual(["assets", "assets/fonts/a.ttf"]);
});
