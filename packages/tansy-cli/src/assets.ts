import { readdirSync } from "node:fs";
import { join } from "node:path";

/** The directory `{ bundle: "…" }` image sources are read from in development. */
export interface Assets {
  readonly directory: string;
  /** The directory and every directory below it. */
  readonly directories: readonly string[];
  readonly files: readonly string[];
}

/** Everything in `<app>/assets`, or `null` if there is no such directory. */
export function listAssets(app: string): Assets | null {
  const directory = join(app, "assets");
  const directories = [directory];
  const files: string[] = [];
  try {
    for (const entry of readdirSync(directory, {
      recursive: true,
      withFileTypes: true,
    })) {
      const path = join(entry.parentPath, entry.name);
      if (entry.isDirectory()) directories.push(path);
      else if (entry.isFile() || entry.isSymbolicLink()) files.push(path);
    }
  } catch {
    // Absent, or removed while it was being read: the app has no assets now.
    return null;
  }
  return { directory, directories, files };
}
