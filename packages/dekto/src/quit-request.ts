import { useInsertionEffect, useRef } from "react";

/** Decides whether the app quits: `true` quits, and anything else keeps it open. */
export type QuitRequestHandler = () => boolean | Promise<boolean>;

/** One mounted hook: its latest committed handler, null while it has nothing to ask. */
interface Entry {
  readonly current: QuitRequestHandler | null;
}

/** Every mounted hook, in mount order. One without a handler keeps its place. */
const entries = new Set<Entry>();

/** How many of `entries` have a handler; native hears only of the first and the last. */
let asking = 0;

/** The number of the newest question. */
let question = 0;

/**
 * The app's one answer to native: whether every handler agrees. Each is asked at most once,
 * in mount order, until one refuses. A decision may take as long as the person likes, so a
 * handler that went away before its turn is skipped, and one that came meanwhile, at
 * whatever place, is still asked. Native asks again only once it has dropped the question
 * before, which then asks no further handler. A throw or a rejection leaves here as the
 * answer's own: native reports it and keeps the app open.
 */
async function decide(): Promise<boolean> {
  const own = ++question;
  const asked = new Set<Entry>();
  let before: number;
  do {
    before = asked.size;
    for (const entry of entries) {
      const handler = entry.current;
      if (handler === null || asked.has(entry)) continue;
      asked.add(entry);
      if ((await handler()) !== true || own !== question) return false;
    }
  } while (asked.size > before);
  return true;
}

/** Tells native whether to ask; a runner before host interface 10 never does. */
function declare(listener: typeof decide | null): void {
  globalThis.__dekto.quitRequests?.(listener);
}

/**
 * Asks `handler` before the app quits because the person asked it to: closing the main
 * window, Quit, or logging out. Pass `null` while there is nothing to ask, and the app
 * quits at once. The latest handler is called; a new one each render tells native nothing.
 * With several mounted, each is asked in mount order, a child before its parent, until one
 * refuses. Dekto offers "Quit Anyway" by itself when the app does not answer.
 */
export function useQuitRequest(handler: QuitRequestHandler | null): void {
  // Untyped code may pass `dirty && save`. Neither reading of its `false` is safe to guess.
  if (handler !== null && typeof handler !== "function")
    throw new TypeError("useQuitRequest: handler must be a function or null");
  const latest = useRef(handler);
  // Insertion effects, so that the commit that shows unsaved work also declares it, and a
  // tree that Suspense or Activity hides goes on being asked: its work is still unsaved.
  useInsertionEffect(() => {
    latest.current = handler;
  });
  useInsertionEffect(() => {
    entries.add(latest);
    return () => {
      entries.delete(latest);
    };
  }, []);
  const asks = handler !== null;
  useInsertionEffect(() => {
    if (!asks) return;
    if (++asking === 1) declare(decide);
    return () => {
      if (--asking === 0) declare(null);
    };
  }, [asks]);
}
