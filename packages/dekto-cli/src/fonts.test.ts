import {
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  truncateSync,
} from "node:fs";
import { join } from "node:path";
import { describe, expect, onTestFinished, test, vi } from "vitest";
import { AppSources } from "./app-sources.js";
import { BundleFiles } from "./bundle-files.js";
import { fontWarnings } from "./fonts.js";
import type { RebuildOptions } from "./rebuilds.js";
import type { SessionInput } from "./session.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import {
  MAX_FONT_BYTES,
  MAX_FONT_FACES,
  MAX_FONT_FAMILIES,
  MAX_FONT_TOTAL_BYTES,
} from "./update-limits.js";
import { UpdateError } from "./update-manifest.js";
import { checkContents, writePackage } from "./update-package.js";
import { watchBuilds } from "./watch.js";

// `dekto build` and `dekto package` refuse, and `dekto dev` warns of, the font mistakes the
// runner would skip at launch. Faces are the OFL fixtures in fixtures/fonts/; bad ones are
// those bytes patched here.

const rebuilds: RebuildOptions[] = [];

// The dev build is started by hand, as in watch.test.ts.
vi.mock("./rebuilds.js", () => ({
  Rebuilds: class {
    constructor(options: RebuildOptions) {
      rebuilds.push(options);
    }

    start() {}

    stop() {}
  },
}));

const fixture = (name: string) =>
  readFileSync(new URL(`../../../fixtures/fonts/${name}`, import.meta.url));

const INTER = fixture("Inter-Regular.ttf");
const FIRA = fixture("FiraMono-Medium.ttf");
const GARAMOND = fixture("EBGaramond12-Italic.otf");
const HEBREW = fixture("NotoSansHebrew.ttf");

/** A copy of `bytes` with its first four bytes replaced by `head`. */
function withHead(bytes: Buffer, head: string): Buffer {
  const copy = Buffer.from(bytes);
  copy.write(head, 0, "latin1");
  return copy;
}

/** An app whose `assets` holds these files; returns the assets directory. */
function assetsOf(
  files: Readonly<Record<string, string | Uint8Array>>,
): string {
  const root = temporaryDirectory();
  writeFiles(root, files);
  return join(root, "assets");
}

/** What `dekto build` and `dekto package` do with these assets. */
function check(files: Readonly<Record<string, string | Uint8Array>>) {
  return () =>
    checkContents(Buffer.from("globalThis.ok = 1;\n"), assetsOf(files));
}

/** The messages `dekto dev` prints for these assets. */
function warned(
  files: Readonly<Record<string, string | Uint8Array>>,
): string[] {
  return fontWarnings(assetsOf(files)).map(({ message }) => message);
}

/**
 * Writes `count` faces of `size` bytes, each only a CFF magic and zeros, in `families`
 * folders. The files are sparse.
 */
function sparseFaces(
  assets: string,
  {
    count,
    size,
    families = 1,
  }: { count: number; size: number; families?: number },
): void {
  for (let index = 0; index < count; index++) {
    const path = `fonts/Family${index % families}/Face${index}.otf`;
    writeFiles(assets, { [path]: "OTTO" });
    truncateSync(join(assets, path), size);
  }
}

const GOOD = {
  "assets/fonts/Inter/Inter-Regular.ttf": INTER,
  "assets/fonts/Inter/OFL.txt": "licence",
  "assets/fonts/Fira-Mono/FiraMono-Medium.TTF": FIRA,
  "assets/fonts/EB_Garamond/EBGaramond12-Italic.otf": GARAMOND,
  "assets/fonts/Hebrew/NotoSansHebrew.ttf": HEBREW,
  "assets/fonts/Hebrew/static/Unused.woff2": "ignored below a family",
  "assets/fonts/Hebrew/Old.ttf/Unused.ttf": "a folder is no face",
  "assets/fonts/.DS_Store": "",
  "assets/fonts/_licenses/OFL.txt": "a folder without faces is no family",
};

