import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  launchSettingsBytes,
  MAX_LAUNCH_SETTINGS_BYTES,
} from "./launch-settings.js";
import { PackageError } from "./macos-bundle.js";

/**
 * The file both suites read: crates/tansy-runner/src/packaged/tests.rs decodes it with the
 * runner's own decoder, and this suite writes it byte for byte.
 */
const SHARED = readFileSync(
  new URL("../../../fixtures/packaging/launch.json", import.meta.url),
);

test("the fixed config writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes("com.example.notes", {
      title: "Notes ✎",
      width: 1280,
      height: 860.5,
      titlebar: "transparent:40",
    }),
  ).toEqual(SHARED);
});

/** The file with `updates` both suites read, as the shared fixture above. */
const SHARED_UPDATES = readFileSync(
  new URL("../../../fixtures/packaging/launch-updates.json", import.meta.url),
);

/** The test-only update key, as tansy keygen prints it. */
const KEY = readFileSync(
  new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
  "utf8",
);

test("the fixed config with updates writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes(
      "com.example.notes",
      { title: "Notes" },
      { key: KEY, source: "https://updates.example.com/notes" },
    ),
  ).toEqual(SHARED_UPDATES);
});

test("updates hold the key, and the source only when it is set", () => {
  expect(
    launchSettingsBytes("com.example.notes", {}, { key: KEY }).toString(),
  ).toBe(
    `{\n  "format": 1,\n  "app": "com.example.notes",\n  "updates": {\n    "key": "${KEY}"\n  }\n}\n`,
  );
});

test("only the members that are set are written, and no window without one", () => {
  expect(launchSettingsBytes("com.example.notes", {}).toString()).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes"\n}\n',
  );
  expect(
    launchSettingsBytes("com.example.notes", { height: 480 }).toString(),
  ).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes",\n  "window": {\n    "height": 480\n  }\n}\n',
  );
});

/** The settings for a title of `bytes` ASCII bytes, and their size. */
function sized(bytes: number): number {
  return launchSettingsBytes("com.example.notes", { title: "x".repeat(bytes) })
    .byteLength;
}

test("a file of the runner's cap is written, and one byte more is refused", () => {
  const overhead = sized(0);
  const fits = MAX_LAUNCH_SETTINGS_BYTES - overhead;
  expect(sized(fits)).toBe(MAX_LAUNCH_SETTINGS_BYTES);
  expect(() => sized(fits + 1)).toThrow(
    new PackageError(
      `launch.json would be ${MAX_LAUNCH_SETTINGS_BYTES + 1} bytes, more than the runner reads (${MAX_LAUNCH_SETTINGS_BYTES}); shorten package.json "tansy".title`,
    ),
  );
});

test("a title that is not well-formed Unicode is refused, since the runner refuses its escape", () => {
  expect(() =>
    launchSettingsBytes("com.example.notes", { title: "Notes\ud800" }),
  ).toThrow(
    new PackageError(
      'package.json "tansy".title is not well-formed Unicode, so the runner cannot read it; fix the title',
    ),
  );
});
