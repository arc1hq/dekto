import { useSyncExternalStore } from "react";
import type { EnvironmentSnapshot, Titlebar } from "./protocol.js";

/** Removes one subscription; calling it again does nothing. */
export interface EnvironmentSubscription {
  remove(): void;
}

/** Stable codes on errors the environment facades throw synchronously. */
export type EnvironmentErrorCode = "invalid_argument" | "unavailable";

/** Thrown for invalid facade arguments, and for names v1 does not support. */
export function environmentError(
  code: EnvironmentErrorCode,
  message: string,
): Error & { readonly code: EnvironmentErrorCode } {
  const error =
    code === "invalid_argument" ? new TypeError(message) : new Error(message);
  // An own enumerable code, like the service errors native constructs.
  return Object.assign(error, { code });
}

interface Entry<T> {
  readonly listener: (value: T) => void;
  active: boolean;
}

/** Newest snapshot seen by this module; the host cache can only be newer. */
let latest: EnvironmentSnapshot | undefined;

let registered = false;

/** Refresh functions of the stores that currently have listeners. */
const attached = new Set<() => void>();

function current(): EnvironmentSnapshot {
  const snapshot = globalThis.__tansy.getEnvironment();
  if (latest === undefined || snapshot.revision > latest.revision)
    latest = snapshot;
  return latest;
}

function deliver(snapshot: EnvironmentSnapshot): void {
  // Stale and equal revisions keep the newer snapshot; the per-store comparison
  // below then finds nothing changed, so they notify no one.
  if (latest === undefined || snapshot.revision > latest.revision)
    latest = snapshot;
  for (const refresh of [...attached]) refresh();
}

function attach(refresh: () => void): void {
  if (!registered) {
    // host.listenEnvironment replaces a single callback, so this module owns it:
    // one registration for every facade, made on the first subscriber.
    globalThis.__tansy.listenEnvironment(deliver);
    registered = true;
  }
  attached.add(refresh);
}

/** Number of active listeners across stores; for tests that check cleanup. */
let listenerTotal = 0;

export function environmentListenerCount(): number {
  return listenerTotal;
}

/**
 * A value derived from the environment snapshot. `select` receives the
 * previously returned value and must return that same value when nothing it
 * covers changed, so getters stay referentially stable and listeners fire only
 * on real changes.
 */
export function createEnvironmentStore<T>(
  select: (snapshot: EnvironmentSnapshot, previous: T | undefined) => T,
  report: string,
) {
  let cached: T | undefined;
  let published: T | undefined;
  const entries = new Set<Entry<T>>();

  function get(): T {
    const value = select(current(), cached);
    cached = value;
    return value;
  }

  function notify(value: T): void {
    // Listeners added during this pass wait for the next change; listeners
    // removed before their turn are skipped through the active flag.
    for (const entry of [...entries]) {
      if (!entry.active) continue;
      try {
        entry.listener(value);
      } catch (error) {
        // A heap-exhaustion value stops the session inside caught; the engine
        // is then interrupted and this loop does not continue.
        globalThis.__tansy.caught(error);
        console.error(report, error);
      }
    }
  }

  function refresh(): void {
    const value = get();
    if (Object.is(value, published)) return;
    published = value;
    notify(value);
  }

  function subscribe(listener: (value: T) => void): () => void {
    if (entries.size === 0) {
      // Listeners hear only changes after they subscribe.
      published = get();
      attach(refresh);
    }
    const entry: Entry<T> = { listener, active: true };
    entries.add(entry);
    listenerTotal++;
    return () => {
      if (!entry.active) return;
      entry.active = false;
      entries.delete(entry);
      listenerTotal--;
      if (entries.size === 0) attached.delete(refresh);
    };
  }

  return { get, subscribe };
}

/** Rejects a non-function listener before anything subscribes. */
export function checkListener(listener: unknown): void {
  if (typeof listener !== "function")
    throw environmentError("invalid_argument", "Listener must be a function");
}

const titlebarStore = /* @__PURE__ */ createEnvironmentStore<Titlebar>(
  (snapshot, previous) => {
    const { style, height, leading } = snapshot.titlebar;
    return previous?.style === style &&
      previous.height === height &&
      previous.leading === leading
      ? previous
      : Object.freeze({ style, height, leading });
  },
  "Titlebar listener failed",
);

/** Stable native titlebar metrics; rerenders only when those metrics change. */
export function useTitlebar(): Titlebar {
  return useSyncExternalStore(
    titlebarStore.subscribe,
    titlebarStore.get,
    titlebarStore.get,
  );
}
