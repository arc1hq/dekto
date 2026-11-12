import type {
  Acknowledgement,
  ApplyError,
  Batch,
  Event,
  Startup,
} from "./protocol.js";

/** Exact data request for the native alert service; callbacks stay in JS. */
export interface AlertRequest {
  root: number;
  title: string;
  message?: string;
  buttons: readonly { text: string; style?: "default" | "cancel" }[];
  level: "info" | "warning" | "critical";
}

/** Successful service completion; cancellation is an ordinary result. */
export type AlertResult =
  | { kind: "button"; index: number }
  | { kind: "dismissed"; reason: "window_closed" | "native_cancelled" };

/** Stable code carried by asynchronous service Error objects. */
export type AlertServiceErrorCode = "invalid_button" | "submission";

export type Fatal =
  | { kind: "apply"; error: ApplyError }
  | { kind: "decode"; message: string }
  | { kind: "version"; expected: number; actual: number };

/** Renderer session surface. A fatal failure requires a fresh runtime. */
export interface Host {
  readonly startup: Startup;
  acknowledge(ack: Acknowledgement): void;
  commit(batch: Batch): void;
  /**
   * Hands native a value React caught and will not rethrow. The engine's
   * out-of-memory values (`null`, `InternalError: out of memory`) stop the session;
   * any other value is ignored. Never throws and allocates nothing.
   */
  caught(value: unknown): void;
  listen(handlers: {
    event(event: Event): void;
    fatal(error: Fatal): void;
  }): void;
}

/** Full native host, including the imperative service lane. */
export interface ServiceHost extends Host {
  /** Throws synchronously on validation/admission; settles in a later native task. */
  alert(request: AlertRequest): Promise<AlertResult>;
}

declare global {
  var __tansy: ServiceHost;
}
