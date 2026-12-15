// Two steps that each write a source map leave two maps, and an error needs one.

/** A source map of version 3, as esbuild and oxc write it: one list of mappings, no sections. */
export interface PlainSourceMap {
  readonly version: number;
  readonly sources: readonly (string | null)[];
  readonly sourcesContent?: readonly (string | null)[];
  readonly names: readonly string[];
  readonly mappings: string;
}

/** A place in one of a map's sources. Everything counts from 0. */
interface SourcePlace {
  readonly source: number;
  readonly line: number;
  readonly column: number;
}

/** What begins at one column of a generated line. */
interface Segment {
  readonly column: number;
  /** `null` for code that comes from no source. */
  readonly place: SourcePlace | null;
}

const DIGITS =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const DIGIT_VALUES: ReadonlyMap<string, number> = new Map(
  [...DIGITS].map((digit, value) => [digit, value]),
);

/**
 * The map from `outer`'s generated text straight to `inner`'s sources, where `outer` was
 * made from the text `inner` was generated with. A position `inner` does not map is marked as
 * coming from no source, so it never takes the place of the code before it. Names are
 * dropped: nothing in Dekto reads them.
 *
 * Throws if either map holds mappings that are not valid.
 */
export function composeMaps(
  outer: PlainSourceMap,
  inner: PlainSourceMap,
): PlainSourceMap {
  const innerLines = decodeMappings(inner.mappings);
  const composed = decodeMappings(outer.mappings).map((line) => {
    const segments: Segment[] = [];
    for (const { column, place } of line) {
      const origin =
        place === null ? null : placeAt(innerLines[place.line], place);
      // A line has no source until a segment gives it one, so `null` only ends one.
      if (origin !== null || segments.at(-1)?.place)
        segments.push({ column, place: origin });
    }
    return segments;
  });
  return {
    version: 3,
    sources: inner.sources,
    ...(inner.sourcesContent === undefined
      ? {}
      : { sourcesContent: inner.sourcesContent }),
    names: [],
    mappings: encodeMappings(composed),
  };
}

/** Where the last segment of `line` that begins at or before `column` comes from. */
function placeAt(
  line: readonly Segment[] | undefined,
  { column }: SourcePlace,
): SourcePlace | null {
  let low = 0;
  let high = line?.length ?? 0;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if ((line?.[middle]?.column ?? 0) <= column) low = middle + 1;
    else high = middle;
  }
  return line?.[low - 1]?.place ?? null;
}

/** The segments of every generated line, by ascending column. */
function decodeMappings(mappings: string): Segment[][] {
  // Every number but the generated column is relative to the one before it in the whole map.
  let source = 0;
  let line = 0;
  let column = 0;
  return mappings.split(";").map((text) => {
    const segments: Segment[] = [];
    let generated = 0;
    for (const field of text === "" ? [] : text.split(",")) {
      const [toColumn, toSource, toLine, toSourceColumn] = decodeNumbers(field);
      if (toColumn === undefined) throw invalid(field);
      generated += toColumn;
      if (toSource === undefined) {
        segments.push({ column: generated, place: null });
        continue;
      }
      if (toLine === undefined || toSourceColumn === undefined)
        throw invalid(field);
      source += toSource;
      line += toLine;
      column += toSourceColumn;
      segments.push({ column: generated, place: { source, line, column } });
    }
    return segments;
  });
}

function encodeMappings(lines: readonly (readonly Segment[])[]): string {
  let previous: SourcePlace = { source: 0, line: 0, column: 0 };
  return lines
    .map((segments) => {
      let generated = 0;
      return segments
        .map(({ column, place }) => {
          let text = encodeNumber(column - generated);
          generated = column;
          if (place === null) return text;
          text += encodeNumber(place.source - previous.source);
          text += encodeNumber(place.line - previous.line);
          text += encodeNumber(place.column - previous.column);
          previous = place;
          return text;
        })
        .join(",");
    })
    .join(";");
}

// Base64 VLQ: five bits to a digit, the lowest first, and 32 says that more follow. The
// number's lowest bit is its sign.

function decodeNumbers(field: string): number[] {
  const numbers: number[] = [];
  let value = 0;
  let shift = 0;
  for (const character of field) {
    const digit = DIGIT_VALUES.get(character);
    // No line or column takes more than 32 bits.
    if (digit === undefined || shift > 30) throw invalid(field);
    value += (digit & 31) * 2 ** shift;
    if (digit >= 32) {
      shift += 5;
      continue;
    }
    const magnitude = Math.floor(value / 2);
    numbers.push(value % 2 === 1 ? -magnitude : magnitude);
    value = 0;
    shift = 0;
  }
  if (shift > 0) throw invalid(field);
  return numbers;
}

function encodeNumber(number: number): string {
  let rest = number < 0 ? -number * 2 + 1 : number * 2;
  let text = "";
  do {
    const more = rest >= 32;
    text += DIGITS.charAt((rest % 32) + (more ? 32 : 0));
    rest = Math.floor(rest / 32);
  } while (rest > 0);
  return text;
}

function invalid(field: string): Error {
  return new Error(`a source map holds the invalid mapping "${field}"`);
}
