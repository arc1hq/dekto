/** A stream as far as deciding on colours goes. */
export interface OutputStream {
  readonly isTTY?: boolean;
  hasColors?(): boolean;
}

/**
 * Whether text for `stream` may carry colours: only when stdout is a terminal and `NO_COLOR`
 * is unset, and when `stream` is a terminal that can show them.
 */
export function usesColor(
  stream: OutputStream,
  stdout: OutputStream,
  environment: Readonly<Record<string, string | undefined>>,
): boolean {
  return (
    environment.NO_COLOR === undefined &&
    stdout.isTTY === true &&
    stream.isTTY === true &&
    stream.hasColors?.() === true
  );
}

/** Wraps text in terminal attributes, or leaves it alone. */
export interface Style {
  bold(text: string): string;
  dim(text: string): string;
  red(text: string): string;
  yellow(text: string): string;
}

/** The style for a stream that shows colours, or for one that does not. */
export function styleFor(color: boolean): Style {
  const attribute = (on: number, off: number) => (text: string) =>
    color ? `\u001b[${on}m${text}\u001b[${off}m` : text;
  return {
    bold: attribute(1, 22),
    dim: attribute(2, 22),
    red: attribute(31, 39),
    yellow: attribute(33, 39),
  };
}

/**
 * `text` without control characters other than newline and tab, so that text from an app, a
 * file or a path cannot drive the terminal. C1 controls go too: U+009B starts an escape
 * sequence by itself.
 */
export function printable(text: string): string {
  return text.replace(/(?![\n\t])\p{Cc}/gu, "");
}

/** `printable` on one line. */
export function printableLine(text: string): string {
  return printable(text).replace(/[\n\t]/g, " ");
}
