import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import {
  dektoFiles,
  type InstalledCli,
  installCli,
} from "./dev-run.test-helper.js";
import { recordOxcLoads } from "./oxc-loads.test-helper.js";
import {
  MAX_ZIP_DIRECTORY_BYTES,
  NOTICES_FILE,
  runProgram,
  zip,
} from "./package.js";
import { png } from "./png.test-helper.js";
import { filesNaming, REFRESH_GLOBAL } from "./refresh-globals.test-helper.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { zipEntryNames, zipHasEntry } from "./zip-entries.js";

// The installed CLI packages an app with the runner `cargo test` built, the real sips and
// iconutil for its PNG icon and the real codesign, and the packaged executable, started with no arguments as Finder starts it,
// reads the launch.json and the bundle the CLI wrote. No window opens: the last step runs
// a bundle the runner refuses before it opens one.

const REPOSITORY = fileURLToPath(new URL("../../..", import.meta.url));

/** What `cargo test` built: the windowed runner, a thin arm64 Mach-O. */
const RUNNER = resolve(
  REPOSITORY,
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/dekto-runner",
);

/** The runner package, which holds the notices every app carries. */
const RUNNER_PACKAGE = join(REPOSITORY, "packages/runner-darwin-arm64");

// `pnpm check` runs cargo first, so the runner must be there; a TypeScript run alone may
// have no Rust build.
const missing =
  !existsSync(RUNNER) && process.env.npm_lifecycle_event !== "check";

/**
 * The ten image types iconutil writes for the ten iconset images, as seen on macOS 26:
 * `ic04` and `ic05` for 16 and 32 px, `ic11` to `ic14` for the 2x images up to 512 px,
 * `ic07` to `ic10` for 128 to 1024 px.
 */
const ICNS_IMAGES = [
  "ic04",
  "ic05",
  "ic07",
  "ic08",
  "ic09",
  "ic10",
  "ic11",
  "ic12",
  "ic13",
  "ic14",
];

/** The entry types of the `.icns` at `path`, after checking its header and lengths. */
function icnsEntries(path: string): string[] {
  const bytes = readFileSync(path);
  expect(bytes.toString("latin1", 0, 4)).toBe("icns");
  expect(bytes.readUInt32BE(4)).toBe(bytes.length);
  const types: string[] = [];
  for (let offset = 8; offset < bytes.length; ) {
    types.push(bytes.toString("latin1", offset, offset + 4));
    const length = bytes.readUInt32BE(offset + 4);
    expect(length).toBeGreaterThanOrEqual(8);
    offset += length;
  }
  return types;
}

let cli: InstalledCli | undefined;

beforeAll(async () => {
  if (process.platform !== "darwin") return;
  cli = await installCli();
  // As npm installs the CLI, with its optional runner package beside it: the app's
  // notices come from there, even with --runner.
  symlinkSync(
    RUNNER_PACKAGE,
    join(dirname(dirname(dirname(cli.bin))), "dekto-runner-darwin-arm64"),
  );
});

afterAll(() => cli?.remove());

