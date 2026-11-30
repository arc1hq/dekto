import { describe, expect, test } from "vitest";
import { isAppId } from "./app-id.js";
import { MAX_MODULES } from "./module-limits.js";
import {
  MAX_ASSET_BYTES,
  MAX_BUNDLE_BYTES,
  MAX_FILES,
  MAX_MANIFEST_BYTES,
  MAX_TOTAL_BYTES,
} from "./update-limits.js";
import {
  checkAssetPaths,
  checkTotal,
  entryFor,
  isPackagePath,
  type Manifest,
  manifestBytes,
  manifestText,
  parseManifest,
  UpdateError,
} from "./update-manifest.js";

const DIGEST = "ab".repeat(32);

const MANIFEST: Manifest = {
  app: "com.example.notes",
  sequence: 12,
  protocol: 54,
  hostInterface: 3,
  bundle: { path: "bundle.js", bytes: 5, sha256: DIGEST },
  files: [{ path: "assets/logo@2x.png", bytes: 7, sha256: DIGEST }],
};

const parse = (text: string) => parseManifest(Buffer.from(text));

/** The manifest text with one member of the root replaced or removed. */
function edited(changes: Record<string, unknown>): string {
  const value = { ...JSON.parse(manifestText(MANIFEST)), ...changes };
  for (const [key, member] of Object.entries(changes))
    if (member === undefined) delete value[key];
  return `${JSON.stringify(value, null, 2)}\n`;
}

describe("the path rule", () => {
  test.each([
    "bundle.js",
    "assets/a.png",
    "assets/logo@2x.png",
    "assets/a+b/C_d-e.f",
    "assets/.hidden",
  ])("%s is a package path", (path) => {
    expect(isPackagePath(path)).toBe(true);
  });

  test.each([
    "",
    "/assets/a.png",
    "assets//a.png",
    "assets/a.png/",
    "assets/./a.png",
    "assets/../a.png",
    "assets\\a.png",
    "assets/a b.png",
    "assets/é.png",
    "C:/a.png",
    "assets/a%20.png",
  ])("%j is not", (path) => {
    expect(isPackagePath(path)).toBe(false);
  });
});

describe("app ids", () => {
  test.each([
    "com.example.notes",
    "dev.tansy.test",
    "io.x2",
    "com.my-company.app",
    `${"a".repeat(63)}.b`,
  ])("%s is an app id", (id) => {
    expect(isAppId(id)).toBe(true);
  });

  test.each([
    "",
    "notes",
    "com.Example.notes",
    "com..notes",
    ".com.notes",
    "com.notes.",
    "com.-notes",
    "com.notes-",
    "com.no_tes",
    "com.nötes",
    `${"a".repeat(64)}.b`,
    Array.from({ length: 64 }, () => "abc").join("."),
  ])("%j is not", (id) => {
    expect(isAppId(id)).toBe(false);
  });
});

describe("asset paths", () => {
  test("two names a case-insensitive disk stores as one are refused", () => {
    expect(() => checkAssetPaths(["assets/A.png", "assets/a.png"])).toThrow(
      new UpdateError(
        "assets/a.png and assets/A.png are one file on a case-insensitive disk; rename one",
      ),
    );
  });

  test("a file that is also a directory, in any case, is refused", () => {
    expect(() =>
      checkAssetPaths(["assets/Icons", "assets/icons/x.png"]),
    ).toThrow(
      "assets/Icons is a file and also the directory of assets/icons/x.png",
    );
  });

  test("distinct paths pass", () => {
    expect(() =>
      checkAssetPaths(["assets/a.png", "assets/ab.png", "assets/a/b.png"]),
    ).not.toThrow();
  });

  test("the total counts the bundle and every file", () => {
    expect(() => checkTotal([MAX_TOTAL_BYTES])).not.toThrow();
    expect(() => checkTotal([MAX_TOTAL_BYTES - 1, 1])).not.toThrow();
    expect(() => checkTotal([MAX_TOTAL_BYTES, 1])).toThrow(
      `the package holds ${MAX_TOTAL_BYTES + 1} bytes, more than an update may (${MAX_TOTAL_BYTES})`,
    );
  });
});

