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
  /** Where in its line the place is, in UTF-16 units from 0. */
  readonly caret: number;
}

/** The longest source line shown whole, in UTF-16 units. */
const LINE_LENGTH = 160;

/** The line of `location` in `text` with one line either side; `null` if there is none. */
export function excerptOf(
  text: string,
  location: SourceLocation,
): Excerpt | null {
  const lines = text.split(/\r?\n/);
  // A final newline ends the last line; it does not start another.
  if (lines.length > 1 && lines.at(-1) === "") lines.pop();
  if (lines[location.line - 1] === undefined) return null;
  const firstLine = Math.max(1, location.line - 1);
  // A minified file is one line: every line is cut to the part around the place.
  const column = location.column - 1;
  const start = column < LINE_LENGTH ? 0 : column - LINE_LENGTH / 2;
  return {
    location,
    firstLine,
    lines: lines
      .slice(firstLine - 1, location.line + 1)
      .map((line) => line.slice(start, start + LINE_LENGTH)),
    caret: column - start,
  };
}
