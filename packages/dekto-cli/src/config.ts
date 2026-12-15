import { existsSync, readFileSync } from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { APP_ID_RULE, isAppId } from "./app-id.js";
import type { DevFlags } from "./arguments.js";
import { errorMessage } from "./fs-errors.js";
import { ICON_RULE, iconKind } from "./icon.js";
import { APP_NAME_RULE, appNameProblem } from "./macos-bundle.js";
import { MAX_MODULES } from "./module-limits.js";
import {
  isMinimumVersion,
  isModuleName,
  MAX_MODULE_VERSION,
  MODULE_NAME_RULE,
  type NativeConfig,
} from "./native-modules.js";
import {
  isUpdateKey,
  UPDATE_KEY_RULE,
  UPDATE_SOURCE_RULE,
  updateKeyPointProblem,
  updateSourceProblem,
} from "./update-settings.js";

/** Reserved heights the runner accepts for a transparent titlebar, in points. */
export const TITLEBAR_HEIGHT = { min: 28, max: 96 } as const;

/** The window width the runner opens with when the app states none, in points. */
export const DEFAULT_WINDOW_WIDTH = 640;

/** The window height the runner opens with when the app states none, in points. */
export const DEFAULT_WINDOW_HEIGHT = 480;

const DEFAULT_ENTRY = "src/index.tsx";

/** A packaged app's update settings, as the runner reads them from launch.json. */
export interface UpdateSettings {
  /** The public key every update must be signed with, as `dekto keygen` printed it. */
  readonly key: string;
  /** Where to install newer packages from: an absolute directory or an `https://` URL. */
  readonly source?: string;
}

/** How a packaged app is signed when `--sign` is not given. */
export interface SigningSettings {
  /** A Developer ID Application identity's full name or SHA-1, never `-`. */
  readonly identity: string;
}

/**
 * The app's `"dekto".native`: its runner crate, the modules its bundle needs and, when it
 * states one, where `dekto native types` writes their types.
 */
export interface NativeSettings extends NativeConfig {
  /**
   * The declaration file of the runner's module types (key `types`), relative to the app
   * and ending in `.d.ts`; absent, it is {@link DEFAULT_MODULE_TYPES}.
   */
  readonly types?: string;
}

/** Where the module types are written when `"dekto".native.types` is not set. */
export const DEFAULT_MODULE_TYPES = "src/native-modules.d.ts";

/** What `"dekto".native.types` must be, for messages. */
export const MODULE_TYPES_RULE =
  "a path relative to the app that ends in .d.ts, without NUL characters";

/** The `"dekto"` object of an app's package.json, validated. */
export interface AppConfig {
  /** The app id an update's manifest names (key `app`); `dekto build` needs it. */
  readonly appId?: string;
  readonly entry?: string;
  /** The packaged app's name (key `name`); `dekto package` falls back to the title. */
  readonly name?: string;
  /**
   * The packaged app's icon (key `icon`): a path relative to the app, ending in `.png` or
   * `.icns`. Only `dekto package` reads the file.
   */
  readonly icon?: string;
  /**
   * The packaged app's update settings (key `updates`). Only `dekto package` reads them,
   * and then it needs `--embed`.
   */
  readonly updates?: UpdateSettings;
  /**
   * The packaged app's signing identity (key `signing`). Only `dekto package` reads it,
   * and `--sign` overrides it.
   */
  readonly signing?: SigningSettings;
  /**
   * The app's own runner and the native modules its bundle needs (key `native`). `dekto
   * build` states the modules in every update it writes.
   */
  readonly native?: NativeSettings;
  readonly title?: string;
  readonly width?: number;
  readonly height?: number;
  /** The narrowest the user may make the window (key `minWidth`), in points. */
  readonly minWidth?: number;
  /** The shortest the user may make the window (key `minHeight`), in points. */
  readonly minHeight?: number;
  readonly titlebar?: string;
  /**
   * Whether the app runs from the menu bar only (key `menuBarApp`): no Dock icon, and a
   * main window that opens hidden. It belongs to the packaged app, so no update changes
   * it, and no option of `dekto dev` does.
   */
  readonly menuBarApp?: boolean;
  /**
   * Whether `dekto dev` may refresh the running app instead of loading it again (key
   * `fastRefresh`); it may unless this is false. No other command reads it.
   */
  readonly fastRefresh?: boolean;
}

