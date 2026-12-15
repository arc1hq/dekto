import { generateKeyPairSync } from "node:crypto";
import {
  chmodSync,
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  symlinkSync,
  truncateSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, join } from "node:path";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
import { ConfigError } from "./config.js";
import { ICONSET_ENTRIES, MAX_PNG_ICON_BYTES } from "./icon.js";
import { infoPlist } from "./info-plist.js";
import { launchSettingsBytes } from "./launch-settings.js";
import { PackageError } from "./macos-bundle.js";
import {
  ModuleTypesFileError,
  type ModuleTypesOutcome,
  type ModuleTypesRequest,
} from "./module-types-file.js";
import type { Rename, Run } from "./package.js";
import {
  app,
  CONFIG,
  DEKTO_RUNNER,
  fakeRun,
  LAYOUT,
  MADE_ICNS,
  type Options,
  packageAt,
  packagedOnce,
  RUNNER,
  refusedBeforeWork,
  snapshot,
  tree,
  versionsJson,
} from "./package.test-helper.js";
import { png } from "./png.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { publicKeyText } from "./update-keys.js";

// `dekto package` with fake tools (package.test-helper.ts), so it runs on any platform;
// the darwin-only test with the real codesign is in package-real.test.ts, and Developer
// ID signing and --zip are in package-signing.test.ts.

// As in update-build.test.ts: pnpm's shims put this repository's packages in NODE_PATH.
beforeAll(() => void vi.stubEnv("NODE_PATH", ""));

afterAll(() => void vi.unstubAllEnvs());

test("makes <Name>.app in dist, signs it ad hoc and verifies it, and leaves nothing else", async () => {
  const paths = app();
  const { run, calls, asked } = fakeRun();
  const result = await packageAt(paths, { run });
  const target = join(paths.root, "dist/Notes.app");
  expect(result).toEqual({
    type: "packaged",
    app: target,
    name: "Notes",
    version: "1.2.0",
    build: "1.2.0",
    warnings: [],
  });
  expect(tree(join(paths.root, "dist"))).toEqual(LAYOUT);
  // Signed where it was made, before it was moved into place.
  expect(calls).toHaveLength(2);
  const [sign, verify] = calls;
  const staged = sign?.[1][3] ?? "";
  expect(staged).toMatch(
    new RegExp(`^${paths.root}/dist/\\.package-[^/]+/Notes\\.app$`),
  );
  expect(calls).toEqual([
    ["codesign", ["--force", "--sign", "-", staged]],
    ["codesign", ["--verify", "--strict", staged]],
  ]);
  expect(verify).toBeDefined();
  // The runner was asked its versions once, before anything was made.
  expect(asked).toEqual([[paths.runner, ["--version", "--json"]]]);
  const contents = join(target, "Contents");
  expect(readFileSync(join(contents, "Info.plist"), "utf8")).toBe(
    infoPlist({
      identifier: "com.example.notes",
      name: "Notes",
      version: "1.2.0",
      build: "1.2.0",
      minimumSystemVersion: "11.0",
    }),
  );
  const executable = join(contents, "MacOS/Notes");
  expect(readFileSync(executable)).toEqual(RUNNER);
  expect(lstatSync(executable).mode & 0o777).toBe(0o755);
  expect(
    readFileSync(join(contents, "Resources/dekto/launch.json"), "utf8"),
  ).toBe(
    '{\n  "format": 1,\n  "app": "com.example.notes",\n  "name": "Notes",\n  "window": {\n    "title": "Notes",\n    "width": 640,\n    "titlebar": "transparent:40"\n  }\n}\n',
  );
  const dekto = join(contents, "Resources/dekto/package");
  const bundle = readFileSync(join(dekto, "bundle.js"), "utf8");
  expect(bundle).toContain('"hello from the app"');
  expect(bundle).not.toContain("developmentOnly");
  expect(bundle).not.toContain("sourceMappingURL");
  expect(readFileSync(join(dekto, "assets/logo.png"), "utf8")).toBe("logo");
  expect(readFileSync(join(dekto, "assets/icons/a.png"), "utf8")).toBe("a");
});

test("the name is dekto.name, else the title; --build is CFBundleVersion", async () => {
  const paths = app();
  const result = await packageAt(paths, {
    dekto: { ...CONFIG, name: "Field Notes" },
    build: "42",
  });
  expect(result).toMatchObject({
    type: "packaged",
    app: join(paths.root, "dist/Field Notes.app"),
    build: "42",
  });
  const contents = join(paths.root, "dist/Field Notes.app/Contents");
  expect(existsSync(join(contents, "MacOS/Field Notes"))).toBe(true);
  const plist = readFileSync(join(contents, "Info.plist"), "utf8");
  expect(plist).toContain(
    "<key>CFBundleName</key>\n\t<string>Field Notes</string>",
  );
  expect(plist).toContain(
    "<key>CFBundleShortVersionString</key>\n\t<string>1.2.0</string>",
  );
  expect(plist).toContain("<key>CFBundleVersion</key>\n\t<string>42</string>");
  // The window title is still the title, and launch.json names the app as Info.plist does.
  const launch = readFileSync(
    join(contents, "Resources/dekto/launch.json"),
    "utf8",
  );
  expect(launch).toContain('"title": "Notes"');
  expect(launch).toContain('"name": "Field Notes"');
});

test("launch.json holds only the window members the config sets", async () => {
  const paths = app();
  await packageAt(paths, { dekto: { app: "com.example.notes", name: "N" } });
  expect(
    readFileSync(
      join(paths.root, "dist/N.app/Contents/Resources/dekto/launch.json"),
    ),
  ).toEqual(launchSettingsBytes({ app: "com.example.notes", name: "N" }, {}));
});

test.each<[string, Options, Error]>([
  [
    "another platform",
    { platform: "linux" },
    new PackageError(
      "dekto package makes macOS apps and signs them with macOS's codesign, so it runs on macOS only, not linux",
    ),
  ],
  [
    "no app id",
    { dekto: { title: "Notes" } },
    new ConfigError(
      'a packaged app needs an id: set package.json "dekto".app, for example "com.example.notes"',
    ),
  ],
  [
    "no name and no title",
    { dekto: { app: "com.example.notes" } },
    new ConfigError(
      'a packaged app needs a name: set package.json "dekto".name (or "dekto".title) to 1 to 128 UTF-8 bytes, also decomposed (NFD), without "/", ":" or control characters, not starting with "." and without leading or trailing spaces',
    ),
  ],
  [
    "a title that cannot name the app",
    { dekto: { app: "com.example.notes", title: "Notes: 2026" } },
    new ConfigError(
      'package.json "dekto".title holds "/" or ":", so it cannot name the app; set package.json "dekto".name to 1 to 128 UTF-8 bytes, also decomposed (NFD), without "/", ":" or control characters, not starting with "." and without leading or trailing spaces',
    ),
  ],
  [
    "no version",
    { version: undefined },
    new ConfigError(
      `package.json "version" must be one to three dot-separated whole numbers without leading zeros, such as 1.2.0: it is the app's version`,
    ),
  ],
  [
    "a version that is a number",
    { version: 1 },
    new ConfigError(
      `package.json "version" must be one to three dot-separated whole numbers without leading zeros, such as 1.2.0: it is the app's version`,
    ),
  ],
  [
    "a prerelease version",
    { version: "1.0.0-beta.1" },
    new ConfigError(
      `package.json "version" is 1.0.0-beta.1; it must be one to three dot-separated whole numbers without leading zeros, such as 1.2.0: it is the app's version`,
    ),
  ],
  [
    "a title too long for launch.json",
    { dekto: { ...CONFIG, name: "Notes", title: "x".repeat(16 * 1024) } },
    new PackageError(
      `launch.json would be ${16 * 1024 + 154} bytes, more than the runner reads (16384); shorten package.json "dekto".title`,
    ),
  ],
])("%s is refused before any work", async (_, options, error) => {
  await refusedBeforeWork(app(), options, error);
});

