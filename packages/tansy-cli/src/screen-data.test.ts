import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import type { Excerpt } from "./excerpt.js";
import type { MappedError, MappedFrame } from "./mapped-error.js";
import { SCREEN_LIMITS, screenData } from "./screen-data.js";

const tree = readFileSync(
  new URL("../../../crates/tansy-core/src/tree.rs", import.meta.url),
  "utf8",
);

/** A limit of the renderer's, as Rust declares it. */
function limit(name: string): number {
  const value = new RegExp(`pub const ${name}: usize = ([0-9_]+);`).exec(tree);
  return Number(value?.[1]?.replaceAll("_", ""));
}

const location = { file: "src/app.tsx", line: 2, column: 3 };
const frame = (name: string, more: Partial<MappedFrame> = {}): MappedFrame => ({
  name,
  location,
  note: null,
  framework: false,
  ...more,
});
const error = (more: Partial<MappedError> = {}): MappedError => ({
  kind: "exception",
  title: "Uncaught exception",
  message: "TypeError: row 2",
  frames: [],
  excerpt: null,
  componentStack: [],
  truncated: false,
  ...more,
});
const excerpt = (more: Partial<Excerpt> = {}): Excerpt => ({
  location,
  firstLine: 1,
  lines: ["first", "\tthrow x", ""],
  caret: 1,
  ...more,
});
/** The data of one error. */
function problem(more: Partial<MappedError>) {
  const data = screenData([error(more)]);
  expect(data.omitted).toBe(0);
  const [only] = data.problems;
  if (only === undefined) throw new Error("no problem");
  return only;
}

describe("what the screen is told", () => {
  test("is the error, its source and its stacks", () => {
    expect(
      problem({
        excerpt: excerpt(),
        frames: [
          frame("Row"),
          frame("renderWithHooks", { framework: true }),
          frame("commit", { framework: true }),
          frame("App"),
        ],
        componentStack: [frame("Row"), frame("View", { location: null })],
      }),
    ).toEqual({
      title: "Uncaught exception",
      message: "TypeError: row 2",
      excerpt: {
        place: "src/app.tsx:2:3",
        lines: [
          { number: "1", text: "first", mark: null },
          {
            number: "2",
            text: "    throw x",
            mark: { before: "    ", marked: "throw" },
          },
          { number: "3", text: "", mark: null },
        ],
      },
      stack: {
        frames: "at Row (src/app.tsx:2:3)\nat App (src/app.tsx:2:3)",
        more: "… 2 framework frames",
      },
      componentStack: {
        frames: "at Row (src/app.tsx:2:3)\nat View",
        more: null,
      },
      note: null,
    });
  });

  test("repeats no place the excerpt names", () => {
    const frames = [frame("", { name: null })];
    expect(problem({ excerpt: excerpt(), frames }).stack).toBeNull();
    expect(problem({ frames }).stack).not.toBeNull();
    const elsewhere = [frame("", { name: null, location: { ...location } })];
    for (const more of [elsewhere, [...frames, frame("App")]])
      expect(
        problem({ excerpt: excerpt(), frames: more }).stack,
      ).not.toBeNull();
    expect(problem({}).stack).toBeNull();
    expect(problem({}).componentStack).toBeNull();
  });

  test("is the whole lines of the source, with what is marked", () => {
    const lines = problem({
      excerpt: excerpt({
        lines: ["\tif (a)", "\t\tcall(\t\u{1F600}, thing)", "\t}"],
        caret: 12,
      }),
    }).excerpt?.lines;
    expect(lines).toEqual([
      { number: "1", text: "    if (a)", mark: null },
      {
        number: "2",
        text: "        call(    😀, thing)",
        mark: { before: "        call(    😀, ", marked: "thing" },
      },
      { number: "3", text: "    }", mark: null },
    ]);
  });

  test("is the part around a place that is further away than a line may be long", () => {
    const { line } = SCREEN_LIMITS;
    const at = (source: string, caret: number) =>
      problem({
        excerpt: excerpt({ lines: ["first", source], caret }),
      }).excerpt?.lines[1];
    const far = at(`${"x".repeat(line)}; ${"y".repeat(line)}`, line);
    expect(far).toEqual({
      number: "2",
      text: `…${"x".repeat(line / 2)}; ${"y".repeat(line / 2 - 3)}…`,
      mark: { before: `…${"x".repeat(line / 2)}`, marked: ";" },
    });
    // The last that is whole, and the first that is not.
    const name = (length: number) => at(`${" ".repeat(length)}name`, length);
    expect(name(line - 4)).toMatchObject({
      text: `${" ".repeat(line - 4)}name`,
      mark: { before: " ".repeat(line - 4), marked: "name" },
    });
    expect(name(line - 3)).toMatchObject({
      text: `…${" ".repeat(line / 2)}name`,
      mark: { before: `…${" ".repeat(line / 2)}`, marked: "name" },
    });
    // Tabs count as what they are drawn as.
    expect(at(`${"\t".repeat(159)}name`, 159)?.mark).toEqual({
      before: `…${" ".repeat(line / 2)}`,
      marked: "name",
    });
    const long = at(`${"x".repeat(200)} ${"y".repeat(line)}`, 201);
    expect(long).toEqual({
      number: "2",
      text: `${"x".repeat(200)} ${"y".repeat(line - 201)}…`,
      mark: {
        before: `${"x".repeat(200)} `,
        marked: `${"y".repeat(line - 201)}…`,
      },
    });
    expect(at("😀".repeat(line), line + 1)?.mark?.before.isWellFormed()).toBe(
      true,
    );
  });

  test("marks a place that is inside a character from the next one", () => {
    const { lines } =
      problem({ excerpt: excerpt({ lines: ["", "a😀b"], caret: 2 }) })
        .excerpt ?? {};
    expect(lines?.[1]).toEqual({
      number: "2",
      text: "a😀b",
      mark: { before: "a😀", marked: "b" },
    });
  });

  test("says when the runner cut a text", () => {
    expect(problem({ truncated: true }).note).toBe("… (cut by the runner)");
  });
});