/** Everything `dekto dev` needs to know about the app it runs. */
export interface DevSettings {
  /** Absolute directory of the app's package.json. */
  readonly app: string;
  /** Absolute path of the entry module. */
  readonly entry: string;
  /** The app id; see {@link AppConfig.appId}. */
  readonly appId?: string;
  /** See {@link AppConfig.name}. */
  readonly name?: string;
  /** See {@link AppConfig.icon}. */
  readonly icon?: string;
  /** See {@link AppConfig.updates}. */
  readonly updates?: UpdateSettings;
  /** See {@link AppConfig.signing}. */
  readonly signing?: SigningSettings;
  /** See {@link AppConfig.native}. */
  readonly native?: NativeSettings;
  readonly title?: string;
  readonly width?: number;
  readonly height?: number;
  /** See {@link AppConfig.minWidth}. */
  readonly minWidth?: number;
  /** See {@link AppConfig.minHeight}. */
  readonly minHeight?: number;
  readonly titlebar?: string;
  /** See {@link AppConfig.menuBarApp}. */
  readonly menuBarApp?: boolean;
  /** See {@link AppConfig.fastRefresh}. */
  readonly fastRefresh?: boolean;
}

/** A package.json value or flag that cannot be used; the message names it. */
export class ConfigError extends Error {
  override readonly name = "ConfigError";
}

/** The nearest directory at or above `from` that holds a package.json. */
export function findApp(from: string): string {
  for (let directory = resolve(from); ; directory = dirname(directory)) {
    if (existsSync(join(directory, "package.json"))) return directory;
    if (dirname(directory) === directory)
      throw new ConfigError(`no package.json in ${from} or above it`);
  }
}

/** Reads and validates the `"dekto"` object of `app`'s package.json. */
export function readConfig(app: string): AppConfig {
  return parseConfig(readManifest(join(app, "package.json")).dekto);
}

/** The members of the package.json at `path`. */
export function readManifest(path: string): Record<string, unknown> {
  let manifest: unknown;
  try {
    manifest = JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    const reason = errorMessage(error);
    throw new ConfigError(`cannot read ${path}: ${reason}`);
  }
  if (!isObject(manifest))
    throw new ConfigError(`${path} must hold a JSON object`);
  return manifest;
}

/** Validates one `"dekto"` value; an absent one is an empty configuration. */
export function parseConfig(value: unknown): AppConfig {
  if (value === undefined) return {};
  if (!isObject(value))
    throw new ConfigError('package.json "dekto" must be an object');
  let config: AppConfig = {};
  for (const [key, member] of Object.entries(value)) {
    const name = `package.json "dekto".${key}`;
    switch (key) {
      case "app":
        config = { ...config, appId: appId(member, name) };
        break;
      case "entry":
        config = { ...config, entry: nonEmpty(text(member, name), name) };
        break;
      case "name":
        config = { ...config, name: appName(member, name) };
        break;
      case "icon":
        config = { ...config, icon: icon(member, name) };
        break;
      case "updates":
        config = { ...config, updates: updates(member, name) };
        break;
      case "signing":
        config = { ...config, signing: signing(member, name) };
        break;
      case "native":
        config = { ...config, native: native(member, name) };
        break;
      case "title":
        config = { ...config, title: text(member, name) };
        break;
      case "width":
      case "height":
      case "minWidth":
      case "minHeight":
        config = { ...config, [key]: points(member, name) };
        break;
      case "titlebar":
        config = { ...config, titlebar: titlebar(text(member, name), name) };
        break;
      case "menuBarApp":
        config = { ...config, menuBarApp: flag(member, name) };
        break;
      case "fastRefresh":
        config = { ...config, fastRefresh: flag(member, name) };
        break;
      default:
        throw new ConfigError(
          `${name} is not a known key (app, entry, name, icon, updates, signing, native, title, width, height, minWidth, minHeight, titlebar, menuBarApp, fastRefresh)`,
        );
    }
  }
  return config;
}

/**
 * Combines the app's configuration with the command line, which wins, and refuses a
 * minimum size larger than the window's size on its axis, stated or the runner's default:
 * the runner refuses it too, so `dekto package` would make an app that never starts.
 */
export function resolveSettings(
  app: string,
  cwd: string,
  config: AppConfig,
  flags: DevFlags,
): DevSettings {
  const entry =
    flags.entry === undefined
      ? resolve(app, config.entry ?? DEFAULT_ENTRY)
      : resolve(cwd, nonEmpty(flags.entry, "the entry argument"));
  const overrides: Omit<AppConfig, "entry"> = {
    ...(flags.title === undefined
      ? {}
      : { title: text(flags.title, "--title") }),
    ...(flags.width === undefined
      ? {}
      : { width: pointsFlag(flags.width, "--width") }),
    ...(flags.height === undefined
      ? {}
      : { height: pointsFlag(flags.height, "--height") }),
    ...(flags["min-width"] === undefined
      ? {}
      : { minWidth: pointsFlag(flags["min-width"], "--min-width") }),
    ...(flags["min-height"] === undefined
      ? {}
      : { minHeight: pointsFlag(flags["min-height"], "--min-height") }),
    ...(flags.titlebar === undefined
      ? {}
      : { titlebar: titlebar(flags.titlebar, "--titlebar") }),
    ...(flags["no-fast-refresh"] === true ? { fastRefresh: false } : {}),
  };
  const settings = { ...config, ...overrides, app, entry };
  refuseMinimumAboveSize(settings, flags);
  return settings;
}

