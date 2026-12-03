import { execFileSync } from "node:child_process";
import {
  chmodSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  truncateSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, test } from "vitest";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import {
  MAX_ASSET_BYTES,
  MAX_BUNDLE_BYTES,
  MAX_FILES,
} from "./update-limits.js";
import {
  entryFor,
  manifestText,
  parseManifest,
  UpdateError,
} from "./update-manifest.js";
import {
  findAssets,
  openPackage,
  type PackageContents,
  readListed,
  writePackage,
} from "./update-package.js";

const RUNNER = { protocol: 54, hostInterface: 3 };

/** An app directory with these files, and what `dekto build` would package of it. */
function app(files: Readonly<Record<string, string | Uint8Array>> = {}): {
  root: string;
  contents: PackageContents;
} {
  const root = temporaryDirectory();
  writeFiles(root, files);
  return {
    root,
    contents: {
      app: "com.example.notes",
      sequence: 3,
      runner: RUNNER,
      bundle: Buffer.from("globalThis.ok = true;\n"),
      assets: join(root, "assets"),
    },
  };
}

/** Writes a package of `files` and returns its directory. */
function built(files: Readonly<Record<string, string>> = {}): string {
  const { root, contents } = app(files);
  const out = join(root, "out");
  writePackage(out, contents);
  return out;
}

describe("findAssets", () => {
  test("finds every regular file in byte order of its package path", () => {
    const { root } = app({
      "assets/b.png": "b",
      "assets/a/z.png": "z",
      "assets/a-b.png": "ab",
      "assets/A.png": "A",
    });
    mkdirSync(join(root, "assets/empty"));
    expect(findAssets(join(root, "assets")).map(({ path }) => path)).toEqual([
      "assets/A.png",
      "assets/a-b.png",
      "assets/a/z.png",
      "assets/b.png",
    ]);
  });

  test("an app without assets has none", () => {
    expect(findAssets(join(temporaryDirectory(), "assets"))).toEqual([]);
  });

  test.each([
    ["a space", "assets/my logo.png"],
    ["a non-ASCII letter", "assets/café.png"],
    ["a non-ASCII directory", "assets/é/a.png"],
  ])("a name with %s is refused by name", (_, path) => {
    const { root } = app({ [path]: "x" });
    expect(() => findAssets(join(root, "assets"))).toThrow(
      new UpdateError(
        `${path.split("/").slice(0, 2).join("/")} cannot ship in an update: names may use only ASCII letters, digits and . _ - @ +, and may not be . or ..`,
      ),
    );
  });

  test("a symlinked file or directory is refused, and so is a symlinked assets directory", () => {
    const { root } = app({ "assets/a.png": "a", "elsewhere/b.png": "b" });
    symlinkSync(join(root, "elsewhere/b.png"), join(root, "assets/b.png"));
    expect(() => findAssets(join(root, "assets"))).toThrow(
      "assets/b.png is a symlink",
    );
    const other = app({ "elsewhere/b.png": "b" }).root;
    mkdirSync(join(other, "assets"));
    symlinkSync(join(other, "elsewhere"), join(other, "assets/icons"));
    expect(() => findAssets(join(other, "assets"))).toThrow(
      "assets/icons is a symlink",
    );
    const linked = app({ "elsewhere/b.png": "b" }).root;
    symlinkSync(join(linked, "elsewhere"), join(linked, "assets"));
    expect(() => findAssets(join(linked, "assets"))).toThrow(
      "is not a directory",
    );
  });

  test("a FIFO is refused", () => {
    const { root } = app({ "assets/a.png": "a" });
    execFileSync("mkfifo", [join(root, "assets/pipe")]);
    expect(() => findAssets(join(root, "assets"))).toThrow(
      "assets/pipe is not a regular file or directory",
    );
  });

  test("an asset over MAX_ASSET_BYTES is refused; one at it is found", () => {
    const { root } = app({ "assets/big.bin": "", "assets/edge.bin": "" });
    truncateSync(join(root, "assets/edge.bin"), MAX_ASSET_BYTES);
    expect(findAssets(join(root, "assets"))).toHaveLength(2);
    truncateSync(join(root, "assets/big.bin"), MAX_ASSET_BYTES + 1);
    expect(() => findAssets(join(root, "assets"))).toThrow(
      `assets/big.bin is ${MAX_ASSET_BYTES + 1} bytes, more than an asset may be (${MAX_ASSET_BYTES})`,
    );
  });

  test("more than MAX_FILES files are refused", () => {
    const { root } = app();
    mkdirSync(join(root, "assets"));
    for (let index = 0; index < MAX_FILES; index += 1)
      writeFileSync(join(root, "assets", `${index}`), "");
    expect(findAssets(join(root, "assets"))).toHaveLength(MAX_FILES);
    writeFileSync(join(root, "assets/one-more"), "");
    expect(() => findAssets(join(root, "assets"))).toThrow(
      `assets holds more than ${MAX_FILES} files, more than an update may`,
    );
  });
});

