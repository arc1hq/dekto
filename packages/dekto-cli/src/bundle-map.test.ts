import { expect, test } from "vitest";
import { BundleMap } from "./bundle-map.js";
import {
  bundle,
  bundleLines,
  bundlePath,
  failure,
  scripts,
} from "./engine-stacks.test-helper.js";
import { parseFrame } from "./stack-frames.js";

/** Where the frames of a captured exception are in the sources. */
function places(message: string): (string | null)[] {
  return failure(message)
    .stack.split("\n")
    .flatMap((line) => {
      const position = parseFrame(line, scripts)?.position;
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

// Index maps, which the scripts of Fast Refresh have.

/** One mapping: the first character of the line is that of `source`. */
const flat = (source: string | null, text: string, mappings = "AAAA") => ({
  version: 3,
  sources: [source],
  sourcesContent: [text],
  names: [],
  mappings,
});

/** A script as the linker writes it, and its map. */
const LINKED = {
  // The second module's lines are: one with a character of four bytes, one without a mapping.
  script: `runtime
begin
define {
a()
}
define {
/🙂/; b()
helper()
}
run
`,
  map: {
    version: 3 as const,
    sections: [
      { offset: { line: 3, column: 0 }, map: flat("/app/a%20b.ts", "a") },
      {
        offset: { line: 6, column: 0 },
        map: flat("/app/b.ts", "b", "AAAA,MAAM,EAAE"),
      },
    ],
  },
};

const linked = (map: ConstructorParameters<typeof BundleMap>[2]) =>
  new BundleMap("/run/app.1.js", Buffer.from(LINKED.script), map);

test.each([
  ["an object", linked(LINKED.map)],
  ["JSON", linked(JSON.stringify(LINKED.map))],
])("an index map given as %s is read as a flat one", (_, map) => {
  const places = LINKED.script
    .split("\n")
    .map((_, line) => map.locate({ file: "", line: line + 1, column: 1 }));
  const a = { file: "/app/a b.ts", line: 1, column: 1 };
  const b = { file: "/app/b.ts", line: 1, column: 1 };
  // Not the module above, for a line the map does not know.
  expect(places).toEqual(
    [null, null, null, a, null, null, b, null, null, null, null], //
  );
  // Column 9 is after the four bytes of the emoji, which are two units, and not at the mapping
  // that begins there.
  expect(map.locate({ file: "", line: 7, column: 9 })).toEqual({
    ...b,
    column: 7,
  });
  expect(map.sourceText("/app/a b.ts")).toBe("a");
  expect(map.sourceText("/app/b.ts")).toBe("b");
  expect(map.sourceText("/app/c.ts")).toBeNull();
});

test("what surrounds the modules of a script is told from what is in them", () => {
  const surrounding = (map: BundleMap, lines: number) =>
    Array.from({ length: lines }, (_, line) => line + 1).filter((line) =>
      map.isRefreshRuntime({ file: "", line, column: 1 }),
    );
  // Nothing can throw on the lines between two modules.
  expect(surrounding(linked(LINKED.map), 11)).toEqual([1, 2, 3, 10]);
  // A patch that has no code.
  const empty = { version: 3 as const, sections: [] };
  expect(surrounding(linked(empty), 10)).toEqual([
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
  ]);
  expect(linked(empty).locate({ file: "", line: 4, column: 1 })).toBeNull();
  // A bundle has none, also before its first mapping.
  expect(surrounding(bundle, bundleLines.length)).toEqual([]);
});

test("a source without a name has no text, and the others keep theirs", () => {
  const { sources, sourcesContent, ...rest } = flat("/app/b.ts", "b");
  const map = linked({
    version: 3,
    sections: [
      {
        offset: { line: 0, column: 0 },
        map: {
          ...rest,
          sources: [null, ...sources],
          sourcesContent: ["gone", ...sourcesContent],
        },
      },
    ],
  });
  expect(map.sourceText("/app/b.ts")).toBe("b");
  expect(map.sourceText("/run/null")).toBeNull();
});
