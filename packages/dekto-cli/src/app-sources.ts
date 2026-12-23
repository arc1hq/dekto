import { readFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";

/** Packages whose frames an app's developer does not need to read. */
const FRAMEWORK_PACKAGES = new Set([
  "react",
  "react-reconciler",
  "scheduler",
  "@dekto/core",
]);

/** The files an app's bundle is made of, seen from the app's directory. */
export class AppSources {
  readonly #app: string;
  readonly #packages = new Map<string, string | null>();

  /** @param app - the absolute directory of the app's package.json */
  constructor(app: string) {
    this.#app = app;
  }

  /** `file` as shown: relative to the app, unless it is no path at all (`<input>`). */
  display(file: string): string {
    return isAbsolute(file) ? relative(this.#app, file) : file;
  }

  /** Whether `file` belongs to React, its reconciler or Dekto rather than to the app. */
  isFramework(file: string): boolean {
    const name = this.#packageOf(dirname(file));
    return name !== null && FRAMEWORK_PACKAGES.has(name);
  }

  /** The text of `file`, absolute or as shown, as it is now; `null` if it cannot be read. */
  read(file: string): string | null {
    try {
      return readFileSync(resolve(this.#app, file), "utf8");
    } catch {
      return null;
    }
  }

  /**
   * The name of the package `directory` belongs to; `null` for the app itself. The manifest
   * decides, not the path: a linked package may live outside any node_modules.
   */
  #packageOf(directory: string): string | null {
    if (directory === this.#app || directory === dirname(directory))
      return null;
    const known = this.#packages.get(directory);
    if (known !== undefined) return known;
    const name = packageName(directory) ?? this.#packageOf(dirname(directory));
    this.#packages.set(directory, name);
    return name;
  }
}

/** The `"name"` in `directory`'s package.json, if it has one. */
function packageName(directory: string): string | null {
  try {
    const { name }: { name?: unknown } = JSON.parse(
      readFileSync(join(directory, "package.json"), "utf8"),
    );
    return typeof name === "string" ? name : null;
  } catch {
    return null;
  }
}
