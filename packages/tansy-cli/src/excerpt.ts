/** A place in a source file, as it is shown. */
export interface SourceLocation {
  /** Relative to the app's directory. */
  readonly file: string;
  /** 1-based. */
  readonly line: number;
  /** 1-based, in UTF-16 units of the source and in bytes of anything else. */
  readonly column: number;
}

/** A few source lines around a place. */
export interface Excerpt {
  readonly location: SourceLocation;
  /** The number of the first of `lines`. */
  readonly firstLine: number;
  readonly lines: readonly string[];
  /** Where in its line, as it is here, the place is, in UTF-16 units from 0. */
  readonly caret: number;
}

/** The longest source line shown whole, in UTF-16 units; a longer one is cut with "…". */
const LINE_LENGTH = 160;

/** An identifier, not the end of one. */
const IDENTIFIER =
  /(?<![$\p{ID_Continue}])#?[$_\p{ID_Start}][$\p{ID_Continue}]*/uy;

const characters = new Intl.Segmenter("en", { granularity: "grapheme" });

/** The line of `location` in `text` with one line either side; `null` if there is none. */
export function excerptOf(
  text: string,
  location: SourceLocation,
): Excerpt | null {
  const lines = text.split(/\r?\n/);
  // A final newline ends the last line; it does not start another.
  if (lines.length > 1 && lines.at(-1) === "") lines.pop();
  const placed = lines[location.line - 1];
  if (placed === undefined) return null;
  const firstLine = Math.max(1, location.line - 1);
  // A minified file is one line: every line is cut to the part around the place.
  const column = location.column - 1;
  const start = column < LINE_LENGTH ? 0 : column - LINE_LENGTH / 2;
  return {
    location,
    firstLine,
    lines: lines
      .slice(firstLine - 1, location.line + 1)
      .map((line) =>
        withoutStart(withoutEnd(line, start + LINE_LENGTH), start),
      ),
    caret: withoutStart(placed, start).length - (placed.length - column),
  };
}

/**
 * `line` without its first `count` UTF-16 units, or one more if that would split a character,
 * with "…" in their place unless the line is blank.
 */
export function withoutStart(line: string, count: number): string {
  const start = characterStart(line, count);
  const rest = line.slice(start);
  return start === 0 || isBlank(line) ? rest : `…${rest}`;
}

/** As `withoutStart`, without what follows the first `length` units. */
function withoutEnd(line: string, length: number): string {
  const end = characterStart(line, length);
  const rest = line.slice(0, end);
  return end >= line.length || isBlank(line) ? rest : `${rest}…`;
}

function isBlank(line: string): boolean {
  return line.trim() === "";
}

/** The identifier that starts at `caret` in `line`, else the character there, if any. */
export function markedAt(line: string, caret: number): string {
  // A copy, as the expression holds where it looks next.
  const identifier = new RegExp(IDENTIFIER);
  identifier.lastIndex = caret;
  const [name] = identifier.exec(line) ?? [];
  if (name !== undefined) return name;
  const [character] = characters.segment(line.slice(caret));
  return character?.segment ?? "";
}

/** `index`, or the next one if that is inside a character of `text`. */
export function characterStart(text: string, index: number): number {
  const around = text.slice(index - 1, index + 1);
  return /^[\uD800-\uDBFF][\uDC00-\uDFFF]$/.test(around) ? index + 1 : index;
}
