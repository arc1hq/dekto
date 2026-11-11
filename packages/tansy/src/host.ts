import type {
  Acknowledgement,
  ApplyError,
  Batch,
  Event,
  Startup,
} from "./protocol.js";

export type Fatal =
  | { kind: "apply"; error: ApplyError }
  | { kind: "decode"; message: string }
  | { kind: "version"; expected: number; actual: number };

/** Native session. A fatal failure requires a fresh runtime. */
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

declare global {
  var __tansy: Host;
}
