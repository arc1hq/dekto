import { expect, test } from "vitest";
import {
  type OutputStream,
  printable,
  printableLine,
  styleFor,
  usesColor,
} from "./terminal.js";

const terminal: OutputStream = { isTTY: true, hasColors: () => true };

test("colours need a terminal on stdout, one for the stream and no NO_COLOR", () => {
  expect(usesColor(terminal, terminal, {})).toBe(true);
  expect(usesColor(terminal, {}, {})).toBe(false);
  expect(usesColor({}, terminal, {})).toBe(false);
  const file = { isTTY: false, hasColors: () => true };
  expect(usesColor(file, terminal, {})).toBe(false);
  expect(usesColor(terminal, file, {})).toBe(false);
  const colorless = { isTTY: true, hasColors: () => false };
  expect(usesColor(colorless, terminal, {})).toBe(false);
  for (const NO_COLOR of ["", "0", "1"])
    expect(usesColor(terminal, terminal, { NO_COLOR })).toBe(false);
});

test("a style adds attributes or nothing", () => {
  expect(styleFor(true).bold("x")).toBe("\u001b[1mx\u001b[22m");
  const plain = styleFor(false);
  for (const style of [plain.bold, plain.dim, plain.red, plain.yellow])
    expect(style("x")).toBe("x");
});

test("printable keeps every character but controls", () => {
  const kept = "tab\t, newline\n, é, 日本, 😀, ​,  , �";
  expect(printable(kept)).toBe(kept);
  const controls = Array.from({ length: 0xa0 }, (_, code) =>
    String.fromCharCode(code),
  ).filter((character) => !(character >= " " && character <= "~"));
  expect(controls).toHaveLength(65);
  expect(printable(`<${controls.join("")}>`)).toBe("<\t\n>");
  expect(printable("\u001b]0;title\u0007\u009b2J\r")).toBe("]0;title2J");
});

test("printableLine is one line", () => {
  expect(printableLine("a\nb\tc\u001b")).toBe("a b c");
});