/**
 * Refuses a minimum larger than the size on its axis, the stated one or else the runner's
 * default, naming where each value came from.
 */
function refuseMinimumAboveSize(settings: DevSettings, flags: DevFlags): void {
  const named = (key: keyof AppConfig, flag: keyof DevFlags) =>
    flags[flag] === undefined ? `package.json "dekto".${key}` : `--${flag}`;
  for (const axis of [
    {
      name: "width",
      size: settings.width,
      sizeName: named("width", "width"),
      fallback: DEFAULT_WINDOW_WIDTH,
      minimum: settings.minWidth,
      minimumName: named("minWidth", "min-width"),
    },
    {
      name: "height",
      size: settings.height,
      sizeName: named("height", "height"),
      fallback: DEFAULT_WINDOW_HEIGHT,
      minimum: settings.minHeight,
      minimumName: named("minHeight", "min-height"),
    },
  ]) {
    const size = axis.size ?? axis.fallback;
    // The runner compares single-precision points, so a minimum that rounds to the size
    // is not larger than it.
    if (
      axis.minimum !== undefined &&
      Math.fround(axis.minimum) > Math.fround(size)
    )
      throw new ConfigError(
        `${axis.minimumName} (${axis.minimum} points) is larger than the window's ${axis.name} (${size} points, ${axis.size === undefined ? "the runner's default" : axis.sizeName}); the window would open smaller than its own minimum`,
      );
  }
}

/**
 * The arguments the runner is started with. The app id names where the runner keeps the
 * app's stored data under `dekto dev`; an app without one keeps none past the run.
 */
export function runnerArguments(settings: DevSettings): string[] {
  const {
    appId,
    title,
    width,
    height,
    minWidth,
    minHeight,
    titlebar,
    menuBarApp = false,
  } = settings;
  return [
    "--dev",
    ...(appId === undefined ? [] : ["--app", appId]),
    ...(title === undefined ? [] : ["--title", title]),
    ...(width === undefined ? [] : ["--width", `${width}`]),
    ...(height === undefined ? [] : ["--height", `${height}`]),
    ...(minWidth === undefined ? [] : ["--min-width", `${minWidth}`]),
    ...(minHeight === undefined ? [] : ["--min-height", `${minHeight}`]),
    ...(titlebar === undefined ? [] : ["--titlebar", titlebar]),
    ...(menuBarApp ? ["--menu-bar-app"] : []),
  ];
}

/** Whether `value` is a JSON object. */
export function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** A string that can be one process argument. */
function text(value: unknown, name: string): string {
  if (typeof value !== "string" || value.includes("\0"))
    throw new ConfigError(`${name} must be a string without NUL characters`);
  return value;
}

function flag(value: unknown, name: string): boolean {
  if (typeof value !== "boolean")
    throw new ConfigError(`${name} must be true or false`);
  return value;
}

function appId(value: unknown, name: string): string {
  if (typeof value !== "string" || !isAppId(value))
    throw new ConfigError(`${name} must be ${APP_ID_RULE}`);
  return value;
}

function appName(value: unknown, name: string): string {
  if (typeof value !== "string")
    throw new ConfigError(`${name} must be a string: ${APP_NAME_RULE}`);
  const problem = appNameProblem(value);
  if (problem !== null)
    throw new ConfigError(`${name} ${problem}; it must be ${APP_NAME_RULE}`);
  return value;
}

function icon(value: unknown, name: string): string {
  if (
    typeof value !== "string" ||
    value.includes("\0") ||
    isAbsolute(value) ||
    iconKind(value) === null
  )
    throw new ConfigError(`${name} must be ${ICON_RULE}`);
  return value;
}

function updates(value: unknown, name: string): UpdateSettings {
  if (!isObject(value))
    throw new ConfigError(
      `${name} must be an object: { "key": <public key>, "source"?: <directory or URL> }`,
    );
  const unknown = Object.keys(value).find(
    (key) => key !== "key" && key !== "source",
  );
  if (unknown !== undefined)
    throw new ConfigError(
      `${name}.${unknown} is not a known key (key, source)`,
    );
  const { key, source } = value;
  if (typeof key !== "string" || !isUpdateKey(key))
    throw new ConfigError(`${name}.key must be ${UPDATE_KEY_RULE}`);
  const keyProblem = updateKeyPointProblem(key);
  if (keyProblem !== null)
    throw new ConfigError(
      `${name}.key ${keyProblem}; it must be ${UPDATE_KEY_RULE}`,
    );
  if (source === undefined) return { key };
  if (typeof source !== "string")
    throw new ConfigError(`${name}.source must be ${UPDATE_SOURCE_RULE}`);
  const problem = updateSourceProblem(source);
  if (problem !== null)
    throw new ConfigError(
      `${name}.source ${problem}; it must be ${UPDATE_SOURCE_RULE}`,
    );
  return { key, source };
}

