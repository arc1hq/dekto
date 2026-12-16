import { describeLocation, type MappedError } from "./mapped-error.js";
import { shortLine } from "./screen-data.js";

const FAILED = "Build failed";

/**
 * What the window says over the running app while the build fails with `error`: its place and
 * the first line of its message, as one short line. `null` is a build that failed without one.
 */
export function buildNotice(error: MappedError | null): string {
  if (error === null) return FAILED;
  const location = error.excerpt?.location ?? error.frames[0]?.location ?? null;
  const [message = ""] = error.message.trim().split(/\r|[\n\p{Zl}\p{Zp}]/u, 1);
  const parts = [
    FAILED,
    ...(location === null ? [] : [describeLocation(location)]),
    ...(message === "" ? [] : [message]),
  ];
  return shortLine(parts.join(": "));
}