test("--out outside the app is refused before any work", async () => {
  const paths = app();
  const elsewhere = realpathSync(temporaryDirectory());
  for (const out of [join(elsewhere, "dist"), join(paths.root, "../x/y")])
    await refusedBeforeWork(
      paths,
      { out },
      new PackageError(
        `--out ${out} resolves to ${out}, outside the app ${paths.root}; dekto package writes only inside the app`,
      ),
    );
  expect(readdirSync(elsewhere)).toEqual([]);
});

test("a symlink that leaves the app is refused, whether dist or an ancestor of --out", async () => {
  const paths = app();
  const elsewhere = realpathSync(temporaryDirectory());
  symlinkSync(elsewhere, join(paths.root, "dist"));
  const refusal = (name: string, resolved: string) =>
    new PackageError(
      `${name} resolves to ${resolved}, outside the app ${paths.root}; dekto package writes only inside the app`,
    );
  let asked = false;
  const runner = async () => {
    asked = true;
    return paths.runner;
  };
  await expect(packageAt(paths, { runner })).rejects.toThrow(
    refusal("dist", elsewhere),
  );
  const out = join(paths.root, "dist/release/new");
  await expect(packageAt(paths, { out, runner })).rejects.toThrow(
    refusal(`--out ${out}`, join(elsewhere, "release/new")),
  );
  expect(asked).toBe(false);
  expect(readdirSync(elsewhere)).toEqual([]);
});

test("--out may be any directory inside the app, made if missing, through symlinks that stay inside", async () => {
  const paths = app();
  mkdirSync(join(paths.root, "build"));
  symlinkSync(join(paths.root, "build"), join(paths.root, "release"));
  const result = await packageAt(paths, {
    out: join(paths.root, "release/mac/arm64"),
  });
  expect(result).toMatchObject({
    type: "packaged",
    app: join(paths.root, "build/mac/arm64/Notes.app"),
  });
  expect(tree(join(paths.root, "build/mac/arm64"))).toEqual(LAYOUT);
  expect(await packageAt(paths, { out: paths.root })).toMatchObject({
    type: "packaged",
    app: join(paths.root, "Notes.app"),
  });
});

test("an existing <Name>.app that dekto package did not write is refused and left alone", async () => {
  const paths = app();
  const target = join(paths.root, "dist/Notes.app");
  const refusal = new PackageError(
    `${target} exists, but dekto package did not write it (it has no Contents/Resources/dekto/launch.json); remove it yourself or pass another --out`,
  );
  writeFiles(target, { "Contents/Info.plist": "mine" });
  await expect(packageAt(paths)).rejects.toThrow(refusal);
  expect(tree(join(paths.root, "dist"))).toEqual([
    "Notes.app/",
    "Notes.app/Contents/",
    "Notes.app/Contents/Info.plist",
  ]);
  // A directory in the marker's place is not the marker.
  mkdirSync(join(target, "Contents/Resources/dekto/launch.json"), {
    recursive: true,
  });
  await expect(packageAt(paths)).rejects.toThrow(refusal);
  // Nor is a symlink to an app that has one.
  const other = app();
  await packageAt(other);
  renameSync(target, join(paths.root, "mine"));
  symlinkSync(join(other.root, "dist/Notes.app"), target);
  await expect(packageAt(paths)).rejects.toThrow(refusal);
  expect(lstatSync(target).isSymbolicLink()).toBe(true);
  // Nor a plain file.
  unlinkSync(target);
  writeFileSync(target, "mine");
  await expect(packageAt(paths)).rejects.toThrow(refusal);
  expect(readFileSync(target, "utf8")).toBe("mine");
});

test("an app may be named as the staging directory's own entries are", async () => {
  const paths = app();
  for (const name of ["previous", "Notes"]) {
    const dekto = { ...CONFIG, name };
    await packageAt(paths, { dekto });
    expect(await packageAt(paths, { dekto, version: "2.0" })).toMatchObject({
      type: "packaged",
      app: join(paths.root, `dist/${name}.app`),
    });
  }
  expect(readdirSync(join(paths.root, "dist")).sort()).toEqual([
    "Notes.app",
    "previous.app",
  ]);
});

test("--out that is, or is below, a file is refused before any work", async () => {
  const paths = app();
  writeFileSync(join(paths.root, "notes.txt"), "x");
  const file = join(paths.root, "notes.txt");
  await refusedBeforeWork(
    paths,
    { out: file },
    new PackageError(`--out ${file} names ${file}, which is not a directory`),
  );
  await refusedBeforeWork(
    paths,
    { out: join(file, "x/y") },
    new PackageError(
      `--out ${join(file, "x/y")} names ${file} as a directory, which is not a directory`,
    ),
  );
});

test("an app dekto package wrote is replaced as a whole", async () => {
  const paths = app();
  await packageAt(paths);
  const target = join(paths.root, "dist/Notes.app");
  writeFiles(target, { "Contents/Resources/stale.txt": "old" });
  writeFiles(paths.root, {
    "src/index.tsx": 'import "dekto";\nglobalThis.two = "second";\n',
  });
  expect(await packageAt(paths, { version: "1.3" })).toMatchObject({
    type: "packaged",
    version: "1.3",
  });
  expect(tree(join(paths.root, "dist"))).toEqual(LAYOUT);
  expect(
    readFileSync(
      join(target, "Contents/Resources/dekto/package/bundle.js"),
      "utf8",
    ),
  ).toContain('"second"');
  expect(readFileSync(join(target, "Contents/Info.plist"), "utf8")).toContain(
    "<string>1.3</string>",
  );
});

