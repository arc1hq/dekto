import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

/** The globals that only `dekto dev` gives to an engine. */
export const REFRESH_GLOBAL = /__dekto(?:Hot|Settling)/;

/** The files in `directory` whose bytes have `text`, by their path from there, in order. */
export function filesNaming(text: RegExp, directory: string): string[] {
  return readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name))
    .filter((path) => text.test(readFileSync(path, "latin1")))
    .map((path) => relative(directory, path))
    .sort();
}
