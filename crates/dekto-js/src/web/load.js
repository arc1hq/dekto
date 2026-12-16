(loaders, web, randomBytes, sockets) => {
  // Globals whose file loads when a bundle first reads one of them. `loaders` are native's, of
  // one file each (load.rs), which compile it and return its function; `web` is what web.js
  // returns: body.js's `connect`, which takes the way to what a body needs of the streams,
  // blobs and forms, and what socket.js shares with it; `randomBytes` is the native helper of
  // random.js (random.rs), and `sockets` are the native functions of socket.js
  // (session/socket_calls.rs). They all stay in this closure. A file loads
  // after the bundle has run, so it may use nothing but syntax and these built-ins, captured
  // here before the bundle runs: a bundle that patches a prototype or replaces a global cannot
  // change how it works.
  const {
    streams,
    transforms,
    bodies,
    random,
    clone,
    blob,
    multipart,
    socket,
  } = loaders;
  const { connect, trust, headerList } = web;
  const define = Object.defineProperty,
    attempt = Reflect.defineProperty,
    descriptor = Object.getOwnPropertyDescriptor,
    { hasOwn } = Object,
    global = globalThis;
  const getter = (type, key) => descriptor(type.prototype, key).get;
  const TypedArray = Object.getPrototypeOf(Uint8Array);
  const arrayTypes = { __proto__: null };
  for (const type of [
    Int8Array,
    Uint8Array,
    Uint8ClampedArray,
    Int16Array,
    Uint16Array,
    Int32Array,
    Uint32Array,
    BigInt64Array,
    BigUint64Array,
    Float16Array,
    Float32Array,
    Float64Array,
  ])
    arrayTypes[type.name] = type;
  const limit = descriptor(Error, "stackTraceLimit"),
    prepare = descriptor(Error, "prepareStackTrace");
  const builtins = {
    __proto__: null,
    define,
    attempt,
    setPrototype: Object.setPrototypeOf,
    apply: Reflect.apply,
    microtask: queueMicrotask,
    later: setTimeout,
    freeze: Object.freeze,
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
    findText: String.prototype.indexOf,
    lowerCase: String.prototype.toLowerCase,
    wellFormed: String.prototype.toWellFormed,
    now: Date.now,
    min: Math.min,
    max: Math.max,
    AbortControllerType: AbortController,
    abort: AbortController.prototype.abort,
    signalOf: getter(AbortController, "signal"),
    abortedOf: getter(AbortSignal, "aborted"),
    reasonOf: getter(AbortSignal, "reason"),
    anySignal: AbortSignal.any,
    EventType: Event,
    EventTargetType: EventTarget,
    addListener: EventTarget.prototype.addEventListener,
    removeListener: EventTarget.prototype.removeEventListener,
    dispatchEvent: EventTarget.prototype.dispatchEvent,
    URLType: URL,
    parseUrl: URL.parse,
    hrefOf: getter(URL, "href"),
    protocolOf: getter(URL, "protocol"),
    originOf: getter(URL, "origin"),
    HeadersType: Headers,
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
    // The rest are for clone.js, which tells the type of an object by its own built-ins, and
    // some of them for blob.js too.
    prototypeOf: Object.getPrototypeOf,
    descriptor,
    hasOwn,
    ownNames: Object.keys,
    isPrototype: Object.prototype.isPrototypeOf,
    ObjectType: Object,
    isArray: Array.isArray,
    iteratorPrototype: Object.getPrototypeOf(
      Object.getPrototypeOf([][Symbol.iterator]()),
    ),
    valueOfBoolean: Boolean.prototype.valueOf,
    valueOfNumber: Number.prototype.valueOf,
    valueOfString: String.prototype.valueOf,
    valueOfBigInt: BigInt.prototype.valueOf,
    valueOfSymbol: Symbol.prototype.valueOf,
    DateType: Date,
    valueOfDate: Date.prototype.valueOf,
    RegExpType: RegExp,
    patternOf: getter(RegExp, "source"),
    regExpFlags: {
      __proto__: null,
      d: getter(RegExp, "hasIndices"),
      g: getter(RegExp, "global"),
      i: getter(RegExp, "ignoreCase"),
      m: getter(RegExp, "multiline"),
      s: getter(RegExp, "dotAll"),
      u: getter(RegExp, "unicode"),
      v: getter(RegExp, "unicodeSets"),
      y: getter(RegExp, "sticky"),
    },
    MapType: Map,
    sizeOfMap: getter(Map, "size"),
    getEntry: Map.prototype.get,
    setEntry: Map.prototype.set,
    eachEntry: Map.prototype.forEach,
    SetType: Set,
    sizeOfSet: getter(Set, "size"),
    addValue: Set.prototype.add,
    eachValue: Set.prototype.forEach,
    ErrorType: Error,
    errorTypes: {
      __proto__: null,
      EvalError,
      RangeError,
      ReferenceError,
      SyntaxError,
      TypeError,
      URIError,
    },
    isError: Error.isError,
    stackOf: getter(Error, "stack"),
    getLimit: limit.get,
    setLimit: limit.set,
    getPrepare: prepare.get,
    setPrepare: prepare.set,
    exceptionName: getter(DOMException, "name"),
    exceptionMessage: getter(DOMException, "message"),
    ArrayBufferType: ArrayBuffer,
    lengthOfBuffer: getter(ArrayBuffer, "byteLength"),
    maxLengthOfBuffer: getter(ArrayBuffer, "maxByteLength"),
    isResizable: getter(ArrayBuffer, "resizable"),
    isDetached: getter(ArrayBuffer, "detached"),
    isImmutable: getter(ArrayBuffer, "immutable"),
    transferBuffer: ArrayBuffer.prototype.transfer,
    lengthOfShared: getter(SharedArrayBuffer, "byteLength"),
    isView: ArrayBuffer.isView,
    arrayTypes,
    countOf: getter(TypedArray, "length"),
    arrayKeys: TypedArray.prototype.keys,
    DataViewType: DataView,
    bufferOfView: getter(DataView, "buffer"),
    offsetOfView: getter(DataView, "byteOffset"),
    bytesOfView: getter(DataView, "byteLength"),
    isRawJson: JSON.isRawJSON,
    // Each throws a TypeError for an object of another type and changes none of its own.
    slotTests: [
      WeakMap.prototype.has,
      WeakSet.prototype.has,
      WeakRef.prototype.deref,
      FinalizationRegistry.prototype.unregister,
      getter(DisposableStack, "disposed"),
      getter(AsyncDisposableStack, "disposed"),
    ],
    // The same for the classes of web.js.
    hostTests: [
      getter(Event, "type"),
      EventTarget.prototype.removeEventListener,
      getter(AbortController, "signal"),
      getter(URL, "href"),
      getter(URLSearchParams, "size"),
      getter(TextEncoder, "encoding"),
      getter(TextDecoder, "encoding"),
      Headers.prototype.has,
      getter(Request, "method"),
      getter(Response, "status"),
    ],
  };
  // Whether one of the files below made `value`. Each file that loads adds its own test.
  let isHost = () => false;

  // Runs a file when it is first needed and keeps what it returns: `globals`, by name, and
  // `internals`, which another file may build on and no bundle can reach. A file calls
  // `tellBy` with a test for the instances of each class it has, by a private name, which no
  // prototype or property can fake or hide. `given` returns what else the file needs. A run
  // that throws keeps nothing, so the next one tries again.
  const once = (load, given) => {
    let file;
    return () => {
      if (file === undefined) {
        // First, because it may load another file.
        const needed = given?.();
        let tests = isHost;
        const tellBy = (test) => {
          const before = tests;
          tests = (value) => test(value) || before(value);
        };
        file = load()(builtins, needed, tellBy);
        isHost = tests;
      }
      return file;
    };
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
          const key = names[index],
            found = descriptor(global, key);
          if (found === undefined) continue;
          // Its own `get`, because a bundle can put another on Object.prototype. `attempt`,
          // because a frozen global object keeps its accessors.
          if (hasOwn(found, "get") && found.get === getters[key])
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
  const secure = once(random, () => randomBytes);
  lazily(secure, ["crypto", "Crypto"]);
  let blobsLoaded = false;
  const blobs = once(
    () => {
      const run = blob();
      blobsLoaded = true;
      return run;
    },
    // The way to them, so that a Blob that is never streamed loads no streams.
    () => readableInternals,
  );
  lazily(blobs, ["Blob", "File", "FormData"]);
  const forms = once(multipart, () => ({
    __proto__: null,
    blobs: blobs().internals,
    newUuid: () => secure().internals.newUuid(),
  }));
  connect({
    __proto__: null,
    streams: () => bodyStreams().internals,
    anyStream: () => streamsLoaded,
    blobs: () => blobs().internals,
    anyBlob: () => blobsLoaded,
    forms: () => forms().internals,
  });
  lazily(
    once(clone, () => ({
      __proto__: null,
      isHost: (value) => isHost(value),
      cloneBlob: (value) =>
        blobsLoaded ? blobs().internals.cloneOf(value) : undefined,
    })),
    ["structuredClone"],
  );
  lazily(
    once(socket, () => ({
      __proto__: null,
      native: sockets,
      trust,
      headerList,
      anyBlob: () => blobsLoaded,
      blobs: () => blobs().internals,
    })),
    ["WebSocket", "MessageEvent", "CloseEvent"],
  );
};
