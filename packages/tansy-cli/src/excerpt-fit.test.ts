import { describe, expect, test } from "vitest";
import type { ScreenSourceLine } from "./error-screen/data.js";
import {
  fitExcerpt,
  sourceWidth,
  widthOf,
} from "./error-screen/excerpt-fit.js";
import { excerptOf } from "./excerpt.js";
import type { MappedError } from "./mapped-error.js";
import { screenData } from "./screen-data.js";

/**
 * How far each character from U+0020 to U+007E moves the next at most, kerning included, in
 * the system font at 12 points: measured with CoreText on macOS 26.5, rounded up.
 */
const ASCII_ADVANCES = `
  3.38 3.74 5.74 7.56 7.56 11.11 8.54 3.57 4.94 4.59 5.67 7.56 4.04 5.67 4.04 3.84
  7.92 5.57 7.25 7.70 7.73 7.60 7.82 7.07 7.84 8.00 3.63 3.63 7.56 7.56 7.56 6.16
  11.02 8.09 7.89 8.77 8.72 7.39 6.99 8.96 9.15 3.45 6.70 7.91 6.82 10.73 9.15 9.26
  7.92 9.26 8.14 7.65 7.84 9.09 8.33 11.85 8.27 8.04 7.94 4.94 4.13 4.59 7.56 7.94
  6.00 6.63 7.38 6.95 7.38 6.86 4.52 7.67 7.07 2.97 2.96 6.52 3.04 10.45 7.01 7.09
  7.33 7.67 4.93 6.29 4.36 7.18 6.51 9.30 6.53 6.52 6.47 4.94 3.11 4.59 7.56`;

/** The same for some others, up to the widest anybody is likely to write. */
const ADVANCES = new Map([
  ...ASCII_ADVANCES.trim()
    .split(/\s+/)
    .map((advance, index): [string, number] => [
      String.fromCharCode(0x20 + index),
      Number(advance),
    ]),
  ["é", 6.86],
  ["…", 9.66],
  ["—", 10.49],
  ["日", 11.92],
  ["Ж", 12.25],
  ["\uFFFD", 12.41],
  ["Œ", 13.63],
  ["Ǆ", 16.66],
  ["😀", 17],
]);

/** How wide `text` is drawn. */
function drawnWidth(text: string): number {
  return Array.from(text).reduce((sum, character) => {
    const advance = ADVANCES.get(character);
    if (advance === undefined) throw new Error(`no width of ${character}`);
    return sum + advance;
  }, 0);
}

/**
 * An excerpt of `sources`, whose place is the `«` in the first of them, with the numbers from
 * 11 on; `marked` is what is marked after it.
 */
function excerpt(
  sources: readonly string[],
  marked: string,
): ScreenSourceLine[] {
  return sources.map((source, index) => {
    const place = source.indexOf("«");
    const text = source.replace("«", "");
    const before = text.slice(0, place);
    expect(text.slice(place).startsWith(marked) || place === -1).toBe(true);
    return {
      number: `${11 + index}`,
      text,
      mark: place === -1 ? null : { before, marked },
    };
  });
}

/** What is shown of `«marked` in `source` and of the lines around it, in a window. */
function fit(
  source: string,
  windowWidth: number,
  { marked = "", others = [] as readonly string[] } = {},
) {
  const [placed, ...rest] = fitExcerpt(
    excerpt([source, ...others], marked),
    windowWidth,
  );
  if (!placed?.mark) throw new Error("no mark");
  const { before } = placed.mark;
  expect(placed.mark.marked).toBe(marked);
  expect(placed.text.startsWith(before + marked)).toBe(true);
  return {
    before,
    after: placed.text.slice(before.length + marked.length),
    others: rest.map(({ text }) => text),
  };
}

/** The window that leaves `width` points of a source line in view. */
const windowFor = (width: number) => width - sourceWidth(0, 2);

const WINDOWS = [0, 60, 200, 320, 400, 640, 1000, 1800];

describe("the width that is assumed", () => {
  test("is what the window leaves beside the numbers", () => {
    expect(sourceWidth(400, 2)).toBe(400 - 2 * 16 - 2 * 10 - 2 * 8.5 - 10);
    expect(sourceWidth(400, 5)).toBe(sourceWidth(400, 2) - 3 * 8.5);
    expect(sourceWidth(1000, 2)).toBe(sourceWidth(400, 2) + 600);
  });

  test("of every character is at least what it is drawn with", () => {
    expect(ADVANCES.size).toBe(95 + 9);
    for (const [character, advance] of ADVANCES)
      expect([character, widthOf(character) >= advance]).toEqual([
        character,
        true,
      ]);
  });

  test("of code is not much more than what it is drawn with", () => {
    const code =
      "const total = orders.reduce((sum, order) => sum + order.lines.length, 0);";
    expect(widthOf(code) / drawnWidth(code)).toBeLessThan(1.3);
  });
});

