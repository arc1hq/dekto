import { stripVTControlCharacters } from "node:util";
import { describe, expect, test } from "vitest";
import {
  bundlePath,
  consoleTexts,
  failure,
  scripts,
  sources,
} from "./engine-stacks.test-helper.js";
import { formatError, formatLines } from "./error-text.js";
import { excerptOf } from "./excerpt.js";
import {
  buildFailure,
  COMPONENT_STACK_HEADING,
  type FailureLine,
  type MappedError,
  mapBuildMessage,
  mapFailure,
  mapText,
} from "./mapped-error.js";
import { styleFor } from "./terminal.js";

const context = { scripts, sources };
const plain = styleFor(false);
const print = (line: FailureLine) =>
  formatError(mapFailure(line, context), plain);

const base: MappedError = buildFailure("no");

describe("golden output", () => {
  test("a build error", () => {
    const error = mapBuildMessage(
      {
        id: "",
        pluginName: "",
        text: 'Unexpected ";"',
        location: {
          file: "src/a.ts",
          namespace: "file",
          line: 1,
          column: 23,
          length: 1,
          lineText: "const broken: number = ;",
          suggestion: "",
        },
        notes: [{ text: "Types are not checked", location: null }],
        detail: undefined,
      },
      "build",
      sources,
    );
    expect(formatError(error, plain)).toBe(`\
Build error: Unexpected ";"
Types are not checked

  src/a.ts:1:24
  > 1 | const broken: number = ;
      |                        ^`);
  });

  test("a build failure without a place", () => {
    expect(formatError(buildFailure("cannot write the bundle"), plain)).toBe(
      "Build error: cannot write the bundle",
    );
  });

  test("an exception", () => {
    expect(print(failure("native"))).toBe(`\
Uncaught exception: native

  src/odd (name)/fail.ts:2:19
    1 | export function fail(message: string): never {
  > 2 |   throw new Error(message);
      |                   ^
    3 | }

    at fail (src/odd (name)/fail.ts:2:19)
    at src/index.ts:13:31
    at map (native)
    at native (src/index.ts:13:21)
    … 2 framework frames`);
  });

  test("a rejection", () => {
    expect(print(failure("async"))).toBe(`\
Unhandled rejection: async

  src/odd (name)/fail.ts:2:19
    1 | export function fail(message: string): never {
  > 2 |   throw new Error(message);
      |                   ^
    3 | }

    at fail (src/odd (name)/fail.ts:2:19)
    at async (src/index.ts:19:5)`);
  });

  test("an exception without a stack", () => {
    expect(print(failure("a string"))).toBe("Uncaught exception: a string");
    expect(print({ ...failure("a string"), message: "" })).toBe(
      "Uncaught exception",
    );
  });

  test("a frame with no mapping", () => {
    expect(print(failure("no mapping"))).toBe(`\
Uncaught exception: no mapping

  src/module.cjs:1:11
  > 1 | throw new Error("no mapping");
      |           ^

    at src/module.cjs (src/module.cjs:1:11)
    at no mapping (src/index.ts:34:23)
    … 3 framework frames`);
  });

  test("a place far to the right, between lines that are cut", () => {
    const location = { file: "a.ts", line: 2, column: 301 };
    const text = [
      "short",
      `${"a".repeat(300)}X${"b".repeat(300)}`,
      "",
      "not shown",
    ].join("\n");
    const excerpt = excerptOf(text, location);
    expect(formatError({ ...base, excerpt }, plain)).toBe(`\
Build error: no

  a.ts:2:301
    1 | …
  > 2 | …${"a".repeat(80)}X${"b".repeat(79)}…
      |  ${" ".repeat(80)}^
    3 |`);
  });

  test("an uncaught React error cut by the runner", () => {
    const stack = `${failure("arrow").stack}${COMPONENT_STACK_HEADING}\n    at Row (${bundlePath}:29:7)\n    at View (<anonymous>)`;
    expect(print({ ...failure("arrow"), stack, truncated: true })).toBe(`\
Uncaught exception: arrow

  src/odd (name)/fail.ts:2:19
    1 | export function fail(message: string): never {
  > 2 |   throw new Error(message);
      |                   ^
    3 | }

    at fail (src/odd (name)/fail.ts:2:19)
    at arrow (src/index.ts:12:16)
    … 2 framework frames

  React component stack:
    at Row (src/index.ts:10:5)
    at View

  … (cut by the runner)`);
  });

  test.each([
    [
      "decode",
      "ops[3].kind.view.style.width: expected a finite number",
      "JavaScript stopped: the app sent an update Dekto cannot read: ops[3].kind.view.style.width: expected a finite number",
    ],
    [
      "version",
      "native expects 53, bundle uses 52",
      "JavaScript stopped: the bundle and the runner do not match: native expects 53, bundle uses 52",
    ],
    [
      "apply",
      "op 4: unknown node",
      "JavaScript stopped: the runner rejected an update: op 4: unknown node",
    ],
    [
      "engine",
      "could not create a context",
      "JavaScript stopped: the engine failed: could not create a context",
    ],
    [
      "out_of_memory",
      "limit 268435456 bytes",
      "JavaScript stopped: the JavaScript heap is full: limit 268435456 bytes",
    ],
  ] as const)("a stop by %s", (reason, detail, expected) => {
    expect(
      print({ type: "stopped", session: 1, reason, detail, truncated: false }),
    ).toBe(expected);
  });

  test("console text", () => {
    expect(
      consoleTexts.map((text) => formatLines(mapText(text, context), plain)),
    ).toEqual([
      `\
failed: Error: console error
    at console error (src/index.ts:42:55)
    … 2 framework frames
`,
      `\
{error: Error: console object
    at console object (src/index.ts:43:53)
    … 2 framework frames
}`,
    ]);
  });
});

