import { execFileSync } from "node:child_process";
import { mkdirSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { zipOf } from "./zip.test-helper.js";
import { zipEntryNames, zipHasEntry } from "./zip-entries.js";

const MARKER = "Notes.app/Contents/Resources/dekto/launch.json";

const NAMES = ["Notes.app/", "Notes.app/Contents/", MARKER];

/** A cap no test zip reaches. */
const CAP = 1024 * 1024;

/** `bytes` written to a fresh file. */
function file(bytes: Uint8Array): string {
  const path = join(temporaryDirectory(), "Notes.zip");
  writeFileSync(path, bytes);
  return path;
}

function names(bytes: Uint8Array, cap = CAP): string[] | null {
  return (
    zipEntryNames(file(bytes), cap)?.map((name) => name.toString("utf8")) ??
    null
  );
}

/** The offset of the end record in a zip without a comment. */
function endOf(zip: Buffer): number {
  return zip.length - 22;
}

/** A copy of `zip` with `change` applied. */
function changed(zip: Buffer, change: (copy: Buffer) => void): Buffer {
  const copy = Buffer.from(zip);
  change(copy);
  return copy;
}

test("reads the entry names in central directory order", () => {
  expect(names(zipOf(NAMES))).toEqual(NAMES);
  expect(names(zipOf([]))).toEqual([]);
});

test("the end record is found behind a comment, even one that holds its signature", () => {
  const fake = Buffer.alloc(22);
  fake.writeUInt32LE(0x06054b50, 0);
  const comment = `x${fake.toString("latin1")}y`;
  expect(names(zipOf(NAMES, comment))).toEqual(NAMES);
  expect(names(zipOf(NAMES, "z".repeat(0xffff)))).toEqual(NAMES);
});

test.each<[string, (zip: Buffer) => Buffer]>([
  ["an empty file", () => Buffer.alloc(0)],
  ["a file shorter than an end record", (zip) => zip.subarray(-21)],
  ["a file without an end record", () => Buffer.alloc(4096, 7)],
  ["a zip cut short by one byte", (zip) => zip.subarray(0, -1)],
  [
    "a zip with a byte after its end record",
    (zip) => Buffer.concat([zip, Buffer.from([0])]),
  ],
  ["a zip cut before its central directory", (zip) => zip.subarray(30 + 10)],
  [
    "a comment longer than the bytes after the end record",
    (zip) => changed(zip, (copy) => copy.writeUInt16LE(1, endOf(copy) + 20)),
  ],
  [
    "a second disk",
    (zip) => changed(zip, (copy) => copy.writeUInt16LE(1, endOf(copy) + 4)),
  ],
  [
    "a central directory on another disk",
    (zip) => changed(zip, (copy) => copy.writeUInt16LE(1, endOf(copy) + 6)),
  ],
  [
    "entries on this disk other than the total",
    (zip) => changed(zip, (copy) => copy.writeUInt16LE(2, endOf(copy) + 8)),
  ],
  [
    "the zip64 entry count",
    (zip) =>
      changed(zip, (copy) => {
        copy.writeUInt16LE(0xffff, endOf(copy) + 8);
        copy.writeUInt16LE(0xffff, endOf(copy) + 10);
      }),
  ],
  [
    "the zip64 central directory size",
    (zip) =>
      changed(zip, (copy) => copy.writeUInt32LE(0xffffffff, endOf(copy) + 12)),
  ],
  [
    "the zip64 central directory offset",
    (zip) =>
      changed(zip, (copy) => copy.writeUInt32LE(0xffffffff, endOf(copy) + 16)),
  ],
  [
    "a zip64 locator before the end record",
    (zip) =>
      changed(zip, (copy) => copy.writeUInt32LE(0x07064b50, endOf(copy) - 20)),
  ],
  [
    "a central directory that ends before the end record",
    (zip) =>
      changed(zip, (copy) =>
        copy.writeUInt32LE(
          copy.readUInt32LE(endOf(copy) + 16) - 1,
          endOf(copy) + 16,
        ),
      ),
  ],
  [
    "a central directory said to be larger than it is",
    (zip) =>
      changed(zip, (copy) =>
        copy.writeUInt32LE(
          copy.readUInt32LE(endOf(copy) + 12) + 1,
          endOf(copy) + 12,
        ),
      ),
  ],
  [
    "more entries than the central directory holds",
    (zip) =>
      changed(zip, (copy) => {
        copy.writeUInt16LE(4, endOf(copy) + 8);
        copy.writeUInt16LE(4, endOf(copy) + 10);
      }),
  ],
  [
    "fewer entries than the central directory holds",
    (zip) =>
      changed(zip, (copy) => {
        copy.writeUInt16LE(2, endOf(copy) + 8);
        copy.writeUInt16LE(2, endOf(copy) + 10);
      }),
  ],
  [
    "an entry with another signature",
    (zip) =>
      changed(zip, (copy) =>
        copy.writeUInt32LE(0x04034b50, copy.readUInt32LE(endOf(copy) + 16)),
      ),
  ],
  [
    "an entry whose name runs past the central directory",
    (zip) =>
      changed(zip, (copy) =>
        copy.writeUInt16LE(0xffff, copy.readUInt32LE(endOf(copy) + 16) + 28),
      ),
  ],
])("%s is not a zip it reads", (_, make) => {
  expect(names(make(zipOf(NAMES)))).toBeNull();
});

test("a central directory over the cap is not read; one at the cap is", () => {
  const zip = zipOf(NAMES);
  const size = zip.readUInt32LE(endOf(zip) + 12);
  expect(names(zip, size)).toEqual(NAMES);
  expect(names(zip, size - 1)).toBeNull();
});

test("an entry matches only by its exact name", () => {
  const path = file(
    zipOf([
      "Notes.app/",
      "notes.app/Contents/Resources/dekto/launch.json",
      `${MARKER}.old`,
      `${MARKER}/`,
      `x/${MARKER}`,
      "Notes.app/Contents/Resources/dekto/launch.jso",
    ]),
  );
  expect(zipHasEntry(path, MARKER, CAP)).toBe(false);
  expect(zipHasEntry(path, "Notes.app/", CAP)).toBe(true);
  expect(zipHasEntry(file(zipOf([MARKER])), MARKER, CAP)).toBe(true);
  // A name outside ASCII is compared as its UTF-8 bytes.
  const named = "Café ✎.app/Contents/Resources/dekto/launch.json";
  expect(zipHasEntry(file(zipOf([named])), named, CAP)).toBe(true);
  expect(zipHasEntry(file(zipOf([named.normalize("NFD")])), named, CAP)).toBe(
    false,
  );
  expect(zipHasEntry(file(Buffer.alloc(100)), MARKER, CAP)).toBe(false);
});

test("a directory is not a zip it reads, and a symlink is not followed", () => {
  const directory = temporaryDirectory();
  mkdirSync(join(directory, "Notes.zip"));
  expect(zipEntryNames(join(directory, "Notes.zip"), CAP)).toBeNull();
  const target = file(zipOf(NAMES));
  symlinkSync(target, join(directory, "link.zip"));
  expect(() => zipEntryNames(join(directory, "link.zip"), CAP)).toThrow(
    expect.objectContaining({ code: "ELOOP" }),
  );
});

test("finds the marker in a zip the real ditto made of an app, by its exact name", ({
  skip,
}) => {
  skip(process.platform !== "darwin", "ditto is macOS only");
  const directory = realpathSync(temporaryDirectory());
  // A precomposed character: ditto writes the name as it is on disk.
  const app = join(directory, "Café ✎.app");
  mkdirSync(join(app, "Contents/Resources/dekto/package"), { recursive: true });
  writeFileSync(join(app, "Contents/Resources/dekto/launch.json"), "{}\n");
  writeFileSync(join(app, "Contents/Resources/dekto/package/bundle.js"), "1");
  const zip = join(directory, "Café ✎.zip");
  execFileSync("ditto", ["-c", "-k", "--keepParent", app, zip], {
    stdio: "pipe",
  });
  expect(
    zipHasEntry(zip, "Café ✎.app/Contents/Resources/dekto/launch.json", CAP),
  ).toBe(true);
  expect(
    zipHasEntry(zip, "Café ✎.app/Contents/Resources/dekto/launch.jso", CAP),
  ).toBe(false);
  // ditto also stores a file's extended attributes, such as the com.apple.provenance
  // macOS gives files some processes write, as an AppleDouble "._" entry beside it.
  const listed = zipEntryNames(zip, CAP)?.map((name) => name.toString("utf8"));
  expect(
    listed?.filter((name) => !/(^|\/)\._[^/]+$/.test(name)).sort(),
  ).toEqual([
    "Café ✎.app/",
    "Café ✎.app/Contents/",
    "Café ✎.app/Contents/Resources/",
    "Café ✎.app/Contents/Resources/dekto/",
    "Café ✎.app/Contents/Resources/dekto/launch.json",
    "Café ✎.app/Contents/Resources/dekto/package/",
    "Café ✎.app/Contents/Resources/dekto/package/bundle.js",
  ]);
});
