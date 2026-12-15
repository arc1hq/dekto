(streams, transforms) => {
  // Globals whose file loads when a bundle first reads one of them. Each argument is
  // native's loader of one file (load.rs), which compiles it and returns its function;
  // the loaders stay in this closure. A file loads after the bundle has run, so it may
  // use nothing but syntax and these built-ins, captured here before the bundle runs: a
  // bundle that patches a prototype or replaces a global cannot change how it works.
  const define = Object.defineProperty,
    attempt = Reflect.defineProperty,
    descriptor = Object.getOwnPropertyDescriptor,
    global = globalThis;
  const getter = (type, key) => descriptor(type.prototype, key).get;
  const builtins = {
    __proto__: null,
    define,
    attempt,
    setPrototype: Object.setPrototypeOf,
    apply: Reflect.apply,
    microtask: queueMicrotask,
    PromiseType: Promise,
    TypeErrorType: TypeError,
    RangeErrorType: RangeError,
    asyncIterator: Symbol.asyncIterator,
    iterator: Symbol.iterator,
    tag: Symbol.toStringTag,
    asyncIteratorPrototype: Object.getPrototypeOf(
      Object.getPrototypeOf(async function* () {}).prototype,
    ),
    concatString: String.prototype.concat,
    sliceString: String.prototype.slice,
    AbortControllerType: AbortController,
    abort: AbortController.prototype.abort,
    signalOf: getter(AbortController, "signal"),
    abortedOf: getter(AbortSignal, "aborted"),
    reasonOf: getter(AbortSignal, "reason"),
    anySignal: AbortSignal.any,
    addListener: EventTarget.prototype.addEventListener,
    removeListener: EventTarget.prototype.removeEventListener,
    TextEncoderType: TextEncoder,
    encode: TextEncoder.prototype.encode,
    TextDecoderType: TextDecoder,
    decode: TextDecoder.prototype.decode,
  };

  // Runs a file when it is first needed and keeps what it returns: `globals`, by name, and
  // `internals`, which the file that `needs` this one builds on and no bundle can reach. A
  // run that throws keeps nothing, so the next one tries again.
  const once = (load, needs) => {
    let file;
    return () => (file ??= load()(builtins, needs?.().internals));
  };

  // Makes each of `names` an accessor that the first read of any of them replaces, all at
  // once, by what the file defines. Assigning or redefining one replaces it like any other
  // global and loads nothing; a load leaves alone what the bundle replaced or deleted. A
  // load that throws changes nothing, so the next read tries again.
  const lazily = (open, names) => {
    const getters = { __proto__: null };
    let replaced = false;
    const read = (name) => {
      const types = open().globals;
      if (!replaced) {
        replaced = true;
        for (let index = 0; index < names.length; index++) {
          const key = names[index];
          // `attempt`, because a frozen global object keeps its accessors.
          if (descriptor(global, key)?.get === getters[key])
            attempt(global, key, {
              __proto__: null,
              value: types[key],
              writable: true,
              enumerable: false,
              configurable: true,
            });
        }
      }
      return types[name];
    };
    for (let index = 0; index < names.length; index++) {
      const name = names[index];
      const { get, set } = {
        get: () => read(name),
        // `this` is another object when one that inherits from the global is assigned to;
        // the property is then created there, as it would be past a plain global.
        set(value) {
          define(this, name, {
            __proto__: null,
            value,
            writable: true,
            enumerable: this !== global,
            configurable: true,
          });
        },
      };
      getters[name] = get;
      define(global, name, { get, set, configurable: true });
    }
  };

  const readable = once(streams);
  lazily(readable, [
    "ReadableStream",
    "ReadableStreamDefaultReader",
    "ReadableStreamDefaultController",
  ]);
  lazily(once(transforms, readable), [
    "WritableStream",
    "WritableStreamDefaultWriter",
    "WritableStreamDefaultController",
    "TransformStream",
    "TransformStreamDefaultController",
    "TextEncoderStream",
    "TextDecoderStream",
    "CountQueuingStrategy",
    "ByteLengthQueuingStrategy",
  ]);
};
