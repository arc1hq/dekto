import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  launchSettingsBytes,
  launchWindowKeys,
  MAX_LAUNCH_SETTINGS_BYTES,
} from "./launch-settings.js";
import { PackageError } from "./macos-bundle.js";

/**
 * The file both suites read: crates/dekto-runner/src/packaged/tests.rs decodes it with the
 * runner's own decoder, and this suite writes it byte for byte.
 */
const SHARED = readFileSync(
  new URL("../../../fixtures/packaging/launch.json", import.meta.url),
);

/** The app of the fixed configs; "\u00e9" keeps the name's form fixed (NFC). */
const NOTES = { app: "com.example.notes", name: "Caf\u00e9 Notes" };

test("the fixed config writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes(NOTES, {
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

/** The test-only update key, as dekto keygen prints it. */
const KEY = readFileSync(
  new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
  "utf8",
);

test("the fixed config with updates writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes(
      { app: "com.example.notes", name: "Notes" },
      { title: "Notes" },
      { key: KEY, source: "https://updates.example.com/notes" },
    ),
  ).toEqual(SHARED_UPDATES);
});

/** The file with a minimum size both suites read, as the shared fixture above. */
const SHARED_MINIMUM = readFileSync(
  new URL("../../../fixtures/packaging/launch-minimum.json", import.meta.url),
);

test("the fixed config with a minimum size writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes(
      { app: "com.example.notes", name: "Notes" },
      { width: 900, minWidth: 300, minHeight: 240.5 },
    ),
  ).toEqual(SHARED_MINIMUM);
});

/** The menu-bar-only app's file both suites read, as the shared fixture above. */
const SHARED_MENU_BAR = readFileSync(
  new URL("../../../fixtures/packaging/launch-menu-bar.json", import.meta.url),
);

test("the fixed config of a menu-bar-only app writes the shared fixture byte for byte", () => {
  expect(
    launchSettingsBytes(
      { app: "com.example.notes", name: "Notes", menuBarApp: true },
      { title: "Notes" },
      { key: KEY },
    ),
  ).toEqual(SHARED_MENU_BAR);
});

test("menuBarApp is written only when it is true, so an older runner reads any other app's file", () => {
  expect(launchSettingsBytes({ ...NOTES, menuBarApp: false }, {})).toEqual(
    launchSettingsBytes(NOTES, {}),
  );
});

test("a minimum is written on its own axis only, after the original members", () => {
  expect(launchSettingsBytes(NOTES, { minHeight: 200 }).toString()).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes",\n  "name": "Caf\u00e9 Notes",\n  "window": {\n    "minHeight": 200\n  }\n}\n',
  );
  expect(
    launchWindowKeys({ minHeight: 1, title: "", titlebar: "standard" }),
  ).toEqual(["title", "titlebar", "minHeight"]);
  expect(launchWindowKeys({})).toEqual([]);
});

test("updates hold the key, and the source only when it is set", () => {
  expect(launchSettingsBytes(NOTES, {}, { key: KEY }).toString()).toBe(
    `{\n  "format": 1,\n  "app": "com.example.notes",\n  "name": "Caf\u00e9 Notes",\n  "updates": {\n    "key": "${KEY}"\n  }\n}\n`,
  );
});

test("only the members that are set are written, and no window without one", () => {
  expect(launchSettingsBytes(NOTES, {}).toString()).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes",\n  "name": "Caf\u00e9 Notes"\n}\n',
  );
  expect(launchSettingsBytes(NOTES, { height: 480 }).toString()).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes",\n  "name": "Caf\u00e9 Notes",\n  "window": {\n    "height": 480\n  }\n}\n',
  );
});

test("the name is written as given, in the Unicode form it is given in", () => {
  // "\u00e9" is one code point (NFC), "e\u0301" the same letter decomposed (NFD).
  for (const name of ["Caf\u00e9 Notes", "Cafe\u0301 Notes"]) {
    const launch: unknown = JSON.parse(
      launchSettingsBytes({ app: "com.example.notes", name }, {}).toString(),
    );
    expect(launch).toEqual({ format: 1, app: "com.example.notes", name });
  }
});

/** The settings for a title of `bytes` ASCII bytes, and their size. */
function sized(bytes: number): number {
  return launchSettingsBytes(NOTES, { title: "x".repeat(bytes) }).byteLength;
}

test("a file of the runner's cap is written, and one byte more is refused", () => {
  const overhead = sized(0);
  const fits = MAX_LAUNCH_SETTINGS_BYTES - overhead;
  expect(sized(fits)).toBe(MAX_LAUNCH_SETTINGS_BYTES);
  expect(() => sized(fits + 1)).toThrow(
    new PackageError(
      `launch.json would be ${MAX_LAUNCH_SETTINGS_BYTES + 1} bytes, more than the runner reads (${MAX_LAUNCH_SETTINGS_BYTES}); shorten package.json "dekto".title`,
    ),
  );
});

test("a title that is not well-formed Unicode is refused, since the runner refuses its escape", () => {
  expect(() => launchSettingsBytes(NOTES, { title: "Notes\ud800" })).toThrow(
    new PackageError(
      'package.json "dekto".title is not well-formed Unicode, so the runner cannot read it; fix the title',
    ),
  );
});
