import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { findPackageJSON } from "node:module";
import {
  basename,
  dirname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
} from "node:path";
import {
  ConfigError,
  type DevSettings,
  isObject,
  type NativeSettings,
  type UpdateSettings,
} from "./config.js";
import type { DektoPackage } from "./dekto-package.js";
import { checkEmbeddedModules, readEmbedded } from "./embed.js";
import {
  errorCode,
  lstatOrNull,
  programFailure,
  refuseFailure,
} from "./fs-errors.js";
import {
  type CheckedIcon,
  checkIcon,
  ICNS_FILE,
  ICON_FILE,
  ICON_RULE,
  ICONSET_DIRECTORY,
  icnsSteps,
  iconKind,
  iconTooLarge,
  RECOMMENDED_ICON_PIXELS,
  type ToolStep,
} from "./icon.js";
import { infoPlist } from "./info-plist.js";
import {
  LAUNCH_SETTINGS_FILE,
  type LaunchWindow,
  launchSettingsBytes,
  launchWindowKeys,
  ORIGINAL_WINDOW_KEYS,
} from "./launch-settings.js";
import { type RunnerVersions, runnerVersions } from "./lines.js";
import { minimumMacos } from "./macho.js";
import {
  APP_NAME_RULE,
  appNameProblem,
  executableName,
  isBundleVersion,
  MAX_APP_NAME_BYTES,
  PackageError,
  VERSION_RULE,
} from "./macos-bundle.js";
import type { MappedError } from "./mapped-error.js";
import {
  generateModuleTypes,
  ModuleTypesFileError,
  type ModuleTypesOutcome,
  type ModuleTypesRequest,
  moduleTypesLine,
  moduleTypesPath,
} from "./module-types-file.js";
import {
  type ModuleVersions,
  moduleProblem,
  runnerModules,
} from "./native-modules.js";
import {
  chooseIdentity,
  describeStep,
  FIND_IDENTITY,
  hasHardenedRuntime,
  listedIdentities,
  type SigningIdentity,
  signingRequest,
  signingSteps,
} from "./signing.js";
import {
  bundleForProduction,
  NEWER_MODULE_TITLE,
  newerModuleTexts,
  plainWarning,
} from "./update-build.js";
import { MAX_FILES, MAX_MANIFEST_BYTES } from "./update-limits.js";
import {
  ASSETS_DIR,
  BUNDLE_PATH,
  type Manifest,
  UpdateError,
} from "./update-manifest.js";
import {
  checkContents,
  type PackageFile,
  writeContents,
} from "./update-package.js";
import { zipEntryNames, zipHasEntry } from "./zip-entries.js";

// `dekto package`: the app as `<out>/<Name>.app`, signed ad hoc or with a Developer ID,
// and with `--zip` `<out>/<Name>.zip` of it. The app is made, signed and zipped in a
// staging directory beside its final place and only then moved there, so a failure at any
// step leaves an earlier app and zip as they were.

/** Where `dekto package` writes `<Name>.app`, relative to the app, without `--out`. */
export const DEFAULT_PACKAGE_OUT = "dist";

/**
 * The notices of the third-party code the runner links and an app's bundle carries: the
 * runner package holds this file, and the app carries it as `Contents/Resources/<file>`.
 */
export const NOTICES_FILE = "THIRD-PARTY-NOTICES.txt";

/** The package whose notices every app carries: the prebuilt runner of this CLI's release. */
const NOTICES_PACKAGE = "dekto-runner-darwin-arm64";

/**
 * Runs one program to its end and returns its stdout; throws if it cannot start or exits
 * with another status than 0. Every external tool `dekto package` uses runs through one.
 */
export type Run = (program: string, args: readonly string[]) => string;

/** Runs the program with its output captured. */
export const runProgram: Run = (program, args) =>
  execFileSync(program, [...args], { encoding: "utf8", stdio: "pipe" });

/** What a program wrote to its stdout and its stderr. */
export interface Output {
  readonly stdout: string;
  readonly stderr: string;
}

/**
 * Runs one program to its end and returns both its outputs, for a tool that writes what
 * is asked of it to stderr (`codesign -dv`); throws as {@link Run} does.
 */
export type RunOutput = (program: string, args: readonly string[]) => Output;

/** Runs the program with both its outputs captured. */
export const runProgramOutput: RunOutput = (program, args) => {
  const result = spawnSync(program, [...args], { encoding: "utf8" });
  if (result.error !== undefined) throw result.error;
  if (result.status !== 0)
    throw Object.assign(
      new Error(
        `${program} exited with ${result.status ?? `signal ${result.signal}`}`,
      ),
      { stderr: result.stderr },
    );
  return { stdout: result.stdout, stderr: result.stderr };
};

