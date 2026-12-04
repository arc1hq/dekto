(startup, session, output, now, microtask, timers, initialUpdates) => {
  const { acknowledge, commit, caught, alert, clipboard, linking } = session;
  const nativeSchedule = timers.schedule,
    nativeClear = timers.clear;
  const define = Object.defineProperty,
    freeze = Object.freeze;
  const keys = Object.keys,
    isArray = Array.isArray;
  const apply = Reflect.apply,
    stringify = String;
  const ErrorType = Error,
    TypeErrorType = TypeError;
  const wellFormed = Function.prototype.call.bind(
    String.prototype.toWellFormed,
  );
  const map = Function.prototype.call.bind(Array.prototype.map);
  const join = Function.prototype.call.bind(Array.prototype.join);
  const slice = Function.prototype.call.bind(Array.prototype.slice);
  const includes = Function.prototype.call.bind(Array.prototype.includes);
  const freezeLocale = (locale) => {
    freeze(locale.digits);
    freeze(locale.months);
    freeze(locale.months_standalone);
    freeze(locale.months_standalone_abbreviated);
    freeze(locale.weekdays);
    freeze(locale.weekdays_very_short);
    freeze(locale.weekdays_standalone_short);
    freeze(locale);
  };
  let eventHandler, fatalHandler, environmentHandler, updatesHandler;
  let environment = startup.environment;
  const inspect = (value, depth = 0, seen = []) => {
    try {
      if (typeof value === "string") return value;
      if (value === null || typeof value !== "object") return stringify(value);
      if (includes(seen, value)) return "[Circular]";
      if (depth >= 3) return isArray(value) ? "[Array]" : "[Object]";
      if (value instanceof ErrorType) {
        const heading = stringify(value);
        const stack = value.stack;
        return stack ? `${heading}\n${stack}` : heading;
      }
      const next = slice(seen);
      next[next.length] = value;
      const names = slice(keys(value), 0, 32);
      const values = map(names, (key) =>
        isArray(value)
          ? inspect(value[key], depth + 1, next)
          : `${key}: ${inspect(value[key], depth + 1, next)}`,
      );
      return (
        (isArray(value) ? "[" : "{") +
        join(values, ", ") +
        (isArray(value) ? "]" : "}")
      );
    } catch (_) {
      return "[Uninspectable]";
    }
  };
  const console = {};
  for (const level of ["log", "info", "warn", "error", "debug"]) {
    console[level] = (...args) => {
      try {
        // Engine errors must remain reportable when JS cannot allocate inspector arrays.
        if (args.length === 1 && args[0] instanceof ErrorType) {
          output(level, args[0], undefined, wellFormed);
          return;
        }
        output(
          level,
          wellFormed(
            join(
              map(args, (value) => inspect(value)),
              " ",
            ),
          ),
        );
      } catch (_) {
        try {
          output(level, "[Uninspectable]", args, wellFormed);
        } catch (_) {}
      }
    };
  }
  const schedule = (kind, callback, delay, args) => {
    if (typeof callback !== "function")
      throw new TypeErrorType("callback must be a function");
    const milliseconds = +delay || 0;
    return nativeSchedule(
      kind,
      () => apply(callback, undefined, args),
      milliseconds,
    );
  };
  const clear = (id) => nativeClear(+id);
  const globals = {
    console,
    setTimeout: (fn, delay = 0, ...args) => schedule(1, fn, delay, args),
    setInterval: (fn, delay = 0, ...args) => schedule(2, fn, delay, args),
    clearTimeout: clear,
    clearInterval: clear,
    setImmediate: (fn, ...args) => schedule(0, fn, 0, args),
    clearImmediate: clear,
    queueMicrotask: microtask,
    performance: { now },
  };
  for (const key of keys(globals))
    define(globalThis, key, {
      value: globals[key],
      writable: true,
      configurable: true,
    });
  freeze(startup.environment.window);
  freezeLocale(startup.environment.locale);
  freeze(startup.environment);
  freeze(startup.roots);
  freeze(startup);
  const freezeUpdates = (status) => {
    freeze(status.running);
    return freeze(status);
  };
  let updates = freezeUpdates(initialUpdates);
  // Declared below the timer code, which keeps its line numbers in pinned engine stacks.
  let modulesHandler;
  const modules = session.modules;
  for (let index = 0; index < modules.length; index++) {
    freeze(modules[index].functions);
    freeze(modules[index]);
  }
  freeze(modules);
  const host = {};
  for (const [key, value] of Object.entries({
    startup,
    acknowledge,
    commit,
    caught,
    alert,
    clipboard,
    linking,
    getEnvironment: () => environment,
    listenEnvironment(listener) {
      if (typeof listener !== "function")
        throw new TypeErrorType("listenEnvironment requires a function");
      environmentHandler = listener;
    },
    getUpdates: () => updates,
    listenUpdates(listener) {
      if (typeof listener !== "function")
        throw new TypeErrorType("listenUpdates requires a function");
      updatesHandler = listener;
    },
    applyUpdate: session.applyUpdate,
    setColorScheme: session.setColorScheme,
    storage: session.storage,
    modules,
    module: session.module,
    listenModules(listener) {
      if (typeof listener !== "function")
        throw new TypeErrorType("listenModules requires a function");
      modulesHandler = listener;
    },
    listen(handlers) {
      const event = handlers.event,
        fatal = handlers.fatal;
      if (typeof event !== "function" || typeof fatal !== "function")
        throw new TypeErrorType("listen requires event and fatal functions");
      eventHandler = event;
      fatalHandler = fatal;
    },
  }))
    define(host, key, { value, enumerable: true });
  define(globalThis, "__dekto", { value: host });
  return {
    native(kind, data) {
      if (kind === "environment") {
        if (data.revision <= environment.revision) return;
        freeze(data.window);
        freezeLocale(data.locale);
        environment = freeze(data);
        if (environmentHandler)
          apply(environmentHandler, undefined, [environment]);
        return;
      }
      if (kind === "updates") {
        updates = freezeUpdates(data);
        if (updatesHandler) apply(updatesHandler, undefined, [updates]);
        return;
      }
      if (kind === "module") {
        if (modulesHandler) apply(modulesHandler, undefined, [data]);
        return;
      }
      const handler = kind === "event" ? eventHandler : fatalHandler;
      if (handler) apply(handler, undefined, [data]);
    },
  };
};