describe("dekto build and dekto package", () => {
  test("ship TrueType and CFF faces in family folders, with other files", () => {
    const found = check(GOOD)();
    expect(found.map(({ path }) => path)).toContain(
      "assets/fonts/EB_Garamond/EBGaramond12-Italic.otf",
    );
    expect(found).toHaveLength(Object.keys(GOOD).length);
  });

  test("refuse a face directly in assets/fonts", () => {
    expect(check({ "assets/fonts/Inter.ttf": INTER })).toThrow(
      new UpdateError(
        "assets/fonts/Inter.ttf: the runner loads faces only from a family folder, assets/fonts/<Family>/Inter.ttf",
      ),
    );
    expect(check({ "assets/fonts/Inter.woff2": "w" })).toThrow(
      "assets/fonts/Inter.woff2: the runner loads faces only from a family folder",
    );
  });

  test.each([
    "1Inter",
    "Inter.Display",
    "Inter@2x",
    "Inter+",
    `A${"b".repeat(32)}`,
  ])("refuse the family folder %s, which breaks the name grammar", (name) => {
    expect(check({ [`assets/fonts/${name}/Face.ttf`]: INTER })).toThrow(
      `assets/fonts/${name}: a font family folder's name is an ASCII letter, then at most 31 ASCII letters, digits, - or _`,
    );
  });

  test("accept a family name of 32 bytes", () => {
    expect(
      check({ [`assets/fonts/A${"b".repeat(31)}/Face.ttf`]: INTER }),
    ).not.toThrow();
  });

  test.each(["system", "System", "MONOSPACE", "monoSpace"])(
    "refuse the reserved family folder %s",
    (name) => {
      expect(check({ [`assets/fonts/${name}/Face.ttf`]: INTER })).toThrow(
        `assets/fonts/${name}: system and monospace are generic families, so no folder may take either name in any case`,
      );
    },
  );

  test.each(["ttc", "otc", "woff", "woff2", "dfont", "WOFF2"])(
    "refuse a .%s file in a family folder",
    (extension) => {
      expect(
        check({ [`assets/fonts/Inter/Inter.${extension}`]: "font" }),
      ).toThrow(
        `assets/fonts/Inter/Inter.${extension}: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf`,
      );
    },
  );

  test.each([
    ["wOFF", ": it is a WOFF font; convert it to .ttf or .otf"],
    ["wOF2", ": it is a WOFF2 font; convert it to .ttf or .otf"],
    [
      "ttcf",
      ": it is a font collection; split it into one .ttf or .otf file per face",
    ],
    ["true", ""],
    ["\u0000\u0001\u0000\u0001", ""],
  ])("refuse a .ttf that starts with %j", (head, hint) => {
    expect(
      check({ "assets/fonts/Inter/Inter.ttf": withHead(INTER, head) }),
    ).toThrow(
      new UpdateError(
        `assets/fonts/Inter/Inter.ttf: not a TrueType or OpenType face, which starts with 00 01 00 00 or OTTO${hint}`,
      ),
    );
  });

  test.each(["", "OTT"])(
    "refuse a face of %j, shorter than its magic",
    (bytes) => {
      expect(check({ "assets/fonts/Inter/Inter.otf": bytes })).toThrow(
        "assets/fonts/Inter/Inter.otf: not a TrueType or OpenType face",
      );
    },
  );

  test(`refuse more than ${MAX_FONT_FACES} faces`, () => {
    const assets = assetsOf({});
    sparseFaces(assets, { count: MAX_FONT_FACES, size: 4 });
    const bundle = Buffer.from("1;");
    expect(() => checkContents(bundle, assets)).not.toThrow();
    sparseFaces(assets, { count: MAX_FONT_FACES + 1, size: 4 });
    expect(() => checkContents(bundle, assets)).toThrow(
      new UpdateError(
        `assets/fonts holds ${MAX_FONT_FACES + 1} faces, more than an app may load (${MAX_FONT_FACES})`,
      ),
    );
  });

  test(`refuse more than ${MAX_FONT_FAMILIES} families`, () => {
    const assets = assetsOf({});
    const bundle = Buffer.from("1;");
    sparseFaces(assets, {
      count: MAX_FONT_FAMILIES,
      size: 4,
      families: MAX_FONT_FAMILIES,
    });
    // A folder with no .ttf or .otf face declares no family.
    writeFiles(assets, { "fonts/Extra/OFL.txt": "licence" });
    expect(() => checkContents(bundle, assets)).not.toThrow();
    writeFiles(assets, { "fonts/Extra/Extra.woff2": "font" });
    expect(fontWarnings(assets).map(({ message }) => message)).toEqual([
      "assets/fonts/Extra/Extra.woff2: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf",
    ]);
    rmSync(join(assets, "fonts/Extra/Extra.woff2"));
    writeFiles(assets, { "fonts/Extra/Extra.ttf": INTER });
    expect(() => checkContents(bundle, assets)).toThrow(
      new UpdateError(
        `assets/fonts holds ${MAX_FONT_FAMILIES + 1} families, more than an app may declare (${MAX_FONT_FAMILIES})`,
      ),
    );
  });

  test(`refuse faces of more than ${MAX_FONT_TOTAL_BYTES} bytes in all`, () => {
    const count = MAX_FONT_TOTAL_BYTES / MAX_FONT_BYTES;
    const assets = assetsOf({});
    const bundle = Buffer.from("1;");
    sparseFaces(assets, { count, size: MAX_FONT_BYTES });
    expect(() => checkContents(bundle, assets)).not.toThrow();
    writeFiles(assets, { "fonts/Family0/Tiny.otf": "OTTO" });
    expect(() => checkContents(bundle, assets)).toThrow(
      new UpdateError(
        `the faces in assets/fonts are ${MAX_FONT_TOTAL_BYTES + 4} bytes, more than an app may load (${MAX_FONT_TOTAL_BYTES})`,
      ),
    );
  });

  test("a refused font writes no package", () => {
    const root = temporaryDirectory();
    writeFiles(root, { "assets/fonts/Inter/Inter.woff2": "font" });
    const out = join(root, "out");
    expect(() =>
      writePackage(out, {
        app: "com.example.notes",
        sequence: 1,
        runner: { protocol: 64, hostInterface: 7 },
        bundle: Buffer.from("1;"),
        assets: join(root, "assets"),
      }),
    ).toThrow("assets/fonts/Inter/Inter.woff2: the runner loads only .ttf");
    expect(readdirSync(root)).toEqual(["assets"]);
  });
});