/**
 * The largest central directory of a `<Name>.zip` this command is taken to have written;
 * a zip with a larger one is not replaced. It bounds what is read, whatever the zip's
 * size. ditto writes one record per path in the app: at most {@link MAX_FILES} assets, 8
 * other files and 8 fixed directories, counted again for asset directories and doubled
 * for the AppleDouble `._` record of a path with extended attributes, which ditto wrote
 * before this command passed it `--norsrc`, so an older zip is still replaced. A record is 46
 * bytes, ditto's 12-byte timestamp field and its name: the prefix
 * `<Name>.app/Contents/Resources/dekto/package/` (with `._`) and the asset path, whose
 * bytes the manifest bounds. An app whose asset tree is deeper than this counts can make
 * a larger one, and its `--zip` run then fails when the new zip is read back, before
 * anything is renamed, so the old app and zip stay in place.
 */
export const MAX_ZIP_DIRECTORY_BYTES =
  4 * (MAX_FILES + 16) * (46 + 12 + MAX_APP_NAME_BYTES + 40) +
  4 * MAX_MANIFEST_BYTES;

/** Renames a file or directory, as `rename(2)` does. */
export type Rename = (from: string, to: string) => void;

/** What `dekto package` needs to know and to do. */
export interface PackageRequest {
  readonly settings: DevSettings;
  /** package.json's top-level `version`, as read. */
  readonly version: unknown;
  /** `--build`, already checked by the version rule; else the version. */
  readonly build?: string;
  /**
   * `--embed`: the directory of a package `dekto publish` signed, absolute. Required with
   * `"dekto".updates`, and refused without it.
   */
  readonly embed?: string;
  /**
   * `--sign`: a Developer ID Application identity's full name or SHA-1, or `-` for ad
   * hoc; it wins over `"dekto".signing.identity`. With neither, the app is signed ad hoc.
   */
  readonly sign?: string;
  /** `--zip`: also write `<out>/<Name>.zip` of the signed app. */
  readonly zip?: boolean;
  /** The `@dekto/core` the app resolves; `null` if none, which is then not checked. */
  readonly dekto: DektoPackage | null;
  /** The directory `<Name>.app` goes in, absolute. */
  readonly out: string;
  /** Says what `out` is in messages: `--out <dir>` or the default. */
  readonly outName: string;
  /** `process.platform`. */
  readonly platform: string;
  /** Finds the runner binary; called once the app's settings and `out` are checked. */
  readonly runner: () => Promise<string>;
  /**
   * Finds the runner's third-party notices, which the app carries; {@link runnerNotices}
   * unless a test replaces it. Called right after `runner`.
   */
  readonly notices?: () => string;
  readonly run: Run;
  /** Runs `codesign -dv`, whose answer is on stderr. */
  readonly runOutput: RunOutput;
  readonly rename?: Rename;
  /**
   * Asks a runner for its module types and compares them with the app's file, which it
   * is only ever asked to check; `generateModuleTypes` unless a test replaces it.
   */
  readonly moduleTypes?: (request: ModuleTypesRequest) => ModuleTypesOutcome;
}

/** What `dekto package` made, or why it made nothing. */
export type PackageResult =
  | {
      readonly type: "packaged";
      /** `<out>/<Name>.app`, with `out` resolved. */
      readonly app: string;
      readonly name: string;
      readonly version: string;
      readonly build: string;
      /** With `--embed`, the embedded package's sequence. */
      readonly embedded?: number;
      /** The Developer ID identity it is signed with; absent when signed ad hoc. */
      readonly identity?: SigningIdentity;
      /** With `--zip`, `<out>/<Name>.zip`. */
      readonly zip?: string;
      readonly warnings: readonly MappedError[];
    }
  | { readonly type: "failed"; readonly errors: readonly MappedError[] };

/** The settings of the app's bundle, as `dekto package` writes them. */
interface Bundle {
  readonly app: string;
  readonly name: string;
  readonly version: string;
  readonly build: string;
}

/**
 * Makes the app at `<out>/<Name>.app`: Info.plist, the runner as `Contents/MacOS/<Name>`
 * (the name decomposed by {@link executableName}; everywhere else it is as written),
 * `Resources/dekto/launch.json`, `Resources/THIRD-PARTY-NOTICES.txt` from the runner's
 * notices, in `Resources/dekto/package/` the production bundle with
 * its assets or, with `"dekto".updates`, the signed package `--embed` names byte for byte,
 * and, with `"dekto".icon`, `Resources/AppIcon.icns`, signed and verified: ad hoc, or
 * with a Developer ID identity, the hardened runtime and a timestamp, and then the
 * signature must show the runtime flag. With `--zip`, ditto zips the signed app into
 * `<Name>.zip`, which must then hold the marker. Everything that can be checked before
 * work is: the app's id, name and version, that `"dekto".updates` and `--embed` come
 * together, its launch.json, the platform, the icon file (inside the app, and its bytes),
 * that `out` resolves inside the app, that an existing `<Name>.app` is one `dekto package`
 * wrote (it holds `Contents/Resources/dekto/launch.json`) and, with `--zip`, that an
 * existing `<Name>.zip` is too (an entry `<Name>.app/Contents/Resources/dekto/launch.json`), the
 * embedded package as the runner checks it, and that a Developer ID identity is the one
 * valid Developer ID Application identity in the keychain it names. Only then is the
 * runner found, read and asked its versions (its notices read too), which must be those of the embedded package
 * or, without one, of the app's `@dekto/core`, its native modules, which must serve those
 * package.json `"dekto".native` needs, and the `launch.json` keys it reads, which must
 * include every window key the app sets and, for a menu-bar-only app, `menuBarApp`. With
 * `"dekto".native`, the runner's module types are compared with the app's file, which is
 * never written: a stale or missing file, a runner that cannot say its types, and each
 * module newer than package.json needs are warnings.
 */
