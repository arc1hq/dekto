import type { Fatal } from "./host.js";
import type { Reason } from "./protocol.js";

/**
 * What the app gave, through which public API, for each apply refusal an app's own
 * values can cause. Every other code is the renderer's fault: its message asks for a
 * bug report.
 */
const CAUSES: { readonly [Code in Reason["code"]]?: string } = {
  input_text: "a TextInput's text",
  window_title: "useWindowTitle's title",
  menu_bar: "useMenuBar's menus",
  status_items: "a StatusItem",
  list_metadata: "a List's stickyHeaderIndices",
  list_rows: "a List's keys",
  kind: 'a prop of another kind, such as accessibilityRole "searchbox"',
};

/** Fatal native failures need a fresh runtime, never another partial commit. */
export function fatalMessage(error: unknown): string {
  const restart = " Restart the runtime after correcting the cause.";
  if (typeof error !== "object" || error === null || !("kind" in error))
    return `Dekto commit failed: ${String(error)}.${restart}`;
  const fatal = error as Fatal;
  switch (fatal.kind) {
    case "decode":
      return `Dekto rejected a malformed commit at ${fatal.message}.${restart}`;
    case "version":
      return `Dekto protocol mismatch: native expects ${fatal.expected}, bundle uses ${fatal.actual}. Rebuild the bundle for this runtime.${restart}`;
    case "apply": {
      const reason = fatal.error.reason;
      const location =
        fatal.error.level === "op" ? `operation ${fatal.error.op}` : "batch";
      if (reason.code === "limit")
        return `Dekto rejected ${location}: ${reason.resource === "depth" ? "the tree is nested deeper than the renderer supports; reduce nesting" : `the ${reason.resource} budget was exceeded; reduce this commit's resource use`} (limit ${reason.limit}, received ${reason.value}).${restart}`;
      const cause = CAUSES[reason.code];
      if (cause !== undefined)
        return `Dekto rejected ${location}: native refuses ${cause}${"reason" in reason ? ` (${reason.reason})` : ""}.${restart}`;
      return `Dekto rejected ${location}: tree invariant ${reason.code} failed. Check the emitted operations and report a renderer bug.${restart}`;
    }
  }
}
