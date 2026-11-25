import type { ScreenSourceLine } from "./data.js";
import { LAYOUT } from "./layout.js";

// How an excerpt is cut so that its place is in view without scrolling sideways. The engine
// that runs this has no `Intl`, and only what it has of regular expressions: what is marked
// comes from the CLI.

/** More than the widest digit has in bold. */
const DIGIT_WIDTH = 8.5;

/**
 * How many points of a source line are in view in a window of `windowWidth` points, beside
 * numbers of up to `digits` digits.
 */
export function sourceWidth(windowWidth: number, digits: number): number {
  const { contentPadding, excerptPadding, numberGap } = LAYOUT;
  return (
    windowWidth -
    2 * (contentPadding + excerptPadding) -
    digits * DIGIT_WIDTH -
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
 * At least how wide `text` is in the system font at `LAYOUT.codeFontSize`, in points: each
 * character counts as the widest of its kind with any kerning after it. Of those that are not
 * ASCII that is an emoji; a few scripts have wider ones.
 */
export function widthOf(text: string): number {
  let width = 0;
  for (const character of text) width += characterWidth(character);
  return width;
}

function characterWidth(character: string): number {
  if (character < " " || character > "~") return 17;
  if (/[ !'(),./:;I[\\\]fijlrt{|}]/.test(character)) return 5;
  if (/[%@MWmw]/.test(character)) return 12;
  const isUpperCase = character >= "A" && character <= "Z";
  return isUpperCase || character === "&" ? 9.5 : 8;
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