describe("the manifest", () => {
  test("has one text form, which reads back as itself", () => {
    const text = manifestText(MANIFEST);
    expect(text).toBe(`{
  "format": 1,
  "app": "com.example.notes",
  "sequence": 12,
  "protocol": 54,
  "hostInterface": 3,
  "bundle": {
    "path": "bundle.js",
    "bytes": 5,
    "sha256": "${DIGEST}"
  },
  "files": [
    {
      "path": "assets/logo@2x.png",
      "bytes": 7,
      "sha256": "${DIGEST}"
    }
  ]
}
`);
    expect(parse(text)).toEqual(MANIFEST);
    expect(parse(manifestText({ ...MANIFEST, files: [] }))).toEqual({
      ...MANIFEST,
      files: [],
    });
  });

  test("an entry is the size and lowercase sha256 of its bytes", () => {
    expect(entryFor("bundle.js", Buffer.from("abc"))).toEqual({
      path: "bundle.js",
      bytes: 3,
      sha256:
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    });
  });

  test.each([
    ["not JSON", "{", "manifest.json is not JSON"],
    ["an array", "[]\n", "the manifest must be an object"],
    ["format 3", edited({ format: 3 }), "is not format 1 or 2"],
    ["format 0", edited({ format: 0 }), "is not format 1 or 2"],
    [
      "format 2 without modules",
      edited({ format: 2 }),
      "the manifest has no modules",
    ],
    [
      "format 1 with modules",
      edited({ modules: { echo: 1 } }),
      "the manifest has a key format 1 does not define",
    ],
    [
      "an unknown key",
      edited({ extra: 1 }),
      "has a key format 1 does not define",
    ],
    ["no files", edited({ files: undefined }), "the manifest has no files"],
    ["an empty app", edited({ app: "" }), "app must be a reverse-DNS name"],
    ["sequence 0", edited({ sequence: 0 }), "sequence must be a positive"],
    ["sequence 1.5", edited({ sequence: 1.5 }), "sequence must be a positive"],
    [
      "sequence 2^53",
      edited({ sequence: 2 ** 53 }),
      "sequence must be a positive",
    ],
    [
      "a negative protocol",
      edited({ protocol: -1 }),
      "protocol must be a whole",
    ],
    [
      "a hostInterface over u32",
      edited({ hostInterface: 2 ** 32 }),
      "hostInterface must be at most 4294967295",
    ],
    [
      "another bundle path",
      edited({ bundle: { ...MANIFEST.bundle, path: "app.js" } }),
      "bundle.path must be bundle.js",
    ],
    [
      "a bundle over the cap",
      edited({ bundle: { ...MANIFEST.bundle, bytes: MAX_BUNDLE_BYTES + 1 } }),
      `bundle is ${MAX_BUNDLE_BYTES + 1} bytes, more than an update may`,
    ],
    [
      "an uppercase sha256",
      edited({ bundle: { ...MANIFEST.bundle, sha256: DIGEST.toUpperCase() } }),
      "bundle.sha256 must be 64 lowercase hex digits",
    ],
    [
      "a fractional size",
      edited({ bundle: { ...MANIFEST.bundle, bytes: 0.5 } }),
      "bundle.bytes must be a whole number",
    ],
    [
      "a file outside assets",
      edited({ files: [{ ...MANIFEST.bundle, path: "lib/a.js" }] }),
      "files[0].path is not under assets/",
    ],
    [
      "the assets directory itself",
      edited({ files: [{ ...MANIFEST.bundle, path: "assets" }] }),
      "files[0].path is not under assets/",
    ],
    [
      "a traversal",
      edited({ files: [{ ...MANIFEST.bundle, path: "assets/../x" }] }),
      "files[0].path breaks the path rule",
    ],
    [
      "an asset over the cap",
      edited({
        files: [
          { path: "assets/a", bytes: MAX_ASSET_BYTES + 1, sha256: DIGEST },
        ],
      }),
      `files[0] is ${MAX_ASSET_BYTES + 1} bytes, more than an update may`,
    ],
    [
      "too many files",
      edited({
        files: Array.from({ length: MAX_FILES + 1 }, (_, index) => ({
          path: `assets/${index}`,
          bytes: 0,
          sha256: DIGEST,
        })),
      }),
      `lists more than ${MAX_FILES} files`,
    ],
    [
      "a case-insensitive duplicate",
      edited({
        files: [
          { path: "assets/a", bytes: 0, sha256: DIGEST },
          { path: "assets/A", bytes: 0, sha256: DIGEST },
        ],
      }),
      "are one file on a case-insensitive disk",
    ],
    [
      "a total over the cap",
      edited({
        files: Array.from({ length: 33 }, (_, index) => ({
          path: `assets/${index}`,
          bytes: MAX_ASSET_BYTES,
          sha256: DIGEST,
        })),
      }),
      "more than an update may (268435456)",
    ],
    [
      "a duplicate key",
      manifestText(MANIFEST).replace(
        '"sequence": 12,',
        '"sequence": 99,\n  "sequence": 12,',
      ),
      "is not in the form tansy build writes",
    ],
    [
      "keys in another order",
      manifestText(MANIFEST).replace(
        '"format": 1,\n  "app": "com.example.notes",',
        '"app": "com.example.notes",\n  "format": 1,',
      ),
      "is not in the form tansy build writes",
    ],
    [
      "another number spelling",
      manifestText(MANIFEST).replace('"sequence": 12', '"sequence": 1.2e1'),
      "is not in the form tansy build writes",
    ],
    [
      "compact JSON",
      `${JSON.stringify(JSON.parse(manifestText(MANIFEST)))}\n`,
      "is not in the form tansy build writes",
    ],
    [
      "no final newline",
      manifestText(MANIFEST).trimEnd(),
      "is not in the form tansy build writes",
    ],
  ])("%s is refused", (_, text, message) => {
    expect(() => parse(text)).toThrow(UpdateError);
    expect(() => parse(text)).toThrow(message);
  });

  test("a manifest over its cap is refused, written or read", () => {
    const files = Array.from({ length: MAX_FILES }, (_, index) => ({
      path: `assets/${"x".repeat(200)}${index}`,
      bytes: 0,
      sha256: DIGEST,
    }));
    const large = { ...MANIFEST, files };
    expect(Buffer.byteLength(manifestText(large))).toBeGreaterThan(
      MAX_MANIFEST_BYTES,
    );
    expect(() => manifestBytes(large)).toThrow(
      `more than an update may (${MAX_MANIFEST_BYTES})`,
    );
    expect(() => parse(manifestText(large))).toThrow(
      `manifest.json exceeds ${MAX_MANIFEST_BYTES} bytes`,
    );
    expect(manifestBytes(MANIFEST).toString()).toBe(manifestText(MANIFEST));
  });

  test("MAX_FILES entries of ordinary names fit the manifest cap", () => {
    const files = Array.from({ length: MAX_FILES }, (_, index) => ({
      path: `assets/images/picture-${index}@2x.png`,
      bytes: MAX_ASSET_BYTES,
      sha256: DIGEST,
    }));
    expect(() => manifestBytes({ ...MANIFEST, files })).not.toThrow();
  });
});

