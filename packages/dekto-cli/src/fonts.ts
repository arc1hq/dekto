import {
  closeSync,
  constants,
  fstatSync,
  lstatSync,
  openSync,
  readdirSync,
  readSync,
} from "node:fs";
import { join } from "node:path";
import type { MappedError } from "./mapped-error.js";
import {
  MAX_FONT_BYTES,
  MAX_FONT_FACES,
  MAX_FONT_FAMILIES,
  MAX_FONT_FAMILY_BYTES,
  MAX_FONT_TOTAL_BYTES,
} from "./update-limits.js";
import { ASSETS_DIR, onDisk, UpdateError } from "./update-manifest.js";

// An app's fonts are `assets/fonts/<Family>/*.ttf|*.otf` (docs/decisions/FONTS-1.md). The
// runner checks every face it loads and skips a bad one with a warning, but `dekto build`
// never runs the runner, so the mistakes that would ship silently are caught here: the
// folder grammar, formats the runner refuses by extension or first bytes, and the
// per-session caps. Whether a face parses, its tables, its names, its glyphs and two faces
// with one weight are the runner's to judge; this reads four bytes of each face, no more.

/** The directory below an app's assets that holds its font families. */
const FONTS_DIR = "fonts";

/** Extensions of the files the runner loads as faces, compared ignoring ASCII case. */
const FACE_EXTENSIONS = [".ttf", ".otf"];

/** Font formats the runner never loads, compared ignoring ASCII case. */
const REFUSED_EXTENSIONS = [".ttc", ".otc", ".woff", ".woff2", ".dfont"];

/** A family folder's name: dekto-core's `FamilyName` grammar. */
const FAMILY_NAME = new RegExp(
  `^[A-Za-z][A-Za-z0-9_-]{0,${MAX_FONT_FAMILY_BYTES - 1}}$`,
);

/** Generic families, which no folder may name in any ASCII case. */
const RESERVED_FAMILIES = ["system", "monospace"];

/** The first four bytes of a face the runner accepts: TrueType outlines, or CFF. */
const FACE_MAGIC = ["00010000", "4f54544f"];

/** First four bytes the runner refuses that have a likely cause, by their hex. */
const KNOWN_MAGIC: Readonly<Record<string, string>> = {
  "774f4646": "it is a WOFF font; convert it to .ttf or .otf",
  "774f4632": "it is a WOFF2 font; convert it to .ttf or .otf",
  "74746366":
    "it is a font collection; split it into one .ttf or .otf file per face",
};

/** A regular file of an app's assets, as `findAssets` in update-package.ts finds one. */
export interface FontFile {
  /** Its package path, `assets/…`, which messages name it by. */
  readonly path: string;
  /** Its absolute path on disk. */
  readonly source: string;
  /** Its size when it was found. */
  readonly size: number;
}

/**
 * Checks the fonts among `files`, the assets an update package carries, and refuses the
 * first problem by name. The runner finds fonts in a package by the same paths.
 */
export function checkFonts(files: readonly FontFile[]): void {
  const [first] = onDisk("checking the fonts", () => fontProblems(files));
  if (first !== undefined) throw new UpdateError(first);
}

/**
 * Every problem with the fonts below `assets`, the app's assets directory, as `dekto dev`
 * warnings, so a bad font never stops a build. A directory that is missing has none, and
 * so has one that a filesystem error shows changing while it is read: the save that
 * changed it starts another build.
 */
export function fontWarnings(assets: string | null): MappedError[] {
  if (assets === null) return [];
  let problems: string[];
  try {
    problems = fontProblems(listFonts(assets));
  } catch (error) {
    const changed =
      error instanceof UpdateError ||
      (error instanceof Error && "code" in error);
    if (!changed) throw error;
    return [];
  }
  return problems.map((message) => ({
    kind: "warning",
    title: "Font warning",
    message,
    frames: [],
    excerpt: null,
    componentStack: [],
    truncated: false,
  }));
}

/**
 * The regular files of `<assets>/fonts` and of each directory in it, not following
 * symlinks, as a package would list them. Deeper files are no font of the runner's.
 */
function listFonts(assets: string): FontFile[] {
  const top = join(assets, FONTS_DIR);
  const stats = lstatSync(top, { throwIfNoEntry: false });
  if (stats === undefined || !stats.isDirectory()) return [];
  const files: FontFile[] = [];
  const prefix = `${ASSETS_DIR}/${FONTS_DIR}`;
  for (const name of readdirSync(top)) {
    const source = join(top, name);
    const entry = lstatSync(source);
    if (entry.isFile()) {
      files.push({ path: `${prefix}/${name}`, source, size: entry.size });
      continue;
    }
    if (!entry.isDirectory()) continue;
    for (const inner of readdirSync(source)) {
      const file = join(source, inner);
      const innerEntry = lstatSync(file);
      if (innerEntry.isFile())
        files.push({
          path: `${prefix}/${name}/${inner}`,
          source: file,
          size: innerEntry.size,
        });
    }
  }
  return files;
}