describe("limits", () => {
  test("a long message and long lines are cut", () => {
    const long = problem({
      title: "t".repeat(1000),
      message: "m".repeat(1 << 20),
      truncated: true,
      excerpt: excerpt({ lines: ["l".repeat(1000), "x".repeat(1000)] }),
      frames: [frame("f".repeat(1000))],
    });
    expect(long.title).toBe(`${"t".repeat(SCREEN_LIMITS.line)}…`);
    expect(long.message).toBe(`${"m".repeat(SCREEN_LIMITS.message)}…`);
    expect(long.note).toBe("The terminal shows more of it.");
    expect(long.excerpt?.lines[0]?.text).toBe(
      `${"l".repeat(SCREEN_LIMITS.line)}…`,
    );
    const cutLine = `${"x".repeat(SCREEN_LIMITS.line)}…`;
    expect(long.excerpt?.lines[1]).toEqual({
      number: "2",
      text: cutLine,
      mark: { before: "x", marked: "x" },
    });
    const name = problem({
      excerpt: excerpt({ lines: ["", "x".repeat(1000)], caret: 0 }),
    });
    expect(name.excerpt?.lines[1]?.mark).toEqual({
      before: "",
      marked: cutLine,
    });
    expect(long.stack?.frames).toBe(
      `at ${"f".repeat(SCREEN_LIMITS.line - 3)}…`,
    );
  });

  test("texts of exactly the limit are whole", () => {
    const exact = problem({
      title: "t".repeat(SCREEN_LIMITS.line),
      message: "m".repeat(SCREEN_LIMITS.message),
    });
    expect(exact.title).toBe("t".repeat(SCREEN_LIMITS.line));
    expect(exact.message).toBe("m".repeat(SCREEN_LIMITS.message));
    expect(exact.note).toBeNull();
  });

  test("a text is never cut inside a character", () => {
    const { line } = SCREEN_LIMITS;
    const title = (text: string) => problem({ title: text }).title;
    expect(title(`${"t".repeat(line - 1)}😀!`)).toBe(
      `${"t".repeat(line - 1)}…`,
    );
    expect(title(`${"t".repeat(line - 2)}😀!`)).toBe(
      `${"t".repeat(line - 2)}😀…`,
    );
  });

  test("long stacks are cut, and what is left out is counted", () => {
    const many = (count: number) =>
      Array.from({ length: count }, (_, index) => frame(`f${index}`));
    const { frames } = SCREEN_LIMITS;
    const stackOf = (list: readonly MappedFrame[]) =>
      problem({ frames: list, componentStack: list });
    const whole = stackOf(many(frames));
    expect(whole.stack?.frames.split("\n")).toHaveLength(frames);
    expect(whole.stack?.more).toBeNull();
    expect(stackOf(many(frames + 1)).stack?.more).toBe("… 1 more frame");
    const long = stackOf([
      ...many(10_000),
      frame("react", { framework: true }),
    ]);
    expect(long.stack).toEqual({
      frames: expect.stringMatching(/\(src\/app\.tsx:2:3\)$/),
      more: `… ${10_000 - frames} more frames\n… 1 framework frame`,
    });
    expect(long.stack?.frames.split("\n")).toHaveLength(frames);
    expect(long.componentStack).toEqual(long.stack);
  });

  test("the problems and source lines shown are limited", () => {
    const { problems, sourceLines } = SCREEN_LIMITS;
    const data = screenData(
      Array.from({ length: problems + 3 }, (_, index) =>
        error({ message: `${index}` }),
      ),
    );
    expect(data.omitted).toBe(3);
    expect(data.problems.map(({ message }) => message)).toEqual(
      Array.from({ length: problems }, (_, index) => `${index}`),
    );
    const lines = Array.from({ length: 1000 }, () => "line");
    expect(
      problem({ excerpt: excerpt({ lines }) }).excerpt?.lines,
    ).toHaveLength(sourceLines);
  });

  test("all of them at once are far from what native refuses", () => {
    // Three bytes for one UTF-16 unit, which nothing exceeds.
    const wide = "\uFFFD".repeat(20_000);
    const list = Array.from({ length: 10_000 }, () => frame(wide));
    const data = screenData(
      Array.from({ length: 100 }, () =>
        error({
          title: wide,
          message: wide,
          excerpt: excerpt({
            location: { ...location, file: wide },
            lines: Array.from({ length: 100 }, () => wide),
            caret: wide.length,
          }),
          frames: list,
          componentStack: list,
        }),
      ),
    );
    const texts: string[] = [];
    JSON.stringify(data, (_, value) => {
      if (typeof value === "string") texts.push(value);
      return value;
    });
    const bytes = texts.map((text) => Buffer.byteLength(text));
    expect(Math.max(...bytes)).toBeLessThan(limit("MAX_TEXT_BYTES") / 6);
    expect(bytes.reduce((sum, length) => sum + length)).toBeLessThan(
      limit("MAX_BATCH_TEXT_BYTES") / 4,
    );
  });
});