describe("writePackage", () => {
  test("writes the bundle, every asset and the manifest that describes them", () => {
    const { root, contents } = app({
      "assets/logo.png": "logo",
      "assets/icons/x.jpg": "x",
    });
    const out = join(root, "dist/update");
    const manifest = writePackage(out, contents);
    expect(manifest).toEqual({
      app: "com.example.notes",
      sequence: 3,
      ...RUNNER,
      bundle: entryFor("bundle.js", contents.bundle),
      files: [
        entryFor("assets/icons/x.jpg", Buffer.from("x")),
        entryFor("assets/logo.png", Buffer.from("logo")),
      ],
    });
    expect(readFileSync(join(out, "manifest.json"), "utf8")).toBe(
      manifestText(manifest),
    );
    expect(parseManifest(readFileSync(join(out, "manifest.json")))).toEqual(
      manifest,
    );
    expect(readFileSync(join(out, "bundle.js"), "utf8")).toBe(
      "globalThis.ok = true;\n",
    );
    expect(readFileSync(join(out, "assets/icons/x.jpg"), "utf8")).toBe("x");
    // Nothing is left beside it.
    expect(readdirSync(join(root, "dist"))).toEqual(["update"]);
  });

  test("an empty out directory is replaced; any other is refused untouched", () => {
    const { root, contents } = app({ "out/keep.txt": "mine" });
    mkdirSync(join(root, "empty"));
    writePackage(join(root, "empty"), contents);
    expect(readdirSync(join(root, "empty")).sort()).toEqual([
      "bundle.js",
      "manifest.json",
    ]);
    expect(() => writePackage(join(root, "out"), contents)).toThrow(
      `${join(root, "out")} already exists and is not an empty directory; remove it or pass another --out`,
    );
    writeFileSync(join(root, "file"), "");
    expect(() => writePackage(join(root, "file"), contents)).toThrow(
      "already exists and is not an empty directory",
    );
    expect(readdirSync(join(root, "out"))).toEqual(["keep.txt"]);
    expect(readdirSync(root).sort()).toEqual(["empty", "file", "out"]);
  });

  test("a bundle over MAX_BUNDLE_BYTES is refused before anything is written", () => {
    const { root, contents } = app();
    const bundle = Buffer.alloc(MAX_BUNDLE_BYTES + 1);
    expect(() =>
      writePackage(join(root, "out"), { ...contents, bundle }),
    ).toThrow(
      `the bundle is ${MAX_BUNDLE_BYTES + 1} bytes, more than an update may (${MAX_BUNDLE_BYTES})`,
    );
    expect(readdirSync(root)).toEqual([]);
  });

  test("assets over MAX_TOTAL_BYTES together are refused before anything is written", () => {
    const { root, contents } = app();
    mkdirSync(join(root, "assets"));
    for (let index = 0; index < 32; index += 1) {
      writeFileSync(join(root, "assets", `${index}`), "");
      truncateSync(join(root, "assets", `${index}`), MAX_ASSET_BYTES);
    }
    expect(() => writePackage(join(root, "out"), contents)).toThrow(
      "more than an update may (268435456)",
    );
    expect(readdirSync(root)).toEqual(["assets"]);
  });

  test.each([
    ["an app id", { app: "" }, "app must be a reverse-DNS name"],
    ["a sequence", { sequence: 0 }, "sequence must be a positive"],
    [
      "runner versions",
      { runner: { protocol: -1, hostInterface: 3 } },
      "protocol must be a whole number",
    ],
  ])(
    "%s publish would refuse is refused, and nothing is written",
    (_, change, message) => {
      const { root, contents } = app({ "assets/a.png": "a" });
      expect(() =>
        writePackage(join(root, "out"), { ...contents, ...change }),
      ).toThrow(message);
      expect(readdirSync(root)).toEqual(["assets"]);
    },
  );

  test("an out directory that cannot be written ends in one UpdateError line", () => {
    const { root, contents } = app();
    mkdirSync(join(root, "locked"));
    chmodSync(join(root, "locked"), 0o500);
    const out = join(root, "locked/update");
    try {
      expect(() => writePackage(out, contents)).toThrow(
        new UpdateError(`writing the package ${out} failed (EACCES)`),
      );
    } finally {
      chmodSync(join(root, "locked"), 0o700);
    }
  });

  test("an asset the package cannot carry leaves nothing behind", () => {
    const { root, contents } = app({ "assets/a b.png": "x" });
    expect(() => writePackage(join(root, "dist/update"), contents)).toThrow(
      "assets/a b.png cannot ship in an update",
    );
    expect(readdirSync(root)).toEqual(["assets"]);
  });
});