/** One family folder and the face files in it. */
interface Family {
  readonly name: string;
  readonly faces: FontFile[];
  readonly refused: FontFile[];
}

/**
 * Every problem with the fonts among `files`: first faces directly in `assets/fonts/`, then
 * for each family in path order a name that breaks the grammar, or else refused formats,
 * faces that do not start as one and faces over {@link MAX_FONT_BYTES}; last the caps on
 * faces, families and bytes. Reads the first four bytes of each face of a well-named family.
 */
function fontProblems(files: readonly FontFile[]): string[] {
  const problems: string[] = [];
  const families = new Map<string, Family>();
  const sorted = [...files].sort((left, right) =>
    left.path < right.path ? -1 : left.path > right.path ? 1 : 0,
  );
  for (const file of sorted) {
    const [assets, fonts, family, name, ...deeper] = file.path.split("/");
    if (assets !== ASSETS_DIR || fonts !== FONTS_DIR || family === undefined)
      continue;
    const kind = fontKind(name ?? family);
    if (kind === null || deeper.length > 0) continue;
    if (name === undefined) {
      problems.push(
        `${file.path}: the runner loads faces only from a family folder, assets/fonts/<Family>/${family}`,
      );
      continue;
    }
    const known = families.get(family) ?? {
      name: family,
      faces: [],
      refused: [],
    };
    families.set(family, known);
    (kind === "face" ? known.faces : known.refused).push(file);
  }
  let faces = 0;
  let declared = 0;
  let bytes = 0;
  for (const family of families.values()) {
    const named = familyNameProblem(family.name);
    if (named !== null) {
      problems.push(`${ASSETS_DIR}/${FONTS_DIR}/${family.name}: ${named}`);
      continue;
    }
    for (const { path } of family.refused)
      problems.push(
        `${path}: the runner loads only .ttf and .otf faces; convert it to .ttf or .otf`,
      );
    if (family.faces.length > 0) declared += 1;
    for (const face of family.faces) {
      faces += 1;
      bytes += face.size;
      const problem = faceProblem(face);
      if (problem !== null) problems.push(`${face.path}: ${problem}`);
    }
  }
  const where = `${ASSETS_DIR}/${FONTS_DIR}`;
  if (faces > MAX_FONT_FACES)
    problems.push(
      `${where} holds ${faces} faces, more than an app may load (${MAX_FONT_FACES})`,
    );
  if (declared > MAX_FONT_FAMILIES)
    problems.push(
      `${where} holds ${declared} families, more than an app may declare (${MAX_FONT_FAMILIES})`,
    );
  if (bytes > MAX_FONT_TOTAL_BYTES)
    problems.push(
      `the faces in ${where} are ${bytes} bytes, more than an app may load (${MAX_FONT_TOTAL_BYTES})`,
    );
  return problems;
}

/** Whether `name` is a face the runner loads, a format it refuses, or neither. */
function fontKind(name: string): "face" | "refused" | null {
  const lower = name.toLowerCase();
  if (FACE_EXTENSIONS.some((extension) => lower.endsWith(extension)))
    return "face";
  if (REFUSED_EXTENSIONS.some((extension) => lower.endsWith(extension)))
    return "refused";
  return null;
}

/** Why a family folder's name cannot name a family, or `null` if it can. */
function familyNameProblem(name: string): string | null {
  if (!FAMILY_NAME.test(name))
    return `a font family folder's name is an ASCII letter, then at most ${MAX_FONT_FAMILY_BYTES - 1} ASCII letters, digits, - or _`;
  if (RESERVED_FAMILIES.includes(name.toLowerCase()))
    return "system and monospace are generic families, so no folder may take either name in any case";
  return null;
}

/** Why the runner would refuse `face` before parsing it, or `null`. */
function faceProblem(face: FontFile): string | null {
  if (face.size > MAX_FONT_BYTES)
    return `${face.size} bytes, more than a face may be (${MAX_FONT_BYTES})`;
  const magic = readMagic(face.source);
  if (magic !== null && FACE_MAGIC.includes(magic)) return null;
  const known = magic === null ? undefined : KNOWN_MAGIC[magic];
  return `not a TrueType or OpenType face, which starts with 00 01 00 00 or OTTO${known === undefined ? "" : `: ${known}`}`;
}

/** The first four bytes of the regular file at `path` in hex, or `null` if it is shorter. */
function readMagic(path: string): string | null {
  const descriptor = openSync(
    path,
    constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
  );
  try {
    if (!fstatSync(descriptor).isFile())
      throw new UpdateError(`${path} is not a regular file`);
    const head = Buffer.alloc(4);
    let filled = 0;
    while (filled < head.byteLength) {
      const read = readSync(
        descriptor,
        head,
        filled,
        head.byteLength - filled,
        null,
      );
      if (read === 0) return null;
      filled += read;
    }
    return head.toString("hex");
  } finally {
    closeSync(descriptor);
  }
}