test("an app named with a precomposed character has its executable named decomposed (NFD), and the name as written everywhere else", async () => {
  // Escapes keep the forms fixed: "\u00e9" is one code point, "e\u0301" two.
  const name = "H\u00e9llo";
  const decomposed = "He\u0301llo";
  const paths = app();
  const { run, calls } = fakeRun();
  const result = await packageAt(paths, { dekto: { ...CONFIG, name }, run });
  const target = join(paths.root, `dist/${name}.app`);
  expect(result).toMatchObject({ type: "packaged", app: target, name });
  // Listings return the bytes written, whatever the file system matches on lookup.
  expect(readdirSync(join(paths.root, "dist"))).toEqual([`${name}.app`]);
  expect(readdirSync(join(target, "Contents/MacOS"))).toEqual([decomposed]);
  expect(readFileSync(join(target, "Contents/MacOS", decomposed))).toEqual(
    RUNNER,
  );
  const plist = readFileSync(join(target, "Contents/Info.plist"), "utf8");
  expect(plist).toContain(
    `<key>CFBundleName</key>\n\t<string>${name}</string>\n\t<key>CFBundleDisplayName</key>\n\t<string>${name}</string>\n\t<key>CFBundleExecutable</key>\n\t<string>${decomposed}</string>\n`,
  );
  // The runner's menu names the app from launch.json's name, as CFBundleName has it: the
  // path it is started from may spell the name decomposed.
  const launch: unknown = JSON.parse(
    readFileSync(join(target, "Contents/Resources/dekto/launch.json"), "utf8"),
  );
  expect(launch).toMatchObject({ app: CONFIG.app, name });
  expect(calls[0]?.[1][3]).toMatch(new RegExp(`/${name}\\.app$`));
});

test.each([
  ["signing", ["--force", "--sign", "-"], "codesign --force --sign - failed"],
  ["verifying", ["--verify", "--strict"], "codesign --verify --strict failed"],
])(
  "a failure %s leaves the old app untouched and no staging behind",
  async (_, flags, message) => {
    const paths = app();
    const { target, before, files } = await packagedOnce(paths);
    writeFiles(paths.root, {
      "src/index.tsx": 'import "dekto";\nglobalThis.two = 2;\n',
    });
    const { run, calls } = fakeRun((args) => args[0] === flags[0]);
    await expect(packageAt(paths, { run })).rejects.toThrow(
      new PackageError(
        `${message} for Notes.app: Notes.app: a sealed resource is missing or invalid`,
      ),
    );
    // Nothing runs after the step that failed.
    expect(calls.at(-1)?.[1].slice(0, -1)).toEqual(flags);
    expect(files()).toEqual(before);
    expect(readdirSync(join(paths.root, "dist"))).toEqual(["Notes.app"]);
    expect(existsSync(target)).toBe(true);
  },
);

test("a failure moving the new app into place puts the old one back", async () => {
  const paths = app();
  const { target, before, files } = await packagedOnce(paths);
  let renames = 0;
  const rename: Rename = (from, to) => {
    renames += 1;
    if (renames === 2)
      throw Object.assign(new Error("busy"), { code: "EBUSY" });
    renameSync(from, to);
  };
  await expect(packageAt(paths, { rename })).rejects.toThrow(
    new PackageError(`moving the new app to ${target} failed (EBUSY)`),
  );
  expect(renames).toBe(3);
  expect(files()).toEqual(before);
  expect(readdirSync(join(paths.root, "dist"))).toEqual(["Notes.app"]);
});

test("if the old app cannot be put back either, the staging directory that holds it is kept", async () => {
  const paths = app();
  const { target, before } = await packagedOnce(paths);
  let renames = 0;
  const rename: Rename = (from, to) => {
    renames += 1;
    if (renames >= 2) throw Object.assign(new Error("busy"), { code: "EBUSY" });
    renameSync(from, to);
  };
  const failure = packageAt(paths, { rename });
  await expect(failure).rejects.toThrow(PackageError);
  const message = await failure.catch((error: Error) => error.message);
  const kept = /it is at (\S+\.previous\.app)$/.exec(`${message}`)?.[1] ?? "";
  expect(message).toBe(
    `the new app could not be moved to ${target}, and the app that was there could not be moved back; it is at ${kept}`,
  );
  expect(existsSync(target)).toBe(false);
  expect(snapshot(kept)).toEqual(before);
});

test("a runner that is not an arm64 Mach-O is refused before anything is written", async () => {
  const paths = app();
  writeFileSync(paths.runner, "#!/bin/sh\n");
  await expect(packageAt(paths)).rejects.toThrow(
    new PackageError(
      `the runner ${paths.runner} is not a Mach-O executable; pass an arm64 dekto-runner`,
    ),
  );
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});

test("a build error writes nothing and says where", async () => {
  const paths = app({ "src/index.tsx": 'import "dekto";\nconst = 1;\n' });
  const { run, calls } = fakeRun();
  const result = await packageAt(paths, { run });
  expect(result.type).toBe("failed");
  if (result.type !== "failed") return;
  expect(result.errors[0]).toMatchObject({
    kind: "build",
    frames: [
      expect.objectContaining({
        location: expect.objectContaining({ line: 2 }),
      }),
    ],
  });
  expect(calls).toEqual([]);
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});

test("an asset an app cannot carry is refused by name before anything is written", async () => {
  const paths = app({ "assets/my logo.png": "x" });
  await expect(packageAt(paths)).rejects.toThrow(
    "assets/my logo.png cannot ship in an update",
  );
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});

const ICON_LAYOUT = [
  ...LAYOUT,
  "Notes.app/Contents/Resources/AppIcon.icns",
].sort();

/** Info.plist of the test app, with or without its icon. */
function plistFor(icon: boolean): string {
  return infoPlist({
    identifier: "com.example.notes",
    name: "Notes",
    version: "1.2.0",
    build: "1.2.0",
    minimumSystemVersion: "11.0",
    ...(icon ? { iconFile: "AppIcon" } : {}),
  });
}

test("a PNG icon is scaled by sips and converted by iconutil in staging, into Resources/AppIcon.icns", async () => {
  const icon = png(1024);
  const paths = app({ "art/icon.png": icon });
  const fake = fakeRun();
  const sources: Buffer[] = [];
  const run: Run = (program, args) => {
    if (program === "sips") sources.push(readFileSync(args[3] ?? ""));
    return fake.run(program, args);
  };
  const result = await packageAt(paths, {
    dekto: { ...CONFIG, icon: "art/icon.png" },
    run,
  });
  expect(result).toMatchObject({ type: "packaged", warnings: [] });
  const staging = /^(.*)\/AppIcon\.png$/.exec(fake.calls[0]?.[1][3] ?? "")?.[1];
  expect(staging).toMatch(new RegExp(`^${paths.root}/dist/\\.package-[^/]+$`));
  const iconset = `${staging}/AppIcon.iconset`;
  const staged = `${staging}/Notes.app`;
  expect(fake.calls).toEqual([
    ...ICONSET_ENTRIES.map(({ file, pixels }) => [
      "sips",
      [
        "-z",
        `${pixels}`,
        `${pixels}`,
        `${staging}/AppIcon.png`,
        "--out",
        `${iconset}/${file}`,
      ],
    ]),
    [
      "iconutil",
      [
        "-c",
        "icns",
        iconset,
        "-o",
        `${staged}/Contents/Resources/AppIcon.icns`,
      ],
    ],
    ["codesign", ["--force", "--sign", "-", staged]],
    ["codesign", ["--verify", "--strict", staged]],
  ]);
  // sips read the bytes that were checked, from staging; nothing of it is in the app.
  expect(sources).toHaveLength(10);
  for (const source of sources) expect(source).toEqual(icon);
  expect(tree(join(paths.root, "dist"))).toEqual(ICON_LAYOUT);
  const contents = join(paths.root, "dist/Notes.app/Contents");
  expect(readFileSync(join(contents, "Resources/AppIcon.icns"))).toEqual(
    MADE_ICNS,
  );
  expect(readFileSync(join(contents, "Info.plist"), "utf8")).toBe(
    plistFor(true),
  );
});

