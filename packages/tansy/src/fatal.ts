import type { Fatal } from "./host.js";
/** Fatal native failures need a fresh runtime, never another partial commit. */
export function fatalMessage(error: unknown): string {
  const restart = " Restart the runtime after correcting the cause.";
  if (typeof error !== "object" || error === null || !("kind" in error))
    return `Tansy commit failed: ${String(error)}.${restart}`;
  const fatal = error as Fatal;
  switch (fatal.kind) {
    case "decode":
      return `Tansy rejected a malformed commit at ${fatal.message}.${restart}`;
    case "version":
      return `Tansy protocol mismatch: native expects ${fatal.expected}, bundle uses ${fatal.actual}. Rebuild the bundle for this runtime.${restart}`;
    case "apply": {
      const reason = fatal.error.reason;
      const location =
        fatal.error.level === "op" ? `operation ${fatal.error.op}` : "batch";
      if (reason.code === "limit")
        return `Tansy rejected ${location}: ${reason.resource === "depth" ? "the tree is nested deeper than the renderer supports; reduce nesting" : `the ${reason.resource} budget was exceeded; reduce this commit's resource use`} (limit ${reason.limit}, received ${reason.value}).${restart}`;
      return `Tansy rejected ${location}: tree invariant ${reason.code} failed. Check the emitted operations and report a renderer bug.${restart}`;
    }
  }
}