describe("hostile text", () => {
  const hostile = "a\0b\u001b[31m\u009bc\ud800d\udc00e\u007f";
  const harmless = "a\uFFFDb\uFFFD[31m\uFFFDc\uFFFDd\uFFFDe\uFFFD";

  test("is replaced in every text", () => {
    const shown = problem({
      title: hostile,
      message: hostile,
      excerpt: excerpt({
        location: { ...location, file: hostile },
        lines: [hostile, hostile],
        caret: 3,
      }),
      frames: [frame(hostile)],
      componentStack: [frame(hostile, { location: null })],
    });
    expect(shown).toEqual({
      title: harmless,
      message: harmless,
      excerpt: {
        place: `${harmless}:2:3`,
        lines: [
          { number: "1", text: harmless, mark: null },
          {
            number: "2",
            text: harmless,
            mark: { before: "a\uFFFDb", marked: "\uFFFD" },
          },
        ],
      },
      stack: { frames: `at ${harmless} (src/app.tsx:2:3)`, more: null },
      componentStack: { frames: `at ${harmless}`, more: null },
      note: null,
    });
  });

  test("every line separator is a newline in a message and a blank elsewhere", () => {
    const separated = "1\n2\r\n3\r4\u20285\u20296\t7";
    const shown = problem({ title: separated, message: `${separated}\n\n` });
    expect(shown.message).toBe("1\n2\n3\n4\n5\n6    7");
    expect(shown.title).toBe("1 2 3 4 5 6    7");
  });

  test("what people write stays", () => {
    const text = "Ünïcode 日本語 👨‍👩‍👧 \u200F עברית";
    expect(problem({ message: text }).message).toBe(text);
  });
});