test("an .icns icon is copied as new bytes and runs no tool but codesign", async () => {
  const icns = Buffer.concat([
    MADE_ICNS.subarray(0, 4),
    Buffer.from([0, 0, 0, 24]),
    Buffer.from("ic10\0\0\0\x10datadata", "latin1"),
  ]);
  const paths = app({ "Icon.ICNS": icns });
  symlinkSync(join(paths.root, "Icon.ICNS"), join(paths.root, "linked.icns"));
  const { run, calls } = fakeRun();
  await packageAt(paths, { dekto: { ...CONFIG, icon: "./linked.icns" }, run });
  expect(calls.map(([program]) => program)).toEqual(["codesign", "codesign"]);
  expect(tree(join(paths.root, "dist"))).toEqual(ICON_LAYOUT);
  const copied = join(
    paths.root,
    "dist/Notes.app/Contents/Resources/AppIcon.icns",
  );
  expect(readFileSync(copied)).toEqual(icns);
  expect(lstatSync(copied).isFile()).toBe(true);
  expect(
    readFileSync(
      join(paths.root, "dist/Notes.app/Contents/Info.plist"),
      "utf8",
    ),
  ).toBe(plistFor(true));
});

test("an app without an icon has no AppIcon.icns and no CFBundleIconFile", async () => {
  const paths = app({ "icon.png": png(1024) });
  await packageAt(paths);
  expect(tree(join(paths.root, "dist"))).toEqual(LAYOUT);
  expect(
    readFileSync(
      join(paths.root, "dist/Notes.app/Contents/Info.plist"),
      "utf8",
    ),
  ).toBe(plistFor(false));
});

test("a PNG icon under 1024 px is scaled up for its largest image, with a warning", async () => {
  const paths = app({ "icon.png": png(512) });
  const { run, calls } = fakeRun();
  const result = await packageAt(paths, {
    dekto: { ...CONFIG, icon: "icon.png" },
    run,
  });
  expect(result).toMatchObject({
    type: "packaged",
    warnings: [
      {
        kind: "warning",
        title: "The icon is scaled up",
        message:
          'package.json "dekto".icon icon.png is 512 px, so its 1024 px image (512 points at 2x) is scaled up from it; a 1024 px PNG is sharp on Retina displays',
      },
    ],
  });
  expect(calls.filter(([program]) => program === "sips")).toHaveLength(10);
});

test.each<
  [string, Readonly<Record<string, string | Uint8Array>>, string, string]
>([
  ["a missing icon", {}, "icon.png", "does not exist"],
  [
    "a missing directory on the way",
    { "icon.png": png(512) },
    "icon.png/icon.png",
    "does not exist",
  ],
  ["a directory", { "icon.png/x": "x" }, "icon.png", "is not a file"],
  [
    "a PNG that is not square",
    { "icon.png": png(1024, 512) },
    "icon.png",
    "is 1024×512 px; an icon must be square",
  ],
  [
    "a PNG too small",
    { "icon.png": png(256) },
    "icon.png",
    "is 256 px square; an icon must be at least 512 px (1024 px recommended)",
  ],
  [
    "a JPEG named .png",
    { "icon.png": Buffer.from([0xff, 0xd8, 0xff]) },
    "icon.png",
    "is not a PNG: it does not start with the PNG signature",
  ],
  [
    "a PNG named .icns",
    { "icon.icns": png(1024) },
    "icon.icns",
    'is not an .icns file: it does not start with "icns"',
  ],
  [
    "an .icns of the wrong length",
    { "icon.icns": Buffer.from("icns\0\0\0\x10x", "latin1") },
    "icon.icns",
    "is not an .icns file: it states 16 bytes but has 9",
  ],
])("%s is refused by name before any work", async (_, files, icon, problem) => {
  await refusedBeforeWork(
    app(files),
    { dekto: { ...CONFIG, icon } },
    new PackageError(`package.json "dekto".icon ${icon} ${problem}`),
  );
});

test("a PNG icon over the cap is refused by its size before it is read", async () => {
  const paths = app();
  const path = join(paths.root, "icon.png");
  writeFileSync(path, png(512));
  // Sparse and unreadable: the cap is checked on the file's size, before any read.
  truncateSync(path, MAX_PNG_ICON_BYTES + 1);
  chmodSync(path, 0o200);
  await refusedBeforeWork(
    paths,
    { dekto: { ...CONFIG, icon: "icon.png" } },
    new PackageError(
      `package.json "dekto".icon icon.png is ${MAX_PNG_ICON_BYTES + 1} bytes, more than 8388608 an icon may be`,
    ),
  );
});

test("an icon outside the app, by path or through a symlink, is refused before any work", async () => {
  const paths = app();
  const elsewhere = realpathSync(temporaryDirectory());
  writeFileSync(join(elsewhere, "icon.png"), png(1024));
  const outside = (icon: string) =>
    new PackageError(
      `package.json "dekto".icon ${icon} resolves to ${join(elsewhere, "icon.png")}, outside the app ${paths.root}; the icon must be inside the app`,
    );
  const relativePath = join("..", basename(elsewhere), "icon.png");
  await refusedBeforeWork(
    paths,
    { dekto: { ...CONFIG, icon: relativePath } },
    outside(relativePath),
  );
  symlinkSync(join(elsewhere, "icon.png"), join(paths.root, "icon.png"));
  await refusedBeforeWork(
    paths,
    { dekto: { ...CONFIG, icon: "icon.png" } },
    outside("icon.png"),
  );
  symlinkSync(elsewhere, join(paths.root, "art"));
  await refusedBeforeWork(
    paths,
    { dekto: { ...CONFIG, icon: "art/icon.png" } },
    outside("art/icon.png"),
  );
});