test("dekto package makes an app that codesign verifies and that runs its own bundle with no arguments", ({
  skip,
}) => {
  skip(
    process.platform !== "darwin",
    "codesign and the runner's .app trigger are macOS only",
  );
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const cwd = realpathSync(temporaryDirectory());
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "0.3.1",
      dekto: {
        app: "com.example.notes",
        name: "Field Notes ✎",
        title: "Notes",
        width: 480,
        icon: "art/icon.png",
        menuBarApp: true,
      },
    }),
    "art/icon.png": png(1024),
    "src/index.tsx": 'import "@dekto/core";\nglobalThis.packaged = true;\n',
    "assets/logo.png": "logo",
    ...dektoFiles(),
  });
  const { DEKTO_RUNNER: _inherited, ...environment } = process.env;
  const oxc = recordOxcLoads();
  const packaged = spawnSync(
    process.execPath,
    [cli?.bin ?? "", "package", "--runner", RUNNER, "--build", "7"],
    {
      cwd,
      encoding: "utf8",
      env: { ...environment, ...oxc.environment, NODE_PATH: "" },
    },
  );
  // Only `dekto dev` may load it (refresh-load.test.ts).
  expect(oxc.loads()).toEqual([]);
  expect(packaged).toMatchObject({
    status: 0,
    stderr: "",
    stdout:
      "Packaged Field Notes ✎ 0.3.1 (build 7) as dist/Field Notes ✎.app, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.\n",
  });
  // A name with a space and a character outside ASCII, as the name rule allows.
  const app = join(cwd, "dist/Field Notes ✎.app");
  expect(filesNaming(REFRESH_GLOBAL, app)).toEqual([]);
  expect(filesNaming(/globalThis\.packaged/, app)).toEqual([
    "Contents/Resources/dekto/package/bundle.js",
  ]);
  expect(readFileSync(join(app, "Contents/Resources", NOTICES_FILE))).toEqual(
    readFileSync(join(RUNNER_PACKAGE, NOTICES_FILE)),
  );
  // codesign exits with 0 only if the signature and the sealed resources verify.
  execFileSync("codesign", ["--verify", "--strict", app], { stdio: "pipe" });
  const details = spawnSync("codesign", ["-dv", app], { encoding: "utf8" });
  expect(details.stderr).toContain("Signature=adhoc");
  expect(details.stderr).toContain("Identifier=com.example.notes");
  const plist = join(app, "Contents/Info.plist");
  expect(execFileSync("plutil", ["-lint", plist], { encoding: "utf8" })).toBe(
    `${plist}: OK\n`,
  );
  expect(
    execFileSync(
      "plutil",
      ["-extract", "CFBundleIconFile", "raw", "-o", "-", plist],
      { encoding: "utf8" },
    ),
  ).toBe("AppIcon\n");
  expect(
    execFileSync(
      "plutil",
      ["-extract", "LSUIElement", "raw", "-o", "-", plist],
      {
        encoding: "utf8",
      },
    ),
  ).toBe("true\n");
  // iconutil made all ten images: 16 to 512 points at 1x and 2x, 1024 px the largest.
  expect(icnsEntries(join(app, "Contents/Resources/AppIcon.icns"))).toEqual(
    expect.arrayContaining(ICNS_IMAGES),
  );
  expect(readdirSync(join(app, "Contents/Resources")).sort()).toEqual([
    "AppIcon.icns",
    NOTICES_FILE,
    "dekto",
  ]);
  expect(readdirSync(join(cwd, "dist"))).toEqual(["Field Notes ✎.app"]);
  const minimum = execFileSync(
    "plutil",
    ["-extract", "LSMinimumSystemVersion", "raw", "-o", "-", plist],
    { encoding: "utf8" },
  ).trim();
  expect(execFileSync("otool", ["-l", RUNNER], { encoding: "utf8" })).toMatch(
    new RegExp(`cmd LC_BUILD_VERSION\\n.*\\n.*\\n\\s+minos ${minimum}\\n`),
  );
  const executable = join(app, "Contents/MacOS/Field Notes ✎");
  // The re-signed copy executes, and with arguments the command line is parsed as always.
  const version = spawnSync(executable, ["--version", "--json"], {
    encoding: "utf8",
  });
  expect(version.status).toBe(0);
  expect(JSON.parse(version.stdout)).toHaveProperty("runner");
  // With no arguments it reads the launch.json the CLI wrote and then runs the bundle at
  // Resources/dekto/package/bundle.js. Bytes the runner refuses there stop it before a
  // window opens; that it names the bundle shows launch.json decoded.
  writeFileSync(
    join(app, "Contents/Resources/dekto/package/bundle.js"),
    Buffer.from([0xff, 0xfe]),
  );
  const started = spawnSync(executable, [], { encoding: "utf8" });
  expect({ status: started.status, stderr: started.stderr }).toEqual({
    status: 1,
    stderr:
      "[fatal] bundle is not UTF-8: invalid utf-8 sequence of 1 bytes from index 0\n",
  });
  const launch = readFileSync(
    join(app, "Contents/Resources/dekto/launch.json"),
    "utf8",
  );
  expect(launch).toContain('"width": 480');
  // So the runner both says that it knows the mode and reads the key.
  expect(launch).toContain('"menuBarApp": true');
}, 120_000);

test("an app packaged with --embed starts its embedded package, with its store under HOME", ({
  skip,
}) => {
  skip(
    process.platform !== "darwin",
    "codesign and the runner's .app trigger are macOS only",
  );
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const cwd = realpathSync(temporaryDirectory());
  const hello = fileURLToPath(
    new URL("../../../fixtures/updates/hello", import.meta.url),
  );
  const key = readFileSync(
    new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
    "utf8",
  );
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "1.0.0",
      dekto: { app: "dev.dekto.test", name: "Hello", updates: { key } },
    }),
    "src/index.tsx": 'import "@dekto/core";\n',
    ...dektoFiles(),
  });
  const { DEKTO_RUNNER: _inherited, ...environment } = process.env;
  const packaged = spawnSync(
    process.execPath,
    [cli?.bin ?? "", "package", "--runner", RUNNER, "--embed", hello],
    { cwd, encoding: "utf8", env: { ...environment, NODE_PATH: "" } },
  );
  expect(packaged).toMatchObject({
    status: 0,
    stderr: "",
    stdout:
      "Packaged Hello 1.0.0 (build 1.0.0) as dist/Hello.app with update 1 embedded, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.\n",
  });
  const app = join(cwd, "dist/Hello.app");
  execFileSync("codesign", ["--verify", "--strict", app], { stdio: "pipe" });
  // A changed bundle byte stops the runner at the embedded package's check, before any
  // window: that it gets there shows it decoded the updates the CLI wrote. HOME is a
  // temporary directory, so the store it opens is not the user's.
  const bundle = join(app, "Contents/Resources/dekto/package/bundle.js");
  const bytes = readFileSync(bundle);
  bytes[0] = 0xff;
  writeFileSync(bundle, bytes);
  const home = realpathSync(temporaryDirectory());
  const started = spawnSync(join(app, "Contents/MacOS/Hello"), [], {
    encoding: "utf8",
    env: { ...environment, HOME: home },
  });
  expect(started.status).toBe(1);
  expect(started.stderr).toMatch(
    /^\[update\] running the embedded package 1\n\[fatal\] the embedded update package: [^\n]+\n$/,
  );
  expect(
    existsSync(
      join(home, "Library/Application Support/dev.dekto.test/updates/lock"),
    ),
  ).toBe(true);
}, 120_000);

