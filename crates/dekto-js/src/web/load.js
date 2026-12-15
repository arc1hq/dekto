(streams, transforms, bodies, connect, random, randomBytes) => {
  // Globals whose file loads when a bundle first reads one of them. `streams`, `transforms`,
  // `bodies` and `random` are native's loaders of one file each (load.rs), which compile it
  // and return its function; `connect` is body.js's and takes the way to what a response
  // needs of the streams; `randomBytes` is the native helper of random.js (random.rs). They
  // all stay in this closure. A file loads after the bundle has run, so it may use nothing
  // but syntax and these built-ins, captured here before the bundle runs: a bundle that
  // patches a prototype or replaces a global cannot change how it works.
  const define = Object.defineProperty,
    attempt = Reflect.defineProperty,
    descriptor = Object.getOwnPropertyDescriptor,
    global = globalThis;
  const getter = (type, key) => descriptor(type.prototype, key).get;
  const TypedArray = Object.getPrototypeOf(Uint8Array);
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
    DOMExceptionType: DOMException,
    Uint8ArrayType: Uint8Array,
    arrayTypeOf: getter(TypedArray, Symbol.toStringTag),
    bufferOf: getter(TypedArray, "buffer"),
    offsetOf: getter(TypedArray, "byteOffset"),
    bytesOf: getter(TypedArray, "byteLength"),
    setBytes: TypedArray.prototype.set,
  };

  // Runs a file when it is first needed and keeps what it returns: `globals`, by name, and
  // `internals`, which another file may build on and no bundle can reach. `given` returns
  // what this file needs besides the built-ins. A run that throws keeps nothing, so the
  // next one tries again.
  const once = (load, given) => {
    let file;
    return () => (file ??= load()(builtins, given?.()));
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

  // Until then no stream exists, so nothing needs to load to tell that a value is none.
  let streamsLoaded = false;
  const readable = once(() => {
    const run = streams();
    streamsLoaded = true;
    return run;
  });
  lazily(readable, [
    "ReadableStream",
    "ReadableStreamDefaultReader",
    "ReadableStreamDefaultController",
  ]);
  const readableInternals = () => readable().internals;
  lazily(once(transforms, readableInternals), [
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
  const bodyStreams = once(bodies, readableInternals);
  connect(
    () => bodyStreams().internals,
    () => streamsLoaded,
  );
  lazily(
    once(random, () => randomBytes),
    ["crypto", "Crypto"],
  );
};