test.each([
  [
    "sips",
    "sips -z 64 64 failed for icon_32x32@2x.png",
    (args: readonly string[]) => args[1] === "64",
  ],
  [
    "iconutil",
    "iconutil -c icns failed for AppIcon.iconset",
    (_: readonly string[], program: string) => program === "iconutil",
  ],
])(
  "%s failing leaves the old app untouched and no staging behind",
  async (_, message, fails) => {
    const paths = app({ "icon.png": png(1024) });
    const { target, before, files } = await packagedOnce(paths);
    const { run, calls } = fakeRun(fails);
    await expect(
      packageAt(paths, { dekto: { ...CONFIG, icon: "icon.png" }, run }),
    ).rejects.toThrow(
      new PackageError(
        `${message}: Notes.app: a sealed resource is missing or invalid`,
      ),
    );
    expect(calls.some(([program]) => program === "codesign")).toBe(false);
    expect(files()).toEqual(before);
    expect(readdirSync(join(paths.root, "dist"))).toEqual(["Notes.app"]);
    expect(existsSync(target)).toBe(true);
  },
);

test.each<[string, Uint8Array | null, string]>([
  ["nothing", null, "reading the AppIcon.icns iconutil made failed (ENOENT)"],
  [
    "a file that is not an .icns",
    Buffer.from("icns"),
    'the AppIcon.icns iconutil made is not an .icns file: it does not start with "icns"',
  ],
])(
  "iconutil exiting with 0 having made %s is refused, and the old app stays",
  async (_, made, message) => {
    const paths = app({ "icon.png": png(1024) });
    const { before, files } = await packagedOnce(paths);
    const { run, calls } = fakeRun(undefined, made);
    await expect(
      packageAt(paths, { dekto: { ...CONFIG, icon: "icon.png" }, run }),
    ).rejects.toThrow(new PackageError(message));
    expect(calls.at(-1)?.[0]).toBe("iconutil");
    expect(files()).toEqual(before);
    expect(readdirSync(join(paths.root, "dist"))).toEqual(["Notes.app"]);
  },
);

/** fixtures/updates/hello: a package dekto publish signed with the test-only key. */
const HELLO = realpathSync(
  new URL("../../../fixtures/updates/hello", import.meta.url),
);

/** The test-only update key, as dekto keygen prints it. */
const TEST_KEY = readFileSync(
  new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
  "utf8",
);

/** The config of an app that updates: the fixture's app id and key, and a source. */
const UPDATING = {
  app: "dev.dekto.test",
  name: "Notes",
  updates: { key: TEST_KEY, source: "https://updates.example.com/notes" },
};

const HELLO_FILES = [
  "manifest.json",
  "manifest.sig",
  "bundle.js",
  "assets/pixel.png",
];

/** A copy of the fixture package that a test may change. */
function helloCopy(): string {
  const copy = join(realpathSync(temporaryDirectory()), "12");
  cpSync(HELLO, copy, { recursive: true });
  return copy;
}

test("with updates, --embed puts the signed package in byte for byte, builds nothing and writes the updates into launch.json", async () => {
  // An entry that does not build: the embedded package is the bundle.
  const paths = app({ "src/index.tsx": 'import "dekto";\nconst = 1;\n' });
  const { run, calls, asked } = fakeRun();
  const result = await packageAt(paths, {
    dekto: UPDATING,
    embed: HELLO,
    run,
  });
  const target = join(paths.root, "dist/Notes.app");
  expect(result).toEqual({
    type: "packaged",
    app: target,
    name: "Notes",
    version: "1.2.0",
    build: "1.2.0",
    embedded: 1,
    warnings: [],
  });
  const embedded = join(target, "Contents/Resources/dekto/package");
  expect(tree(embedded)).toEqual([
    "assets/",
    "assets/pixel.png",
    "bundle.js",
    "manifest.json",
    "manifest.sig",
  ]);
  for (const file of HELLO_FILES)
    expect(readFileSync(join(embedded, file))).toEqual(
      readFileSync(join(HELLO, file)),
    );
  expect(
    readFileSync(join(target, "Contents/Resources/dekto/launch.json")),
  ).toEqual(launchSettingsBytes(UPDATING, {}, UPDATING.updates));
  expect(calls.map(([program]) => program)).toEqual(["codesign", "codesign"]);
  expect(asked).toEqual([[paths.runner, ["--version", "--json"]]]);
});

test("a source is optional, and launch.json then has the key only", async () => {
  const paths = app();
  const updates = { key: TEST_KEY };
  await packageAt(paths, {
    dekto: { ...UPDATING, updates },
    embed: HELLO,
  });
  expect(
    readFileSync(
      join(paths.root, "dist/Notes.app/Contents/Resources/dekto/launch.json"),
    ),
  ).toEqual(launchSettingsBytes(UPDATING, {}, updates));
});

/** The public key of a key pair made now, which signed nothing. */
function otherKey(): string {
  return publicKeyText(generateKeyPairSync("ed25519").privateKey);
}

/** A copy of the fixture package with `change` made to it, for `UPDATING`. */
function changed(change: (copy: string) => void): Options {
  const copy = helloCopy();
  change(copy);
  return { dekto: UPDATING, embed: copy };
}

test.each<[string, () => Options, (embed: string) => Error]>([
  [
    "updates without --embed",
    () => ({ dekto: UPDATING }),
    () =>
      new ConfigError(
        'package.json "dekto".updates is set, so the app runs only an embedded package signed with its key: pass --embed <dir>, a package dekto publish wrote, such as --embed <source>/<sequence>',
      ),
  ],
  [
    "--embed without updates",
    () => ({ dekto: { app: "dev.dekto.test", name: "Notes" }, embed: HELLO }),
    () =>
      new ConfigError(
        '--embed needs package.json "dekto".updates: the public key the embedded package, and every update after it, is checked with',
      ),
  ],
  [
    "a package signed with another key",
    () => ({
      dekto: { ...UPDATING, updates: { key: otherKey() } },
      embed: HELLO,
    }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: manifest.sig does not verify with package.json "dekto".updates.key; embed a package dekto publish signed with that key's private key`,
      ),
  ],
  [
    "a package with a changed bundle byte",
    () =>
      changed((copy) => {
        const bundle = readFileSync(join(copy, "bundle.js"));
        bundle[0] = (bundle[0] ?? 0) ^ 1;
        writeFileSync(join(copy, "bundle.js"), bundle);
      }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: bundle.js does not have the sha256 the manifest states; embed the directory dekto publish wrote`,
      ),
  ],
  [
    "a package of another app",
    () => ({
      dekto: { ...UPDATING, app: "com.example.notes" },
      embed: HELLO,
    }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: the package is for the app dev.dekto.test, not com.example.notes (package.json "dekto".app); embed a package of this app`,
      ),
  ],
  [
    "a package without manifest.sig, as dekto build wrote it",
    () => changed((copy) => unlinkSync(join(copy, "manifest.sig"))),
    (embed) =>
      new PackageError(
        `--embed ${embed}: ${embed} has no manifest.sig, so it is not signed; embed the directory dekto publish wrote, not the one dekto build wrote`,
      ),
  ],
  [
    "a signature line that ends in a space",
    () =>
      changed((copy) => {
        const signature = readFileSync(join(copy, "manifest.sig"), "utf8");
        writeFileSync(join(copy, "manifest.sig"), signature.replace("\n", " "));
      }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: manifest.sig is not one base64 signature line, as dekto publish writes it`,
      ),
  ],
  [
    "a package with a file its manifest does not list",
    () => changed((copy) => writeFileSync(join(copy, "assets/extra.png"), "x")),
    (embed) =>
      new PackageError(
        `--embed ${embed}: assets/extra.png is in the package but not in its manifest; embed the directory dekto publish wrote`,
      ),
  ],
  [
    "a signature longer than one line",
    () =>
      changed((copy) => {
        const signature = readFileSync(join(copy, "manifest.sig"), "utf8");
        writeFileSync(join(copy, "manifest.sig"), `${signature}\n`);
      }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: manifest.sig is more than 89 bytes, more than a signature`,
      ),
  ],
  [
    "a directory that is not a package",
    () => ({ dekto: UPDATING, embed: join(HELLO, "assets") }),
    (embed) =>
      new PackageError(
        `--embed ${embed}: ${join(embed, "pixel.png")} is not part of an update package; embed the directory dekto publish wrote`,
      ),
  ],
])("%s is refused before any work", async (_, options, error) => {
  const made = options();
  await refusedBeforeWork(app(), made, error(made.embed ?? ""));
});