export async function packageApp(
  request: PackageRequest,
): Promise<PackageResult> {
  const { settings, run, rename = renameSync } = request;
  const bundle = bundleSettings(request);
  const embedding = embedSettings(request);
  const menuBarApp = settings.menuBarApp === true;
  const launch = launchSettingsBytes(
    { ...bundle, menuBarApp },
    settings,
    embedding?.updates,
  );
  if (request.platform !== "darwin")
    throw new PackageError(
      `dekto package makes macOS apps and signs them with macOS's codesign, so it runs on macOS only, not ${request.platform}`,
    );
  const icon =
    settings.icon === undefined
      ? undefined
      : readIcon(settings.app, settings.icon);
  const out = onDisk(`resolving ${request.outName}`, () =>
    confined(settings.app, request.out, request.outName),
  );
  const target = join(out, `${bundle.name}.app`);
  const replaces = onDisk(`reading ${target}`, () => existingApp(target));
  const zipTarget =
    request.zip === true ? join(out, `${bundle.name}.zip`) : undefined;
  if (zipTarget !== undefined)
    onDisk(`reading ${zipTarget}`, () =>
      checkExistingZip(zipTarget, bundle.name),
    );
  const embedded =
    embedding === undefined
      ? undefined
      : {
          directory: embedding.directory,
          ...readEmbedded(
            embedding.directory,
            `--embed ${embedding.directory}`,
            bundle.app,
            embedding.updates,
          ),
        };
  const identity = signingIdentity(request);
  const types =
    settings.native === undefined
      ? null
      : {
          native: settings.native,
          path: moduleTypesPath(settings.app, settings.native),
        };
  const runnerPath = await request.runner();
  const runner = onDisk(`reading the runner ${runnerPath}`, () =>
    readFileSync(runnerPath),
  );
  const noticesPath = (request.notices ?? runnerNotices)();
  const notices = onDisk(
    `reading the runner's third-party notices ${noticesPath}`,
    () => readFileSync(noticesPath),
  );
  // Read before the runner runs: only an arm64 Mach-O is executed.
  const minimumSystemVersion = minimumMacos(runner, runnerPath);
  const versions = askVersions(run, runnerPath);
  if (embedded === undefined) checkDekto(versions, runnerPath, request.dekto);
  else checkEmbedded(versions, runnerPath, embedded);
  const unmet = moduleProblem(
    settings.native?.modules ?? new Map(),
    versions.modules,
    `the runner ${versions.runner} at ${runnerPath}`,
  );
  if (unmet !== null) throw new PackageError(unmet);
  checkWindowKeys(settings, versions, runnerPath);
  if (menuBarApp)
    checkMenuBarApp(
      "is written to launch.json as menuBarApp",
      versions,
      runnerPath,
    );
  const typesWarnings =
    types === null
      ? []
      : moduleTypesWarnings({
          ask: request.moduleTypes ?? generateModuleTypes,
          app: settings.app,
          ...types,
          runner: runnerPath,
          present: versions.modules,
        });
  const resources = join("Contents", "Resources", "dekto");
  const packageDirectory = join(target, resources, "package");
  const files = await packageContents(
    settings,
    packageDirectory,
    embedded?.files,
  );
  if (files.type === "failed") return files;
  const plist = infoPlist({
    identifier: bundle.app,
    name: bundle.name,
    version: bundle.version,
    build: bundle.build,
    minimumSystemVersion,
    menuBarApp,
    ...(icon === undefined ? {} : { iconFile: ICON_FILE }),
  });
  onDisk(`making ${out}`, () => mkdirSync(out, { recursive: true }));
  const staging = onDisk(`making a staging directory in ${out}`, () =>
    mkdtempSync(join(out, ".package-")),
  );
  let keepStaging = false;
  try {
    const staged = join(staging, `${bundle.name}.app`);
    onDisk(`writing ${staged}`, () => {
      const contents = join(staged, "Contents");
      mkdirSync(join(contents, "MacOS"), { recursive: true });
      mkdirSync(join(staged, resources, "package"), { recursive: true });
      writeFileSync(join(contents, "Info.plist"), plist);
      // New bytes in a new file: macOS kills a process whose signed file is rewritten in
      // place, and a copy call could carry extended attributes codesign refuses.
      const executable = join(contents, "MacOS", executableName(bundle.name));
      writeFileSync(executable, runner);
      chmodSync(executable, 0o755);
      writeFileSync(join(staged, resources, LAUNCH_SETTINGS_FILE), launch);
      // Before signing, so the seal covers it like every other resource.
      writeFileSync(join(contents, "Resources", NOTICES_FILE), notices);
      files.write(join(staged, resources, "package"));
      if (icon?.kind === "icns")
        writeFileSync(join(contents, "Resources", ICNS_FILE), icon.bytes);
    });
    if (icon?.kind === "png")
      makeIcns(run, icon, staging, join(staged, "Contents", "Resources"));
    sign(request, staged, identity);
    const stagedZip = join(staging, `${bundle.name}.zip`);
    if (zipTarget !== undefined) zip(run, staged, stagedZip, bundle.name);
    // A leading "." keeps it apart from `staged`: the name rule refuses one.
    const previous = join(staging, ".previous.app");
    const moves: Move[] = [
      ...(replaces
        ? [
            {
              from: target,
              to: previous,
              doing: `moving ${target} aside`,
              failure: `${target} could not be moved aside`,
              stranded: `the app that was there could not be moved back; it is at ${previous}`,
            },
          ]
        : []),
      {
        from: staged,
        to: target,
        doing: `moving the new app to ${target}`,
        failure: `the new app could not be moved to ${target}`,
        stranded: `the new app could not be moved back out of ${target}`,
      },
      // Last, and over the old zip at once: if it fails, nothing else is left to undo.
      ...(zipTarget === undefined
        ? []
        : [
            {
              from: stagedZip,
              to: zipTarget,
              doing: `moving the new zip to ${zipTarget}`,
              failure: `the new zip could not be moved to ${zipTarget}`,
              stranded: `the new zip could not be moved back out of ${zipTarget}`,
            },
          ]),
    ];
    const done: Move[] = [];
    for (const move of moves) {
      try {
        onDisk(move.doing, () => rename(move.from, move.to));
      } catch (error) {
        const stranded = undoMoves(rename, done);
        if (stranded.length === 0) throw error;
        keepStaging = true;
        throw new PackageError(
          `${move.failure}, and ${stranded.join(", and ")}`,
        );
      }
      done.push(move);
    }
  } finally {
    if (!keepStaging) rmSync(staging, { recursive: true, force: true });
  }
  return {
    type: "packaged",
    ...bundle,
    app: target,
    ...(embedded === undefined ? {} : { embedded: embedded.manifest.sequence }),
    ...(identity === undefined ? {} : { identity }),
    ...(zipTarget === undefined ? {} : { zip: zipTarget }),
    warnings: [...files.warnings, ...iconWarnings(icon), ...typesWarnings],
  };
}

