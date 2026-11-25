import type {
  ScreenData,
  ScreenExcerpt,
  ScreenProblem,
  ScreenStack,
} from "./error-screen/data.js";
import type { Excerpt } from "./excerpt.js";
import {
  describeFrame,
  describeHidden,
  describeLocation,
  type MappedError,
  type MappedFrame,
  repeatsExcerpt,
  visibleFrames,
} from "./mapped-error.js";

/**
 * What the screen shows at most. A window is read, not searched: the terminal has the rest.
 * The renderer takes 1 MiB in one text, 16 MiB of text in one batch, 100,000 nodes and
 * operations, and all of it at once reaches a seventh of the first and a quarter of the second
 * even if every character takes three bytes: the runner can reject no error screen. They also
 * bound the text the main thread lays out.
 */
export const SCREEN_LIMITS = {
  problems: 10,
  /** Of one message, in UTF-16 units, as the others. */
  message: 8192,
  /** Of a title, a place, a frame or a source line. */
  line: 500,
  /** Of one stack. */
  frames: 100,
  /** Of one excerpt; `excerptOf` makes three. */
  sourceLines: 9,
} as const;

const TAB = "    ";

/** `errors` as the error screen shows them. */
export function screenData(errors: readonly MappedError[]): ScreenData {
  const shown = errors.slice(0, SCREEN_LIMITS.problems);
  return {
    problems: shown.map(problemOf),
    omitted: errors.length - shown.length,
  };
}

function problemOf(error: MappedError): ScreenProblem {
  const { excerpt, frames, componentStack } = error;
  const whole = cleaned(error.message).trimEnd();
  const message = cut(whole, SCREEN_LIMITS.message);
  const cutByRunner = error.truncated ? "… (cut by the runner)" : null;
  return {
    title: line(error.title),
    message,
    excerpt: excerpt === null ? null : excerptData(excerpt),
    stack: repeatsExcerpt(frames, excerpt) ? null : stackData(frames),
    componentStack: stackData(componentStack),
    note: message === whole ? cutByRunner : "The terminal shows more of it.",
  };
}

function excerptData(excerpt: Excerpt): ScreenExcerpt {
  const { location, firstLine, lines, caret } = excerpt;
  return {
    place: line(describeLocation(location)),
    lines: lines.slice(0, SCREEN_LIMITS.sourceLines).map((text, index) => {
      const number = firstLine + index;
      return {
        number: `${number}`,
        text: line(text),
        beforePlace:
          number === location.line ? line(text.slice(0, caret)) : null,
      };
    }),
  };
}

function stackData(frames: readonly MappedFrame[]): ScreenStack | null {
  if (frames.length === 0) return null;
  const { shown, hidden } = visibleFrames(frames);
  const listed = shown.slice(0, SCREEN_LIMITS.frames);
  const more = shown.length - listed.length;
  const notes = [
    ...(more > 0 ? [`… ${more} more ${more === 1 ? "frame" : "frames"}`] : []),
    ...(hidden > 0 ? [describeHidden(hidden)] : []),
  ];
  return {
    frames: listed.map((frame) => line(describeFrame(frame))).join("\n"),
    more: notes.length === 0 ? null : notes.join("\n"),
  };
}

/** `text` as one short line. */
function line(text: string): string {
  return cut(cleaned(text).replaceAll("\n", " "), SCREEN_LIMITS.line);
}

/** `text` cut to `limit` UTF-16 units, never inside a character. */
function cut(text: string, limit: number): string {
  if (text.length <= limit) return text;
  const end = /[\uD800-\uDBFF]$/.test(text.slice(0, limit)) ? limit - 1 : limit;
  return `${text.slice(0, end)}…`;
}

/**
 * `text` with one newline for every line separator, blanks for tabs, and U+FFFD for what a
 * batch may not hold (lone surrogates) and what cannot be drawn (other control characters).
 */
function cleaned(text: string): string {
  return text
    .toWellFormed()
    .replace(/\r\n?|[\p{Zl}\p{Zp}]/gu, "\n")
    .replaceAll("\t", TAB)
    .replace(/(?!\n)\p{Cc}/gu, "\uFFFD");
}
