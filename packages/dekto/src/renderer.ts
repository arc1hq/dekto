import {
  createElement,
  type ReactNode,
  useInsertionEffect,
  useReducer,
} from "react";
import Reconciler from "react-reconciler";
import { ConcurrentRoot, NoEventPriority } from "react-reconciler/constants.js";
import { handlerFor } from "./event-handler.js";
import { dispatchAtPriority } from "./events.js";
import { fatalMessage } from "./fatal.js";
import type { Host } from "./host.js";
import { createHostConfig } from "./host-config.js";
import {
  createWindowDeclarations,
  WindowDeclarationsContext,
} from "./menu-bar.js";
import { type RootPortal, RootPortalContext } from "./modal.js";
import { createEmitter } from "./op-emitter.js";
import { PROTOCOL_VERSION } from "./protocol.js";
import {
  type ChildNode,
  declaredHidden,
  type Node,
  type RootNode,
} from "./shadow-tree.js";

/** Visibility of an interaction target, including retained hidden ancestors. */
function hiddenTarget(instance: ChildNode): boolean {
  for (
    let ancestor: Node | null = instance;
    ancestor && ancestor.type !== "Root";
    ancestor = ancestor.parent
  )
    if (
      ancestor.hidden ||
      (ancestor.type !== "Raw" &&
        declaredHidden(ancestor.props, ancestor.style))
    )
      return true;
  return false;
}

/**
 * Rendered beside each root's app, so that a request made outside a render gets a commit
 * to ride in without rendering any component of the app.
 */
function Commits({ committers }: { committers: Set<() => void> }): null {
  const [, commit] = useReducer((count: number) => count + 1, 0);
  // Without dependencies: React calls `resetAfterCommit` only for a commit with an effect
  // or a change, and this is the only one a bare request has.
  useInsertionEffect(() => {
    committers.add(commit);
    return () => {
      committers.delete(commit);
    };
  });
  return null;
}

type OnError = (error: unknown, info: unknown) => void;

/** What `read` returns, or `fallback` if code of the value it reads throws. */
function attempt<Result>(read: () => Result, fallback: Result): Result {
  try {
    return read();
  } catch {
    return fallback;
  }
}

/** A thrown value as texts, whatever its getters do. */
function describeThrown(error: unknown) {
  if (!attempt(() => error instanceof Error, false))
    return {
      // Only an Error has a name to put before its message.
      name: "",
      message: attempt(() => String(error), "a value without a text"),
      stack: "",
    };
  const read = (key: "name" | "message" | "stack", fallback: string) =>
    attempt(() => {
      const value: unknown = (error as Error)[key];
      return value === undefined ? fallback : String(value);
    }, fallback);
  return {
    name: read("name", "Error"),
    message: read("message", ""),
    stack: read("stack", ""),
  };
}

/** Prints the uncaught errors whose tasks have not run; each is here until it has. */
const unreported = /* @__PURE__ */ new Set<() => void>();

/**
 * Development only: an uncaught error is thrown once more from a task of its own, where
 * native reports it, with React's component stack after its own under a heading `dekto dev`
 * looks for. That report takes the place of the console line of `report`, unless the session
 * stops before the task runs.
 */
function reportUncaught(
  host: Host,
  report: OnError,
  isStopped: () => boolean,
): OnError {
  return (error, info) => {
    // The engine's heap-exhaustion signal, not an error of the app.
    if (error === null) {
      report(error, info);
      return;
    }
    host.caught(error);
    const print = () => console.error("Dekto React error", error, info);
    if (isStopped()) {
      print();
      return;
    }
    unreported.add(print);
    // React calls this inside its commit, which must finish first.
    setImmediate(() => {
      if (!unreported.delete(print)) return;
      const { name, message, stack } = describeThrown(error);
      const { componentStack } = info as { componentStack: string | null };
      // A fresh Error: the app may hold, freeze or rethrow its own, and a thrown string has
      // no stack to extend.
      throw Object.assign(Error(message), {
        name,
        stack: `${stack}\ncomponent stack:${componentStack ?? ""}`,
      });
    });
  };
}