/**
 * The notices file of the runner package this CLI resolves, which lists what Dekto's runner
 * links and what an app's bundle carries of Dekto's dependencies. The same file goes into
 * every app, whichever runner it has: an app's own runner crate or a `--runner` links at
 * least Dekto's runner, and what it adds is the app's to list (docs/packaging.md).
 */
export function runnerNotices(): string {
  let manifest: string | undefined;
  try {
    // Not `require.resolve`: that also looks in NODE_PATH, which pnpm's shims set.
    manifest = findPackageJSON(NOTICES_PACKAGE, import.meta.url);
  } catch (error) {
    if (errorCode(error) !== "ERR_MODULE_NOT_FOUND") throw error;
  }
  if (manifest === undefined)
    throw new PackageError(
      `${NOTICES_PACKAGE} is not installed, so there are no notices of the third-party code the runner links, which every app must carry; install dekto-cli with its optional dependencies`,
    );
  return join(dirname(manifest), NOTICES_FILE);
}

/**
 * The warnings about the app's module types: the file is missing or stale, or the runner
 * cannot say its types, and each module the runner has newer than package.json needs. A
 * package does not hold the types, so none of this stops it.
 */
function moduleTypesWarnings({
  ask,
  app,
  native,
  path,
  runner,
  present,
}: {
  readonly ask: (request: ModuleTypesRequest) => ModuleTypesOutcome;
  readonly app: string;
  readonly native: NativeSettings;
  readonly path: string;
  readonly runner: string;
  /** The runner's modules by `--version --json`; `null` in a shape this CLI does not read. */
  readonly present: ModuleVersions | null;
}): MappedError[] {
  const newer = newerModuleTexts(
    native.modules,
    present ?? new Map(),
    relative(app, path),
  ).map((message) => plainWarning(NEWER_MODULE_TITLE, message));
  let outcome: ModuleTypesOutcome;
  try {
    outcome = ask({ path, needs: native.modules, runner, check: true });
  } catch (error) {
    if (!(error instanceof ModuleTypesFileError)) throw error;
    return [plainWarning(UNCHECKED_TYPES_TITLE, error.message), ...newer];
  }
  switch (outcome.type) {
    // Either way the file holds the runner's types; a check never writes.
    case "fresh":
    case "written":
      return newer;
    case "missing":
    case "stale":
      return [
        plainWarning(
          "The module types are out of date",
          moduleTypesLine(app, outcome).text,
        ),
        ...newer,
      ];
    case "unsupported":
      return [
        plainWarning(UNCHECKED_TYPES_TITLE, moduleTypesLine(app, outcome).text),
        ...newer,
      ];
  }
}

