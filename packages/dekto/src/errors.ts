import type { AlertServiceErrorCode, HostApiErrorCode } from "./host.js";

/** Every `code` a Dekto error has: those of the host APIs, of Alert and of `fetch`. */
const CODES: Readonly<
  Record<
    | HostApiErrorCode
    | AlertServiceErrorCode
    | "certificate"
    | "connect"
    | "crashed"
    | "protocol"
    | "redirect"
    | "timeout"
    | "tls"
    | "unsupported",
    true
  >
> = {
  busy: true,
  certificate: true,
  connect: true,
  crashed: true,
  denied: true,
  invalid_argument: true,
  invalid_button: true,
  invalid_root: true,
  invalid_utf8: true,
  io_failed: true,
  module_crashed: true,
  module_failed: true,
  no_module: true,
  not_a_file: true,
  not_allowed: true,
  not_found: true,
  not_ready: true,
  notification_failed: true,
  open_failed: true,
  permission_denied: true,
  protocol: true,
  rate_limited: true,
  redirect: true,
  reentrant: true,
  stopped: true,
  storage_full: true,
  submission: true,
  timeout: true,
  tls: true,
  token_exhausted: true,
  too_large: true,
  unavailable: true,
  unsupported: true,
  window_closed: true,
};

/** What a host API, a native module's `call` or `fetch` throws or rejects with. */
export interface DektoError extends Error {
  readonly code: keyof typeof CODES;
  /** A native module's own error code; present only when `code` is `"module_failed"`. */
  readonly reason?: string;
}

/**
 * Whether `error`, as a `catch` gives it, is a Dekto error: one whose `code` is one of
 * Dekto's. Dekto marks its errors in no other way, so an error of your own or of a library
 * that uses one of these codes is one too.
 */
export function isDektoError(error: unknown): error is DektoError {
  // Read by name: where an app is tested, an error can come from another realm, and
  // `instanceof Error` is false for it.
  return (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    "code" in error &&
    Object.hasOwn(CODES, String(error.code))
  );
}