describe("dekto dev", () => {
  test("warns of every problem: faces outside a family, then each family in path order", () => {
    expect(
      warned({
        ...GOOD,
        "assets/fonts/Lora.otf": GARAMOND,
        "assets/fonts/system/Face.ttf": INTER,
        "assets/fonts/Inter/Inter-Bold.woff2": "font",
        "assets/fonts/Inter/Inter-Italic.ttf": withHead(INTER, "wOF2"),
      }),
    ).toEqual([
      "assets/fonts/Lora.otf: the runner loads faces only from a family folder, assets/fonts/<Family>/Lora.otf",
      "assets/fonts/Inter/Inter-Bold.woff2: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf",
      "assets/fonts/Inter/Inter-Italic.ttf: not a TrueType or OpenType face, which starts with 00 01 00 00 or OTTO: it is a WOFF2 font; convert it to .ttf or .otf",
      "assets/fonts/system: system and monospace are generic families, so no folder may take either name in any case",
    ]);
  });

  test("warns of a face over the size cap, which no package check reaches in dev", () => {
    const assets = assetsOf({});
    sparseFaces(assets, { count: 1, size: MAX_FONT_BYTES });
    expect(fontWarnings(assets)).toEqual([]);
    sparseFaces(assets, { count: 1, size: MAX_FONT_BYTES + 1 });
    expect(fontWarnings(assets).map(({ message }) => message)).toEqual([
      `assets/fonts/Family0/Face0.otf: ${MAX_FONT_BYTES + 1} bytes, more than a face may be (${MAX_FONT_BYTES})`,
    ]);
  });

  test("has no warnings without assets, fonts or problems", () => {
    expect(fontWarnings(null)).toEqual([]);
    expect(fontWarnings(join(temporaryDirectory(), "assets"))).toEqual([]);
    expect(warned({ "assets/fonts": "a file" })).toEqual([]);
    expect(warned(GOOD)).toEqual([]);
  });

  test("checks no symlink, which the runner does not load from a dev directory either", () => {
    const assets = assetsOf({
      "assets/elsewhere/Bad.ttf": "bad",
      "assets/fonts/Inter/Inter.woff2": "font",
    });
    symlinkSync(
      join(assets, "elsewhere/Bad.ttf"),
      join(assets, "fonts/Inter/Bad.ttf"),
    );
    symlinkSync(join(assets, "elsewhere"), join(assets, "fonts/Linked"));
    expect(fontWarnings(assets).map(({ message }) => message)).toEqual([
      "assets/fonts/Inter/Inter.woff2: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf",
    ]);
  });

  test("prints font warnings with a build that succeeds", async () => {
    const app = temporaryDirectory();
    writeFiles(app, {
      "src/index.ts": 'console.log("hello");',
      "assets/fonts/Inter/Inter.woff2": "font",
    });
    const reports: SessionInput[] = [];
    const stop = await watchBuilds({
      settings: { app, entry: join(app, "src/index.ts") },
      files: new BundleFiles(join(app, "cache")),
      sources: new AppSources(app),
      refresh: null,
      base: () => null,
      report: (report) => reports.push(report),
    });
    onTestFinished(stop);
    const started = rebuilds.pop();
    if (started === undefined) throw new Error("nothing was started");
    expect(await started.build()).toMatchObject({ succeeded: true });
    const built = reports.find(({ type }) => type === "build_succeeded");
    expect(built).toMatchObject({
      assets: join(app, "assets"),
      warnings: [
        {
          kind: "warning",
          title: "Font warning",
          message:
            "assets/fonts/Inter/Inter.woff2: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf",
        },
      ],
    });
  });
});
