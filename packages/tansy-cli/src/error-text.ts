import type { Excerpt } from "./excerpt.js";
import {
  describeFrame,
  describeHidden,
  describeLocation,
  type MappedError,
  type MappedFrame,
  type MappedLine,
  repeatsExcerpt,
  visibleFrames,
} from "./mapped-error.js";
import { printable, printableLine, type Style } from "./terminal.js";

// Everything that comes from outside is made printable before a colour is added.

/** `error` for a terminal, without a final newline. */
export function formatError(error: MappedError, style: Style): string {
  const heading = style.bold(
    (error.kind === "warning" ? style.yellow : style.red)(error.title),
  );
  const { excerpt, frames, componentStack } = error;
  const blocks = [
    error.message === ""
      ? heading
      : `${heading}: ${printable(error.message).trimEnd()}`,
  ];
  if (excerpt !== null) blocks.push(formatExcerpt(excerpt, style));
  if (!repeatsExcerpt(frames, excerpt))
    blocks.push(formatFrames(frames, style));
  if (componentStack.length > 0)
    blocks.push(
      `  React component stack:\n${formatFrames(componentStack, style)}`,
    );
  if (error.truncated) blocks.push(style.dim("  … (cut by the runner)"));
  return blocks.filter((block) => block !== "").join("\n\n");
}

/** Lines of text for a terminal. */
export function formatLines(
  lines: readonly MappedLine[],
  style: Style,
): string {
  return lines
    .map(({ text, dimmed }) =>
      dimmed ? style.dim(printable(text)) : printable(text),
    )
    .join("\n");
}

function formatFrames(frames: readonly MappedFrame[], style: Style): string {
  const { shown, hidden } = visibleFrames(frames);
  const lines = shown.map(
    (frame) => `    ${printableLine(describeFrame(frame))}`,
  );
  if (hidden > 0) lines.push(style.dim(`    ${describeHidden(hidden)}`));
  return lines.join("\n");
}

function formatExcerpt(excerpt: Excerpt, style: Style): string {
  const { location, firstLine, lines, caret } = excerpt;
  const width = `${firstLine + lines.length - 1}`.length;
  const gutter = (label: string) => style.dim(`${label.padStart(width)} |`);
  const body = lines.flatMap((line, index) => {
    const number = firstLine + index;
    const marked = number === location.line;
    const text = printable(line);
    const shown = `  ${marked ? style.red(">") : " "} ${gutter(`${number}`)} ${text}`;
    return marked
      ? [
          shown.trimEnd(),
          `    ${gutter("")} ${blank(printable(line.slice(0, caret)))}${style.red("^")}`,
        ]
      : [shown.trimEnd()];
  });
  return [`  ${printableLine(describeLocation(location))}`, ...body].join("\n");
}

/** Blanks as wide as `text` in a terminal, where most Asian letters and emoji fill two cells. */
function blank(text: string): string {
  return text
    .replace(
      /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Extended_Pictographic}]/gu,
      "  ",
    )
    .replace(/\p{M}/gu, "")
    .replace(/[^\t]/gu, " ");
}