describe("with colours", () => {
  const color = styleFor(true);

  test("the kind is bold, what is left out is dim", () => {
    const text = formatError(mapFailure(failure("async"), context), color);
    expect(text.split("\n")[0]).toBe(
      "\u001b[1m\u001b[31mUnhandled rejection\u001b[39m\u001b[22m: async",
    );
    expect(formatError(mapFailure(failure("arrow"), context), color)).toContain(
      "\u001b[2m    … 2 framework frames\u001b[22m",
    );
    expect(formatLines([{ text: "…", dimmed: true }], color)).toBe(
      "\u001b[2m…\u001b[22m",
    );
  });

  test("a warning is yellow", () => {
    expect(formatError({ ...base, kind: "warning" }, color)).toContain(
      "\u001b[33mBuild error",
    );
  });

  test("the text is the same without its attributes", () => {
    for (const line of [failure("native"), failure("no mapping")]) {
      const colored = formatError(mapFailure(line, context), color);
      expect(stripVTControlCharacters(colored)).toBe(print(line));
    }
  });
});

test("one framework frame is one frame", () => {
  const frame = { name: "f", location: null, note: null };
  expect(
    formatError(
      {
        ...base,
        frames: [
          { ...frame, framework: false },
          { ...frame, framework: true },
        ],
      },
      plain,
    ),
  ).toBe("Build error: no\n\n    at f\n    … 1 framework frame");
});

test("the caret is under its character, whatever stands before it", () => {
  const text = "\t日本é\u001b😀x";
  const formatted = formatError(
    {
      ...base,
      excerpt: {
        location: { file: "a.ts", line: 9, column: 1 },
        firstLine: 9,
        lines: [text, "10"],
        caret: text.indexOf("x"),
      },
    },
    plain,
  );
  expect(formatted.split("\n").slice(3)).toEqual([
    "  >  9 | \t日本é😀x",
    "       | \t       ^",
    "    10 | 10",
  ]);
});

test("nothing from outside can drive the terminal", () => {
  const evil = "\u001b]0;x\u0007\u009b2J\r";
  const location = { file: `${evil}\n.ts`, line: 1, column: 1 };
  const error: MappedError = {
    kind: "exception",
    title: "Uncaught exception",
    message: evil,
    frames: [
      { name: evil, location, note: null, framework: false },
      { name: null, location: null, note: evil, framework: false },
    ],
    excerpt: { location, firstLine: 1, lines: [evil], caret: 0 },
    componentStack: [{ name: evil, location, note: null, framework: false }],
    truncated: false,
  };
  const controls = /(?!\n)\p{Cc}/u;
  expect(formatError(error, plain)).not.toMatch(controls);
  expect(formatLines([{ text: evil, dimmed: true }], plain)).not.toMatch(
    controls,
  );
  // A name or a path stays on its line.
  expect(formatError(error, plain).split("\n")).toHaveLength(11);
});
