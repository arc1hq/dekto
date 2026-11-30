import { execFileSync } from "node:child_process";
import {
  chmodSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  type Stats,
  statSync,
  writeFileSync,
} from "node:fs";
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
  type UpdateSettings,
} from "./config.js";
import { readEmbedded } from "./embed.js";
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
  launchSettingsBytes,
} from "./launch-settings.js";
import { type RunnerVersions, runnerVersions } from "./lines.js";
import { minimumMacos } from "./macho.js";
import {
  APP_NAME_RULE,
  appNameProblem,
  isBundleVersion,
  PackageError,
  VERSION_RULE,
} from "./macos-bundle.js";
import type { MappedError } from "./mapped-error.js";
import type { TansyPackage } from "./tansy-package.js";
import { bundleForProduction } from "./update-build.js";
import {
  ASSETS_DIR,
  BUNDLE_PATH,
  errorCode,
  type Manifest,
  UpdateError,
} from "./update-manifest.js";
import {
  checkContents,
  type PackageFile,
  writeContents,
} from "./update-package.js";

// `tansy package`: the app as `<out>/<Name>.app`, ad-hoc signed. The app is made and
// signed in a staging directory beside its final place and only then moved there, so a
// failure at any step leaves an earlier app as it was.

/** Where `tansy package` writes `<Name>.app`, relative to the app, without `--out`. */
export const DEFAULT_PACKAGE_OUT = "dist";

/**
 * Runs one program to its end and returns its stdout; throws if it cannot start or exits
 * with another status than 0. Every external tool `tansy package` uses runs through one.
 */
export type Run = (program: string, args: readonly string[]) => string;

/** Runs the program with its output captured. */
export const runProgram: Run = (program, args) =>
  execFileSync(program, [...args], { encoding: "utf8", stdio: "pipe" });

/** Renames a file or directory, as `rename(2)` does. */
export type Rename = (from: string, to: string) => void;

/** What `tansy package` needs to know and to do. */
export interface PackageRequest {
  readonly settings: DevSettings;
  /** package.json's top-level `version`, as read. */
  readonly version: unknown;
  /** `--build`, already checked by the version rule; else the version. */
  readonly build?: string;
  /**
   * `--embed`: the directory of a package `tansy publish` signed, absolute. Required with
   * `"tansy".updates`, and refused without it.
   */
  readonly embed?: string;
  /** The `tansy` the app resolves; `null` if none, which is then not checked. */
  readonly tansy: TansyPackage | null;
  /** The directory `<Name>.app` goes in, absolute. */
  readonly out: string;
  /** Says what `out` is in messages: `--out <dir>` or the default. */
  readonly outName: string;
  /** `process.platform`. */
  readonly platform: string;
  /** Finds the runner binary; called once the app's settings and `out` are checked. */
  readonly runner: () => Promise<string>;
  readonly run: Run;
  readonly rename?: Rename;
}

/** What `tansy package` made, or why it made nothing. */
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
      readonly warnings: readonly MappedError[];
    }
  | { readonly type: "failed"; readonly errors: readonly MappedError[] };

/** The settings of the app's bundle, as `tansy package` writes them. */
interface Bundle {
  readonly app: string;
  readonly name: string;
  readonly version: string;
  readonly build: string;
}

/**
 * Makes the app at `<out>/<Name>.app`: Info.plist, the runner as `Contents/MacOS/<Name>`,
 * `Resources/tansy/launch.json`, in `Resources/tansy/package/` the production bundle with
 * its assets or, with `"tansy".updates`, the signed package `--embed` names byte for byte,
 * and, with `"tansy".icon`, `Resources/AppIcon.icns`, signed ad hoc and verified.
 * Everything that can be checked before work is: the app's id, name and version, that
 * `"tansy".updates` and `--embed` come together, its launch.json, the platform, the icon
 * file (inside the app, and its bytes), that `out` resolves inside the app, that an
 * existing `<Name>.app` is one `tansy package` wrote (it holds
 * `Contents/Resources/tansy/launch.json`), and the embedded package as the runner checks
 * it. Only then is the runner found, read and asked its versions, which must be those of
 * the embedded package or, without one, of the app's `tansy`.
 */