test("--zip writes <Name>.zip of the signed app with the real ditto, and a second run replaces it", ({
  skip,
}) => {
  skip(process.platform !== "darwin", "codesign and ditto are macOS only");
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  const cwd = realpathSync(temporaryDirectory());
  const hello = fileURLToPath(
    new URL("../../../fixtures/updates/hello", import.meta.url),
  );
  const key = readFileSync(
    new URL("../../../fixtures/updates/test-key.pub", import.meta.url),
    "utf8",
  );
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "1.0.0",
      dekto: { app: "dev.dekto.test", name: "Hello ✎", updates: { key } },
    }),
    "src/index.tsx": 'import "@dekto/core";\n',
    ...dektoFiles(),
  });
  const { DEKTO_RUNNER: _inherited, ...environment } = process.env;
  const packaged = () =>
    spawnSync(
      process.execPath,
      [
        cli?.bin ?? "",
        "package",
        "--runner",
        RUNNER,
        "--embed",
        hello,
        "--zip",
      ],
      { cwd, encoding: "utf8", env: { ...environment, NODE_PATH: "" } },
    );
  const stdout =
    "Packaged Hello ✎ 1.0.0 (build 1.0.0) as dist/Hello ✎.app with update 1 embedded, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.\nZipped it as dist/Hello ✎.zip.\n";
  expect(packaged()).toMatchObject({ status: 0, stderr: "", stdout });
  const zip = join(cwd, "dist/Hello ✎.zip");
  const marker = "Hello ✎.app/Contents/Resources/dekto/launch.json";
  expect(zipHasEntry(zip, marker, MAX_ZIP_DIRECTORY_BYTES)).toBe(true);
  expect(readdirSync(join(cwd, "dist")).sort()).toEqual([
    "Hello ✎.app",
    "Hello ✎.zip",
  ]);
  // No AppleDouble "._" entries, whatever extended attributes the app's files have.
  expect(
    zipEntryNames(zip, MAX_ZIP_DIRECTORY_BYTES)
      ?.map(String)
      .filter((entry) => /(^|\/)\._/.test(entry)),
  ).toEqual([]);
  // The zip unpacks to an app codesign verifies.
  const unpacked = realpathSync(temporaryDirectory());
  execFileSync("ditto", ["-x", "-k", zip, unpacked], { stdio: "pipe" });
  execFileSync(
    "codesign",
    ["--verify", "--strict", join(unpacked, "Hello ✎.app")],
    { stdio: "pipe" },
  );
  // Its own zip is replaced: a new file renamed over it.
  const first = statSync(zip).ino;
  expect(packaged()).toMatchObject({ status: 0, stderr: "", stdout });
  expect(statSync(zip).ino).not.toBe(first);
  expect(zipHasEntry(zip, marker, MAX_ZIP_DIRECTORY_BYTES)).toBe(true);
}, 120_000);

