import { expect, test } from "vitest";
import { excerptOf } from "./excerpt.js";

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
  expect(excerpt?.caret).toBe(80);
  expect(excerpt?.lines[0]).toBe(`${"a".repeat(80)}X${"b".repeat(79)}`);
  expect(excerpt?.lines[1]).toBe("c".repeat(160));
  expect(excerptOf(text, at(1, 10))).toMatchObject({
    caret: 9,
    lines: ["a".repeat(160), "c".repeat(160)],
  });
});