const UNCHECKED_TYPES_TITLE = "The module types were not checked";

/** The package `--embed` names and the update settings it is checked with. */
interface Embedding {
  /** Absolute. */
  readonly directory: string;
  readonly updates: UpdateSettings;
}

/** `--embed` with `"dekto".updates`, each refused without the other. */
function embedSettings({
  settings,
  embed,
}: PackageRequest): Embedding | undefined {
  const { updates } = settings;
  if (updates === undefined && embed === undefined) return undefined;
  if (updates === undefined)
    throw new ConfigError(
      '--embed needs package.json "dekto".updates: the public key the embedded package, and every update after it, is checked with',
    );
  if (embed === undefined)
    throw new ConfigError(
      'package.json "dekto".updates is set, so the app runs only an embedded package signed with its key: pass --embed <dir>, a package dekto publish wrote, such as --embed <source>/<sequence>',
    );
  return { directory: embed, updates };
}

/** What a runner says it is by `--version --json`. */
export interface RunnerReport extends RunnerVersions {
  /** Its native modules; `null` when it states them in a shape this CLI does not read. */
  readonly modules: ModuleVersions | null;
  /**
   * The `launch.json` window keys it reads (`launch.window`): the original four when it
   * states none, as a runner older than the list does, and `null` when it states them in a
   * shape this CLI does not read.
   */
  readonly windowKeys: readonly string[] | null;
  /**
   * Whether it says that it reads `launch.json`'s `menuBarApp` (`launch.menuBarApp`), and
   * so knows `--menu-bar-app`; a runner older than the mode says nothing of it.
   */
  readonly menuBarApp: boolean;
}

/**
 * The versions the runner at `path` says it has, by `--version --json`, and its native
 * modules; refused when it cannot run or does not say its versions.
 */
export function askVersions(run: Run, path: string): RunnerReport {
  let output: string;
  try {
    output = run(path, ["--version", "--json"]);
  } catch (error) {
    throw new PackageError(
      `the runner ${path} --version --json failed: ${programFailure(error)}`,
    );
  }
  let value: unknown;
  try {
    value = JSON.parse(output);
  } catch {
    value = null;
  }
  const versions = isObject(value) ? runnerVersions(value) : null;
  if (versions === null || !isObject(value))
    throw new PackageError(
      `the runner ${path} does not say which protocol it speaks (--version --json); pass a dekto-runner of this release`,
    );
  return {
    ...versions,
    modules: runnerModules(value.modules),
    windowKeys: runnerWindowKeys(value.launch),
    menuBarApp: isObject(value.launch) && value.launch.menuBarApp === true,
  };
}

/** The window keys a runner's `launch` member lists; see {@link RunnerReport.windowKeys}. */
function runnerWindowKeys(launch: unknown): readonly string[] | null {
  if (launch === undefined) return ORIGINAL_WINDOW_KEYS;
  if (!isObject(launch)) return null;
  const { window } = launch;
  if (window === undefined) return ORIGINAL_WINDOW_KEYS;
  return Array.isArray(window) &&
    window.every((key): key is string => typeof key === "string")
    ? window
    : null;
}

/**
 * Refuses a runner that would refuse the `launch.json` window keys the app sets: a runner
 * refuses a key it does not know at start, after the app has shipped. The original four
 * are read by every runner that reads format 1.
 */
function checkWindowKeys(
  window: LaunchWindow,
  versions: RunnerReport,
  path: string,
): void {
  for (const key of launchWindowKeys(window)) {
    if (ORIGINAL_WINDOW_KEYS.includes(key)) continue;
    const written = `package.json "dekto".${key} is written to launch.json as window.${key}`;
    const runner = `the runner ${versions.runner} at ${path}`;
    if (versions.windowKeys === null)
      throw new PackageError(
        `${written}, but ${runner} does not say which launch.json keys it reads (--version --json); pass a dekto-runner of this release with --runner <path>`,
      );
    if (!versions.windowKeys.includes(key))
      throw new PackageError(
        `${written}, which ${runner} does not read, so the app would not start; pass a dekto-runner of this release with --runner <path>`,
      );
  }
}

/**
 * Refuses a runner that does not say it knows menu-bar-only apps: one from before the mode
 * refuses the `launch.json` key and the flag alike, so the app would not start. `use` says
 * what becomes of `"dekto".menuBarApp`.
 */
export function checkMenuBarApp(
  use: string,
  versions: RunnerReport,
  path: string,
): void {
  if (versions.menuBarApp) return;
  throw new PackageError(
    `package.json "dekto".menuBarApp ${use}, but the runner ${versions.runner} at ${path} does not say that it knows menu-bar-only apps (--version --json), and one that does not would not start the app; pass a dekto-runner of this release with --runner <path>`,
  );
}

/** How a runner is named in a message. */
function speaks(versions: RunnerVersions, path: string): string {
  return `the runner ${versions.runner} at ${path} speaks protocol ${versions.protocol} with host interface ${versions.hostInterface}`;
}

