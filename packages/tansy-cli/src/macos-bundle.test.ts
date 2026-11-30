import { expect, test } from "vitest";
import {
  appNameProblem,
  isBundleVersion,
  MAX_APP_NAME_BYTES,
} from "./macos-bundle.js";

test.each([
  "Notes",
  "Tansy gallery",
  "a",
  "Notes 2.0",
  "Café ✎",
  "Notes.",
  "x".repeat(MAX_APP_NAME_BYTES),
  "é".repeat(MAX_APP_NAME_BYTES / 2),
  "Notes & <Co>",
])("%j can name an app", (name) => {
  expect(appNameProblem(name)).toBeNull();
});

test.each([
  ["", "is empty"],
  ["x".repeat(MAX_APP_NAME_BYTES + 1), "is 129 UTF-8 bytes, more than 128"],
  [
    `${"é".repeat(MAX_APP_NAME_BYTES / 2)}x`,
    "is 129 UTF-8 bytes, more than 128",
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