describe("a manifest that needs native modules", () => {
  const NEEDING: Manifest = {
    ...MANIFEST,
    modules: new Map([
      ["zip", 3],
      ["echo", 1],
      ["Files", 4294967295],
    ]),
  };

  /** NEEDING's text with `modules` replaced by `modules`, as written. */
  const needing = (modules: string) =>
    manifestText(NEEDING).replace(
      /"modules": \{[^}]*\}/,
      `"modules": ${modules}`,
    );

  test("is format 2, with modules last and sorted by name, and reads back as itself", () => {
    const text = manifestText(NEEDING);
    expect(text).toBe(
      manifestText(MANIFEST)
        .replace('"format": 1', '"format": 2')
        .replace(
          /\n {2}\]\n\}\n$/,
          `\n  ],
  "modules": {
    "Files": 4294967295,
    "echo": 1,
    "zip": 3
  }
}
`,
        ),
    );
    expect(parse(text)).toEqual(NEEDING);
    expect(
      [...(parse(text).modules ?? new Map()).keys()],
      "in the order the text states them",
    ).toEqual(["Files", "echo", "zip"]);
  });

  test("with no module is format 1, byte for byte", () => {
    expect(manifestText({ ...MANIFEST, modules: new Map() })).toBe(
      manifestText(MANIFEST),
    );
    expect(parse(manifestText(MANIFEST)).modules).toBeUndefined();
  });

  test(`states at most ${MAX_MODULES} modules`, () => {
    const modules = (count: number) =>
      new Map(Array.from({ length: count }, (_, index) => [`m${index}`, 1]));
    const most = { ...MANIFEST, modules: modules(MAX_MODULES) };
    expect(parse(manifestText(most))).toEqual(most);
    expect(() =>
      parse(manifestText({ ...MANIFEST, modules: modules(MAX_MODULES + 1) })),
    ).toThrow(`modules names more than ${MAX_MODULES} modules`);
  });

  test.each([
    ["an empty modules", needing("{}"), "modules is empty"],
    ["an array", needing("[]"), "modules must be an object"],
    [
      "a bad name",
      needing('{ "echo": 1, "a-b": 1 }'),
      "modules member 1 is not a module name",
    ],
    ["version 0", needing('{ "echo": 0 }'), "modules.echo must be a whole"],
    [
      "a version over u32",
      needing('{ "echo": 4294967296 }'),
      "modules.echo must be a whole number from 1 to 4294967295",
    ],
    ["a string version", needing('{ "echo": "1" }'), "modules.echo must be"],
    [
      "names out of order",
      needing('{\n    "zip": 3,\n    "echo": 1\n  }'),
      "is not in the form tansy build writes",
    ],
    [
      "a name twice",
      needing('{\n    "echo": 2,\n    "echo": 1\n  }'),
      "is not in the form tansy build writes",
    ],
    [
      "an unknown key",
      edited({ format: 2, modules: { echo: 1 }, extra: 1 }),
      "has a key format 2 does not define",
    ],
  ])("%s is refused", (_, text, message) => {
    expect(() => parse(text)).toThrow(UpdateError);
    expect(() => parse(text)).toThrow(message);
  });
});
