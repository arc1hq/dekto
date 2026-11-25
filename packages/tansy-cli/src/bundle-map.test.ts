import { expect, test } from "vitest";
import { BundleMap } from "./bundle-map.js";
import {
  bundle,
  bundleLines,
  bundlePath,
  failure,
} from "./engine-stacks.test-helper.js";
import { parseFrame } from "./stack-frames.js";

/** Where the frames of a captured exception are in the sources. */
function places(message: string): (string | null)[] {
  return failure(message)
    .stack.split("\n")
    .flatMap((line) => {
      const position = parseFrame(line, bundlePath)?.position;
      if (position?.file !== bundlePath) return [];
      const place = bundle.locate(position);
      return place === null
        ? [null]
        : [
            `${place.file.slice("/apps/my app (1)/".length)}:${place.line}:${place.column}`,
          ];
    });
}

const FAIL = "src/odd (name)/fail.ts:2:19";

test.each([
  ["a (named) function", [FAIL, "src/index.ts:10:5"]],
  ["native", [FAIL, "src/index.ts:13:31", "src/index.ts:13:21"]],
  ["evaluated", ["src/index.ts:15:5"]],
  ["expecting ';'", ["src/index.ts:16:25"]],
  ["async", [FAIL, "src/index.ts:19:5"]],
  ["async caller", [FAIL, "src/index.ts:24:7"]],
  // The column counts bytes, and the line holds characters of two, three and four.
  ["non-ASCII line", [FAIL, "src/index.ts:31:36"]],
  ["two on a line", [FAIL, "src/index.ts:32:53", "src/index.ts:32:39"]],
  ["no mapping", ["src/module.cjs:1:11", null, "src/index.ts:34:23"]],
  // The constructor is reported at the first column, before the first mapping of its line.
  [
    "field initialiser",
    [FAIL, "src/index.ts:47:20", "src/index.ts:48:1", "src/index.ts:35:34"],
  ],
  ["template line", [FAIL, "src/index.ts:37:7"]],
  ["proxy trap", [FAIL, "src/index.ts:38:50", "src/index.ts:38:27"]],
])("the engine's frames of %s map to the sources", (message, expected) => {
  expect(places(message)).toEqual(expected);
});

test("the mapped columns are where the calls are", () => {
  const source = bundle
    .sourceText("/apps/my app (1)/src/index.ts")
    ?.split("\n");
  expect(source?.[30]?.slice(35)).toMatch(/^fail\("non-ASCII line"\)/);
  expect(source?.[31]?.slice(52)).toMatch(/^each\("two on a line"\)/);
});

test("esbuild's output is not ASCII, which is why columns are counted in bytes", () => {
  const line = bundleLines.findIndex((text) => /[^\0-\x7f]/.test(text));
  expect(bundleLines[line]).toContain('"non-ASCII line"');
});

test("positions outside the bundle have no place", () => {
  const position = { file: bundlePath, line: 22, column: 21 };
  expect(bundle.locate(position)).not.toBeNull();
  for (const line of [0, bundleLines.length + 1, 999_999_999])
    expect(bundle.locate({ ...position, line })).toBeNull();
  // Beyond the end of a line is still that line.
  expect(bundle.locate({ ...position, column: 999_999_999 })?.line).toBe(2);
  expect(bundle.locate({ ...position, column: 0 })?.line).toBe(2);
});

test("sources are URLs relative to the bundle", () => {
  const map = new BundleMap(
    "/app/cache/app.1.js",
    Buffer.from("x"),
    JSON.stringify({
      version: 3,
      sources: ["../src/a%20%28b%29%25.ts", "../src/100%.ts", "/abs/c.ts"],
      sourcesContent: ["one", "two"],
      mappings: "AAAA",
      names: [],
    }),
  );
  expect(map.locate({ file: "", line: 1, column: 1 })).toEqual({
    file: "/app/src/a (b)%.ts",
    line: 1,
    column: 1,
  });
  expect(map.sourceText("/app/src/a (b)%.ts")).toBe("one");
  expect(map.sourceText("/app/src/100%.ts")).toBe("two");
  expect(map.sourceText("/abs/c.ts")).toBeNull();
  expect(map.sourceText("/app/src/other.ts")).toBeNull();
});

test("a map without a source for a position, and without contents, is fine", () => {
  const map = new BundleMap(
    "/app/app.1.js",
    Buffer.from("xy\nz"),
    JSON.stringify({
      version: 3,
      sources: ["a.ts"],
      mappings: "A,CAAA",
      names: [],
    }),
  );
  expect(map.locate({ file: "", line: 1, column: 1 })).toBeNull();
  expect(map.locate({ file: "", line: 1, column: 2 })?.file).toBe("/app/a.ts");
  expect(map.locate({ file: "", line: 2, column: 1 })).toBeNull();
  expect(map.sourceText("/app/a.ts")).toBeNull();
});
