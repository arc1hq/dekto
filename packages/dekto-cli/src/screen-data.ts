import type {
  ScreenData,
  ScreenExcerpt,
  ScreenProblem,
  ScreenStack,
} from "./error-screen/data.js";
import {
  characterStart,
  type Excerpt,
  markedAt,
  withoutStart,
} from "./excerpt.js";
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
    title: shortLine(error.title),
    message,
    excerpt: excerpt === null ? null : excerptData(excerpt),
    stack: repeatsExcerpt(frames, excerpt) ? null : stackData(frames),
    componentStack: stackData(componentStack),
    note: message === whole ? cutByRunner : "The terminal shows more of it.",
  };
}

function excerptData(excerpt: Excerpt): ScreenExcerpt {
  const { location, firstLine, caret } = excerpt;
  const lines = excerpt.lines.slice(0, SCREEN_LIMITS.sourceLines);
  return {
    place: shortLine(describeLocation(location)),
    lines: lines.map((source, index) => ({
      number: `${firstLine + index}`,
      ...(firstLine + index === location.line
        ? markedLine(source, caret)
        : { text: shortLine(source), mark: null }),
    })),
  };
}

/** The line of the place, which is at `caret` in it. */
function markedLine(source: string, caret: number) {
  const whole = singleLine(source);
  const before = singleLine(source.slice(0, characterStart(source, caret)));
  const marked = markedAt(whole, before.length);
  const after = whole.length - before.length;
  // The end of a line is what is cut, unless the place is there.
  const limit = SCREEN_LIMITS.line;
  const isFar = before.length + marked.length > limit;
  const skipped = isFar ? Math.max(0, before.length - limit / 2) : 0;
  const kept = withoutStart(whole, skipped);
  const start = kept.length - after;
  const text = cut(kept, limit);
  return {
    text,
    mark: {
      before: text.slice(0, start),
      marked: text.slice(start, start + marked.length),
    },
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
    frames: listed.map((frame) => shortLine(describeFrame(frame))).join("\n"),
    more: notes.length === 0 ? null : notes.join("\n"),
  };
}

/** `text` as one line that can be drawn, of at most `SCREEN_LIMITS.line` and the "…" of a cut. */
export function shortLine(text: string): string {
  return cut(singleLine(text), SCREEN_LIMITS.line);
}

/** `text` as one line. */
function singleLine(text: string): string {
  return cleaned(text).replaceAll("\n", " ");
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
