import type { Batch } from "./protocol.js";
import {
  batchSchema,
  clipboardRequestSchema,
  environmentSchema,
  linkingRequestSchema,
  startupSchema,
} from "./protocol.schema.js";
/** Checks decoded plain data, including canonical list-selection ranges and split declarations, against the Batch schema. `max < min` in a `split_pane` is an apply check, not a shape one. Version agreement is an apply/startup check, and a named `font_family` is checked by its grammar only: membership in the session's declared families (v67) is a decode check. */
export function isBatch(value: unknown): value is Batch {
  return batchSchema.safeParse(value).success;
}

/** Validates the v31 startup, including the sole-root environment contract. */
export function isStartup(
  value: unknown,
): value is import("./protocol.js").Startup {
  return startupSchema.safeParse(value).success;
}

/** Validates a snapshot against its session's explicit native root. */
export function isEnvironmentSnapshot(
  value: unknown,
  root: number,
): value is import("./protocol.js").EnvironmentSnapshot {
  const decoded = environmentSchema.safeParse(value);
  return decoded.success && decoded.data.root === root;
}

/** Validates an exact clipboard request without coercion or native effects. */
export function isClipboardRequest(value: unknown, root: number): boolean {
  const decoded = clipboardRequestSchema.safeParse(value);
  return decoded.success && decoded.data.root === root;
}

/** Validates URL wire grammar and root; final platform parsing remains native. */
export function isLinkRequest(value: unknown, root: number): boolean {
  const decoded = linkingRequestSchema.safeParse(value);
  return decoded.success && decoded.data.root === root;
}
