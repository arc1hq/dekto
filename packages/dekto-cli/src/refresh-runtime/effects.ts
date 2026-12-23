// What a module starts while it runs and this registry can stop again: timers, and
// listeners of Dekto's own facades. Without it, a module that runs a second time would
// have its interval and its listener twice (docs/decisions/HOT-1.md).
//
// The facades are changed from outside, in the running engine, because a line in each of
// them would be in production bundles too.

/** What stops each thing one run of a module started, but for listeners the app removed itself. */
export type Effects = Set<() => unknown>;

/** The method of each facade of `@dekto/core` that adds a listener. */
export const SUBSCRIBE_METHODS = {
  Appearance: "addChangeListener",
  Dimensions: "addEventListener",
  Notifications: "addResponseListener",
  Updates: "addChangeListener",
} as const;

/** The one of every module that `NativeModules.get` returns. */
export const NATIVE_SUBSCRIBE_METHOD = "addListener";

type Callable = (...args: unknown[]) => unknown;

/**
 * Follows the engine's timers from now on, and the listeners of the `@dekto/core` whose exports
 * the returned function is given, as often as it likes. `running` gives the effects of the
 * module whose top level is running. While it gives none, nothing is recorded: what an
 * effect, an event handler, a promise or a timer starts is the app's to stop.
 *
 * `setImmediate` is not followed. It runs once, before there can be a next save, and React's
 * scheduler waits for one it asked for.
 */
export function trackEffects(
  running: () => Effects | undefined,
): (dekto: unknown) => void {
  // Here already and not with the facades: a module can start a timer before anything
  // requires `@dekto/core`. React then has the followed ones, but calls none within `render`.
  const timers = [
    ["setTimeout", globalThis.clearTimeout],
    ["setInterval", globalThis.clearInterval],
  ] as const;
  for (const [name, clear] of timers)
    replace(globalThis, name, (start) =>
      // The engine never gives an ID twice, so one that is over can be cleared.
      after(start, (id) => {
        running()?.add(() => Reflect.apply(clear, undefined, [id]));
        return id;
      }),
    );

  /** Dekto's remover for the app, which makes the registry forget the listener. */
  const followed = (effects: Effects, remove: Callable): Callable => {
    effects.add(remove);
    return after(remove, (result) => {
      effects.delete(remove);
      return result;
    });
  };
  const changed = new WeakSet<object>();
  const follow = (owner: unknown, method: string) => {
    if (typeof owner !== "object" || owner === null || changed.has(owner))
      return;
    changed.add(owner);
    replace(owner, method, (subscribe) =>
      after(subscribe, (subscription) => {
        const effects = running();
        if (effects === undefined) return subscription;
        // A native module returns the remover, a facade an object that has it.
        if (isCallable(subscription)) return followed(effects, subscription);
        replace(subscription, "remove", (remove) => followed(effects, remove));
        return subscription;
      }),
    );
  };
  return (dekto) => {
    for (const [facade, method] of Object.entries(SUBSCRIBE_METHODS))
      follow(memberOf(dekto, facade), method);
    const nativeModules = memberOf(dekto, "NativeModules");
    if (typeof nativeModules !== "object" || nativeModules === null) return;
    if (changed.has(nativeModules)) return;
    changed.add(nativeModules);
    replace(nativeModules, "get", (get) =>
      after(get, (module) => {
        follow(module, NATIVE_SUBSCRIBE_METHOD);
        return module;
      }),
    );
  };
}

/**
 * `original`, with `change` applied to what it returns. A proxy, so that nothing else tells
 * them apart: `this`, `length`, `name`, what it throws, and that `new` is refused.
 */
function after(
  original: Callable,
  change: (result: unknown) => unknown,
): Callable {
  return new Proxy(original, {
    apply: (target, self, args) => change(Reflect.apply(target, self, args)),
  });
}

/**
 * Replaces a method of `object`. Does nothing if there is none or if it cannot be replaced:
 * the app may have a `@dekto/core` of another version than this command, and runs without this too.
 */
function replace(
  object: unknown,
  name: string,
  by: (original: Callable) => Callable,
): void {
  const original = memberOf(object, name);
  if (typeof object === "object" && object !== null && isCallable(original))
    Reflect.set(object, name, by(original));
}

function memberOf(object: unknown, name: string): unknown {
  return typeof object === "object" && object !== null
    ? Reflect.get(object, name)
    : undefined;
}

function isCallable(value: unknown): value is Callable {
  return typeof value === "function";
}
