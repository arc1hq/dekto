import { expect, test } from "vitest";
import { boundedText, spokenText } from "./wire-text.js";

const utf8Bytes = (text: string) => new TextEncoder().encode(text).length;

test.each([
  ["short text", "Save", "Save"],
  ["exactly 4096 bytes", "a".repeat(4096), "a".repeat(4096)],
  ["one byte over", "a".repeat(4097), "a".repeat(4096)],
  // 2049 two-byte characters are 4098 bytes: the last one does not fit.
  ["two-byte characters", "é".repeat(2049), "é".repeat(2048)],
  // The emoji would occupy bytes 4095 to 4098; its pair is never split.
  ["a pair across the limit", `${"a".repeat(4094)}😀`, "a".repeat(4094)],
  ["a pair just inside", `${"a".repeat(4092)}😀b`, `${"a".repeat(4092)}😀`],
  ["a lone high surrogate", "x\ud83d", "x\ufffd"],
  ["a lone low surrogate", "\ude00x", "\ufffdx"],
  // A repaired surrogate is 3 bytes, the size of U+FFFD.
  ["repaired, then cut", `${"a".repeat(4094)}\ud83d`, "a".repeat(4094)],
])("spoken %s", (_label, text, spoken) => {
  expect(spokenText(text, "label")).toBe(spoken);
  expect(utf8Bytes(spokenText(text, "label"))).toBeLessThanOrEqual(4096);
});

// spokenText skips the byte count for text of at most 1365 units (3 bytes each, 4095
// bytes); the pairs below sit on either side of that shortcut.
test.each([
  ["1365 three-byte characters", "€".repeat(1365), "€".repeat(1365)],
  ["1366 three-byte characters", "€".repeat(1366), "€".repeat(1365)],
  ["a lone surrogate in short text", "€\ud83d€", "€\ufffd€"],
  [
    "a lone surrogate at the shortcut's edge",
    `${"€".repeat(1364)}\ud83d`,
    `${"€".repeat(1364)}\ufffd`,
  ],
])("spoken %s", (_label, text, spoken) => {
  expect(spokenText(text, "label")).toBe(spoken);
  expect(utf8Bytes(spokenText(text, "label"))).toBeLessThanOrEqual(4096);
});

test("well-formed text that fits is returned as is", () => {
  const text = "😀".repeat(1024);
  expect(spokenText(text, "label")).toBe(text);
});

// f12: what untyped code may pass instead of a string.
test.each([
  ["a number", 12, "12"],
  ["a fraction", -1.5, "-1.5"],
  ["a bigint", 12n, "12"],
  ["a bigint over the limit", 10n ** 5000n, "1".padEnd(4096, "0")],
])("spoken %s as String() writes it", (_label, value, spoken) => {
  expect(spokenText(value as unknown as string, "label")).toBe(spoken);
});

test.each([
  ["a boolean", true],
  ["an object", {}],
  ["a symbol", Symbol("x")],
])("spoken text refuses %s, naming the prop", (_label, value) => {
  expect(() => spokenText(value as unknown as string, "tooltip")).toThrow(
    new TypeError("tooltip must be a string"),
  );
});

test.each([
  ["exactly the limit", "a".repeat(1_048_576)],
  ["two-byte characters at the limit", "é".repeat(524_288)],
  ["pairs at the limit", "😀".repeat(262_144)],
])("bounded text keeps %s", (_label, text) => {
  expect(boundedText(text, "Text")).toBe(text);
});

test.each([
  ["one byte over", "a".repeat(1_048_577)],
  ["two-byte characters", `${"é".repeat(524_288)}a`],
  ["a pair over", `${"a".repeat(1_048_573)}😀`],
])("bounded text refuses %s, naming the limit", (_label, text) => {
  expect(() => boundedText(text, "Text")).toThrow(
    new TypeError("Text exceeds 1048576 UTF-8 bytes"),
  );
});

test("bounded text repairs a lone surrogate", () => {
  expect(boundedText("x\ud83d", "Text")).toBe("x\ufffd");
});
