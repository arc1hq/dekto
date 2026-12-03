import type { ScreenSourceLine } from "./data.js";
import { LAYOUT } from "./layout.js";

// How an excerpt is cut so that its place is in view without scrolling sideways. The engine
// that runs this has no `Intl`, and only what it has of regular expressions: what is marked
// comes from the CLI.

/**
 * More than one advance of the monospaced font at `LAYOUT.codeFontSize`: SF Mono's is
 * 7.418 points at 12 in every weight (CoreText, macOS 26.5), so it is every ASCII
 * character's width, digits in bold included.
 */
const ADVANCE = 7.5;

/** What a character the monospaced font has no glyph for counts as: an emoji, 17 points. */
const FALLBACK = 17;

/**
 * How many points of a source line are in view in a window of `windowWidth` points, beside
 * numbers of up to `digits` digits.
 */
export function sourceWidth(windowWidth: number, digits: number): number {
  const { contentPadding, excerptPadding, numberGap } = LAYOUT;
  return (
    windowWidth -
    2 * (contentPadding + excerptPadding) -
    digits * ADVANCE -
    numberGap
  );
}

/**
 * Cuts what is needed for the place to be in view in a window of `windowWidth` points:
 * nothing, else the indentation the lines have in common, else the start of the place's line
 * too, until the place is in the left half or the rest of its line is in view with it.
 */
export function fitExcerpt(
  lines: readonly ScreenSourceLine[],
  windowWidth: number,
): readonly ScreenSourceLine[] {
  const placed = lines.find(({ mark }) => mark !== null);
  if (placed === undefined || placed.mark === null) return lines;

  const { before, marked } = placed.mark;
  const digits = Math.max(...lines.map(({ number }) => number.length));
  const width = sourceWidth(windowWidth, digits);
  const room = width - Math.max(widthOf(marked), LAYOUT.markWidth);
  if (widthOf(before) <= room) return lines;

  const indentation = Math.min(
    indentationOf(before),
    ...lines
      .filter((line) => line.text.trim() !== "")
      .map((line) => indentationOf(line.text)),
  );
  const after = placed.text.slice(before.length);
  let start = before.slice(indentation);
  if (widthOf(start) > room) {
    const most = Math.min(room, Math.max(width / 2, width - widthOf(after)));
    start = `…${endWithin(start, most - widthOf("…"))}`;
  }
  return lines.map((line) =>
    line.mark === null
      ? { ...line, text: line.text.slice(indentation) }
      : { ...line, text: start + after, mark: { before: start, marked } },
  );
}

function indentationOf(line: string): number {
  return line.length - line.replace(/^ +/, "").length;
}

/**
 * At least how wide `text` is in the monospaced font at `LAYOUT.codeFontSize`, in points:
 * an ASCII character is one advance, and any other counts as an emoji, the widest a
 * fallback font draws (a few scripts have wider ones).
 */
export function widthOf(text: string): number {
  let width = 0;
  for (const character of text) width += characterWidth(character);
  return width;
}

function characterWidth(character: string): number {
  return character < " " || character > "~" ? FALLBACK : ADVANCE;
}

/** The longest end of `text` that is at most `width` points wide. */
function endWithin(text: string, width: number): string {
  let left = width;
  let length = 0;
  for (const character of Array.from(text).reverse()) {
    left -= characterWidth(character);
    if (left < 0) break;
    length += character.length;
  }
  return text.slice(text.length - length);
}
