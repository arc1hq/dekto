import { describe, expect, test } from "vitest";
import { excerptOf, markedAt } from "./excerpt.js";

const at = (line: number, column = 1) => ({ file: "a.ts", line, column });

test("is the line with one line either side", () => {
  expect(excerptOf("one\ntwo\nthree\nfour\n", at(3, 4))).toEqual({
    location: at(3, 4),
    firstLine: 2,
    lines: ["two", "three", "four"],
    caret: 3,
  });
});

test("ends where the file does", () => {
  const text = "one\r\ntwo\r\n";
  expect(excerptOf(text, at(1))).toMatchObject({
    firstLine: 1,
    lines: ["one", "two"],
  });
  expect(excerptOf(text, at(2))).toMatchObject({
    firstLine: 1,
    lines: ["one", "two"],
  });
  expect(excerptOf(text, at(3))).toBeNull();
  expect(excerptOf("", at(1))).toMatchObject({ lines: [""] });
  expect(excerptOf("\n", at(2))).toBeNull();
});

test("cuts long lines around the place", () => {
  const text = `${"a".repeat(500)}X${"b".repeat(500)}\n${"c".repeat(1000)}`;
  const excerpt = excerptOf(text, at(1, 501));
  expect(excerpt?.caret).toBe(81);
  expect(excerpt?.lines).toEqual([
    `…${"a".repeat(80)}X${"b".repeat(79)}…`,
    `…${"c".repeat(160)}…`,
  ]);
  expect(excerptOf(text, at(1, 10))).toMatchObject({
    caret: 9,
    lines: [`${"a".repeat(160)}…`, `${"c".repeat(160)}…`],
  });
});

test("says only where something was cut", () => {
  const ends = (length: number, column: number) =>
    excerptOf(`${"a".repeat(length)}X\nshort\n`, at(1, column))?.lines;
  expect(ends(159, 160)).toEqual([`${"a".repeat(159)}X`, "short"]);
  expect(ends(160, 160)).toEqual([`${"a".repeat(160)}…`, "short"]);
  expect(ends(160, 161)).toEqual([`…${"a".repeat(80)}X`, "…"]);
  expect(ends(239, 161)).toEqual([`…${"a".repeat(159)}X`, "…"]);
  expect(ends(240, 161)).toEqual([`…${"a".repeat(160)}…`, "…"]);
});

test("a blank line stays blank", () => {
  const text = `\n${"a".repeat(300)}\n${" ".repeat(300)}`;
  expect(excerptOf(text, at(2, 201))?.lines).toEqual([
    "",
    `…${"a".repeat(160)}…`,
    " ".repeat(160),
  ]);
  expect(excerptOf(text, at(2, 1))?.lines[2]).toBe(" ".repeat(160));
  // Also if it is the one with the place.
  expect(excerptOf(text, at(3, 201))).toMatchObject({
    caret: 80,
    lines: [expect.any(String), " ".repeat(160)],
  });
});

test("is never cut inside a character", () => {
  for (const before of ["", "x"]) {
    const text = `${before}${"😀".repeat(300)}`;
    for (const column of [1, 401]) {
      const excerpt = excerptOf(text, at(1, column + before.length));
      const [line = ""] = excerpt?.lines ?? [];
      const cut = `${column === 1 ? before : "…"}${"😀".repeat(80)}…`;
      expect(line).toBe(cut);
      expect(line.slice(excerpt?.caret)).toMatch(/^(😀)+…$/u);
    }
  }
});

test("a place after the end of its line is as far after the end", () => {
  expect(excerptOf("short", at(1, 9))).toMatchObject({
    lines: ["short"],
    caret: 8,
  });
  expect(excerptOf("short", at(1, 400))).toMatchObject({
    lines: ["…"],
    caret: 395,
  });
});

describe("what is marked", () => {
  test.each([
    ["const «total = 1;", "total"],
    ["«list[7]", "list"],
    ["$a._b «$_1\u00E9\u200Cx.y", "$_1\u00E9\u200Cx"],
    ["this.«#secret = 1", "#secret"],
    ["this.#«secret = 1", "secret"],
    ["новая «переменная;", "переменная"],
    ["0«;", ";"],
    ["f(«12)", "1"],
    ["x «👨‍👩‍👧 y", "👨‍👩‍👧"],
    ["«é", "é"],
    ["a «# b", "#"],
    ["a« b", " "],
    ["li«st[7]", "s"],
    ["$«ab", "a"],
    ["«_a.b", "_a"],
    ["«a$b-c", "a$b"],
    ["end«", ""],
    ["«", ""],
  ])("in %j is %j", (source, marked) => {
    const line = source.replace("«", "");
    expect(markedAt(line, source.indexOf("«"))).toBe(marked);
  });
});