/** Refuses a runner that cannot run bundles of the app's `@dekto/core`; `null` is not checked. */
function checkDekto(
  versions: RunnerVersions,
  path: string,
  dekto: DektoPackage | null,
): void {
  if (
    dekto === null ||
    (versions.protocol === dekto.protocol &&
      versions.hostInterface === dekto.hostInterface)
  )
    return;
  throw new PackageError(
    `${speaks(versions, path)}, but @dekto/core ${dekto.version} in ${dekto.directory} needs protocol ${dekto.protocol} with host interface ${dekto.hostInterface}; install @dekto/core and dekto-cli of the same release, or pass a matching runner with --runner <path>`,
  );
}

/** Refuses a runner that would refuse the embedded package at launch. */
function checkEmbedded(
  versions: RunnerReport,
  path: string,
  {
    directory,
    manifest,
  }: { readonly directory: string; readonly manifest: Manifest },
): void {
  if (
    versions.protocol !== manifest.protocol ||
    versions.hostInterface !== manifest.hostInterface
  )
    throw new PackageError(
      `--embed ${directory}: the package is for protocol ${manifest.protocol} with host interface ${manifest.hostInterface}, but ${speaks(versions, path)}, so the app would not start; embed a package built with the dekto of this runner's release, or pass a matching runner with --runner <path>`,
    );
  checkEmbeddedModules(
    `--embed ${directory}`,
    manifest,
    `the runner ${versions.runner} at ${path}`,
    versions.modules,
  );
}

/** What goes in `Resources/dekto/package/`, checked and in memory, or why there is none. */
type Contents =
  | {
      readonly type: "ready";
      /** Writes it into the existing directory. */
      readonly write: (directory: string) => void;
      readonly warnings: readonly MappedError[];
    }
  | { readonly type: "failed"; readonly errors: readonly MappedError[] };

/**
 * The embedded package's files, or else the app's production bundle with its assets
 * within an update's caps. `packageDirectory` is where they go, for the source map's
 * paths.
 */
async function packageContents(
  settings: DevSettings,
  packageDirectory: string,
  embedded: readonly PackageFile[] | undefined,
): Promise<Contents> {
  if (embedded !== undefined)
    return {
      type: "ready",
      write: (directory) => {
        for (const { path, bytes } of embedded) {
          const target = join(directory, path);
          mkdirSync(dirname(target), { recursive: true });
          writeFileSync(target, bytes);
        }
      },
      warnings: [],
    };
  const bundled = await bundleForProduction(
    settings,
    join(packageDirectory, BUNDLE_PATH),
  );
  if (bundled.type === "failed") return bundled;
  const found = checkContents(bundled.script, join(settings.app, ASSETS_DIR));
  return {
    type: "ready",
    write: (directory) => void writeContents(directory, bundled.script, found),
    warnings: bundled.warnings,
  };
}

/** The icon `"dekto".icon` names, with the bytes that were checked. */
type AppIcon = CheckedIcon & {
  readonly bytes: Buffer;
  /** The icon as messages name it. */
  readonly name: string;
};

/**
 * Reads and checks the icon at `icon`, relative to the app. It must resolve, through any
 * symlinks, to a regular file inside the app, at most its kind's cap, which is checked
 * before it is read. The bytes checked are the bytes used.
 */
function readIcon(app: string, icon: string): AppIcon {
  const name = `package.json "dekto".icon ${icon}`;
  const kind = iconKind(icon);
  if (kind === null) throw new ConfigError(`${name} must be ${ICON_RULE}`);
  const real = onDisk(`resolving ${name}`, () => {
    try {
      return realpathSync(resolve(app, icon));
    } catch (error) {
      const code = errorCode(error);
      if (code === "ENOENT" || code === "ENOTDIR")
        throw new PackageError(`${name} does not exist`);
      throw error;
    }
  });
  const root = onDisk("resolving the app directory", () => realpathSync(app));
  if (!isInside(root, real))
    throw new PackageError(
      `${name} resolves to ${real}, outside the app ${root}; the icon must be inside the app`,
    );
  const stats = onDisk(`reading ${name}`, () => statSync(real));
  if (!stats.isFile()) throw new PackageError(`${name} is not a file`);
  const tooLarge = iconTooLarge(kind, stats.size);
  if (tooLarge !== null) throw new PackageError(`${name} ${tooLarge}`);
  const bytes = onDisk(`reading ${name}`, () => readFileSync(real));
  return { ...checkIcon(kind, bytes, name), bytes, name };
}

/**
 * Writes `Resources/AppIcon.icns` from a PNG icon: the checked bytes go into `staging`,
 * `sips` scales them into the iconset there and `iconutil` converts it, then the `.icns`
 * is read back and checked, since `iconutil` can exit with 0 having made less.
 */