function signing(value: unknown, name: string): SigningSettings {
  const shape = `${name} must be an object: { "identity": <a Developer ID Application identity's full name or SHA-1> }`;
  if (!isObject(value)) throw new ConfigError(shape);
  const unknown = Object.keys(value).find((key) => key !== "identity");
  if (unknown !== undefined)
    throw new ConfigError(`${name}.${unknown} is not a known key (identity)`);
  const { identity } = value;
  if (identity === undefined) throw new ConfigError(shape);
  if (
    typeof identity !== "string" ||
    identity === "" ||
    identity.includes("\0")
  )
    throw new ConfigError(
      `${name}.identity must be a non-empty string without NUL characters: a Developer ID Application identity's full name or SHA-1`,
    );
  if (identity === "-")
    throw new ConfigError(
      `${name}.identity is "-", which signs ad hoc, as an app without "dekto".signing is signed; leave "dekto".signing out`,
    );
  return { identity };
}

function native(value: unknown, name: string): NativeSettings {
  if (!isObject(value))
    throw new ConfigError(
      `${name} must be an object: { "crate": <directory of the app's runner crate>, "modules": { <module name>: <minimum version> }, "types"?: <declaration file> }`,
    );
  const unknown = Object.keys(value).find(
    (key) => key !== "crate" && key !== "modules" && key !== "types",
  );
  if (unknown !== undefined)
    throw new ConfigError(
      `${name}.${unknown} is not a known key (crate, modules, types)`,
    );
  const { crate, modules, types } = value;
  if (
    typeof crate !== "string" ||
    crate === "" ||
    crate.includes("\0") ||
    isAbsolute(crate)
  )
    throw new ConfigError(
      `${name}.crate must be the directory of the app's runner crate, relative to the app`,
    );
  if (!isObject(modules))
    throw new ConfigError(
      `${name}.modules must be an object of each module the bundle needs and its minimum version`,
    );
  const entries = Object.entries(modules);
  if (entries.length > MAX_MODULES)
    throw new ConfigError(
      `${name}.modules names ${entries.length} modules, more than a runner registers (${MAX_MODULES})`,
    );
  const needs = new Map<string, number>();
  for (const [module, version] of entries) {
    if (!isModuleName(module))
      throw new ConfigError(
        `${name}.modules names ${JSON.stringify(module)}, which is not a module name: ${MODULE_NAME_RULE}`,
      );
    if (!isMinimumVersion(version))
      throw new ConfigError(
        `${name}.modules.${module} must be a whole number from 1 to ${MAX_MODULE_VERSION}: the oldest version of the module the bundle works with`,
      );
    needs.set(module, version);
  }
  if (types === undefined) return { crate, modules: needs };
  if (
    typeof types !== "string" ||
    types.includes("\0") ||
    isAbsolute(types) ||
    !types.endsWith(".d.ts")
  )
    throw new ConfigError(`${name}.types must be ${MODULE_TYPES_RULE}`);
  return { crate, modules: needs, types };
}

function nonEmpty(value: string, name: string): string {
  if (value === "") throw new ConfigError(`${name} must not be empty`);
  return value;
}

function points(value: unknown, name: string): number {
  // The runner stores points as f32, where a tiny value is 0 and a huge one infinite.
  const single = typeof value === "number" ? Math.fround(value) : Number.NaN;
  if (typeof value !== "number" || !Number.isFinite(single) || single <= 0)
    throw new ConfigError(`${name} must be a finite positive number of points`);
  return value;
}

function pointsFlag(value: string, name: string): number {
  return points(value.trim() === "" ? Number.NaN : Number(value), name);
}

function titlebar(value: string, name: string): string {
  if (value === "standard" || value === "transparent") return value;
  const height = /^transparent:(\d+(?:\.\d+)?)$/.exec(value)?.[1];
  if (
    height === undefined ||
    Number(height) < TITLEBAR_HEIGHT.min ||
    Number(height) > TITLEBAR_HEIGHT.max
  )
    throw new ConfigError(
      `${name} must be standard, transparent or transparent:<points> (${TITLEBAR_HEIGHT.min} to ${TITLEBAR_HEIGHT.max})`,
    );
  return value;
}