test("an embedded package for another protocol or host interface than the runner's is refused before anything is written", async () => {
  for (const versions of [
    { ...DEKTO_RUNNER, protocol: DEKTO_RUNNER.protocol + 1 },
    { ...DEKTO_RUNNER, hostInterface: DEKTO_RUNNER.hostInterface + 1 },
  ]) {
    const paths = app();
    const { run, calls, asked } = fakeRun(
      undefined,
      undefined,
      versionsJson(versions),
    );
    await expect(
      packageAt(paths, { dekto: UPDATING, embed: HELLO, run }),
    ).rejects.toThrow(
      new PackageError(
        `--embed ${HELLO}: the package is for protocol ${DEKTO_RUNNER.protocol} with host interface ${DEKTO_RUNNER.hostInterface}, but the runner 0.0.0 at ${paths.runner} speaks protocol ${versions.protocol} with host interface ${versions.hostInterface}, so the app would not start; embed a package built with the dekto of this runner's release, or pass a matching runner with --runner <path>`,
      ),
    );
    expect(asked).toHaveLength(1);
    expect(calls).toEqual([]);
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  }
});

test("without updates, a runner for another protocol than the app's dekto is refused before anything is written", async () => {
  const paths = app();
  const versions = { ...DEKTO_RUNNER, protocol: DEKTO_RUNNER.protocol - 1 };
  const { run, calls } = fakeRun(undefined, undefined, versionsJson(versions));
  await expect(packageAt(paths, { run })).rejects.toThrow(
    new PackageError(
      `the runner 0.0.0 at ${paths.runner} speaks protocol ${versions.protocol} with host interface ${versions.hostInterface}, but dekto 0.0.0 in ${join(paths.root, "node_modules/dekto")} needs protocol ${DEKTO_RUNNER.protocol} with host interface ${DEKTO_RUNNER.hostInterface}; install dekto and dekto-cli of the same release, or pass a matching runner with --runner <path>`,
    ),
  );
  expect(calls).toEqual([]);
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
  // An app that resolves no dekto is not checked, as under dekto dev.
  const unchecked = await packageAt(paths, { run, dektoPackage: null });
  expect(unchecked.type).toBe("packaged");
});

test.each<[string, Run, string]>([
  [
    "fails",
    (_, args) => {
      if (args[0] === "--version")
        throw Object.assign(new Error("Command failed"), {
          stderr: "dyld: Library not loaded\n",
        });
      return "";
    },
    "--version --json failed: dyld: Library not loaded",
  ],
  [
    "prints no versions",
    (_, args) => (args[0] === "--version" ? "dekto-runner 0.0.0\n" : ""),
    "does not say which protocol it speaks (--version --json); pass a dekto-runner of this release",
  ],
  [
    "prints versions without the host interface",
    (_, args) =>
      args[0] === "--version" ? '{"runner":"0.0.0","protocol":54}\n' : "",
    "does not say which protocol it speaks (--version --json); pass a dekto-runner of this release",
  ],
])(
  "a runner that %s when asked its versions is refused before anything is written",
  async (_, run, message) => {
    const paths = app();
    await expect(packageAt(paths, { run })).rejects.toThrow(
      new PackageError(`the runner ${paths.runner} ${message}`),
    );
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  },
);

/** What `--version --json` prints for a runner of this release stating `launch`. */
function versionsWithLaunch(launch: unknown): string {
  return `${JSON.stringify({ runner: "0.0.0", protocol: DEKTO_RUNNER.protocol, host_interface: DEKTO_RUNNER.hostInterface, modules: {}, launch })}\n`;
}

/** The window keys a runner of this release reads, as `--version --json` lists them. */
const WINDOW_KEYS = [
  "title",
  "width",
  "height",
  "titlebar",
  "minWidth",
  "minHeight",
];

const MINIMUM = { ...CONFIG, minWidth: 300, minHeight: 240 };

test("a minimum size is packaged with a runner that reads it", async () => {
  const paths = app();
  const { run } = fakeRun(
    undefined,
    undefined,
    versionsWithLaunch({ window: WINDOW_KEYS }),
  );
  const result = await packageAt(paths, { dekto: MINIMUM, run });
  expect(result.type).toBe("packaged");
  const launch: unknown = JSON.parse(
    readFileSync(
      join(paths.root, "dist/Notes.app/Contents/Resources/dekto/launch.json"),
      "utf8",
    ),
  );
  expect(launch).toMatchObject({ window: { minWidth: 300, minHeight: 240 } });
});

test("an app with only the original window keys is packaged with a runner that lists none", async () => {
  for (const versions of [versionsJson(), versionsWithLaunch(7)]) {
    const result = await packageAt(app(), {
      run: fakeRun(undefined, undefined, versions).run,
    });
    expect(result.type).toBe("packaged");
  }
});

test.each<[string, unknown, string]>([
  ["states no launch keys", undefined, "minWidth"],
  [
    "lists the original four window keys",
    { window: WINDOW_KEYS.slice(0, 4) },
    "minWidth",
  ],
  [
    "lists minWidth but not minHeight",
    { window: WINDOW_KEYS.slice(0, 5) },
    "minHeight",
  ],
])(
  "a minimum size on a runner that %s is refused by name before anything is written",
  async (_, launch, key) => {
    const paths = app();
    const { run, calls } = fakeRun(
      undefined,
      undefined,
      launch === undefined ? versionsJson() : versionsWithLaunch(launch),
    );
    await expect(packageAt(paths, { dekto: MINIMUM, run })).rejects.toThrow(
      new PackageError(
        `package.json "dekto".${key} is written to launch.json as window.${key}, which the runner 0.0.0 at ${paths.runner} does not read, so the app would not start; pass a dekto-runner of this release with --runner <path>`,
      ),
    );
    expect(calls).toEqual([]);
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  },
);