function makeIcns(
  run: Run,
  icon: AppIcon,
  staging: string,
  resources: string,
): void {
  const source = join(staging, `${ICON_FILE}.png`);
  const iconset = join(staging, ICONSET_DIRECTORY);
  const output = join(resources, ICNS_FILE);
  onDisk(`writing ${iconset}`, () => {
    writeFileSync(source, icon.bytes);
    mkdirSync(iconset);
  });
  for (const step of icnsSteps(source, iconset, output)) runStep(run, step);
  const made = onDisk(`reading the ${ICNS_FILE} iconutil made`, () =>
    readFileSync(output),
  );
  checkIcon("icns", made, `the ${ICNS_FILE} iconutil made`);
}

/** A warning for a PNG icon smaller than the largest iconset image, which is scaled up. */
function iconWarnings(icon: AppIcon | undefined): MappedError[] {
  if (icon?.kind !== "png" || icon.pixels >= RECOMMENDED_ICON_PIXELS) return [];
  return [
    plainWarning(
      "The icon is scaled up",
      `${icon.name} is ${icon.pixels} px, so its ${RECOMMENDED_ICON_PIXELS} px image (512 points at 2x) is scaled up from it; a ${RECOMMENDED_ICON_PIXELS} px PNG is sharp on Retina displays`,
    ),
  ];
}

/** The app id, name, version and build, each refused by its rule before any work. */
function bundleSettings({ settings, version, build }: PackageRequest): Bundle {
  const { appId, name, title } = settings;
  if (appId === undefined)
    throw new ConfigError(
      'a packaged app needs an id: set package.json "dekto".app, for example "com.example.notes"',
    );
  if (typeof version !== "string" || !isBundleVersion(version)) {
    const found = typeof version === "string" ? `is ${version}; it ` : "";
    throw new ConfigError(
      `package.json "version" ${found}must be ${VERSION_RULE}: it is the app's version`,
    );
  }
  return {
    app: appId,
    name: name ?? nameFromTitle(title),
    version,
    build: build ?? version,
  };
}

function nameFromTitle(title: string | undefined): string {
  if (title === undefined)
    throw new ConfigError(
      `a packaged app needs a name: set package.json "dekto".name (or "dekto".title) to ${APP_NAME_RULE}`,
    );
  const problem = appNameProblem(title);
  if (problem !== null)
    throw new ConfigError(
      `package.json "dekto".title ${problem}, so it cannot name the app; set package.json "dekto".name to ${APP_NAME_RULE}`,
    );
  return title;
}

/**
 * `out` with every symlink resolved, refused unless it is the app directory or below it:
 * its nearest existing ancestor is resolved by `realpath` and the missing rest appended,
 * so a symlink anywhere on the way that leaves the app is refused before any work.
 */
function confined(app: string, out: string, outName: string): string {
  const missing: string[] = [];
  let existing = out;
  while (lstatOrNull(existing) === null && dirname(existing) !== existing) {
    missing.unshift(basename(existing));
    existing = dirname(existing);
  }
  const resolve = (path: string, what: string) => {
    try {
      return realpathSync(path);
    } catch (error) {
      throw new PackageError(
        `cannot resolve ${what} ${path} (${errorCode(error)})`,
      );
    }
  };
  const root = resolve(app, "the app directory");
  const ancestor = resolve(existing, outName);
  if (!statSync(ancestor).isDirectory())
    throw new PackageError(
      `${outName} names ${ancestor}${missing.length === 0 ? "" : " as a directory"}, which is not a directory`,
    );
  const resolved = join(ancestor, ...missing);
  if (!isInside(root, resolved))
    throw new PackageError(
      `${outName} resolves to ${resolved}, outside the app ${root}; dekto package writes only inside the app`,
    );
  return resolved;
}

/** Whether `path` is `root` or below it; both are resolved. */
function isInside(root: string, path: string): boolean {
  const inside = relative(root, path);
  return inside.split(sep)[0] !== ".." && !isAbsolute(inside);
}

/**
 * Whether `target` exists, refused unless it is a directory that holds the marker
 * `Contents/Resources/dekto/launch.json`: the CLI replaces only what it wrote.
 */
function existingApp(target: string): boolean {
  const stats = lstatOrNull(target);
  if (stats === null) return false;
  const marker = lstatOrNull(
    join(target, "Contents", "Resources", "dekto", LAUNCH_SETTINGS_FILE),
  );
  if (!stats.isDirectory() || marker === null || !marker.isFile())
    throw new PackageError(
      `${target} exists, but dekto package did not write it (it has no Contents/Resources/dekto/${LAUNCH_SETTINGS_FILE}); remove it yourself or pass another --out`,
    );
  return true;
}

/**
 * The Developer ID identity the app is signed with, or `undefined` for ad hoc. A
 * requested identity must be the one valid identity `security find-identity` lists by
 * that name or SHA-1, and a Developer ID Application one.
 */
function signingIdentity({
  sign,
  settings,
  run,
}: PackageRequest): SigningIdentity | undefined {
  const wanted = signingRequest(sign, settings.signing?.identity);
  if (wanted.type === "ad hoc") return undefined;
  return chooseIdentity(listedIdentities(runStep(run, FIND_IDENTITY)), wanted);
}

