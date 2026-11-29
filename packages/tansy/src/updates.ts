import { useSyncExternalStore } from "react";
import {
  checkListener,
  type EnvironmentSubscription,
  environmentError,
} from "./environment.js";

/** The package this session runs. */
export interface RunningPackage {
  /**
   * `"embedded"`: the bundle the runner was given (a plain bundle, without update
   * settings, is embedded package 0); `"stored"`: a package from the update store.
   */
  readonly kind: "embedded" | "stored";
  /** Its signed sequence; 0 for a plain bundle. */
  readonly sequence: number;
  /** Whether it is a newly installed package still being judged. */
  readonly trial: boolean;
}

/**
 * This launch's check of its update source: none (no source, a trial launch, a busy
 * store or no update settings), running, or how it ended.
 */
export type UpdateCheck =
  | "none"
  | "checking"
  | "installed"
  | "nothing_newer"
  | "failed";

/** What this session runs and what the next launch will try; frozen. */
export interface UpdateStatus {
  readonly running: RunningPackage;
  /** An installed package the next launch tries, or null. */
  readonly pending: number | null;
  readonly check: UpdateCheck;
}

interface Entry {
  readonly listener: (status: UpdateStatus) => void;
  active: boolean;
}

const entries = new Set<Entry>();

let registered = false;

function getStatus(): UpdateStatus {
  return globalThis.__tansy.getUpdates();
}

function deliver(status: UpdateStatus): void {
  // Listeners added during this pass wait for the next change; listeners removed
  // before their turn are skipped through the active flag.
  for (const entry of [...entries]) {
    if (!entry.active) continue;
    try {
      entry.listener(status);
    } catch (error) {
      // A heap-exhaustion value stops the session inside caught.
      globalThis.__tansy.caught(error);
      console.error("Tansy Updates listener failed", error);
    }
  }
}

function subscribe(listener: (status: UpdateStatus) => void): () => void {
  if (!registered) {
    // host.listenUpdates replaces a single callback, so this module owns it.
    globalThis.__tansy.listenUpdates(deliver);
    registered = true;
  }
  const entry: Entry = { listener, active: true };
  entries.add(entry);
  return () => {
    if (!entry.active) return;
    entry.active = false;
    entries.delete(entry);
  };
}

/**
 * The update status of this session, read-only. Native fills it before the bundle
 * runs, so the first render already sees what the launch chose; it changes when this
 * launch's check of its update source ends and when a trial is judged.
 */
export const Updates = {
  /** The current status, read synchronously from the JS-thread cache; safe during render. */
  getStatus,
  /**
   * Calls `listener` after each later change of status, never for the current one.
   * Each call adds a separate subscription, even for the same function.
   */
  addChangeListener(
    listener: (status: UpdateStatus) => void,
  ): EnvironmentSubscription {
    checkListener(listener);
    return { remove: subscribe(listener) };
  },
  applyPending,
};

/**
 * Asks native to try the pending package now, in this window, exactly as the next launch
 * would: the window then shows it as a trial, judged as one, and falls back to what ran
 * before if it fails. Only asks, and never waits; the status changes when it runs.
 * Throws `code: "unavailable"` when nothing can be applied: no pending package, a trial
 * or a check still running, an apply already asked for, or a runner without updates.
 */
function applyPending(): void {
  if (!globalThis.__tansy.applyUpdate())
    throw environmentError(
      "unavailable",
      "Updates.applyPending: no pending update can be applied now",
    );
}

/** The current update status; rerenders only the calling component when it changes. */
export function useUpdateStatus(): UpdateStatus {
  return useSyncExternalStore(subscribe, getStatus, getStatus);
}
