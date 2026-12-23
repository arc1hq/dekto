import {
  existsSync,
  lstatSync,
  readdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from "node:fs";
import { basename, join } from "node:path";
import { expect } from "vitest";
import { type DevSettings, parseConfig } from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { dektoFiles } from "./dev-run.test-helper.js";
import type {
  ModuleTypesOutcome,
  ModuleTypesRequest,
} from "./module-types-file.js";
import {
  NOTICES_FILE,
  type PackageRequest,
  type PackageResult,
  packageApp,
  type Rename,
  type Run,
  type RunOutput,
} from "./package.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";
import { zipOf } from "./zip.test-helper.js";

// `dekto package` with a fake `Run` in place of codesign, security, sips, iconutil and
// ditto, so it runs on any platform and never reads the keychain.

/** A release runner's header and load commands: a runner for the Mach-O reader. */
export const RUNNER = readFileSync(
  new URL("../fixtures/macho/dekto-runner-head.bin", import.meta.url),
);

const ENTRY = `import "@dekto/core";
if (process.env.NODE_ENV !== "production") globalThis.developmentOnly = true;
globalThis.greeting = "hello from the app";
`;

export const CONFIG = {
  app: "com.example.notes",
  title: "Notes",
  width: 640,
  titlebar: "transparent:40",
};

/** What the runner's notices hold in a test, unless it gives its own. */
export const NOTICES = "Notices of the code the runner links.\n";

/** A fresh file holding {@link NOTICES}, for a request that names no notices of its own. */
function noticesFile(): string {
  const path = join(realpathSync(temporaryDirectory()), NOTICES_FILE);
  writeFileSync(path, NOTICES);
  return path;
}

/** An app and a runner file beside it. */
export interface AppPaths {
  readonly root: string;
  readonly runner: string;
}

/** An app with a runner file beside it, in a fresh directory. */
export function app(
  files: Readonly<Record<string, string | Uint8Array>> = {},
): AppPaths {
  const root = realpathSync(temporaryDirectory());
  writeFiles(root, {
    "src/index.tsx": ENTRY,
    "assets/logo.png": "logo",
    "assets/icons/a.png": "a",
    ...dektoFiles(),
    ...files,
  });
  const runner = join(realpathSync(temporaryDirectory()), "dekto-runner");
  writeFileSync(runner, RUNNER);
  return { root, runner };
}

/** The smallest `.icns`: its header and one entry header with 4 bytes of data. */
export const MADE_ICNS = Buffer.from(
  "icns\0\0\0\x14ic10\0\0\0\x0cdata",
  "latin1",
);

const DEKTO_MANIFEST: {
  version: string;
  dektoRunner: { protocol: number; hostInterface: number };
} = JSON.parse(
  readFileSync(new URL("../../dekto/package.json", import.meta.url), "utf8"),
);

/** The versions the repository's `@dekto/core` needs, which a matching runner states. */
export const DEKTO_RUNNER = DEKTO_MANIFEST.dektoRunner;

/** The release of the repository's `@dekto/core`. */
export const DEKTO_VERSION = DEKTO_MANIFEST.version;

/** What `dekto-runner --version --json` prints for a runner of `versions`. */
export function versionsJson(versions = DEKTO_RUNNER): string {
  return `${JSON.stringify({ runner: "0.0.0", protocol: versions.protocol, host_interface: versions.hostInterface })}\n`;
}

/** What `--version --json` prints for a runner of this release stating `launch`. */
export function versionsWithLaunch(launch: unknown): string {
  return `${JSON.stringify({ runner: "0.0.0", protocol: DEKTO_RUNNER.protocol, host_interface: DEKTO_RUNNER.hostInterface, modules: {}, launch })}\n`;
}

/** The window keys a runner of this release reads, as `--version --json` lists them. */
export const WINDOW_KEYS = [
  "title",
  "width",
  "height",
  "titlebar",
  "minWidth",
  "minHeight",
];

/** The SHA-1 of each identity in {@link IDENTITIES}. */
export const SHA1 = {
  jane: "1A2B3C4D5E6F708192A3B4C5D6E7F8091A2B3C4D",
  development: "0123456789ABCDEF0123456789ABCDEF01234567",
  twinA: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
  twinB: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
} as const;

/** The Developer ID identity {@link IDENTITIES} lists once. */
export const JANE = "Developer ID Application: Jane Doe (ABCDE12345)";

/** An identity {@link IDENTITIES} lists twice, each time with another SHA-1. */
export const TWIN = "Developer ID Application: Twin Labs (TWIN000001)";

/** An identity that is not a Developer ID Application one. */
export const DEVELOPMENT = "Apple Development: jane@example.com (VWXYZ67890)";

/**
 * What `security find-identity -v -p codesigning` prints, in the form documented in
 * `man security` and remembered from real runs (not captured from a keychain): one line
 * per valid identity, `  <n>) <SHA-1> "<name>"`, then a count.
 */
export const IDENTITIES = `  1) ${SHA1.jane} "${JANE}"
  2) ${SHA1.development} "${DEVELOPMENT}"
  3) ${SHA1.twinA} "${TWIN}"
  4) ${SHA1.twinB} "${TWIN}"
     4 valid identities found
`;

/** What `codesign -dv` writes to stderr for an app signed with the hardened runtime. */
export const RUNTIME_DESCRIPTION = `Executable=/x/Notes.app/Contents/MacOS/Notes
Identifier=com.example.notes
Format=app bundle with Mach-O thin (arm64)
CodeDirectory v=20500 size=1234 flags=0x10000(runtime) hashes=28+7 location=embedded
Signature size=9000
Timestamp=30 Nov 2026 at 12:00:00
Info.plist entries=10
TeamIdentifier=ABCDE12345
Runtime Version=26.0.0
Sealed Resources version=2 rules=13 files=5
Internal requirements count=1 size=180
`;

/** One recorded run: the program and its arguments. */
export type Call = readonly [string, readonly string[]];

/** A fake of every tool `dekto package` runs, and what it was asked. */
export interface FakeTools {
  readonly run: Run;
  readonly runOutput: RunOutput;
  /** Every run but the runner's, in order, `runOutput`'s too. */
  readonly calls: Call[];
  /** The runner's `--version --json` runs. */
  readonly asked: Call[];
}

/**
 * What `dekto` runs, recorded; `fails` throws for the matching call. Its iconutil writes
 * `made` at its `-o` path, unless `made` is `null`. The runner, asked its versions with
 * `--version --json`, prints `versions`; those calls are kept apart in `asked`, so `calls`
 * holds the tools only. security lists {@link IDENTITIES}, ditto writes a zip whose only
 * entry is the zipped app's launch.json, and `codesign -dv` (through `runOutput`)
 * describes the signature as `described` on stderr.
 */
export function fakeRun(
  fails?: (args: readonly string[], program: string) => boolean,
  made: Uint8Array | null = MADE_ICNS,
  versions = versionsJson(),
  described = RUNTIME_DESCRIPTION,
): FakeTools {
  const calls: Call[] = [];
  const asked: Call[] = [];
  const record = (program: string, args: readonly string[]) => {
    calls.push([program, [...args]]);
    if (fails?.(args, program) === true)
      throw Object.assign(new Error("Command failed"), {
        stderr: "\nNotes.app: a sealed resource is missing or invalid\nmore\n",
      });
  };
  const run: Run = (program, args) => {
    if (args[0] === "--version") {
      asked.push([program, [...args]]);
      return versions;
    }
    record(program, args);
    if (program === "iconutil" && made !== null)
      writeFileSync(args.at(-1) ?? "", made);
    if (program === "ditto") {
      const app = basename(args.at(-2) ?? "");
      writeFileSync(
        args.at(-1) ?? "",
        zipOf([`${app}/Contents/Resources/dekto/launch.json`]),
      );
    }
    return program === "security" ? IDENTITIES : "";
  };
  const runOutput: RunOutput = (program, args) => {
    record(program, args);
    return { stdout: "", stderr: described };
  };
  return { run, runOutput, calls, asked };
}

export interface Options {
  readonly dekto?: object;
  /** The `@dekto/core` the app resolves; else the repository's, in the app. */
  readonly dektoPackage?: DektoPackage | null;
  readonly version?: unknown;
  readonly build?: string;
  readonly embed?: string;
  readonly sign?: string;
  readonly zip?: boolean;
  readonly out?: string;
  readonly platform?: string;
  readonly run?: Run;
  readonly runOutput?: RunOutput;
  readonly rename?: Rename;
  readonly runner?: () => Promise<string>;
  /** Else a fresh file holding {@link NOTICES}. */
  readonly notices?: () => string;
  /** Else the file always holds the runner's types: the runner is not a real program. */
  readonly moduleTypes?: (request: ModuleTypesRequest) => ModuleTypesOutcome;
}

/** Packages the app at `root` with the runner at `runner`, as main does. */
export function packageAt(
  { root, runner }: AppPaths,
  options: Options = {},
): Promise<PackageResult> {
  const config = parseConfig(options.dekto ?? CONFIG);
  const settings: DevSettings = {
    ...config,
    app: root,
    entry: join(root, "src/index.tsx"),
  };
  const fake = fakeRun();
  const request: PackageRequest = {
    settings,
    version: "version" in options ? options.version : "1.2.0",
    ...(options.build === undefined ? {} : { build: options.build }),
    ...(options.embed === undefined ? {} : { embed: options.embed }),
    ...(options.sign === undefined ? {} : { sign: options.sign }),
    ...(options.zip === undefined ? {} : { zip: options.zip }),
    dekto:
      options.dektoPackage === undefined
        ? {
            directory: join(root, "node_modules/@dekto/core"),
            version: "0.0.0",
            ...DEKTO_RUNNER,
          }
        : options.dektoPackage,
    out: options.out ?? join(root, "dist"),
    outName: options.out === undefined ? "dist" : `--out ${options.out}`,
    platform: options.platform ?? "darwin",
    runner: options.runner ?? (async () => runner),
    notices: options.notices ?? noticesFile,
    run: options.run ?? fake.run,
    runOutput: options.runOutput ?? fake.runOutput,
    ...(options.rename === undefined ? {} : { rename: options.rename }),
    moduleTypes:
      options.moduleTypes ??
      (({ path }) => ({ type: "fresh", path, modules: new Map() })),
  };
  return packageApp(request);
}

/** Every path below `directory`, sorted, directories with a final slash. */
export function tree(directory: string): string[] {
  return readdirSync(directory, { recursive: true, encoding: "utf8" })
    .map((path) =>
      lstatSync(join(directory, path)).isDirectory() ? `${path}/` : path,
    )
    .sort();
}

export const LAYOUT = [
  "Notes.app/",
  "Notes.app/Contents/",
  "Notes.app/Contents/Info.plist",
  "Notes.app/Contents/MacOS/",
  "Notes.app/Contents/MacOS/Notes",
  "Notes.app/Contents/Resources/",
  "Notes.app/Contents/Resources/THIRD-PARTY-NOTICES.txt",
  "Notes.app/Contents/Resources/dekto/",
  "Notes.app/Contents/Resources/dekto/launch.json",
  "Notes.app/Contents/Resources/dekto/package/",
  "Notes.app/Contents/Resources/dekto/package/assets/",
  "Notes.app/Contents/Resources/dekto/package/assets/icons/",
  "Notes.app/Contents/Resources/dekto/package/assets/icons/a.png",
  "Notes.app/Contents/Resources/dekto/package/assets/logo.png",
  "Notes.app/Contents/Resources/dekto/package/bundle.js",
];

/** Packages and expects `error` before any work: no runner asked for, nothing written. */
export async function refusedBeforeWork(
  paths: AppPaths,
  options: Options,
  error: Error,
) {
  let asked = false;
  await expect(
    packageAt(paths, {
      ...options,
      runner: async () => {
        asked = true;
        return paths.runner;
      },
    }),
  ).rejects.toThrow(error);
  expect(asked).toBe(false);
  expect(existsSync(join(paths.root, "dist"))).toBe(false);
}

/** Every path below `directory` with the bytes of each file. */
export function snapshot(directory: string): string[] {
  return tree(directory).map((path) =>
    path.endsWith("/")
      ? path
      : `${path}=${readFileSync(join(directory, path))}`,
  );
}

/** A packaged app, then a snapshot of it and a way to take another. */
export async function packagedOnce(paths: AppPaths, options: Options = {}) {
  await packageAt(paths, options);
  const target = join(paths.root, "dist/Notes.app");
  return { target, before: snapshot(target), files: () => snapshot(target) };
}
