// `dekto dev`'s app, `<Name> Dev.app`: an Info.plist and a symbolic link to the runner. The
// runner started through the link is inside a .app with a bundle identifier, which macOS's
// notification centre needs; started bare it answers that notifications are unavailable
// (docs/dev.md "Notifications under dekto dev").

import {
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  renameSync,
  rmSync,
  type Stats,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { isAppId } from "./app-id.js";
import { errorCode } from "./fs-errors.js";
import { infoPlist } from "./info-plist.js";
import { appNameProblem } from "./macos-bundle.js";

/** The directory of the app's dev app, relative to the app. Spotlight skips `.noindex`. */
export const DEV_APP_DIRECTORY = "node_modules/.cache/dekto/dev-app.noindex";

/** The dev app's executable: a symbolic link to the runner. */
export const DEV_APP_EXECUTABLE = "dekto-runner";

/** The dev app's `CFBundleShortVersionString` and `CFBundleVersion`. */
const DEV_APP_VERSION = "1";

/** The app `dekto dev` runs, as the dev app is made from it. */
export interface DevAppRequest {
  /** Absolute directory of the app's package.json. */
  readonly app: string;
  /** `"dekto".app`; without it there is no dev app. */
  readonly appId: string | undefined;
  /** `"dekto".name`. */
  readonly name: string | undefined;
  /** The window title, the name when `"dekto".name` is not set, as `dekto package` has it. */
  readonly title: string | undefined;
  /** `"dekto".menuBarApp`; the dev app then states it as the packaged app does. */
  readonly menuBarApp: boolean;
  /** Absolute path of the runner `dekto dev` resolved. */
  readonly runner: string;
  readonly platform: NodeJS.Platform;
}

/** What `dekto dev` starts. */
export interface DevAppLaunch {
  /** The dev app's executable, or the runner itself. */
  readonly executable: string;
  /** Why an app with an id starts the bare runner, in one line. */
  readonly warning?: string;
}

/** The dev app is something dekto did not make; the message says what and what to do. */
class NotOurs extends Error {
  override readonly name = "NotOurs";
}

/**
 * The executable to start the runner by. On macOS, for an app with an id, that is
 * `<app>/node_modules/.cache/dekto/dev-app.noindex/<Name> Dev.app/Contents/MacOS/dekto-runner`,
 * a symbolic link to `runner`, beside an Info.plist with `CFBundleIdentifier`
 * `<app id>.dev`, `CFBundleName` `<Name> Dev` and, for a menu-bar-only app, `LSUIElement`.
 * `<Name>` is `"dekto".name`, else the window title, else the app id: the first that makes
 * a name by the app name rule. The dev app is made when missing, used as it is when
 * current, and made again when its Info.plist or its link differs. Nothing that is not
 * exactly what this function makes is followed, read beyond its size or replaced.
 * Elsewhere, without an id, or when the dev app cannot be made or is not one dekto made,
 * it is `runner`, the last two with a warning that says why.
 */
export function devApp(request: DevAppRequest): DevAppLaunch {
  const { app, appId, runner } = request;
  if (request.platform !== "darwin" || appId === undefined)
    return { executable: runner };
  const bare = (reason: string) => ({
    executable: runner,
    warning: `Notifications are unavailable in this run: ${reason}.`,
  });
  const identifier = `${appId}.dev`;
  if (!isAppId(identifier))
    return bare(
      `the dev app's id ${identifier} is longer than an app id may be; use a shorter package.json "dekto".app`,
    );
  const name = [request.name, request.title, appId]
    .map((base) => (base === undefined ? undefined : `${base} Dev`))
    .find(
      (candidate) =>
        candidate !== undefined && appNameProblem(candidate) === null,
    );
  if (name === undefined)
    return bare(
      `neither package.json "dekto".name, the window title nor the app id makes a name for the dev app "<Name> Dev"; set a shorter "dekto".name`,
    );
  const root = join(app, DEV_APP_DIRECTORY);
  const bundle = join(root, `${name}.app`);
  const plist = infoPlist({
    identifier,
    name,
    executable: DEV_APP_EXECUTABLE,
    version: DEV_APP_VERSION,
    build: DEV_APP_VERSION,
    menuBarApp: request.menuBarApp,
  });
  try {
    stage(root, bundle, plist, runner);
  } catch (error) {
    if (error instanceof NotOurs) return bare(error.message);
    return bare(`cannot make the dev app ${bundle} (${errorCode(error)})`);
  }
  return { executable: join(bundle, "Contents", "MacOS", DEV_APP_EXECUTABLE) };
}

/** Leaves `bundle` current, making it again when it is missing or stale. */
function stage(root: string, bundle: string, plist: string, runner: string) {
  mkdirSync(dirname(root), { recursive: true });
  try {
    mkdirSync(root);
  } catch (error) {
    if (errorCode(error) !== "EEXIST") throw error;
  }
  if (!lstatSync(root).isDirectory())
    throw new NotOurs(
      `${root} is not a directory; remove it to let dekto make the dev app`,
    );
  // A second try, for a run of the same app that made the dev app meanwhile.
  for (let tries = 0; ; tries += 1) {
    const found = inspect(bundle, plist, runner);
    if (found === "current") return;
    const staging = mkdtempSync(join(root, ".staging-"));
    try {
      const made = join(staging, "made.app");
      write(made, plist, runner);
      if (found === "stale") renameSync(bundle, join(staging, "stale.app"));
      renameSync(made, bundle);
      return;
    } catch (error) {
      const raced = ["EEXIST", "ENOTEMPTY"].includes(errorCode(error));
      if (!raced || tries > 0) throw error;
    } finally {
      rmSync(staging, { recursive: true, force: true });
    }
  }
}

/** Writes a dev app at `bundle`, which does not exist yet. */
function write(bundle: string, plist: string, runner: string) {
  const macos = join(bundle, "Contents", "MacOS");
  mkdirSync(macos, { recursive: true });
  writeFileSync(join(bundle, "Contents", "Info.plist"), plist);
  symlinkSync(runner, join(macos, DEV_APP_EXECUTABLE));
}

/**
 * Whether the dev app at `bundle` is missing, current or stale, or a `NotOurs` when it is
 * not exactly what {@link write} makes: a directory holding `Contents` alone, which holds
 * `Info.plist`, a regular file, and `MacOS`, which holds the executable, a symbolic link.
 */
function inspect(
  bundle: string,
  plist: string,
  runner: string,
): "missing" | "current" | "stale" {
  const top = lstatOrNull(bundle);
  if (top === null) return "missing";
  const notOurs = new NotOurs(
    `${bundle} is not a dev app dekto made; remove it to let dekto make it again`,
  );
  const contents = join(bundle, "Contents");
  const macos = join(contents, "MacOS");
  const plistPath = join(contents, "Info.plist");
  const executable = join(macos, DEV_APP_EXECUTABLE);
  const shapes: readonly (readonly [string, (stats: Stats) => boolean])[] = [
    [bundle, (stats) => stats.isDirectory()],
    [contents, (stats) => stats.isDirectory()],
    [plistPath, (stats) => stats.isFile()],
    [macos, (stats) => stats.isDirectory()],
    [executable, (stats) => stats.isSymbolicLink()],
  ];
  for (const [path, isExpected] of shapes) {
    const stats = lstatOrNull(path);
    if (stats === null || !isExpected(stats)) throw notOurs;
  }
  const holds = (directory: string, names: readonly string[]) =>
    readdirSync(directory).sort().join("/") === [...names].sort().join("/");
  if (
    !holds(bundle, ["Contents"]) ||
    !holds(contents, ["Info.plist", "MacOS"]) ||
    !holds(macos, [DEV_APP_EXECUTABLE])
  )
    throw notOurs;
  // Read only at the size it must have.
  const current =
    lstatSync(plistPath).size === Buffer.byteLength(plist) &&
    readFileSync(plistPath, "utf8") === plist &&
    readlinkSync(executable) === runner;
  return current ? "current" : "stale";
}

function lstatOrNull(path: string): Stats | null {
  return lstatSync(path, { throwIfNoEntry: false }) ?? null;
}
