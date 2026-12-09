import { createContext } from "react";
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

/** Newest snapshot of the main root seen by this module; the host cache can only be newer. */
let latest: EnvironmentSnapshot | undefined;

/**
 * Each open `<Window>` root's own latest snapshot, null until its first arrives. The
 * listener fills it and nothing re-reads the host cache, which forgets the lowest
 * window root once more than 31 have been delivered (MW-1). Entries exist from the
 * commit that opens a window to the one that closes it.
 */
const windowSnapshots = new Map<number, EnvironmentSnapshot | null>();

let registered = false;

/** Refresh functions of the stores that currently have listeners. */
const attached = new Set<() => void>();

function current(): EnvironmentSnapshot {
  const snapshot = globalThis.__dekto.getEnvironment();
  if (latest === undefined || snapshot.revision > latest.revision)
    latest = snapshot;
  return latest;
}

function deliver(snapshot: EnvironmentSnapshot): void {
  // The one listener hears every root; revisions count per root. Stale and equal
  // revisions keep the newer snapshot, and a root no open window has is ignored; the
  // per-store comparison below then finds nothing changed, so they notify no one.
  const { root, revision } = snapshot;
  const held = windowSnapshots.get(root);
  if (held !== undefined) {
    if (held === null || revision > held.revision)
      windowSnapshots.set(root, snapshot);
  } else {
    const main = latest ?? current();
    if (root === main.root && revision > main.revision) latest = snapshot;
  }
  for (const refresh of [...attached]) refresh();
}

function register(): void {
  if (!registered) {
    // host.listenEnvironment replaces a single callback, so this module owns it:
    // one registration for every facade, made on the first subscriber or window.
    globalThis.__dekto.listenEnvironment(deliver);
    registered = true;
  }
}

/**
 * Starts the copy of a window root's environment at the commit that opens it, before
 * native can sample the window, so the listener delivers every one of its snapshots.
 */
export function openWindowEnvironment(root: number): void {
  register();
  windowSnapshots.set(root, null);
}

/** Drops a window root's copy at the commit that closes it; later samples are ignored. */
export function closeWindowEnvironment(root: number): void {
  windowSnapshots.delete(root);
}

/** Number of window roots whose environment is held; for tests that check cleanup. */
export function windowEnvironmentCount(): number {
  return windowSnapshots.size;
}

/** Derives a store's value; see {@link createEnvironmentStore}. */
export type Select<T> = (
  snapshot: EnvironmentSnapshot,
  previous: T | undefined,
) => T;

/**
 * What a `<Window>` tells the environment hooks of its content. Its `store` lives in
 * window.ts, so an app without windows bundles none of the per-window code.
 */
export interface WindowEnvironment {
  /**
   * The window's root container; its ID is null until the commit that opens it. Only
   * the ID is typed here, so dekto-cli's typecheck, which reaches this module through
   * the test helpers, never reaches the shadow tree.
   */
  readonly container: { readonly id: number | null };
  /** The content size the window opens with, in points. */
  readonly width: number;
  readonly height: number;
  /** The titlebar metrics its spec implies, before native measures them. */
  readonly titlebar: Titlebar;
  /** A new store of `select` over this window's snapshots. */
  store<T>(select: Select<T>, report: string): EnvironmentStore<T>;
}

/** The `<Window>` a component renders in, or null in the main window. */
export const WindowContext =
  /* @__PURE__ */ createContext<WindowEnvironment | null>(null);

/**
 * A window's latest snapshot or, until its first arrives, what its declaration
 * implies: its opening size and titlebar with the main window's scale, appearance and
 * locale.
 */
function windowSnapshot(window: WindowEnvironment): EnvironmentSnapshot {
  const { container, width, height, titlebar } = window;
  const own =
    container.id === null ? undefined : windowSnapshots.get(container.id);
  if (own) return own;
  const main = current();
  return {
    ...main,
    titlebar,
    window: { width, height, scale: main.window.scale, font_scale: 1 },
  };
}

/** Number of active listeners across stores; for tests that check cleanup. */
let listenerTotal = 0;

export function environmentListenerCount(): number {
  return listenerTotal;
}

/** A value derived from environment snapshots, read and watched. */
export interface EnvironmentStore<T> {
  get(): T;
  subscribe(listener: (value: T) => void): () => void;
}

/**
 * A value derived from the main window's environment snapshot, or from what `read`
 * returns. `select` receives the previously returned value and must return that same
 * value when nothing it covers changed, so getters stay referentially stable and
 * listeners fire only on real changes.
 */
export function createEnvironmentStore<T>(
  select: Select<T>,
  report: string,
  read: () => EnvironmentSnapshot = current,
): EnvironmentStore<T> {
  let cached: T | undefined;
  let published: T | undefined;
  const entries = new Set<Entry<T>>();

  function get(): T {
    const value = select(read(), cached);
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
        globalThis.__dekto.caught(error);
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
      register();
      attached.add(refresh);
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

/** `select` over a window's own snapshots; each hook that reads a window keeps one. */
export function createWindowStore<T>(
  window: WindowEnvironment,
  select: Select<T>,
  report: string,
): EnvironmentStore<T> {
  return createEnvironmentStore(select, report, () => windowSnapshot(window));
}

/** Rejects a non-function listener before anything subscribes. */
export function checkListener(listener: unknown): void {
  if (typeof listener !== "function")
    throw environmentError("invalid_argument", "Listener must be a function");
}