test("zip leaves the extended attributes of a signed app out, so unzip unpacks it to an app that verifies", ({
  skip,
}) => {
  skip(
    process.platform !== "darwin",
    "codesign, ditto and xattr are macOS only",
  );
  const directory = realpathSync(temporaryDirectory());
  const app = join(directory, "Notes.app");
  writeFiles(app, {
    "Contents/Info.plist": `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.notes</string>
<key>CFBundleExecutable</key><string>Notes</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
`,
    "Contents/Resources/dekto/launch.json": "{}\n",
  });
  mkdirSync(join(app, "Contents/MacOS"));
  copyFileSync("/usr/bin/true", join(app, "Contents/MacOS/Notes"));
  execFileSync("codesign", ["--force", "--sign", "-", app], { stdio: "pipe" });
  // As a download or a copy leaves them, after signing, which they do not break.
  for (const path of [
    app,
    join(app, "Contents/MacOS/Notes"),
    join(app, "Contents/Resources/dekto/launch.json"),
  ])
    execFileSync("xattr", ["-w", "com.example.dekto", "1", path]);
  execFileSync("codesign", ["--verify", "--deep", "--strict", app]);
  const output = join(directory, "Notes.zip");
  zip(runProgram, app, output, "Notes");
  expect(
    zipEntryNames(output, MAX_ZIP_DIRECTORY_BYTES)?.map(String).sort(),
  ).toEqual([
    "Notes.app/",
    "Notes.app/Contents/",
    "Notes.app/Contents/Info.plist",
    "Notes.app/Contents/MacOS/",
    "Notes.app/Contents/MacOS/Notes",
    "Notes.app/Contents/Resources/",
    "Notes.app/Contents/Resources/dekto/",
    "Notes.app/Contents/Resources/dekto/launch.json",
    "Notes.app/Contents/_CodeSignature/",
    "Notes.app/Contents/_CodeSignature/CodeResources",
  ]);
  // unzip knows no AppleDouble: a "._" entry would land in the app as a file.
  const unzipped = join(directory, "unzipped");
  execFileSync("/usr/bin/unzip", ["-q", output, "-d", unzipped]);
  execFileSync("codesign", [
    "--verify",
    "--deep",
    "--strict",
    join(unzipped, "Notes.app"),
  ]);
  const unpacked = join(directory, "unpacked");
  execFileSync("ditto", ["-x", "-k", output, unpacked]);
  execFileSync("codesign", [
    "--verify",
    "--deep",
    "--strict",
    join(unpacked, "Notes.app"),
  ]);
});

test("an app named with a precomposed character verifies: its executable's name is decomposed, and the rest keeps the name as written", ({
  skip,
}) => {
  skip(process.platform !== "darwin", "codesign and ditto are macOS only");
  skip(missing, `no ${RUNNER}; run cargo test --workspace --all-features`);
  // Escapes, so that no editor or tool changes which form the test holds: "é" as one
  // code point (NFC) and as "e" with a combining acute accent (NFD).
  const name = "H\u00e9llo";
  const decomposed = "He\u0301llo";
  const cwd = realpathSync(temporaryDirectory());
  writeFiles(cwd, {
    "package.json": JSON.stringify({
      version: "1.0.0",
      dekto: { app: "com.example.hello", name },
    }),
    "src/index.tsx": 'import "@dekto/core";\n',
    ...dektoFiles(),
  });
  const { DEKTO_RUNNER: _inherited, ...environment } = process.env;
  const packaged = spawnSync(
    process.execPath,
    [cli?.bin ?? "", "package", "--runner", RUNNER, "--zip"],
    { cwd, encoding: "utf8", env: { ...environment, NODE_PATH: "" } },
  );
  expect(packaged).toMatchObject({
    status: 0,
    stderr: "",
    stdout: `Packaged ${name} 1.0.0 (build 1.0.0) as dist/${name}.app, signed ad hoc: it runs on this Mac, and a copy downloaded onto another Mac is blocked by Gatekeeper.\nZipped it as dist/${name}.zip.\n`,
  });
  // APFS keeps names byte for byte, so the listings show the forms that were written.
  const dist = join(cwd, "dist");
  expect(readdirSync(dist).sort()).toEqual([`${name}.app`, `${name}.zip`]);
  const app = join(dist, `${name}.app`);
  expect(readdirSync(join(app, "Contents/MacOS"))).toEqual([decomposed]);
  execFileSync("codesign", ["--verify", "--strict", app], { stdio: "pipe" });
  const plist = JSON.parse(
    execFileSync(
      "plutil",
      ["-convert", "json", "-o", "-", join(app, "Contents/Info.plist")],
      { encoding: "utf8" },
    ),
  );
  expect(plist).toMatchObject({
    CFBundleName: name,
    CFBundleDisplayName: name,
    CFBundleExecutable: decomposed,
  });
  const version = spawnSync(
    join(app, "Contents/MacOS", decomposed),
    ["--version", "--json"],
    { encoding: "utf8" },
  );
  expect(version.status).toBe(0);
  // ditto stores the names as they are on disk: the marker is in the name as written.
  const zip = join(dist, `${name}.zip`);
  expect(
    zipHasEntry(
      zip,
      `${name}.app/Contents/Resources/dekto/launch.json`,
      MAX_ZIP_DIRECTORY_BYTES,
    ),
  ).toBe(true);
  const unpacked = realpathSync(temporaryDirectory());
  execFileSync("ditto", ["-x", "-k", zip, unpacked], { stdio: "pipe" });
  execFileSync(
    "codesign",
    ["--verify", "--strict", join(unpacked, `${name}.app`)],
    {
      stdio: "pipe",
    },
  );
}, 120_000);
