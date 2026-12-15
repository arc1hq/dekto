import { transform } from "esbuild";
import { expect, test } from "vitest";
import { BundleMap } from "./bundle-map.js";
import { composeMaps, type PlainSourceMap } from "./source-map-compose.js";

const SOURCE = "/app/source.ts";

/** A map with these mappings from `/app/source.ts`. */
function mapWith(mappings: string): PlainSourceMap {
  return { version: 3, sources: [SOURCE], names: [], mappings };
}

/** Where `token`, which `code` has exactly once, comes from; everything counts from 1. */
function originOf(token: string, code: string, map: PlainSourceMap) {
  const before = (code.split(token, 1)[0] ?? "").split("\n");
  return new BundleMap(
    "/run/app.js",
    Buffer.from(code),
    JSON.stringify(map),
  ).locate({
    file: "/run/app.js",
    line: before.length,
    column: (before.at(-1)?.length ?? 0) + 1,
  });
}

/** One step: `source` compiled by esbuild under a banner, which moves every line. */
async function step(
  source: string,
  options: { readonly banner: string; readonly minify?: boolean },
) {
  const { code, map } = await transform(source, {
    ...options,
    loader: "ts",
    sourcemap: "external",
    sourcefile: SOURCE,
  });
  const parsed: PlainSourceMap = JSON.parse(map);
  return { code, map: parsed };
}

test("a position after two steps is the one before the first", async () => {
  // Far right, far down and back up: numbers of one digit and of several, and negative ones.
  const source = `${"\n".repeat(700)}${" ".repeat(900)}first();
interface Gone { readonly field: string }
  second(); ${" ".repeat(40)}third();
function fourth() { fifth(); }
`;
  const one = await step(source, { banner: "// One.\n// Line." });
  const two = await step(one.code, { banner: "// Two.", minify: true });
  // The second step alone leads into the middle, which no file on disk holds.
  expect(originOf("first(", two.code, two.map)?.line).toBe(3);
  const composed = composeMaps(two.map, one.map);
  expect(composed.sources).toEqual(one.map.sources);
  expect(composed.sourcesContent).toEqual([source]);
  const lines = source.split("\n");
  for (const token of ["first(", "second(", "third(", "fourth(", "fifth("]) {
    const line = lines.findIndex((text) => text.includes(token));
    expect([token, originOf(token, two.code, composed)]).toEqual([
      token,
      {
        file: SOURCE,
        line: line + 1,
        column: (lines[line]?.indexOf(token) ?? 0) + 1,
      },
    ]);
  }
});

test("a position takes the nearest mapping before it, and only of its own line", () => {
  // The middle's first line maps from columns 0 and 4, its second from column 2 only.
  const inner = mapWith("AAAA,IAAU;EACV");
  const FIRST = { file: SOURCE, line: 1, column: 1 };
  const SECOND = { file: SOURCE, line: 1, column: 11 };
  const THIRD = { file: SOURCE, line: 2, column: 1 };
  // Code of one character that comes from this line and column of the middle, from 0.
  for (const [outer, line, column, origin] of [
    ["AAAA", 0, 0, FIRST],
    ["AAAG", 0, 3, FIRST],
    ["AAAI", 0, 4, SECOND],
    ["AAAO", 0, 7, SECOND],
    ["AACC", 1, 1, null],
    ["AACE", 1, 2, THIRD],
    ["AACG", 1, 3, THIRD],
    ["AAEA", 2, 0, null],
  ] as const) {
    const composed = composeMaps(mapWith(outer), inner);
    expect([line, column, originOf("x", "x", composed)]).toEqual([
      line,
      column,
      origin,
    ]);
  }
});

test("code of no source ends the code before it", () => {
  // From column 4 on the outer map names no source. Column 8 leads to a part of the middle
  // that has none, and column 12 back to the middle's start.
  const composed = composeMaps(mapWith("AAAA,I,IAAI,IAAJ"), mapWith("AAAA,E"));
  const START = { file: SOURCE, line: 1, column: 1 };
  expect(
    [..."abcdefghijklm"].map((token) =>
      originOf(token, "abcdefghijklm", composed),
    ),
  ).toEqual([...Array(4).fill(START), ...Array(8).fill(null), START]);
});

test("a middle made of several sources keeps them apart", () => {
  const inner: PlainSourceMap = {
    version: 3,
    sources: ["/app/one.ts", "/app/two.ts"],
    sourcesContent: ["one", null],
    names: ["unused"],
    // The first segment has a name, which the composed map drops.
    mappings: "AAAAA;ACAA",
  };
  const composed = composeMaps(mapWith("AACA;AADA"), inner);
  expect(composed).toEqual({
    version: 3,
    sources: ["/app/one.ts", "/app/two.ts"],
    sourcesContent: ["one", null],
    names: [],
    mappings: "ACAA;ADAA",
  });
  expect(originOf("a", "a\nb", composed)?.file).toBe("/app/two.ts");
  expect(originOf("b", "a\nb", composed)?.file).toBe("/app/one.ts");
});

test("empty maps compose to an empty map", () => {
  expect(composeMaps(mapWith(""), mapWith("AAAA")).mappings).toBe("");
  expect(composeMaps(mapWith(";;AAAA"), mapWith("")).mappings).toBe(";;");
});

test.each(["A?", "AA", "AAA", "g", ",", "AAAA,,AAAA", "gggggggggB"])(
  "the mappings %j are refused",
  (mappings) => {
    expect(() => composeMaps(mapWith(mappings), mapWith("AAAA"))).toThrow(
      "a source map holds the invalid mapping",
    );
    expect(() => composeMaps(mapWith("AAAA"), mapWith(mappings))).toThrow(
      "a source map holds the invalid mapping",
    );
  },
);
