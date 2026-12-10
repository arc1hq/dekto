import type { DroppedFileHandle } from "./events.js";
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

/** One request to the app's key-value storage; native accepts exactly these own keys. */
export type StorageRequest =
  | { op: "get"; keys: readonly string[] }
  | { op: "set"; keys: readonly string[]; values: readonly string[] }
  | { op: "remove"; keys: readonly string[] }
  | { op: "clear" }
  | { op: "keys" }
  | { op: "persistent" };

type StorageOp<Op extends StorageRequest["op"]> = Extract<
  StorageRequest,
  { op: Op }
>;

/**
 * The app's key-value storage member, one overload per request. Every call is
 * synchronous: it has taken effect for every later call when it returns. It throws a
 * coded Error for every refusal and applies nothing of a refused call.
 */
export interface StorageMember {
  /** The value of each key, or null for a missing one, in the order asked. */
  (request: StorageOp<"get">): (string | null)[];
  /** Sets each key to the value at its index; a repeated key's last value wins. */
  (request: StorageOp<"set">): undefined;
  (request: StorageOp<"remove"> | StorageOp<"clear">): undefined;
  /** Every key, in code point order. */
  (request: StorageOp<"keys">): string[];
  /** Whether changes reach the disk; asked anew each time. */
  (request: StorageOp<"persistent">): boolean;
}

/**
 * What macOS lets this app do with notifications: `"granted"` (provisional and
 * ephemeral count), `"denied"` (refused, or turned off in System Settings),
 * `"undetermined"` (nobody has asked yet) or `"unavailable"` (not inside a `.app`, not
 * macOS, or the native policy is off).
 */
export type NotificationPermission =
  | "granted"
  | "denied"
  | "undetermined"
  | "unavailable";

/** One notification to post. Native checks every field's type, size and characters. */
export interface NotificationContent {
  /** Required and not empty. */
  readonly title: string;
  readonly subtitle?: string;
  readonly body?: string;
  /**
   * Posting again with the same id replaces the earlier notification; native makes one
   * when absent.
   */
  readonly id?: string;
  /** Comes back with a click, after a reload, an update or a relaunch too. */
  readonly data?: string;
  /** Plays the default notification sound; false when absent. */
  readonly sound?: boolean;
}

/** A click on one of this app's notifications. */
export interface NotificationResponse {
  readonly id: string;
  readonly data: string | null;
}

/**
 * The notifications member (host interface 9), one overload per op in dekto-core's
 * order. It throws synchronously for every refusal at admission; native accepts exactly
 * these own keys.
 */
export interface NotificationsMember {
  /** Installs the notification centre so clicks reach this process. */
  (request: { op: "listen" }): Promise<undefined>;
  /** Reads the permission; only `request_permission` may show the system prompt. */
  (request: {
    op: "get_permission" | "request_permission";
  }): Promise<NotificationPermission>;
  /** Resolves the id macOS accepted the notification under. */
  (request: NotificationContent & { op: "post" }): Promise<string>;
}

/**
 * A file the person picked, saved to, dropped or found in a picked folder. It is valid
 * only in the session that issued it and dies with it; `Image source={{ dropped }}`
 * takes any of them.
 */
export type FileHandle = DroppedFileHandle;

/** A file or folder from an open dialog, or an entry of a listed folder. */
export interface PickedFile {
  readonly handle: FileHandle;
  /** The basename; invalid UTF-8 in it shows as U+FFFD. */
  readonly name: string;
  readonly kind: "file" | "directory";
  /** The absolute path, or null unless the packager grants `reveal_picked_paths`. */
  readonly path: string | null;
}

/** Where a save dialog says to save. Nothing is written until a `Files.write*` call. */
export interface SaveTarget {
  readonly handle: FileHandle;
  readonly name: string;
  /** The absolute path, or null unless the packager grants `reveal_picked_paths`. */
  readonly path: string | null;
}

/** One level of a picked folder. */
export interface FileListing {
  /**
   * At most 1024 regular files and folders, those whose names come first in byte
   * order, in that order; symlinks and special files are left out.
   */
  readonly entries: readonly PickedFile[];
  /** Every regular file and folder the folder holds, so more than `entries` when cut. */
  readonly total: number;
}

/** The text a dialog shows; native checks every field's size and characters. */
interface DialogText {
  /** Text above the file list. */
  readonly message?: string;
  /** The default button's label, such as "Import". */
  readonly buttonLabel?: string;
}

/** What an open dialog lets the person pick. */
export interface OpenOptions extends DialogText {
  /** Whether files can be picked; default true. `files` and `folders` cannot both be false. */
  readonly files?: boolean;
  /** Whether folders can be picked; default false. */
  readonly folders?: boolean;
  /** Whether several can be picked at once; default false. */
  readonly multiple?: boolean;
  /** File extensions without the dot, such as "png". Absent or empty: any file. */
  readonly types?: readonly string[];
  /** Default false. True also lets `Files.write*` replace the picked files. */
  readonly writable?: boolean;
}

/** What a save dialog offers. */
export interface SaveOptions extends DialogText {
  /** Filled into the name field, such as "Untitled.txt". */
  readonly defaultName?: string;
  /** Extensions the saved file may have; the first is added when the name has none. */
  readonly types?: readonly string[];
}

/** The dialog member (host interface 9); native accepts exactly these own keys. */
export interface DialogMember {
  (
    request: DialogText & {
      root: number;
      op: "open";
      files: boolean;
      folders: boolean;
      multiple: boolean;
      types: readonly string[];
      writable: boolean;
    },
  ): Promise<PickedFile[] | null>;
  (
    request: DialogText & {
      root: number;
      op: "save";
      defaultName?: string;
      types: readonly string[];
    },
  ): Promise<SaveTarget | null>;
}

/** The files member (host interface 9); native accepts exactly these own keys. */
export interface FilesMember {
  (request: { op: "read"; handle: FileHandle; text: true }): Promise<string>;
  (request: {
    op: "read";
    handle: FileHandle;
    text: false;
  }): Promise<Uint8Array>;
  (
    request:
      | { op: "write"; handle: FileHandle; text: string }
      | { op: "write"; handle: FileHandle; bytes: Uint8Array },
  ): Promise<undefined>;
  (request: { op: "list"; handle: FileHandle }): Promise<FileListing>;
}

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
  /**
   * The frozen latest snapshot of `root`, the startup root when absent (host
   * interface 8). Throws an Error with `code: "invalid_argument"` for a window root
   * whose first snapshot has not arrived, and for a window root the cache forgot: it
   * keeps at most 31, the lowest going first.
   */
  getEnvironment(root?: number): EnvironmentSnapshot;
  /** Replaces the one callback that hears each later snapshot, of every root. */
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
  /**
   * Reads and changes the app's key-value storage, kept by the runner for the whole
   * process (host interface 7); absent on an older runner.
   */
  storage?: StorageMember;
  /** Posts notifications and reads the permission; absent on a runner before them. */
  notifications?: NotificationsMember;
  /**
   * Replaces the one callback that hears each click on this app's notifications;
   * absent whenever `notifications` is.
   */
  listenNotifications?(
    listener: (response: NotificationResponse) => void,
  ): void;
  /** Shows an open or save dialog as a sheet; absent on a runner before them. */
  dialog?: DialogMember;
  /** Reads, replaces and lists what file handles name; absent on a runner before them. */
  files?: FilesMember;
}

declare global {
  var __dekto: ServiceHost;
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
  | "module_crashed"
  | "storage_full"
  | "not_found"
  | "not_a_file"
  | "io_failed"
  | "not_allowed"
  | "notification_failed";
