import type { HostApiErrorCode } from "./host.js";

/**
 * A value a native module takes or returns: bytes are a `Uint8Array`, and an object's
 * members keep their order. The runner checks every argument's shape and size.
 */
export type NativeValue =
  | null
  | boolean
  | number
  | string
  | Uint8Array
  | readonly NativeValue[]
  | { readonly [key: string]: NativeValue };

/** One module the app's own runner registered, as the runner lists it; frozen. */
export interface NativeModuleInfo {
  readonly name: string;
  readonly version: number;
  readonly functions: readonly string[];
}

/** A registered native module; `NativeModules.get` returns the same object for a name. */
export interface NativeModule extends NativeModuleInfo {
  /**
   * Calls `functionName` with `args` on the module's own thread. Never throws: every
   * refusal, the module's own error included, rejects with a {@link NativeModuleError}.
   */
  call(functionName: string, ...args: NativeValue[]): Promise<NativeValue>;
  /**
   * Calls `listener` with the value of each later `event` this module emits, after the
   * listeners added before it. Returns a remover; calling it again does nothing. Each
   * call adds a separate subscription, even for the same function. On a runner that
   * cannot deliver events it subscribes nothing and returns a remover that does nothing.
   */
  addListener(
    event: string,
    listener: (value: NativeValue) => void,
  ): () => void;
}

/** What a rejected `NativeModule.call` carries. */
export interface NativeModuleError extends Error {
  readonly code: HostApiErrorCode;
  /** The module's own error code; present only when `code` is `"module_failed"`. */
  readonly reason?: string;
}

interface Entry {
  readonly listener: (value: NativeValue) => void;
  active: boolean;
}

/** One object per registered module, made on its first `get`. */
const modules = new Map<string, NativeModule>();

/**
 * Subscriptions by `"<module> <event>"`. A module name obeys the name rule and holds no
 * space, so the first space splits every key exactly, whatever the event name is.
 */
const listeners = new Map<string, Set<Entry>>();

let registered = false;

function list(): readonly NativeModuleInfo[] {
  // A runner before host interface 5 has no registry.
  return globalThis.__tansy.modules ?? [];
}

function deliver(message: {
  module: string;
  event: string;
  value: NativeValue;
}): void {
  const subscribed = listeners.get(`${message.module} ${message.event}`);
  if (subscribed === undefined) return;
  // Listeners added during this pass wait for the next event; listeners removed before
  // their turn are skipped through the active flag.
  for (const entry of [...subscribed]) {
    if (!entry.active) continue;
    try {
      entry.listener(message.value);
    } catch (error) {
      // A heap-exhaustion value stops the session inside caught.
      globalThis.__tansy.caught(error);
      console.error("Tansy native module listener failed", error);
    }
  }
}

function subscribe(
  key: string,
  listener: (value: NativeValue) => void,
): () => void {
  if (!registered) {
    const host = globalThis.__tansy;
    // An interface 5 runner built before events (n4) lacks listenModules.
    if (host.listenModules === undefined) return () => {};
    // host.listenModules replaces a single callback, so this module owns it.
    host.listenModules(deliver);
    registered = true;
  }
  const entry: Entry = { listener, active: true };
  let subscribed = listeners.get(key);
  if (subscribed === undefined) {
    subscribed = new Set();
    listeners.set(key, subscribed);
  }
  subscribed.add(entry);
  const owner = subscribed;
  return () => {
    if (!entry.active) return;
    entry.active = false;
    owner.delete(entry);
    if (owner.size === 0) listeners.delete(key);
  };
}

function get(name: string): NativeModule | null {
  const known = modules.get(name);
  if (known !== undefined) return known;
  const info = list().find((candidate) => candidate.name === name);
  if (info === undefined) return null;
  const module: NativeModule = {
    name: info.name,
    version: info.version,
    functions: info.functions,
    // async turns the host's synchronous admission throws into rejections.
    async call(functionName, ...args) {
      return globalThis.__tansy.module({
        module: info.name,
        function: functionName,
        arguments: args,
      });
    },
    addListener: (event, listener) =>
      subscribe(`${info.name} ${event}`, listener),
  };
  modules.set(name, module);
  return module;
}

/**
 * The Rust modules compiled into the app's own runner (needs host interface 5). The
 * stock runner has none, so `get` is `null` for every name and `list` is empty.
 */
export const NativeModules = {
  /** The module registered as `name`, the same object each time, or `null`. */
  get,
  /** Every registered module, in registration order, as the runner lists them. */
  list,
};