/** Per-runtime state is instantiated lazily so importing the package needs no host. */
function session(host: Host) {
  if (host.startup.version !== PROTOCOL_VERSION)
    throw new Error(
      `Dekto protocol mismatch: expected ${PROTOCOL_VERSION}, received ${host.startup.version}`,
    );
  host.acknowledge({ version: PROTOCOL_VERSION });
  let stopped = false;
  const priority = { current: NoEventPriority };
  let nextMenuToken = 0;
  const allocateMenuToken = () => {
    if (!Number.isSafeInteger(nextMenuToken))
      throw new Error("Menu token space exhausted; restart runtime");
    return nextMenuToken++;
  };
  // Each root's declarations by root ID: startup roots here, `<Window>` roots while open.
  const declarations = new Map<
    number,
    ReturnType<typeof createWindowDeclarations>
  >();
  const emitter = createEmitter(
    host,
    fatal,
    () => stopped,
    (ops) => {
      for (const declaration of declarations.values()) declaration.flush(ops);
    },
  );
  const { live } = emitter;
  const roots = new Map<number, ReturnType<typeof makeRoot>>();
  function fatal(error: unknown, reported = false): void {
    if (stopped) return;
    stopped = true;
    if (process.env.NODE_ENV !== "production") {
      // No task runs any more.
      for (const print of unreported) print();
      unreported.clear();
    }
    if (!reported) console.error(fatalMessage(error));
  }
  const config = createHostConfig(emitter, priority);
  const flushCommit = config.resetAfterCommit;
  config.resetAfterCommit = () => {
    flushCommit();
    // Only active gestures are visited; idle sliders add no per-commit tree work.
    for (const [slider, complete] of emitter.sliding) {
      if (!hiddenTarget(slider)) continue;
      emitter.sliding.delete(slider);
      const value = slider.native.value;
      const callback = slider.props.onSlidingComplete ?? complete;
      // React is still committing: callbacks may update state only after it exits.
      queueMicrotask(() => {
        if (!stopped && slider.id !== null && live.has(slider.id))
          dispatchAtPriority(
            "discrete",
            priority,
            () => callback(value),
            (callback) => reconciler.flushSyncFromReconciler(callback),
          );
      });
    }
  };
  const reconciler = Reconciler(config);
  // Hands React's refresh functions to the hook a refreshable development build names
  // (HOT-1). Elsewhere the hook is folded to undefined and this does nothing; a production
  // build drops the line.
  if (process.env.NODE_ENV !== "production") reconciler.injectIntoDevTools();
  host.listen({
    fatal,
    event(event) {
      if (stopped) return;
      const declaration = declarations.get(event.node);
      if (declaration || event.kind === "menu_select") {
        const handler = declaration?.route(event);
        if (handler)
          dispatchAtPriority(event.priority, priority, handler, (callback) =>
            reconciler.flushSyncFromReconciler(callback),
          );
        return;
      }
      const instance = live.get(event.node);
      if (!instance) return;
      // Snapshots synchronize retained edit state even after a hide, and a range
      // posted just before a hide still updates the reservoir; interaction events
      // queued before a hide must still be dropped. Native does not repeat a frame or an
      // end it posted, so one dropped here would be missing once the element is shown.
      if (
        event.kind !== "blur" &&
        event.kind !== "change_text" &&
        event.kind !== "value_change" &&
        event.kind !== "list_range" &&
        event.kind !== "selection_change" &&
        event.kind !== "split_change" &&
        event.kind !== "layout_change" &&
        event.kind !== "at_end_change" &&
        // A closing layer must still be removed when it is hidden, or it would stay
        // mounted with nothing left to dismiss it.
        event.kind !== "dismiss" &&
        hiddenTarget(instance)
      )
        return;
      if (instance.type === "Raw") return;
      const handler = handlerFor(event, instance, emitter);
      if (!handler) return;
      dispatchAtPriority(event.priority, priority, handler, (callback) =>
        reconciler.flushSyncFromReconciler(callback),
      );
    },
  });
  function makeRoot(rootId: number) {
    if (!host.startup.roots.includes(rootId))
      throw new Error(`Unknown native root ${rootId}`);
    const container: RootNode = {
      type: "Root",
      id: rootId,
      first: null,
      last: null,
    };
    const declaration = createWindowDeclarations(container, allocateMenuToken);
    declarations.set(rootId, declaration);
    const portal: RootPortal = (children) =>
      reconciler.createPortal(children, container, null);
    const report: OnError = (error, info) => {
      // Before logging: under heap exhaustion the log itself may fail to allocate.
      host.caught(error);
      if (error === null)
        console.error(
          "Dekto React error: out of memory (JS heap exhausted; engine threw null)",
        );
      else console.error("Dekto React error", error, info);
    };
    const root = reconciler.createContainer(
      container,
      ConcurrentRoot,
      null,
      false,
      null,
      "",
      process.env.NODE_ENV === "production"
        ? (error, info) => {
            report(error, info);
            // React has unmounted the root. Thrown again, as it is, from a task of its
            // own, it ends the session as any uncaught exception does, and its window
            // says so; `null` stops the session itself.
            if (error !== null)
              setImmediate(() => {
                throw error;
              });
          }
        : reportUncaught(host, report, () => stopped),
      report,
      report,
      null,
    );
    // One element for the root's whole life, so that rendering the app skips it.
    const commits = createElement(Commits, { committers: emitter.committers });
    function update(tree: ReactNode): void {
      if (stopped) throw new Error("Dekto session stopped; restart runtime");
      reconciler.updateContainer(tree, root, null, null);
    }
    return {
      render(element: ReactNode): void {
        update(
          createElement(
            WindowDeclarationsContext.Provider,
            { value: declaration },
            createElement(
              RootPortalContext.Provider,
              { value: portal },
              element,
            ),
            commits,
          ),
        );
      },
      unmount(): void {
        update(null);
      },
    };
  }
  return {
    /** What `<Window>` needs of the session; nothing here runs until one renders. */
    windows: {
      declarations,
      emitter,
      allocateMenuToken,
      portal: (children: ReactNode, container: RootNode) =>
        reconciler.createPortal(children, container, null),
    },
    dispatchServiceCallback(callback: () => void): void {
      if (stopped) throw new Error("Dekto session stopped; restart runtime");
      let failed = false;
      let failure: unknown;
      dispatchAtPriority(
        "discrete",
        priority,
        () => {
          try {
            callback();
          } catch (error) {
            failed = true;
            failure = error;
          }
        },
        (handler) => reconciler.flushSyncFromReconciler(handler),
      );
      // The Promise facade must reject callback failures; event dispatch normally logs them.
      if (failed) throw failure;
    },
    createRoot(rootId: number) {
      let root = roots.get(rootId);
      if (!root) {
        root = makeRoot(rootId);
        roots.set(rootId, root);
      }
      return root;
    },
  };
}
let current: ReturnType<typeof session> | undefined;
export function createRoot(rootId: number) {
  current ??= session(globalThis.__dekto);
  return current.createRoot(rootId);
}
export function render(element: ReactNode): void {
  const rootId = globalThis.__dekto.startup.roots[0];
  if (rootId === undefined)
    throw new Error("Dekto startup has no native roots");
  createRoot(rootId).render(element);
}

/** The running session's services for `<Window>`, or undefined before any root. */
export const windowHost = () => current?.windows;

/** Runs service callbacks with the same discrete priority and commit flush as input. */
export function dispatchServiceCallback(callback: () => void): void {
  current ??= session(globalThis.__dekto);
  current.dispatchServiceCallback(callback);
}
