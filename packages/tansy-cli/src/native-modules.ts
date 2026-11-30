import { MAX_NAME_BYTES } from "./module-limits.js";

// The native modules an app needs, as `"tansy".native` declares them (decoded by
// config.ts), and the check of those needs against what a runner says it has. A module's
// name follows the rule of `validate_name` in crates/tansy-module/src/names.rs.

/** A module name and a version, by name; a `Map`, so no name reads a prototype member. */
export type ModuleVersions = ReadonlyMap<string, number>;

/** The app's `"tansy".native`: its own runner's crate and the modules its bundle needs. */
export interface NativeConfig {
  /** The directory of the app's runner crate, relative to the app. */
  readonly crate: string;
  /** Each module the bundle needs, with the oldest version that serves it. */
  readonly modules: ModuleVersions;
}

/** What a module name must be, for messages. */
export const MODULE_NAME_RULE = `an ASCII letter, then ASCII letters, digits and _, at most ${MAX_NAME_BYTES} characters`;

/** The largest version a runner can state: a module's version is a `u32`. */
export const MAX_MODULE_VERSION = 0xffff_ffff;

/** Whether `name` follows the module name rule. */
export function isModuleName(name: string): boolean {
  // The rule allows ASCII only, so the length in UTF-16 units is the length in bytes.
  return name.length <= MAX_NAME_BYTES && /^[A-Za-z][A-Za-z0-9_]*$/.test(name);
}

/** Whether `value` can be the minimum version a bundle needs: from 1 to a `u32`'s largest. */
export function isMinimumVersion(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 1 &&
    value <= MAX_MODULE_VERSION
  );
}

/**
 * The modules a runner states in `--version --json` or `hello` (`modules`: an object of
 * each name and its version): none when it states no `modules`, as a runner older than
 * native modules does, and `null` when it states them in another shape.
 */
export function runnerModules(value: unknown): ModuleVersions | null {
  if (value === undefined) return new Map();
  if (typeof value !== "object" || value === null || Array.isArray(value))
    return null;
  const modules = new Map<string, number>();
  for (const [name, version] of Object.entries(value)) {
    if (
      !isModuleName(name) ||
      typeof version !== "number" ||
      !Number.isSafeInteger(version) ||
      version < 0 ||
      version > MAX_MODULE_VERSION
    )
      return null;
    modules.set(name, version);
  }
  return modules;
}

/** A module a runner lacks or has older than needed. */
export interface UnmetModule {
  readonly name: string;
  readonly needed: number;
  /** The runner's version, or `null` when it has no such module. */
  readonly present: number | null;
}

/**
 * The first module of `needs`, by name, that `runner` lacks or has older than needed, or
 * `null` when the runner serves every one: the check a runner makes of an update's
 * requirements (`Trust::modules` in crates/tansy-updates).
 */
export function unmetModule(
  needs: ModuleVersions,
  runner: ModuleVersions,
): UnmetModule | null {
  for (const [name, needed] of sortedModules(needs)) {
    const present = runner.get(name) ?? null;
    if (present === null || present < needed) return { name, needed, present };
  }
  return null;
}

/** `modules` sorted by name in byte order, the order an update's manifest states them in. */
export function sortedModules(
  modules: ModuleVersions,
): Array<readonly [string, number]> {
  // Names are ASCII, so UTF-16 order is byte order.
  return [...modules].sort(([left], [right]) =>
    left < right ? -1 : left > right ? 1 : 0,
  );
}

/**
 * The line `tansy dev` prints for a runner that states `modules`: each name and version, by
 * name in byte order; `null` when it states none, or states them in a shape this CLI does
 * not read. Each name came through `runnerModules`, so it follows the module name rule
 * (`isModuleName`, after `validate_name` in crates/tansy-module/src/names.rs): no control
 * character from the runner reaches the terminal.
 */
export function runnerModulesText(
  modules: ModuleVersions | null,
): string | null {
  if (modules === null || modules.size === 0) return null;
  const named = sortedModules(modules).map(
    ([name, version]) => `${name} ${version}`,
  );
  return `Runner modules: ${named.join(", ")}.`;
}

/** How a runner's version of a module is named in a message. */
export function presentText({ name, present }: UnmetModule): string {
  return present === null ? `no module ${name}` : `${name} ${present}`;
}

/**
 * Why the runner named `runner`, which states `modules` (`null`: in a shape this CLI does
 * not read), cannot run a bundle that needs `needs` by package.json `"tansy".native`, or
 * `null` when it can: the first module it lacks or has older than needed, by name. No
 * module is needed when `needs` is empty, so nothing is checked.
 */
export function moduleProblem(
  needs: ModuleVersions,
  modules: ModuleVersions | null,
  runner: string,
): string | null {
  if (needs.size === 0) return null;
  if (modules === null)
    return `${runner} does not say which native modules it has, but package.json "tansy".native needs some; pass a runner of this release with --runner <path>`;
  const unmet = unmetModule(needs, modules);
  if (unmet === null) return null;
  return `${runner} has ${presentText(unmet)}, but package.json "tansy".native needs ${unmet.name} ${unmet.needed} or newer; register ${unmet.name} ${unmet.needed} or newer in the app's runner crate, or pass a runner that has it with --runner <path>`;
}
