import { describe, expect, test } from "vitest";
import { buildNotice } from "./build-notice.js";
import { buildFailure, type MappedError } from "./mapped-error.js";
import { SCREEN_LIMITS } from "./screen-data.js";

const at = (file: string, message: string): MappedError => ({
  ...buildFailure(message),
  frames: [
    {
      name: null,
      location: { file, line: 12, column: 5 },
      note: null,
      framework: false,
    },
  ],
});

describe("what the window says of a build that failed", () => {
  test("the place and the first line of the message", () => {
    expect(buildNotice(at("src/app.tsx", 'Expected ";"\nbut found "x"'))).toBe(
      'Build failed: src/app.tsx:12:5: Expected ";"',
    );
  });

  test("the place of the excerpt before that of a frame", () => {
    const error: MappedError = {
      ...at("node_modules/a/index.js", "no"),
      excerpt: {
        location: { file: "src/app.tsx", line: 3, column: 1 },
        lines: ["x"],
        firstLine: 3,
        caret: 0,
      },
    };
    expect(buildNotice(error)).toBe("Build failed: src/app.tsx:3:1: no");
  });

  test.each([
    [null, "Build failed"],
    [buildFailure(" \n "), "Build failed"],
    [buildFailure("No such file"), "Build failed: No such file"],
    [at("a.ts", ""), "Build failed: a.ts:12:5"],
  ])("leaves out what there is not", (error, text) => {
    expect(buildNotice(error)).toBe(text);
  });

  test.each(["\n", "\r\n", "\r", " ", " "])(
    "ends at the line separator %j",
    (separator) => {
      expect(buildNotice(buildFailure(`one${separator}two`))).toBe(
        "Build failed: one",
      );
    },
  );

  test("is one line that the runner can read, whatever the error holds", () => {
    // JSON writes a lone surrogate as an escape the runner refuses with the whole line.
    expect(buildNotice(at("a\nb.ts", "\ud800 \u0007\t日本語 مرحبا"))).toBe(
      "Build failed: a b.ts:12:5: � �    日本語 مرحبا",
    );
  });

  test("is cut", () => {
    const text = buildNotice(buildFailure("é".repeat(100_000)));
    expect(text).toHaveLength(SCREEN_LIMITS.line + 1);
    expect(text.endsWith("é…")).toBe(true);
  });
});