/**
 * Signs `app`, which also seals its resources, then has codesign verify it; signed with a
 * Developer ID, its signature must also show the hardened runtime.
 */
function sign(
  { run, runOutput }: PackageRequest,
  app: string,
  identity: SigningIdentity | undefined,
): void {
  const subject = basename(app);
  for (const step of signingSteps(app, subject, identity)) runStep(run, step);
  if (identity === undefined) return;
  const { program, args, flags } = describeStep(app, subject);
  let description: string;
  try {
    description = runOutput(program, args).stderr;
  } catch (error) {
    throw new PackageError(
      `${program} ${flags} failed for ${subject}: ${programFailure(error)}`,
    );
  }
  if (!hasHardenedRuntime(description))
    throw new PackageError(
      `codesign signed ${subject} without the hardened runtime (codesign -dv shows no runtime flag), which a Developer ID app needs to be notarized`,
    );
}

/**
 * Zips the signed `app` into `output` with ditto, keeping `<name>.app/` as the top
 * entry, then checks the zip holds the marker, since ditto can exit with 0 having made
 * less, and nothing outside `<name>.app/`. `--norsrc` (which implies `--noextattr` and
 * `--noacl`) leaves out the AppleDouble `._` entries ditto otherwise writes for every
 * path with extended attributes: an unzip tool that does not know them writes them into
 * the app as files and breaks its seal. The signature is in the executable and
 * `_CodeSignature`, which are files, so the unpacked app still verifies.
 */
export function zip(run: Run, app: string, output: string, name: string): void {
  const subject = `${name}.zip`;
  runStep(run, {
    program: "ditto",
    args: ["-c", "-k", "--norsrc", "--keepParent", app, output],
    flags: "-c -k --norsrc --keepParent",
    subject,
  });
  const entries = onDisk(
    `reading the ${subject} ditto made`,
    () => zipEntryNames(output, MAX_ZIP_DIRECTORY_BYTES) ?? [],
  );
  const marker = Buffer.from(zipMarker(name), "utf8");
  if (!entries.some((entry) => entry.equals(marker)))
    throw new PackageError(
      `the ${subject} ditto made has no ${zipMarker(name)}, so it is not a zip of the app`,
    );
  // An entry such as __MACOSX/, where ditto --sequesterRsrc puts resource forks.
  const top = Buffer.from(`${name}.app/`, "utf8");
  const outside = entries.find(
    (entry) => !entry.subarray(0, top.length).equals(top),
  );
  if (outside !== undefined)
    throw new PackageError(
      `the ${subject} ditto made holds ${outside.toString("utf8")}, which is outside ${name}.app/, so it is not a zip of the app alone`,
    );
}

/** The entry that marks a `<name>.zip` dekto package wrote: the app's launch.json. */
export function zipMarker(name: string): string {
  return `${name}.app/Contents/Resources/dekto/${LAUNCH_SETTINGS_FILE}`;
}

/**
 * Refuses an existing `target` unless it is a regular file and a zip with the entry
 * {@link zipMarker}: the CLI replaces only what it wrote.
 */
function checkExistingZip(target: string, name: string): void {
  const stats = lstatOrNull(target);
  if (stats === null) return;
  if (
    !stats.isFile() ||
    !zipHasEntry(target, zipMarker(name), MAX_ZIP_DIRECTORY_BYTES)
  )
    throw new PackageError(
      `${target} exists, but dekto package did not write it (it is not a zip with ${zipMarker(name)}); remove it yourself or pass another --out`,
    );
}

/** One rename of the replace step, with what to say if it fails or cannot be undone. */
interface Move {
  readonly from: string;
  readonly to: string;
  /** What the rename does, for the error when it fails. */
  readonly doing: string;
  /** What failed, for the error when it fails and an earlier move cannot be undone. */
  readonly failure: string;
  /** Where things are left when this move cannot be undone. */
  readonly stranded: string;
}

/** Undoes `done`, last first; says what could not be moved back, if anything. */
function undoMoves(rename: Rename, done: readonly Move[]): string[] {
  const stranded: string[] = [];
  for (const move of [...done].reverse())
    try {
      rename(move.to, move.from);
    } catch {
      stranded.push(move.stranded);
    }
  return stranded;
}

/**
 * Runs `step` and returns its stdout; a failure becomes a {@link PackageError} that names
 * the step.
 */
export function runStep(
  run: Run,
  { program, args, flags, subject }: ToolStep,
): string {
  try {
    return run(program, args);
  } catch (error) {
    throw new PackageError(
      `${program} ${flags} failed for ${subject}: ${programFailure(error)}`,
    );
  }
}

/** Runs `step`; a filesystem error becomes a {@link PackageError} saying what was done. */
export function onDisk<Result>(doing: string, step: () => Result): Result {
  return refuseFailure(
    step,
    (error) => new PackageError(`${doing} failed (${errorCode(error)})`),
    (error) =>
      error instanceof PackageError ||
      error instanceof ConfigError ||
      error instanceof UpdateError,
  );
}
