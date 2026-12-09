import { createContext, runInContext, runInNewContext } from "node:vm";
import { build, type Plugin } from "esbuild";
import { hostDefines, hostPlugins } from "../../../scripts/bundle.mjs";
import type { Fatal, ServiceHost } from "./host.js";
import { enUSLocale } from "./locale.test-helper.js";
import {
  type Batch,
  type EnvironmentSnapshot,
  type Event,
  type ListConfig,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";

/**
 * One fake native host and VM realm for tests that run a real Dekto bundle. Dev-only:
 * nothing in the package entry reaches this file.
 *
 * The realm is deterministic: timers, immediates and microtasks share one queue that
 * runs only when a test calls `drain`, and `performance.now` reads a test-owned clock.
 * Everything a test may want to vary is an option; a realm built without options is
 * the plain session host (interface 2, no services).
 */

/** The startup environment a test host publishes, with `change` applied. */
export function startupEnvironment(
  change: Partial<EnvironmentSnapshot> = {},
): EnvironmentSnapshot {
  return {
    root: 0,
    revision: 0,
    color_scheme: null,
    titlebar: { style: "standard", height: 0, leading: 0 },
    locale: enUSLocale,
    window: { width: 800, height: 600, scale: 1, font_scale: 1 },
    ...change,
  };
}

/** How the test bundle is built; the defaults are a development IIFE. */
export interface CompileOptions {
  /** Defines `NODE_ENV` as production instead of development. */
  readonly production?: boolean;
  /** Minifies, as `scripts/bundle.mjs` does for production apps. */
  readonly minify?: boolean;
  /** Plugins that run after the host plugins. */
  readonly plugins?: readonly Plugin[];
}

/**
 * Bundles `contents` as an IIFE for a realm. Imports resolve from the package root,
 * so the entry is `./src/index.ts`. Throws when esbuild emits nothing.
 */
export async function compile(
  contents: string,
  options: CompileOptions = {},
): Promise<string> {
  const compiled = await build({
    stdin: {
      contents,
      resolveDir: new URL("..", import.meta.url).pathname,
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "neutral",
    target: "es2023",
    ...(options.minify === undefined ? {} : { minify: options.minify }),
    define: hostDefines(options.production ?? false),
    plugins: [...hostPlugins(), ...(options.plugins ?? [])],
  });
  const code = compiled.outputFiles[0]?.text ?? "";
  if (!code) throw new Error("Missing test bundle");
  return code;
}

/** What a realm's host does with a value React hands to `caught`. */
export type CaughtMode =
  /** Appends it to `caught` (the default). */
  | "caught"
  /** Appends `[value]` to `errors`, interleaved with `console.error` calls. */
  | "errors";

/** How a realm builds its global object. */
export type IntrinsicsMode =
  /**
   * Copies every own global of a fresh context onto the realm's global object, which
   * then becomes a second context (the default).
   */
  | "copy"
  /** Runs the bundle in a context made from the listed globals alone. */
  | "own";

/** Everything a test may vary about a realm. */
export interface RealmOptions {
  /** Startup environment fields that differ from {@link startupEnvironment}. */
  readonly environment?: Partial<EnvironmentSnapshot>;
  /** The protocol version the startup declares. */
  readonly version?: number;
  /** The roots the startup declares. */
  readonly roots?: number[];
  /** The font families the startup declares, sorted and unique; none by default. */
  readonly fonts?: string[];
  /**
   * Serves `getEnvironment` and `listenEnvironment` (host interface 3).
   * `getEnvironment` returns the snapshot last delivered, the startup one before.
   */
  readonly environmentService?: boolean;
  /**
   * Extra or replacing host functions (alert, clipboard, a throwing `caught`, a
   * checking `commit`, …), merged over the base host. Called once, before the bundle
   * runs, with the realm's records so a replacement can append to them.
   */
  readonly services?: (records: RealmRecords) => Partial<ServiceHost>;
  /** Where `caught` values go. */
  readonly caught?: CaughtMode;
  /** `performance.now`; 0 when absent. */
  readonly now?: () => number;
  /**
   * Holds `setTimeout`/`setInterval` callbacks with a positive delay in `timers`
   * until `fire`, instead of queueing them with every other task.
   */
  readonly delayedTimers?: boolean;
  /** Extra or replacing globals, such as a fixed `Date`. */
  readonly globals?: Record<string, unknown>;
  /** How the global object is built. */
  readonly intrinsics?: IntrinsicsMode;
  /** Copied globals left out of the realm, such as `Intl`. Only with "copy". */
  readonly omitGlobals?: readonly string[];
  /**
   * Records in `missing` every string-keyed global the bundle reads that the realm
   * lacks. Only with "copy".
   */
  readonly trackMissing?: boolean;
  /** Drains the queue once after the bundle's top level ran. */
  readonly settle?: boolean;
}

/** A delayed timer the realm holds until `fire`. */
export interface DelayedTimer {
  readonly callback: () => void;
  readonly delay: number;
}

/** An uncaught React error as native would report it. */
export interface UncaughtReport {
  readonly name: string;
  readonly message: string;
  readonly stack: string;
}

/** What a realm records; `services` may append to it. */
export interface RealmRecords {
  /**
   * Every committed batch, schema-checked and JSON-cloned at commit, unless
   * `services` replaces `commit`.
   */
  readonly batches: Batch[];
  /**
   * What a developer is told: `console.error` arguments, an uncaught React error's report as
   * `["Dekto React error", report]`, and `[value]` per `caught` value in "errors" mode.
   */
  readonly errors: unknown[][];
  /** `console.warn` arguments. */
  readonly warnings: unknown[][];
  /** Values the host's `caught` received, in "caught" mode. */
  readonly caught: unknown[];
  /**
   * Uncaught React errors a development bundle rethrew as tasks. Like the native loop,
   * `drain` goes on after one; anything else a task throws is thrown by `drain`.
   */
  readonly uncaught: UncaughtReport[];
  /**
   * Values a production bundle threw again from a task after it handed them to `caught`:
   * its uncaught React errors, as they are. Like the native loop, `drain` goes on after one.
   */
  readonly rethrown: unknown[];
  /** Globals the bundle read but the realm lacks, with `trackMissing`. */
  readonly missing: Set<string>;
  /** Delayed timers waiting for `fire`, with `delayedTimers`. */
  readonly timers: Map<number, DelayedTimer>;
  /** The realm's global object: the bundle's `globalThis.api` is `globals.api`. */
  readonly globals: Record<string, unknown>;
  /** Runs queued tasks until none is left; throws when they never settle. */
  drain(): void;
}

/** A running bundle and its fake host. */
export interface Realm extends RealmRecords {
  /** The host the bundle sees as `__dekto`. */
  readonly host: ServiceHost;
  /** Delivers `event` to the bundle's receivers without draining. */
  deliver(event: Event): void;
  /** Delivers `event`, then drains. */
  event(event: Event): void;
  /** Delivers a fatal session error without draining. */
  fatal(error: Fatal): void;
  /** Whether the bundle registered its event receivers through `listen`. */
  receivesEvents(): boolean;
  /** Whether the bundle registered an environment listener. */
  listensToEnvironment(): boolean;
  /** Makes `snapshot` current, delivers it to the environment listener, drains. */
  deliverEnvironment(snapshot: EnvironmentSnapshot): void;
  /** Delivers the current snapshot with `change` and the next revision. */
  publish(change?: Partial<EnvironmentSnapshot>): void;
  /** Runs every delayed timer once, as if its deadline passed, then drains. */
  fire(): void;
}

/** Copies a fresh context's own globals; `omit` names globals left out. */
function freshIntrinsics(omit: readonly string[]): Record<string, unknown> {
  const intrinsics: Record<string, unknown> = runInNewContext(
    "Object.fromEntries(Object.getOwnPropertyNames(globalThis).map(key => [key, globalThis[key]]))",
  );
  for (const key of omit) delete intrinsics[key];
  return intrinsics;
}

/** Whether `error` is what a development bundle rethrows for an uncaught React error. */
export function isUncaughtReport(error: unknown): error is UncaughtReport {
  return (
    typeof error === "object" &&
    error !== null &&
    "stack" in error &&
    typeof error.stack === "string" &&
    error.stack.includes("\ncomponent stack:")
  );
}

/**
 * The batches core would refuse with batch-level `list_rows`, which the batch schema
 * cannot express, as `batch <index>: invalid list rows at <id>`. Mirrors
 * `Tree::rows_mismatch` (crates/dekto-core/src/tree/lists.rs), with the row space a
 * windowed or selectable list owns from `sync_rows_mode` and the touched sets
 * `attach`/`detach` (tree/links.rs) and `apply_rows` fill: at batch end, a list with a
 * row space whose rows or children changed fails when its mounted runs do not sum to
 * its direct children, or when it is non-windowed and selectable, its children changed
 * while it was, and the batch carried no `list_rows` for it.
 */
export function listRowsRejections(batches: readonly Batch[]): string[] {
  const rejections: string[] = [];
  const children = new Map<number, Set<number>>();
  const parents = new Map<number, number>();
  const configs = new Map<number, { windowed: boolean; selectable: boolean }>();
  // A list's row space: the sum of its mounted runs.
  const mounted = new Map<number, number>();
  const selectableFixed = (id: number) => {
    const config = configs.get(id);
    return config !== undefined && !config.windowed && config.selectable;
  };
  for (const [index, { ops }] of batches.entries()) {
    const touched = new Set<number>();
    const childrenChanged = new Set<number>();
    const requested = new Set<number>();
    const childEdit = (parent: number) => {
      if (selectableFixed(parent)) childrenChanged.add(parent);
      if (mounted.has(parent)) touched.add(parent);
    };
    const declare = (id: number, list: ListConfig | undefined) => {
      if (list) {
        const config = {
          windowed: list.windowed === true,
          selectable: list.selection !== undefined,
        };
        configs.set(id, config);
        if (config.windowed || config.selectable) {
          touched.add(id);
          if (!mounted.has(id)) mounted.set(id, 0);
          return;
        }
      } else configs.delete(id);
      if (mounted.delete(id)) touched.add(id);
    };
    for (const op of ops)
      if (op.op === "create" && "view" in op.kind)
        declare(op.id, op.kind.view.list);
      else if (op.op === "patch" && op.props.list !== undefined) {
        if (op.props.list !== "keep")
          declare(
            op.id,
            op.props.list === "reset" ? undefined : op.props.list.set,
          );
      } else if (op.op === "append" || op.op === "insert") {
        parents.set(op.child, op.parent);
        const siblings = children.get(op.parent) ?? new Set<number>();
        children.set(op.parent, siblings.add(op.child));
        childEdit(op.parent);
      } else if (op.op === "remove") {
        parents.delete(op.child);
        children.get(op.parent)?.delete(op.child);
        childEdit(op.parent);
      } else if (op.op === "list_rows") {
        requested.add(op.id);
        touched.add(op.id);
        mounted.set(
          op.id,
          op.mounted.reduce((sum, run) => sum + run.count, 0),
        );
      } else if (op.op === "destroy") {
        // Retires the detached subtree, with each descendant's row space.
        const retired = [op.id];
        // Iterates the descendants it appends too.
        for (const id of retired) {
          retired.push(...(children.get(id) ?? []));
          children.delete(id);
          parents.delete(id);
          configs.delete(id);
          mounted.delete(id);
          touched.delete(id);
        }
      }
    const failed = [...touched].filter(
      (id) =>
        mounted.has(id) &&
        ((selectableFixed(id) &&
          !requested.has(id) &&
          childrenChanged.has(id)) ||
          mounted.get(id) !== (children.get(id)?.size ?? 0)),
    );
    if (failed.length > 0)
      rejections.push(
        `batch ${index}: invalid list rows at ${Math.min(...failed)}`,
      );
  }
  return rejections;
}

/**
 * The batches core would refuse with batch-level `list_metadata`, which the batch
 * schema cannot express, as `batch <index>: invalid list metadata at <id>`. Mirrors
 * `Tree::metadata_mismatch` (crates/dekto-core/src/tree/lists.rs) and the touched set
 * it reads: a create that declares metadata (tree/lifecycle.rs), a list patch other
 * than keep (tree/props.rs), a child attached to or detached from a list that has
 * metadata (tree/links.rs `link`/`unlink`), and `apply_rows`. At batch end, a touched
 * live list fails when its last metadata index is not below its rows: the logical
 * count of a windowed list, from its row space (`sync_rows_mode`: zero when the space
 * starts, kept while the list stays windowed or selectable), else its direct children.
 */
export function listMetadataRejections(batches: readonly Batch[]): string[] {
  const rejections: string[] = [];
  const children = new Map<number, Set<number>>();
  const lists = new Map<number, ListConfig>();
  // A list's row space: its logical count.
  const logical = new Map<number, number>();
  for (const [index, { ops }] of batches.entries()) {
    const touched = new Set<number>();
    const declare = (id: number, list: ListConfig | undefined) => {
      if (list) lists.set(id, list);
      else lists.delete(id);
      if (list?.windowed || list?.selection) {
        if (!logical.has(id)) logical.set(id, 0);
      } else logical.delete(id);
    };
    const childEdit = (parent: number) => {
      if (lists.get(parent)?.row_metadata?.length) touched.add(parent);
    };
    for (const op of ops)
      if (op.op === "create" && "view" in op.kind) {
        declare(op.id, op.kind.view.list);
        if (op.kind.view.list?.row_metadata?.length) touched.add(op.id);
      } else if (op.op === "patch" && op.props.list !== undefined) {
        if (op.props.list !== "keep") {
          declare(
            op.id,
            op.props.list === "reset" ? undefined : op.props.list.set,
          );
          touched.add(op.id);
        }
      } else if (op.op === "append" || op.op === "insert") {
        const siblings = children.get(op.parent) ?? new Set<number>();
        children.set(op.parent, siblings.add(op.child));
        childEdit(op.parent);
      } else if (op.op === "remove") {
        children.get(op.parent)?.delete(op.child);
        childEdit(op.parent);
      } else if (op.op === "list_rows") {
        logical.set(op.id, op.count);
        touched.add(op.id);
      } else if (op.op === "destroy") {
        // Retires the detached subtree, with each descendant's list.
        const retired = [op.id];
        // Iterates the descendants it appends too.
        for (const id of retired) {
          retired.push(...(children.get(id) ?? []));
          children.delete(id);
          lists.delete(id);
          logical.delete(id);
          touched.delete(id);
        }
      }
    const failed = [...touched].filter((id) => {
      const list = lists.get(id);
      const last = list?.row_metadata?.at(-1);
      if (!list || !last) return false;
      const count = list.windowed
        ? (logical.get(id) ?? 0)
        : (children.get(id)?.size ?? 0);
      return last.index >= count;
    });
    if (failed.length > 0)
      rejections.push(
        `batch ${index}: invalid list metadata at ${Math.min(...failed)}`,
      );
  }
  return rejections;
}

/** Runs `code` in a new realm with a fake host. */
export function createRealm(code: string, options: RealmOptions = {}): Realm {
  const batches: Batch[] = [];
  const errors: unknown[][] = [];
  const warnings: unknown[][] = [];
  const caught: unknown[] = [];
  const uncaught: UncaughtReport[] = [];
  const rethrown: unknown[] = [];
  /** Every value the host's `caught` received, whatever `options.caught` says. */
  const reported = new Set<unknown>();
  const missing = new Set<string>();
  const tasks = new Map<number, () => void>();
  const timers = new Map<number, DelayedTimer>();
  let timer = 0;
  let receivers: Parameters<ServiceHost["listen"]>[0] | undefined;
  let environmentListener:
    | ((snapshot: EnvironmentSnapshot) => void)
    | undefined;
  const startup = {
    environment: startupEnvironment(options.environment),
    version: options.version ?? PROTOCOL_VERSION,
    roots: options.roots ?? [0],
    fonts: options.fonts ?? [],
  };
  let current = startup.environment;

  function drain() {
    for (let count = 0; tasks.size; count++) {
      if (count > 1000) throw new Error("Task queue failed to settle");
      const entry = tasks.entries().next().value;
      if (!entry) throw new Error("Missing task");
      tasks.delete(entry[0]);
      try {
        entry[1]();
      } catch (error) {
        // First: a rethrown value's own getters may throw.
        if (reported.has(error)) {
          rethrown.push(error);
          continue;
        }
        if (!isUncaughtReport(error)) throw error;
        uncaught.push(error);
        errors.push(["Dekto React error", error]);
      }
    }
  }

  function deliverEnvironment(snapshot: EnvironmentSnapshot) {
    current = snapshot;
    environmentListener?.(snapshot);
    drain();
  }

  const globals: Record<string, unknown> =
    options.intrinsics === "own"
      ? {}
      : freshIntrinsics(options.omitGlobals ?? []);
  const records: RealmRecords = {
    batches,
    errors,
    warnings,
    caught,
    uncaught,
    rethrown,
    missing,
    timers,
    globals,
    drain,
  };

  const base: Partial<ServiceHost> = {
    startup,
    acknowledge() {},
    caught(value) {
      reported.add(value);
      if (options.caught === "errors") errors.push([value]);
      else caught.push(value);
    },
    commit(batch) {
      batchSchema.parse(batch);
      batches.push(JSON.parse(JSON.stringify(batch)));
    },
    listen(handlers) {
      receivers = handlers;
    },
    ...(options.environmentService
      ? {
          getEnvironment: () => current,
          listenEnvironment(listener: (snapshot: EnvironmentSnapshot) => void) {
            environmentListener = listener;
          },
        }
      : {}),
  };
  // A partial host on purpose: the bundle must see only the services a test opts into.
  const host = {
    ...base,
    ...options.services?.(records),
  } as ServiceHost;

  const schedule = (callback: () => void, delay?: number) => {
    timer++;
    if (options.delayedTimers && delay !== undefined && delay > 0)
      timers.set(timer, { callback, delay });
    else tasks.set(timer, callback);
    return timer;
  };
  const cancel = (id: number) => {
    tasks.delete(id);
    timers.delete(id);
  };
  Object.assign(globals, {
    __dekto: host,
    console: {
      log() {},
      info() {},
      warn(...args: unknown[]) {
        warnings.push(args);
      },
      debug() {},
      error(...args: unknown[]) {
        errors.push(args);
      },
    },
    performance: { now: options.now ?? (() => 0) },
    setTimeout: schedule,
    clearTimeout: cancel,
    setInterval: schedule,
    clearInterval: cancel,
    setImmediate: schedule,
    clearImmediate: cancel,
    queueMicrotask: schedule,
    ...options.globals,
  });

  if (options.intrinsics === "own") runInNewContext(code, globals);
  else {
    const target = options.trackMissing
      ? new Proxy(globals, {
          get(object, key, receiver) {
            if (typeof key === "string" && !(key in object)) missing.add(key);
            return Reflect.get(object, key, receiver);
          },
        })
      : globals;
    globals.globalThis = target;
    runInContext(code, createContext(target));
  }
  if (options.settle) drain();
  return {
    ...records,
    host,
    deliver(event) {
      receivers?.event(event);
    },
    event(event) {
      receivers?.event(event);
      drain();
    },
    fatal(error) {
      receivers?.fatal(error);
    },
    receivesEvents: () => receivers !== undefined,
    listensToEnvironment: () => environmentListener !== undefined,
    deliverEnvironment,
    publish(change = {}) {
      deliverEnvironment({
        ...current,
        ...change,
        revision: current.revision + 1,
      });
    },
    fire() {
      const due = [...timers.values()];
      timers.clear();
      for (const entry of due) entry.callback();
      drain();
    },
  };
}