test.each<[string, unknown]>([
  ["a number", 7],
  ["window as a string", { window: "minWidth" }],
  ["a window key that is not a string", { window: ["title", 1] }],
])(
  "a minimum size on a runner that states its launch keys as %s is refused before anything is written",
  async (_, launch) => {
    const paths = app();
    const { run, calls } = fakeRun(
      undefined,
      undefined,
      versionsWithLaunch(launch),
    );
    await expect(packageAt(paths, { dekto: MINIMUM, run })).rejects.toThrow(
      new PackageError(
        `package.json "dekto".minWidth is written to launch.json as window.minWidth, but the runner 0.0.0 at ${paths.runner} does not say which launch.json keys it reads (--version --json); pass a dekto-runner of this release with --runner <path>`,
      ),
    );
    expect(calls).toEqual([]);
  },
);

const MENU_BAR = { ...CONFIG, menuBarApp: true };

/** The launch.json and Info.plist of the packaged Notes.app. */
function stated(root: string): { launch: unknown; plist: string } {
  const contents = join(root, "dist/Notes.app/Contents");
  return {
    launch: JSON.parse(
      readFileSync(join(contents, "Resources/dekto/launch.json"), "utf8"),
    ),
    plist: readFileSync(join(contents, "Info.plist"), "utf8"),
  };
}

test("a menu-bar-only app states it in launch.json and Info.plist", async () => {
  const paths = app();
  const versions = versionsWithLaunch({
    window: WINDOW_KEYS,
    menuBarApp: true,
  });
  const { run } = fakeRun(undefined, undefined, versions);
  const result = await packageAt(paths, { dekto: MENU_BAR, run });
  expect(result.type).toBe("packaged");
  const { launch, plist } = stated(paths.root);
  expect(launch).toMatchObject({ app: CONFIG.app, menuBarApp: true });
  expect(plist).toContain("\t<key>LSUIElement</key>\n\t<true/>\n");
});

test("any other app states nothing of it, and a runner from before the mode packages it", async () => {
  for (const dekto of [CONFIG, { ...CONFIG, menuBarApp: false }]) {
    const paths = app();
    expect((await packageAt(paths, { dekto })).type).toBe("packaged");
    const { launch, plist } = stated(paths.root);
    expect(launch).not.toHaveProperty("menuBarApp");
    expect(plist).not.toContain("LSUIElement");
  }
});

test.each<[string, unknown]>([
  ["states no launch keys", undefined],
  ["lists the window keys alone", { window: WINDOW_KEYS }],
  ["says no", { window: WINDOW_KEYS, menuBarApp: false }],
  ["states it as a string", { window: WINDOW_KEYS, menuBarApp: "true" }],
  ["states its launch keys as a number", 7],
])(
  "a menu-bar-only app on a runner that %s is refused before anything is written",
  async (_, launch) => {
    const paths = app();
    const { run, calls } = fakeRun(
      undefined,
      undefined,
      launch === undefined ? versionsJson() : versionsWithLaunch(launch),
    );
    await expect(packageAt(paths, { dekto: MENU_BAR, run })).rejects.toThrow(
      new PackageError(
        `package.json "dekto".menuBarApp is written to launch.json as menuBarApp, but the runner 0.0.0 at ${paths.runner} does not say that it knows menu-bar-only apps (--version --json), and one that does not would not start the app; pass a dekto-runner of this release with --runner <path>`,
      ),
    );
    expect(calls).toEqual([]);
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  },
);

const HELLO_MODULES = realpathSync(
  new URL("../../../fixtures/updates/hello-modules", import.meta.url),
);

/** What `--version --json` prints for a runner of this release with `modules`. */
function versionsWithModules(modules: unknown): string {
  return `${JSON.stringify({ runner: "0.0.0", protocol: DEKTO_RUNNER.protocol, host_interface: DEKTO_RUNNER.hostInterface, modules })}\n`;
}

test("an embedded package that needs native modules is packaged with a runner that has them", async () => {
  for (const modules of [{ echo: 1 }, { audio: 3, echo: 2 }]) {
    const paths = app();
    const { run } = fakeRun(undefined, undefined, versionsWithModules(modules));
    const result = await packageAt(paths, {
      dekto: UPDATING,
      embed: HELLO_MODULES,
      run,
    });
    expect(result).toMatchObject({ type: "packaged", embedded: 1 });
  }
});

test.each<[string, unknown, string]>([
  ["has no modules", {}, "no module echo"],
  ["has other modules", { Echo: 1, files: 4 }, "no module echo"],
  ["has an older echo", { echo: 0 }, "echo 0"],
  ["states no modules", undefined, "no module echo"],
])(
  "an embedded package needing echo 1 on a runner that %s is refused by name before anything is written",
  async (_, modules, has) => {
    const paths = app();
    const { run, calls } = fakeRun(
      undefined,
      undefined,
      versionsWithModules(modules),
    );
    await expect(
      packageAt(paths, { dekto: UPDATING, embed: HELLO_MODULES, run }),
    ).rejects.toThrow(
      new PackageError(
        `--embed ${HELLO_MODULES}: the package needs native module echo 1 or newer, but the runner 0.0.0 at ${paths.runner} has ${has}, so the app would not start; pass a runner built with echo 1 or newer with --runner <path>, or embed a package that does not need it`,
      ),
    );
    expect(calls).toEqual([]);
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  },
);

test("an embedded package that needs native modules is refused by a runner whose modules cannot be read, and a package that needs none is not", async () => {
  const unreadable = versionsWithModules({ echo: "1" });
  const paths = app();
  await expect(
    packageAt(paths, {
      dekto: UPDATING,
      embed: HELLO_MODULES,
      run: fakeRun(undefined, undefined, unreadable).run,
    }),
  ).rejects.toThrow(
    new PackageError(
      `--embed ${HELLO_MODULES}: the package needs native modules, but the runner 0.0.0 at ${paths.runner} does not say which it has (--version --json); pass a runner of this release with --runner <path>`,
    ),
  );
  const plain = await packageAt(app(), {
    dekto: UPDATING,
    embed: HELLO,
    run: fakeRun(undefined, undefined, unreadable).run,
  });
  expect(plain.type).toBe("packaged");
});

const NATIVE = {
  ...CONFIG,
  native: { crate: "native", modules: { greeting: 2, files: 1 } },
};