export async function packageApp(
  request: PackageRequest,
): Promise<PackageResult> {
  const { settings, run, rename = renameSync } = request;
  const bundle = bundleSettings(request);
  const embedding = embedSettings(request);
  const launch = launchSettingsBytes(bundle.app, settings, embedding?.updates);
  if (request.platform !== "darwin")
    throw new PackageError(
      `tansy package makes macOS apps and signs them with macOS's codesign, so it runs on macOS only, not ${request.platform}`,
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
  const runnerPath = await request.runner();
  const runner = onDisk(`reading the runner ${runnerPath}`, () =>
    readFileSync(runnerPath),
  );
  // Read before the runner runs: only an arm64 Mach-O is executed.
  const minimumSystemVersion = minimumMacos(runner, runnerPath);
  const versions = askVersions(run, runnerPath);
  if (embedded === undefined) checkTansy(versions, runnerPath, request.tansy);
  else checkEmbedded(versions, runnerPath, embedded);
  const resources = join("Contents", "Resources", "tansy");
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
      const executable = join(contents, "MacOS", bundle.name);
      writeFileSync(executable, runner);
      chmodSync(executable, 0o755);
      writeFileSync(join(staged, resources, LAUNCH_SETTINGS_FILE), launch);
      files.write(join(staged, resources, "package"));
      if (icon?.kind === "icns")
        writeFileSync(join(contents, "Resources", ICNS_FILE), icon.bytes);
    });
    if (icon?.kind === "png")
      makeIcns(run, icon, staging, join(staged, "Contents", "Resources"));
    sign(run, staged);
    // A leading "." keeps it apart from `staged`: the name rule refuses one.
    const previous = join(staging, ".previous.app");
    if (replaces)
      onDisk(`moving ${target} aside`, () => rename(target, previous));
    try {
      onDisk(`moving the new app to ${target}`, () => rename(staged, target));
    } catch (error) {
      if (replaces)
        try {
          rename(previous, target);
        } catch {
          keepStaging = true;
          throw new PackageError(
            `the new app could not be moved to ${target}, and the app that was there could not be moved back; it is at ${previous}`,
          );
        }
      throw error;
    }
  } finally {
    if (!keepStaging) rmSync(staging, { recursive: true, force: true });
  }
  return {
    type: "packaged",
    ...bundle,
    app: target,
    ...(embedded === undefined ? {} : { embedded: embedded.manifest.sequence }),
    warnings: [...files.warnings, ...iconWarnings(icon)],
  };
}

/** The package `--embed` names and the update settings it is checked with. */
interface Embedding {
  /** Absolute. */
  readonly directory: string;
  readonly updates: UpdateSettings;
}

/** `--embed` with `"tansy".updates`, each refused without the other. */
function embedSettings({
  settings,
  embed,
}: PackageRequest): Embedding | undefined {
  const { updates } = settings;
  if (updates === undefined && embed === undefined) return undefined;
  if (updates === undefined)
    throw new ConfigError(
      '--embed needs package.json "tansy".updates: the public key the embedded package, and every update after it, is checked with',
    );
  if (embed === undefined)
    throw new ConfigError(
      'package.json "tansy".updates is set, so the app runs only an embedded package signed with its key: pass --embed <dir>, a package tansy publish wrote, such as --embed <source>/<sequence>',
    );
  return { directory: embed, updates };
}

/**
 * The versions the runner at `path` says it has, by `--version --json`; refused when it
 * cannot run or does not say them.
 */
function askVersions(run: Run, path: string): RunnerVersions {
  let output: string;
  try {
    output = run(path, ["--version", "--json"]);
  } catch (error) {
    throw new PackageError(
      `the runner ${path} --version --json failed: ${reason(error)}`,
    );
  }
  let value: unknown;
  try {
    value = JSON.parse(output);
  } catch {
    value = null;
  }
  const versions = isObject(value) ? runnerVersions(value) : null;
  if (versions === null)
    throw new PackageError(
      `the runner ${path} does not say which protocol it speaks (--version --json); pass a tansy-runner of this release`,
    );
  return versions;
}

/** How a runner is named in a message. */
function speaks(versions: RunnerVersions, path: string): string {
  return `the runner ${versions.runner} at ${path} speaks protocol ${versions.protocol} with host interface ${versions.hostInterface}`;
}

/** Refuses a runner that cannot run bundles of the app's `tansy`; `null` is not checked. */
function checkTansy(
  versions: RunnerVersions,
  path: string,
  tansy: TansyPackage | null,
): void {
  if (
    tansy === null ||
    (versions.protocol === tansy.protocol &&
      versions.hostInterface === tansy.hostInterface)
  )
    return;
  throw new PackageError(
    `${speaks(versions, path)}, but tansy ${tansy.version} in ${tansy.directory} needs protocol ${tansy.protocol} with host interface ${tansy.hostInterface}; install tansy and tansy-cli of the same release, or pass a matching runner with --runner <path>`,
  );
}

