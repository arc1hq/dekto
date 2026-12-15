import type { UpdateSettings } from "./config.js";
import { PackageError } from "./macos-bundle.js";

// A packaged app's native launch settings, `Contents/Resources/dekto/launch.json`. The
// constants equal the `pub const`s of the same names in crates/dekto-runner/src/packaged.rs
// (pinned by packages/dekto/src/rust-constants.test.ts), so `dekto package` never writes a
// file the runner refuses.

/** The `launch.json` format `dekto package` writes, the only one the runner reads. */
export const LAUNCH_SETTINGS_FORMAT = 1;

/** Largest `launch.json` the runner reads, in bytes. */
export const MAX_LAUNCH_SETTINGS_BYTES = 16 * 1024;

/** The launch settings' file name in `Resources/dekto`. */
export const LAUNCH_SETTINGS_FILE = "launch.json";

/**
 * The app `launch.json` is for: its id, its name as `CFBundleName` holds it and whether it
 * runs from the menu bar only.
 */
export interface LaunchApp {
  readonly app: string;
  readonly name: string;
  readonly menuBarApp?: boolean;
}

/** The window members of `launch.json`; an absent one keeps the runner's default. */
export interface LaunchWindow {
  readonly title?: string;
  readonly width?: number;
  readonly height?: number;
  readonly titlebar?: string;
  readonly minWidth?: number;
  readonly minHeight?: number;
}

/**
 * The window keys `launch.json` format 1 has, in the order they are written. Every runner
 * that reads format 1 reads the first four; a runner states the ones it reads in
 * `--version --json` (`launch.window`).
 */
const WINDOW_KEYS = [
  "title",
  "width",
  "height",
  "titlebar",
  "minWidth",
  "minHeight",
] as const satisfies readonly (keyof LaunchWindow)[];

/** The window keys every runner that reads format 1 reads. */
export const ORIGINAL_WINDOW_KEYS: readonly string[] = WINDOW_KEYS.slice(0, 4);

/** The keys of `window`'s members that are set, in the order they are written. */
export function launchWindowKeys(window: LaunchWindow): (keyof LaunchWindow)[] {
  return WINDOW_KEYS.filter((key) => window[key] !== undefined);
}

/**
 * The bytes of a format 1 `launch.json` for `launch`: `format`, `app`, `name`, for a
 * menu-bar-only app `menuBarApp`, when any member is set `window` with the set members
 * only, and with `updates` its `key` and, if set, its `source`, as two-space indented JSON
 * with a final newline. Any other app's file has no `menuBarApp`, so a runner from before
 * the key still reads it. `name` is written
 * as given, the same string as `CFBundleName`: the runner names the app in its menu bar
 * from it, because the path it is started from can spell the name in another Unicode
 * form. The values must already obey the config rules (`app` the app id rule, `name` the
 * app name rule, the window members those of `--width` and the others, `updates` those of
 * the runner's update key and source).
 * Refuses a title that is not well-formed Unicode, whose escapes the runner's JSON decoder
 * refuses, and a file over {@link MAX_LAUNCH_SETTINGS_BYTES}.
 */
export function launchSettingsBytes(
  launch: LaunchApp,
  window: LaunchWindow,
  updates?: UpdateSettings,
): Buffer {
  const { title } = window;
  if (title !== undefined && !title.isWellFormed())
    throw new PackageError(
      'package.json "dekto".title is not well-formed Unicode, so the runner cannot read it; fix the title',
    );
  const members = Object.fromEntries(
    launchWindowKeys(window).map((key) => [key, window[key]]),
  );
  const settings = {
    format: LAUNCH_SETTINGS_FORMAT,
    app: launch.app,
    name: launch.name,
    ...(launch.menuBarApp === true ? { menuBarApp: true } : {}),
    ...(Object.keys(members).length === 0 ? {} : { window: members }),
    ...(updates === undefined
      ? {}
      : {
          updates: {
            key: updates.key,
            ...(updates.source === undefined ? {} : { source: updates.source }),
          },
        }),
  };
  const bytes = Buffer.from(`${JSON.stringify(settings, null, 2)}\n`, "utf8");
  if (bytes.byteLength > MAX_LAUNCH_SETTINGS_BYTES)
    throw new PackageError(
      `${LAUNCH_SETTINGS_FILE} would be ${bytes.byteLength} bytes, more than the runner reads (${MAX_LAUNCH_SETTINGS_BYTES}); shorten package.json "dekto".title${updates?.source === undefined ? "" : ' or "dekto".updates.source'}`,
    );
  return bytes;
}