describe("openPackage and readListed", () => {
  test("open what writePackage wrote and return the listed bytes", () => {
    const out = built({ "assets/logo.png": "logo" });
    const { manifest, manifestBytes } = openPackage(out);
    expect(manifestBytes.toString()).toBe(manifestText(manifest));
    const [logo] = manifest.files;
    expect(logo).toBeDefined();
    if (logo === undefined) return;
    expect(readListed(out, logo).toString()).toBe("logo");
    expect(readListed(out, manifest.bundle).toString()).toBe(
      "globalThis.ok = true;\n",
    );
  });

  test.each([
    [
      "a file it does not list",
      (out: string) => writeFileSync(join(out, "assets/extra.png"), ""),
      "assets/extra.png is in the package but not in its manifest",
    ],
    [
      "a listed file that is missing",
      (out: string) => rmSync(join(out, "assets/logo.png")),
      "assets/logo.png is in the manifest but not in the package",
    ],
    [
      "a file beside the package's own",
      (out: string) => writeFileSync(join(out, "notes.txt"), ""),
      "notes.txt is not part of an update package",
    ],
    [
      "a signature already",
      (out: string) => writeFileSync(join(out, "manifest.sig"), ""),
      "already holds manifest.sig",
    ],
    [
      "a manifest edited by hand",
      (out: string) => {
        const path = join(out, "manifest.json");
        writeFileSync(path, readFileSync(path, "utf8").replace("\n", "\r\n"));
      },
      "is not in the form dekto build writes",
    ],
    [
      "a symlinked asset",
      (out: string) => {
        rmSync(join(out, "assets/logo.png"));
        symlinkSync(join(out, "bundle.js"), join(out, "assets/logo.png"));
      },
      "assets/logo.png is a symlink",
    ],
  ])("a package with %s is refused", (_, change, message) => {
    const out = built({ "assets/logo.png": "logo" });
    change(out);
    expect(() => openPackage(out)).toThrow(UpdateError);
    expect(() => openPackage(out)).toThrow(message);
  });

  test.each([
    ["changed", "LOGO", "does not have the sha256 the manifest states"],
    ["shorter", "log", "is 3 bytes, but the manifest says 4"],
    ["longer", "logos", "is more than 4 bytes, more than the manifest says"],
  ])("a listed file whose bytes %s is refused", (_, bytes, message) => {
    const out = built({ "assets/logo.png": "logo" });
    const { manifest } = openPackage(out);
    writeFileSync(join(out, "assets/logo.png"), bytes);
    const [logo] = manifest.files;
    if (logo === undefined) throw new Error("the package lists its logo");
    expect(() => readListed(out, logo)).toThrow(message);
  });

  test("a bundle swapped for a symlink is refused", () => {
    const out = built();
    const { manifest } = openPackage(out);
    rmSync(join(out, "bundle.js"));
    writeFileSync(join(out, "other.js"), "globalThis.ok = true;\n");
    symlinkSync(join(out, "other.js"), join(out, "bundle.js"));
    expect(() => readListed(out, manifest.bundle)).toThrow(
      "bundle.js is a symlink",
    );
  });

  test("a directory that is not there is refused", () => {
    expect(() => openPackage(join(temporaryDirectory(), "none"))).toThrow(
      "is not a directory",
    );
  });
});