describe("the place is in view in a window of", () => {
  test.each(WINDOWS.filter((width) => width >= 320))("%d points", (window) => {
    const width = sourceWidth(window, 2);
    const problems: string[] = [];
    for (const character of ADVANCES.keys())
      for (const length of [0, 1, 20, 40, 79, 80, 159, 250, 480])
        for (const name of ["name", "W", "M".repeat(20), "", "😀"])
          for (const after of ["", " ;", ` ${"W".repeat(80)}`]) {
            const source = `${character.repeat(length)} «${name}${after}`;
            const { before } = fit(source, window, { marked: name });
            if (drawnWidth(before + name) > width) problems.push(source);
          }
    expect(problems).toEqual([]);
  });

  test.each(WINDOWS)("%d points, or nothing is left before it", (window) => {
    const source = `${"a".repeat(300)} «name`;
    const { before } = fit(source, window, { marked: "name" });
    const width = sourceWidth(window, 2) - widthOf("name");
    expect(before === "…" || widthOf(before) <= width).toBe(true);
    if (window === 0 || window === 60) expect(before).toBe("…");
  });

  test("any size, with a mark of its own at the end of the line", () => {
    const source = `${"m".repeat(10)}«`;
    expect(fit(source, windowFor(124))).toMatchObject({
      before: "m".repeat(10),
    });
    expect(fit(source, windowFor(123)).before).toMatch(/^…m+$/);
  });

  test("any size, beside the longest of the numbers", () => {
    const at = (firstLine: number) => {
      const lines = excerpt([`${"W".repeat(25)}«;`, "x"], ";").map(
        (line, index) => ({ ...line, number: `${firstLine + index}` }),
      );
      return fitExcerpt(lines, 400)[0]?.text;
    };
    expect(at(998)).toBe(`${"W".repeat(25)};`);
    expect(at(999)).toMatch(/^…W+;$/);
  });

  test("any size, with the start of a name that is wider than the window", () => {
    const marked = "W".repeat(100);
    expect(fit(`${" ".repeat(9)}call(«${marked})`, 400, { marked })).toEqual({
      before: "…",
      after: ")",
      others: [],
    });
  });
});

describe("nothing is cut", () => {
  test("if the place is in view, whatever follows it", () => {
    const before = `    ${"x".repeat(30)} `;
    const others = [`    ${"y".repeat(200)}`, ""];
    const after = " ".repeat(200);
    const fits = 5 * 5 + 30 * 8 + 12;
    const at = (width: number) =>
      fit(`${before}«W${after}`, windowFor(width), { marked: "W", others });
    expect(at(fits)).toEqual({ before, after, others });
    expect(at(fits - 1).before).toBe(before.slice(4));
  });

  test("in an excerpt without a place", () => {
    const lines = excerpt(["W".repeat(200), " x"], "");
    for (const window of WINDOWS) expect(fitExcerpt(lines, window)).toBe(lines);
    expect(fitExcerpt([], 400)).toEqual([]);
  });

  /** What was on the screen in the check of 25 November 2026. */
  const seen = {
    syntax: [
      "function App() {",
      "  const total = orders.reduce((sum, order) => sum + order.lines.length, 0«;",
      "  return <Text>{total}</Text>;",
    ],
    render: [
      "function Total({ order }: { order: Order | undefined }) {",
      '  const label = "Will this illicit WIMWAM fit?"; const sum = «order.lines.reduce((all, line) => all + line.amount, 0);',
      `  return <Text>{\`\${label} \${sum}\`}</Text>;`,
    ],
  };

  const seenIn = (name: keyof typeof seen, window: number) => {
    const sources = seen[name];
    const line = sources.findIndex((source) => source.includes("«"));
    const location = {
      file: "src/index.tsx",
      line: 12,
      column: (sources[line] ?? "").indexOf("«") + 1,
    };
    const text = sources.map((source) => source.replace("«", ""));
    const error: MappedError = {
      kind: "build",
      title: "",
      message: "",
      frames: [],
      excerpt: excerptOf(`${"\n".repeat(10)}${text.join("\n")}`, location),
      componentStack: [],
      truncated: false,
    };
    const lines = screenData([error]).problems[0]?.excerpt?.lines ?? [];
    return {
      text,
      shown: fitExcerpt(lines, window).map((each) => each.text),
    };
  };

  test.each(["syntax", "render"] as const)(
    "of the %s error that fits in 640 points",
    (name) => {
      const { text, shown } = seenIn(name, 640);
      expect(shown).toEqual(text);
    },
  );

  test("but the start of the place's line in 400 points", () => {
    expect(seenIn("syntax", 400).shown).toEqual([
      "function App() {",
      "…((sum, order) => sum + order.lines.length, 0;",
      "  return <Text>{total}</Text>;",
    ]);
    expect(seenIn("render", 400).shown).toEqual([
      "function Total({ order }: { order: Order | undefined }) {",
      '… fit?"; const sum = order.lines.reduce((all, line) => all + line.amount, 0);',
      `  return <Text>{\`\${label} \${sum}\`}</Text>;`,
    ]);
  });
});

