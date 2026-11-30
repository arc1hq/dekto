import type { NativeModuleInfo, NativeValue } from "./native-modules.js";
import type {
  Acknowledgement,
  ApplyError,
  Batch,
  EnvironmentSnapshot,
  Event,
  Startup,
} from "./protocol.js";
import type { UpdateStatus } from "./updates.js";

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
   * Hands native a value the bundle caught and will not rethrow. The engine's
   * out-of-memory values (`null`, `InternalError: out of memory`) stop a running
   * session, and native logs that failure itself; any other value is ignored. Never
   * throws and allocates nothing on the JS heap.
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
  clipboard(request: { root: number; op: "get_string" }): Promise<string>;
  clipboard(request: {
    root: number;
    op: "set_string";
    text: string;
  }): Promise<undefined>;
  linking(request: {
    root: number;
    op: "open_url";
    url: string;
  }): Promise<undefined>;
  linking(request: {
    root: number;
    op: "can_open_url";
    url: string;
  }): Promise<boolean>;
  getEnvironment(): EnvironmentSnapshot;
  listenEnvironment(listener: (snapshot: EnvironmentSnapshot) => void): void;
  /** The frozen update status cache (host interface 4); native fills it before the bundle runs. */
  getUpdates(): UpdateStatus;
  /** Replaces the one callback that hears each later status. */
  listenUpdates(listener: (status: UpdateStatus) => void): void;
  /** Asks native to try the pending package now; false when it refuses (host interface 4). */
  applyUpdate(): boolean;
  /**
   * Forces the app's appearance, or follows the system again for "unspecified"
   * (host interface 6). Returns at once; the effective appearance arrives in a later
   * environment snapshot. Throws `TypeError` for any other value.
   */
  setColorScheme(scheme: "light" | "dark" | "unspecified"): void;
  /**
   * The runner's registered native modules, frozen (host interface 5); absent on an
   * older runner.
   */
  readonly modules?: readonly NativeModuleInfo[];
  /**
   * Calls a native module function (host interface 5). Throws synchronously for every
   * refusal before submission; settles in a later native turn. Present whenever
   * `modules` is.
   */
  module(request: {
    module: string;
    function: string;
    arguments: readonly NativeValue[];
  }): Promise<NativeValue>;
  /**
   * Replaces the one callback that hears native module events, in the order they were
   * posted with call completions; absent on a runner built before module events.
   */
  listenModules?(
    listener: (message: {
      module: string;
      event: string;
      value: NativeValue;
    }) => void,
  ): void;
}

declare global {
  var __tansy: ServiceHost;
}

/** Stable own enumerable Error.code of host service and native module errors. */
export type HostApiErrorCode =
  | "invalid_argument"
  | "too_large"
  | "invalid_utf8"
  | "busy"
  | "rate_limited"
  | "not_ready"
  | "invalid_root"
  | "reentrant"
  | "stopped"
  | "window_closed"
  | "unavailable"
  | "permission_denied"
  | "submission"
  | "open_failed"
  | "token_exhausted"
  | "denied"
  | "no_module"
  | "module_failed"
  | "module_crashed";