/** Refuses a runner that would refuse the embedded package at launch. */
function checkEmbedded(
  versions: RunnerVersions,
  path: string,
  {
    directory,
    manifest,
  }: { readonly directory: string; readonly manifest: Manifest },
): void {
  if (
    versions.protocol === manifest.protocol &&
    versions.hostInterface === manifest.hostInterface
  )
    return;
  throw new PackageError(
    `--embed ${directory}: the package is for protocol ${manifest.protocol} with host interface ${manifest.hostInterface}, but ${speaks(versions, path)}, so the app would not start; embed a package built with the tansy of this runner's release, or pass a matching runner with --runner <path>`,
  );
}

/** What goes in `Resources/tansy/package/`, checked and in memory, or why there is none. */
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

/** The icon `"tansy".icon` names, with the bytes that were checked. */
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
  const name = `package.json "tansy".icon ${icon}`;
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
    {
      kind: "warning",
      title: "The icon is scaled up",
      message: `${icon.name} is ${icon.pixels} px, so its ${RECOMMENDED_ICON_PIXELS} px image (512 points at 2x) is scaled up from it; a ${RECOMMENDED_ICON_PIXELS} px PNG is sharp on Retina displays`,
      frames: [],
      excerpt: null,
      componentStack: [],
      truncated: false,
    },
  ];
}

/** The app id, name, version and build, each refused by its rule before any work. */
function bundleSettings({ settings, version, build }: PackageRequest): Bundle {
  const { appId, name, title } = settings;
  if (appId === undefined)
    throw new ConfigError(
      'a packaged app needs an id: set package.json "tansy".app, for example "com.example.notes"',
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
      `a packaged app needs a name: set package.json "tansy".name (or "tansy".title) to ${APP_NAME_RULE}`,
    );
  const problem = appNameProblem(title);
  if (problem !== null)
    throw new ConfigError(
      `package.json "tansy".title ${problem}, so it cannot name the app; set package.json "tansy".name to ${APP_NAME_RULE}`,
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
      `${outName} resolves to ${resolved}, outside the app ${root}; tansy package writes only inside the app`,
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
 * `Contents/Resources/tansy/launch.json`: the CLI replaces only what it wrote.
 */
function existingApp(target: string): boolean {
  const stats = lstatOrNull(target);
  if (stats === null) return false;
  const marker = lstatOrNull(
    join(target, "Contents", "Resources", "tansy", LAUNCH_SETTINGS_FILE),
  );
  if (!stats.isDirectory() || marker === null || !marker.isFile())
    throw new PackageError(
      `${target} exists, but tansy package did not write it (it has no Contents/Resources/tansy/${LAUNCH_SETTINGS_FILE}); remove it yourself or pass another --out`,
    );
  return true;
}

/** Signs `app` ad hoc, which also seals its resources, then has codesign verify it. */
function sign(run: Run, app: string): void {
  const subject = basename(app);
  for (const flags of [
    ["--force", "--sign", "-"],
    ["--verify", "--strict"],
  ])
    runStep(run, {
      program: "codesign",
      args: [...flags, app],
      flags: flags.join(" "),
      subject,
    });
}

/** Runs `step`; a failure becomes a {@link PackageError} that names the step. */
function runStep(run: Run, { program, args, flags, subject }: ToolStep): void {
  try {
    run(program, args);
  } catch (error) {
    throw new PackageError(
      `${program} ${flags} failed for ${subject}: ${reason(error)}`,
    );
  }
}

/** The first line a failed program wrote to stderr, else the error's message. */
function reason(error: unknown): string {
  const stderr =
    error instanceof Error && "stderr" in error ? `${error.stderr}` : "";
  const line = stderr
    .split("\n")
    .map((text) => text.trim())
    .find((text) => text !== "");
  return line ?? (error instanceof Error ? error.message : `${error}`);
}

/** Runs `step`; a filesystem error becomes a {@link PackageError} saying what was done. */
function onDisk<Result>(doing: string, step: () => Result): Result {
  try {
    return step();
  } catch (error) {
    if (
      error instanceof PackageError ||
      error instanceof ConfigError ||
      error instanceof UpdateError
    )
      throw error;
    throw new PackageError(`${doing} failed (${errorCode(error)})`);
  }
}

/** `lstat`, or `null` when `path` or a directory on the way to it does not exist. */
function lstatOrNull(path: string): Stats | null {
  try {
    return lstatSync(path, { throwIfNoEntry: false }) ?? null;
  } catch (error) {
    // A file where a directory should be: nothing is at `path`.
    if (errorCode(error) === "ENOTDIR") return null;
    throw error;
  }
}
