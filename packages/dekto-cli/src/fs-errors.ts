import { lstatSync, type Stats } from "node:fs";

// Readers of thrown values and the guarded filesystem steps the commands share, so a
// failure ends a command with one line instead of a stack. This module imports none of
// the commands' error classes: each caller says which error it throws.

/** The `code` of a Node system error, or the error as text. */
export function errorCode(error: unknown): string {
  return error instanceof Error && "code" in error
    ? `${error.code}`
    : `${error}`;
}

/** An `Error`'s message, or any other thrown value as text. */
export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : `${error}`;
}

/** The first line a failed program wrote to stderr, else the error's message. */
export function programFailure(error: unknown): string {
  const stderr =
    error instanceof Error && "stderr" in error ? `${error.stderr}` : "";
  const line = stderr
    .split("\n")
    .map((text) => text.trim())
    .find((text) => text !== "");
  return line ?? errorMessage(error);
}

/**
 * Runs `step`. An error `passes` accepts is rethrown as it is; any other is replaced by
 * the error `refuse` makes of it, which says what was being done.
 */
export function refuseFailure<Result>(
  step: () => Result,
  refuse: (error: unknown) => Error,
  passes: (error: unknown) => boolean = () => false,
): Result {
  try {
    return step();
  } catch (error) {
    if (passes(error)) throw error;
    throw refuse(error);
  }
}

/**
 * `lstat`, or `null` when `path` or a directory on the way to it does not exist. A file
 * where a directory should be (ENOTDIR) also means nothing is at `path`.
 */
export function lstatOrNull(path: string): Stats | null {
  try {
    return lstatSync(path, { throwIfNoEntry: false }) ?? null;
  } catch (error) {
    if (errorCode(error) === "ENOTDIR") return null;
    throw error;
  }
}

/**
 * `lstat`, or `null` when `path` or a directory on the way to it does not exist. Unlike
 * {@link lstatOrNull}, a file where a directory should be throws its ENOTDIR error.
 */
export function strictLstatOrNull(path: string): Stats | null {
  return lstatSync(path, { throwIfNoEntry: false }) ?? null;
}
