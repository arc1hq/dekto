/** The part of a terminal's input stream that key presses need. */
export interface KeyInput {
  readonly isTTY?: boolean;
  setRawMode?(raw: boolean): unknown;
  setEncoding(encoding: "utf8"): unknown;
  on(event: "data", listener: (text: string) => void): unknown;
  off(event: "data", listener: (text: string) => void): unknown;
  pause(): unknown;
  resume(): unknown;
}

/** Whether a person can press keys; input from a pipe or a file is never read. */
export function isInteractive(input: KeyInput): boolean {
  return input.isTTY === true;
}

/**
 * Reports every key pressed until the returned function is called, which gives the terminal
 * back as it was. Does nothing when `input` is not a terminal.
 */
export function listenForKeys(
  input: KeyInput,
  pressed: (key: string) => void,
): () => void {
  if (!isInteractive(input)) return () => {};
  const listener = (text: string) => {
    for (const key of text) pressed(key);
  };
  input.setRawMode?.(true);
  input.setEncoding("utf8");
  input.on("data", listener);
  input.resume();
  return () => {
    input.off("data", listener);
    input.setRawMode?.(false);
    input.pause();
  };
}