describe("the indentation the lines have in common", () => {
  const others = [`${" ".repeat(60)}}`, "", "   "];

  test("is removed if that is enough", () => {
    const source = `${" ".repeat(62)}return «x;`;
    expect(fit(source, 400, { marked: "x", others })).toEqual({
      before: "  return ",
      after: ";",
      others: ["}", "", ""],
    });
  });

  test("is enough if the place just fits without it", () => {
    const source = `${" ".repeat(60)}${"m".repeat(10)}«`;
    const at = (width: number) =>
      fit(source, windowFor(width), { others }).before;
    expect(at(124)).toBe("m".repeat(10));
    expect(at(123)).toMatch(/^…m+$/);
  });

  test("stays if the place is in view with it", () => {
    const source = `${" ".repeat(62)}return «x;`;
    const { before, others: shown } = fit(source, 640, {
      marked: "x",
      others,
    });
    expect(before).toBe(`${" ".repeat(62)}return `);
    expect(shown).toEqual(others);
  });

  test("is all the other lines lose if that is not enough", () => {
    const source = `${" ".repeat(60)}${"x".repeat(60)} «y`;
    const long = `${" ".repeat(62)}${"z".repeat(200)}`;
    const {
      before,
      after,
      others: shown,
    } = fit(source, 400, {
      marked: "y",
      others: [...others, long],
    });
    expect(before).toMatch(/^…x+ $/);
    expect(after).toBe("");
    expect(shown).toEqual(["}", "", "", long.slice(60)]);
  });

  test("ends at a place inside it", () => {
    const source = `${" ".repeat(80)}«${" ".repeat(20)}x`;
    expect(
      fit(source, 400, { marked: " ", others: [`${" ".repeat(90)}y`] }),
    ).toEqual({
      before: "",
      after: `${" ".repeat(19)}x`,
      others: [`${" ".repeat(10)}y`],
    });
  });
});

describe("the start of the place's line", () => {
  test("is cut so that as much as fits is before the place, up to half if more follows", () => {
    // Beside the sign, which counts as an emoji.
    const before = (after: string) =>
      fit(`${"a".repeat(100)}«${after}`, windowFor(200)).before;
    const sign = (length: number) => `…${"a".repeat(Math.floor(length / 8))}`;
    expect(before(" b".repeat(100))).toBe(sign(100 - 17));
    expect(before("; c")).toBe(sign(200 - 18 - 17));
    expect(before("")).toBe(sign(200 - 4 - 17));
    // Exactly, and by the characters next to the place.
    const { before: mixed } = fit(
      `${"W".repeat(50)}${"l".repeat(9)}«`,
      windowFor(90),
    );
    expect(90 - 4 - 17).toBe(2 * 12 + 9 * 5);
    expect(mixed).toBe(`…WW${"l".repeat(9)}`);
  });

  test("is cut once, and none of the other lines is", () => {
    const others = ["0123456789".repeat(20), "short", "", " ".repeat(99)];
    const source = `${"a".repeat(100)}«${" b".repeat(100)}`;
    const { after, others: shown } = fit(source, 400, { others });
    expect(after).toBe(" b".repeat(100));
    expect(shown).toEqual(others);
    const cutBefore = `…${"a".repeat(100)}«`;
    expect(fit(cutBefore, 400).before).toMatch(/^…a+$/);
  });

  test("is never cut inside a character", () => {
    const source = `${"x".repeat(40)}${"😀".repeat(40)}«;`;
    const { before } = fit(source, 374.5, { marked: ";" });
    expect(sourceWidth(374.5, 2)).toBe(295.5);
    expect(before).toBe(`…${"😀".repeat(16)}`);
  });
});
