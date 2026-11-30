import { expect, test } from "vitest";
import {
  appNameProblem,
  executableName,
  isBundleVersion,
  MAX_APP_NAME_BYTES,
} from "./macos-bundle.js";

// Escapes keep each test's Unicode form fixed: "\u00e9" is "é" as one code point (NFC),
// "e\u0301" the same letter decomposed (NFD).

test.each([
  "Notes",
  "Tansy gallery",
  "a",
  "Notes 2.0",
  "Café ✎",
  "Notes.",
  "x".repeat(MAX_APP_NAME_BYTES),
  // At the edge decomposed: 86 bytes as written, 128 decomposed.
  `${"\u00e9".repeat(42)}xx`,
  `${"e\u0301".repeat(42)}xx`,
  // At the edge as written: U+2126 OHM SIGN is 3 bytes, decomposed U+03A9 is 2.
  `${"\u2126".repeat(42)}xx`,
  "Notes & <Co>",
])("%j can name an app", (name) => {
  expect(appNameProblem(name)).toBeNull();
});

test.each([
  ["", "is empty"],
  ["x".repeat(MAX_APP_NAME_BYTES + 1), "is 129 UTF-8 bytes, more than 128"],
  [
    `${"\u00e9".repeat(MAX_APP_NAME_BYTES / 2)}x`,
    "is 129 UTF-8 bytes, more than 128",
  ],
  [
    "\u00e9".repeat(MAX_APP_NAME_BYTES / 2),
    "is 192 UTF-8 bytes decomposed (NFD), as its executable is named, more than 128",
  ],
  [
    `${"\u00e9".repeat(42)}xxx`,
    "is 129 UTF-8 bytes decomposed (NFD), as its executable is named, more than 128",
  ],
  [`${"\u2126".repeat(42)}xxx`, "is 129 UTF-8 bytes, more than 128"],
  // A Hangul syllable is 3 bytes and decomposes into three 3-byte jamo.
  [
    "\ud55c".repeat(15),
    "is 135 UTF-8 bytes decomposed (NFD), as its executable is named, more than 128",
  ],
  ["Notes\ud800", "is not well-formed Unicode"],
  ["\udc00", "is not well-formed Unicode"],
  ["a/b", 'holds "/" or ":"'],
  ["a:b", 'holds "/" or ":"'],
  ["a\0b", "holds a control character"],
  ["a\nb", "holds a control character"],
  ["a\tb", "holds a control character"],
  ["a\u007fb", "holds a control character"],
  ["a\u0085b", "holds a control character"],
  ["a\ufffe", "holds U+FFFE or U+FFFF"],
  ["a\uffff", "holds U+FFFE or U+FFFF"],
  [".Notes", 'starts with "."'],
  ["..", 'starts with "."'],
  [" Notes", "starts or ends with a space"],
  ["Notes ", "starts or ends with a space"],
  ["Notes\u00a0", "starts or ends with a space"],
  ["\u3000Notes", "starts or ends with a space"],
])("%j cannot name an app: it %s", (name, problem) => {
  expect(appNameProblem(name)).toBe(problem);
});

test.each([
  ["Notes", "Notes"],
  ["Field Notes \u270e", "Field Notes \u270e"],
  ["H\u00e9llo", "He\u0301llo"],
  ["Cafe\u0301", "Cafe\u0301"],
  ["\u00c5ngstr\u00f6m", "A\u030angstro\u0308m"],
  ["\ud55c", "\u1112\u1161\u11ab"],
  ["\u2126", "\u03a9"],
])("the executable of %j is named %j: decomposed (NFD)", (name, executable) => {
  expect(executableName(name)).toBe(executable);
});

test.each(["0", "1", "1.2", "1.2.3", "10.0.0", "2026.11.30", "0.0.0"])(
  "%s is a bundle version",
  (version) => {
    expect(isBundleVersion(version)).toBe(true);
  },
);

test.each([
  "",
  "1.0.0-beta.1",
  "1.2.3.4",
  "v1",
  "1.",
  ".1",
  "1..2",
  "01",
  "1.02",
  "1.2.3 ",
  " 1",
  "1,2",
  "-1",
  "1e3",
  "\uff11",
])("%j is not a bundle version", (version) => {
  expect(isBundleVersion(version)).toBe(false);
});