test.each<[string, unknown, string]>([
  [
    "lacks one",
    { greeting: 2 },
    'has no module files, but package.json "dekto".native needs files 1 or newer; register files 1 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>',
  ],
  [
    "has one older than needed",
    { files: 1, greeting: 1 },
    'has greeting 1, but package.json "dekto".native needs greeting 2 or newer; register greeting 2 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>',
  ],
  [
    "states none, as an older runner does,",
    undefined,
    'has no module files, but package.json "dekto".native needs files 1 or newer; register files 1 or newer in the app\'s runner crate, or pass a runner that has it with --runner <path>',
  ],
  [
    "states them in a shape the CLI does not read",
    { greeting: "2" },
    'does not say which native modules it has, but package.json "dekto".native needs some; pass a runner of this release with --runner <path>',
  ],
])(
  'a runner that %s of the modules "dekto".native needs is refused by name before anything is written',
  async (_, modules, problem) => {
    const paths = app();
    const { run, calls } = fakeRun(
      undefined,
      undefined,
      versionsWithModules(modules),
    );
    await expect(packageAt(paths, { dekto: NATIVE, run })).rejects.toThrow(
      new PackageError(`the runner 0.0.0 at ${paths.runner} ${problem}`),
    );
    expect(calls).toEqual([]);
    expect(existsSync(join(paths.root, "dist"))).toBe(false);
  },
);

test('the modules "dekto".native needs are checked with an embedded package too', async () => {
  const paths = app();
  const run = fakeRun(
    undefined,
    undefined,
    versionsWithModules({ files: 1 }),
  ).run;
  const dekto = { ...UPDATING, native: NATIVE.native };
  await expect(packageAt(paths, { dekto, embed: HELLO, run })).rejects.toThrow(
    "has no module greeting, but package.json",
  );
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});

test('a runner with every module "dekto".native needs, at its minimum version or newer, is packaged', async () => {
  const modules = { greeting: 2, files: 3, other: 1 };
  const { run } = fakeRun(undefined, undefined, versionsWithModules(modules));
  const result = await packageAt(app(), { dekto: NATIVE, run });
  expect(result.type).toBe("packaged");
});

/** A `moduleTypes` that answers `outcome` (or throws it) and records what it was asked. */
function askedTypes(outcome: ModuleTypesOutcome["type"] | Error) {
  const requests: ModuleTypesRequest[] = [];
  const moduleTypes = (request: ModuleTypesRequest): ModuleTypesOutcome => {
    requests.push(request);
    if (outcome instanceof Error) throw outcome;
    const { path, runner } = request;
    switch (outcome) {
      case "written":
      case "fresh":
        return { type: outcome, path, modules: new Map() };
      case "missing":
      case "stale":
        return { type: outcome, path };
      case "unsupported":
        return { type: outcome, path, runner };
    }
  };
  return { moduleTypes, requests };
}

/** A warning of `dekto package` with no place in the app's sources. */
function warning(title: string, message: string) {
  return {
    kind: "warning",
    title,
    message,
    frames: [],
    excerpt: null,
    componentStack: [],
    truncated: false,
  };
}

const TYPES_FILE = "src/native-modules.d.ts";

test('with "dekto".native the runner\'s module types are checked against the file, never written, and a current file says nothing', async () => {
  const paths = app();
  const { run } = fakeRun(
    undefined,
    undefined,
    versionsWithModules({ greeting: 2, files: 1 }),
  );
  const { moduleTypes, requests } = askedTypes("fresh");
  const result = await packageAt(paths, { dekto: NATIVE, run, moduleTypes });
  expect(result).toMatchObject({ type: "packaged", warnings: [] });
  expect(requests).toEqual([
    {
      path: join(paths.root, TYPES_FILE),
      needs: new Map([
        ["greeting", 2],
        ["files", 1],
      ]),
      runner: paths.runner,
      check: true,
    },
  ]);
  // Without "dekto".native the runner is not asked.
  const plain = askedTypes("fresh");
  await packageAt(app(), { moduleTypes: plain.moduleTypes });
  expect(plain.requests).toEqual([]);
});

test.each<[string, ModuleTypesOutcome["type"] | Error, string, string]>([
  [
    "a missing file",
    "missing",
    "The module types are out of date",
    `${TYPES_FILE} does not exist; run dekto native types to write it.`,
  ],
  [
    "a stale file",
    "stale",
    "The module types are out of date",
    `${TYPES_FILE} does not hold the runner's module types; run dekto native types to write it again.`,
  ],
  [
    "a runner older than --module-types",
    "unsupported",
    "The module types were not checked",
    "The runner RUNNER does not report module types (it is older than this dekto-cli); src/native-modules.d.ts is unchanged.",
  ],
  [
    "types the CLI refuses",
    new ModuleTypesFileError(
      "the runner printed module types this dekto-cli refuses",
    ),
    "The module types were not checked",
    "the runner printed module types this dekto-cli refuses",
  ],
])(
  "%s is a warning, and the app is packaged",
  async (_, outcome, title, message) => {
    const paths = app();
    const { run } = fakeRun(
      undefined,
      undefined,
      versionsWithModules({ greeting: 2, files: 1 }),
    );
    const { moduleTypes } = askedTypes(outcome);
    const result = await packageAt(paths, { dekto: NATIVE, run, moduleTypes });
    expect(result).toMatchObject({
      type: "packaged",
      warnings: [warning(title, message.replace("RUNNER", paths.runner))],
    });
  },
);

test("each module the runner has newer than package.json needs is a warning, by name", async () => {
  const paths = app();
  const { run } = fakeRun(
    undefined,
    undefined,
    versionsWithModules({ greeting: 3, files: 4, other: 9 }),
  );
  const { moduleTypes } = askedTypes("stale");
  const result = await packageAt(paths, { dekto: NATIVE, run, moduleTypes });
  const newer = (name: string, version: number, needed: number) =>
    warning(
      "A native module is newer than the app needs",
      `The app's runner has ${name} ${version}, but package.json "dekto".native needs only ${name} ${needed}; the types in ${TYPES_FILE} are ${name} ${version}'s, so a bundle that uses what ${name} ${version} added fails on a runner with ${name} ${needed}. Raise "dekto".native.modules.${name} to ${version}, or use only what ${name} ${needed} has.`,
    );
  expect(result).toMatchObject({
    type: "packaged",
    warnings: [
      warning(
        "The module types are out of date",
        `${TYPES_FILE} does not hold the runner's module types; run dekto native types to write it again.`,
      ),
      newer("files", 4, 1),
      newer("greeting", 3, 2),
    ],
  });
});

test('a "dekto".native.types outside the app is refused before the runner is found', async () => {
  const paths = app();
  const runner = vi.fn(async () => paths.runner);
  const dekto = {
    ...CONFIG,
    native: { ...NATIVE.native, types: "../outside.d.ts" },
  };
  await expect(packageAt(paths, { dekto, runner })).rejects.toThrow(
    ConfigError,
  );
  expect(runner).not.toHaveBeenCalled();
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
});
