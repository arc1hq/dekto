(builtins, _needed, tellBy) => {
  // ReadableStream with its default reader and controller, as the Streams standard defines
  // them. Byte streams, and so BYOB readers, are refused with a TypeError.
  //
  // This file loads after the bundle has run (load.js), so it uses only syntax and the
  // built-ins it is given. That rules out what looks harmless: destructuring an array,
  // spreading one and `for...of` go through the array iterator, and resolving a promise
  // with another, or returning one from an async function, goes through its `then`. Every
  // one of those a bundle can patch. A record, like a property descriptor, has no prototype,
  // so that a name it lacks is not looked up on Object.prototype.
  const {
    define,
    attempt,
    setPrototype,
    apply,
    microtask,
    PromiseType,
    TypeErrorType,
    RangeErrorType,
    asyncIterator,
    iterator,
    tag,
    asyncIteratorPrototype,
    concatString,
  } = builtins;
  // Lets the classes construct each other; nothing outside this closure holds it.
  const internal = {};

  const nothing = () => {};
  const isObject = (value) =>
    (typeof value === "object" && value !== null) ||
    typeof value === "function";
  const isNothing = (value) => value === undefined || value === null;
  // A template literal calls `String.prototype.concat`, which a bundle can patch.
  const joined = (...parts) => apply(concatString, "", parts);

  const deferred = () => {
    const result = { __proto__: null };
    result.promise = new PromiseType((resolve, reject) => {
      result.resolve = resolve;
      result.reject = reject;
    });
    return result;
  };
  // What `step` returns, or a promise rejected with what it throws: how Web IDL runs a
  // callback or an operation that returns a promise.
  const promised = (step) => {
    try {
      return step();
    } catch (error) {
      return new PromiseType((_, reject) => reject(error));
    }
  };
  // Runs one of the two in a microtask once `value` has settled; what is not a promise
  // counts as settled. `await` reacts to a promise without calling its `then`.
  const upon = async (value, fulfilled, rejected) => {
    let result;
    try {
      result = await value;
    } catch (error) {
      rejected(error);
      return;
    }
    fulfilled(result);
  };
  // `await` does that only for a promise whose `constructor` is Promise, and a bundle can
  // patch the one on Promise.prototype. So a promise made here gets its own before this
  // file awaits it. Only promises that never reach the bundle may keep it.
  const own = (promise) =>
    define(promise, "constructor", {
      __proto__: null,
      value: PromiseType,
      configurable: true,
    });

  // `upon` for a promise of this file's that the bundle may hold too: it keeps no
  // `constructor` of its own, and one the bundle froze is awaited as it is.
  const watch = (promise, fulfilled, rejected) => {
    const added = attempt(promise, "constructor", {
      __proto__: null,
      value: PromiseType,
      configurable: true,
    });
    void upon(promise, fulfilled, rejected);
    if (added) delete promise.constructor;
  };
  // A deferred whose promise counts as handled: an app that never looks at it must not see
  // an unhandled rejection.
  const handledDeferred = () => {
    const result = deferred();
    watch(result.promise, nothing, nothing);
    return result;
  };

  // First in, first out, in constant time however long it is.
  class Queue {
    #head;
    #tail;
    length = 0;
    push(value) {
      const entry = { __proto__: null, value, next: undefined };
      if (this.length === 0) this.#head = entry;
      else this.#tail.next = entry;
      this.#tail = entry;
      this.length++;
    }
    take() {
      const entry = this.#head;
      this.#head = entry.next;
      this.length--;
      if (this.length === 0) this.#tail = undefined;
      return entry.value;
    }
  }

  // A stream, its controller and its reader are records; the classes the bundle sees only
  // wrap them. `stream.state` is "readable", "closed" or "errored". A read request is a
  // record of three functions, `chunk`, `close` and `error`, of which one is called once.

  const desiredSize = (controller) => {
    const state = controller.stream.state;
    if (state === "errored") return null;
    if (state === "closed") return 0;
    return controller.highWaterMark - controller.total;
  };
  const canEnqueue = (controller) =>
    !controller.closing && controller.stream.state === "readable";
  const clearQueue = (controller) => {
    controller.queue = new Queue();
    controller.total = 0;
  };
  // Lets the source go once it can no longer be called.
  const clearSource = (controller) => {
    controller.pull = undefined;
    controller.cancel = undefined;
    controller.size = undefined;
  };
  // Gives every waiting read to `end`. They leave the reader first, because what `end`
  // does may read again.
  const endReads = (reader, end) => {
    const requests = reader.requests;
    reader.requests = new Queue();
    while (requests.length > 0) end(requests.take());
  };
  const closeStream = (stream) => {
    stream.state = "closed";
    const reader = stream.reader;
    if (reader === undefined) return;
    reader.closed.resolve(undefined);
    endReads(reader, (request) => request.close());
  };
  const errorStream = (stream, reason) => {
    if (stream.state !== "readable") return;
    clearQueue(stream.controller);
    clearSource(stream.controller);
    stream.state = "errored";
    stream.error = reason;
    const reader = stream.reader;
    if (reader === undefined) return;
    reader.closed.reject(reason);
    endReads(reader, (request) => request.error(reason));
  };

  // Whether a read waits or the queue is below its mark.
  const wantsChunk = (controller) => {
    if (!canEnqueue(controller) || !controller.started) return false;
    const reader = controller.stream.reader;
    const waiting = reader !== undefined && reader.requests.length > 0;
    return waiting || desiredSize(controller) > 0;
  };
  // Asks the source for more while it is wanted. One call at a time: what is wanted during
  // one is asked for after it.
  const pullIfNeeded = (controller) => {
    if (!wantsChunk(controller)) return;
    if (controller.pulling) {
      controller.pullAgain = true;
      return;
    }
    if (controller.pull === undefined) return;
    controller.pulling = true;
    void upon(
      promised(() => controller.pull(controller)),
      () => {
        controller.pulling = false;
        if (controller.pullAgain) {
          controller.pullAgain = false;
          pullIfNeeded(controller);
        }
      },
      (error) => errorStream(controller.stream, error),
    );
  };
  // The caller has checked `canEnqueue`. Throws what the strategy's `size` throws, or a
  // RangeError for a size it may not return, after erroring the stream with it.
  const enqueue = (controller, value) => {
    const reader = controller.stream.reader;
    if (reader !== undefined && reader.requests.length > 0)
      reader.requests.take().chunk(value);
    else {
      let size = 1;
      try {
        if (controller.size !== undefined) size = +controller.size(value);
        if (!(size >= 0 && size < Infinity))
          throw new RangeErrorType(
            "The size of a chunk must be a finite number of at least 0",
          );
      } catch (error) {
        errorStream(controller.stream, error);
        throw error;
      }
      controller.queue.push({ __proto__: null, value, size });
      controller.total += size;
    }
    pullIfNeeded(controller);
  };
  // The caller has checked `canEnqueue`. What is queued can still be read.
  const closeController = (controller) => {
    controller.closing = true;
    if (controller.queue.length > 0) return;
    clearSource(controller);
    closeStream(controller.stream);
  };

  const readInto = (reader, request) => {
    const stream = reader.stream;
    stream.disturbed = true;
    if (stream.state === "closed") return request.close();
    if (stream.state === "errored") return request.error(stream.error);
    const controller = stream.controller;
    if (controller.queue.length === 0) {
      reader.requests.push(request);
      pullIfNeeded(controller);
      return;
    }
    const { value, size } = controller.queue.take();
    // Sizes are floating point, so taking them off again can end just below 0.
    controller.total -= size;
    if (controller.total < 0) controller.total = 0;
    if (controller.closing && controller.queue.length === 0) {
      clearSource(controller);
      closeStream(stream);
    } else pullIfNeeded(controller);
    request.chunk(value);
  };
  const cancelStream = async (stream, reason) => {
    stream.disturbed = true;
    if (stream.state === "closed") return;
    if (stream.state === "errored") throw stream.error;
    closeStream(stream);
    const controller = stream.controller,
      cancel = controller.cancel;
    clearQueue(controller);
    clearSource(controller);
    if (cancel !== undefined) await cancel(reason);
  };

  const acquire = (stream) => {
    if (stream.reader !== undefined)
      throw new TypeErrorType("The stream is locked to a reader");
    const reader = {
      __proto__: null,
      stream,
      requests: new Queue(),
      closed: handledDeferred(),
    };
    stream.reader = reader;
    if (stream.state === "closed") reader.closed.resolve(undefined);
    if (stream.state === "errored") reader.closed.reject(stream.error);
    return reader;
  };
  const released = () => new TypeErrorType("The reader has been released");
  const release = (reader) => {
    const stream = reader.stream;
    if (stream.state !== "readable") reader.closed = handledDeferred();
    reader.closed.reject(released());
    stream.reader = undefined;
    reader.stream = undefined;
    endReads(reader, (request) => request.error(released()));
  };

  const newStream = () => ({
    __proto__: null,
    state: "readable",
    // Whether it was ever read, piped or cancelled, for a response's `bodyUsed`.
    disturbed: false,
    error: undefined,
    reader: undefined,
    controller: undefined,
  });
  // Gives `stream` its source: `pull(controller)` and `cancel(reason)`, each may be
  // undefined and may return a promise, and `start(controller)`, whose exception is the
  // caller's. `size` may be undefined, for 1.
  const setUp = (stream, source, highWaterMark, size) => {
    const controller = {
      __proto__: null,
      stream,
      queue: new Queue(),
      total: 0,
      started: false,
      closing: false,
      pulling: false,
      pullAgain: false,
      pull: source.pull,
      cancel: source.cancel,
      highWaterMark,
      size,
      face: undefined,
    };
    stream.controller = controller;
    controller.face = new ReadableStreamDefaultController(internal, controller);
    const start = source.start;
    void upon(
      start === undefined ? undefined : start(controller),
      () => {
        controller.started = true;
        pullIfNeeded(controller);
      },
      (error) => errorStream(stream, error),
    );
  };
  let recordOf, isStream;
  const create = (source, highWaterMark, size) => {
    const stream = new ReadableStream(internal);
    setUp(recordOf(stream), source, highWaterMark, size);
    return stream;
  };

  // Two streams that each get every chunk. The slower one's queue holds what the faster
  // one has read. The source is cancelled once both are. At a `highWaterMark` of 0 neither
  // reads ahead of its reader. `copy`, if given, makes the second stream's chunk of the
  // first one's.
  const tee = (stream, highWaterMark = 1, copy = undefined) => {
    const reader = acquire(stream),
      cancelled = deferred();
    const first = { __proto__: null, cancelled: false, reason: undefined },
      second = { __proto__: null, cancelled: false, reason: undefined };
    let reading = false,
      readAgain = false;
    const open = (side) => !side.cancelled && canEnqueue(side.controller);
    const pull = () => {
      if (reading) {
        readAgain = true;
        return;
      }
      reading = true;
      readInto(reader, {
        __proto__: null,
        // In a microtask, so that a chunk and an error right after it reach both branches
        // in that order: the error arrives through `closed`, a microtask late.
        chunk: (value) =>
          microtask(() => {
            readAgain = false;
            // Copied before the first stream's reader can change it.
            const other =
              copy !== undefined && open(second) ? copy(value) : value;
            if (open(first)) enqueue(first.controller, value);
            if (open(second)) enqueue(second.controller, other);
            reading = false;
            if (readAgain) pull();
          }),
        close: () => {
          reading = false;
          if (open(first)) closeController(first.controller);
          if (open(second)) closeController(second.controller);
          if (!first.cancelled || !second.cancelled)
            cancelled.resolve(undefined);
        },
        error: () => {
          reading = false;
        },
      });
    };
    own(cancelled.promise);
    const branch = (side, other) => {
      const result = create(
        {
          __proto__: null,
          pull,
          cancel: (reason) => {
            side.cancelled = true;
            side.reason = reason;
            if (other.cancelled)
              void upon(
                own(cancelStream(stream, [first.reason, second.reason])),
                cancelled.resolve,
                cancelled.reject,
              );
            return cancelled.promise;
          },
        },
        highWaterMark,
      );
      side.controller = recordOf(result).controller;
      return result;
    };
    const branches = [branch(first, second), branch(second, first)];
    void upon(own(reader.closed.promise), nothing, (reason) => {
      errorStream(first.controller.stream, reason);
      errorStream(second.controller.stream, reason);
      if (!first.cancelled || !second.cancelled) cancelled.resolve(undefined);
    });
    return branches;
  };

  // The stream of an async iterable's values, or of a sync one's with each awaited. It
  // asks for a value only when a read waits.
  const streamOf = (iterable) => {
    if (!isObject(iterable))
      throw new TypeErrorType(
        "ReadableStream.from requires an iterable object",
      );
    let method = iterable[asyncIterator];
    const sync = isNothing(method);
    if (sync) method = iterable[iterator];
    if (typeof method !== "function")
      throw new TypeErrorType(
        "ReadableStream.from requires an iterable object",
      );
    const values = apply(method, iterable, []);
    if (!isObject(values))
      throw new TypeErrorType("The iterator must be an object");
    const next = values.next;
    const checked = (result) => {
      if (!isObject(result))
        throw new TypeErrorType("The iterator's result must be an object");
      return result;
    };
    // Ends a sync iterator whose value was a promise that rejected; that rejection is the
    // error to report, whatever ending it throws.
    const abandon = () => {
      try {
        const end = values.return;
        if (!isNothing(end)) apply(end, values, []);
      } catch (_) {}
    };
    const pull = async (controller) => {
      const answer = apply(next, values, []);
      const result = checked(sync ? answer : await answer);
      const done = !!result.done;
      let value;
      if (sync) {
        try {
          value = await result.value;
        } catch (error) {
          if (!done) abandon();
          throw error;
        }
      } else if (!done) value = result.value;
      if (!canEnqueue(controller)) return;
      if (done) closeController(controller);
      else enqueue(controller, value);
    };
    const cancel = async (reason) => {
      const end = values.return;
      if (isNothing(end)) return;
      const answer = apply(end, values, [reason]);
      const result = checked(sync ? answer : await answer);
      if (sync) await result.value;
    };
    return create(
      {
        __proto__: null,
        pull: (controller) => own(pull(controller)),
        cancel: (reason) => own(cancel(reason)),
      },
      0,
    );
  };

  // A dictionary argument: absent, or an object.
  const dictionary = (value, name) => {
    if (isNothing(value)) return { __proto__: null };
    if (!isObject(value))
      throw new TypeErrorType(joined(name, " must be an object"));
    return value;
  };
  const callback = (value, name) => {
    if (value !== undefined && typeof value !== "function")
      throw new TypeErrorType(joined(name, " must be a function"));
    return value;
  };

  // A queuing strategy's members in the order Web IDL reads them; `highWaterMark` is
  // undefined when it has none. What is wrong with the number is found later, by `markOf`.
  const queuingOf = (strategy) => {
    const given = dictionary(strategy, "The strategy"),
      mark = given.highWaterMark;
    const highWaterMark = mark === undefined ? undefined : +mark;
    const size = callback(given.size, "size");
    return {
      __proto__: null,
      highWaterMark,
      // Called without the strategy as `this`.
      size: size && ((chunk) => size(chunk)),
    };
  };
  const markOf = (queuing, fallback) => {
    const mark = queuing.highWaterMark ?? fallback;
    if (!(mark >= 0))
      throw new RangeErrorType("highWaterMark must be a number of at least 0");
    return mark;
  };

  // `to` and `through`, once the file with WritableStream has loaded (transforms.js). Until
  // then no WritableStream exists, so there is nothing that a stream could be piped to.
  let piping;
  const pipes = () => {
    if (piping === undefined)
      throw new TypeErrorType("The destination must be a WritableStream");
    return piping;
  };

  class ReadableStreamDefaultController {
    #controller;
    constructor(key = undefined, controller = undefined) {
      if (key !== internal) throw new TypeErrorType("Illegal constructor");
      this.#controller = controller;
    }
    get desiredSize() {
      return desiredSize(this.#controller);
    }
    close() {
      if (!canEnqueue(this.#controller))
        throw new TypeErrorType("The stream is closed, closing or errored");
      closeController(this.#controller);
    }
    enqueue(chunk = undefined) {
      if (!canEnqueue(this.#controller))
        throw new TypeErrorType("The stream is closed, closing or errored");
      enqueue(this.#controller, chunk);
    }
    error(reason = undefined) {
      errorStream(this.#controller.stream, reason);
    }
    static {
      tellBy((value) => #controller in value);
    }
  }

  class ReadableStreamDefaultReader {
    #reader;
    constructor(stream) {
      this.#reader = acquire(recordOf(stream));
    }
    get closed() {
      return promised(() => this.#reader.closed.promise);
    }
    cancel(reason = undefined) {
      return promised(() => {
        const stream = this.#reader.stream;
        if (stream === undefined) throw released();
        return cancelStream(stream, reason);
      });
    }
    read() {
      return promised(() => {
        const reader = this.#reader;
        if (reader.stream === undefined) throw released();
        return new PromiseType((resolve, reject) =>
          readInto(reader, {
            __proto__: null,
            chunk: (value) => resolve({ value, done: false }),
            close: () => resolve({ value: undefined, done: true }),
            error: reject,
          }),
        );
      });
    }
    releaseLock() {
      if (this.#reader.stream !== undefined) release(this.#reader);
    }
    static {
      tellBy((value) => #reader in value);
    }
  }

  class StreamIterator {
    #reader;
    #preventCancel;
    #finished = false;
    // Calls take effect one at a time, in order, each after the one before it has settled.
    #busy = false;
    #waiting = new Queue();
    constructor(stream, preventCancel) {
      this.#reader = acquire(stream);
      this.#preventCancel = preventCancel;
    }
    #enter(step) {
      if (this.#busy) return this.#waiting.push(step);
      this.#busy = true;
      step();
    }
    // Free at once when nothing waits: a loop whose body throws calls `return` as soon as it
    // has its chunk, and the engine does not wait for the answer.
    #leave() {
      if (this.#waiting.length > 0) microtask(() => this.#waiting.take()());
      else this.#busy = false;
    }
    #finish() {
      this.#finished = true;
      release(this.#reader);
    }
    #next(resolve, reject) {
      const end = { value: undefined, done: true };
      if (this.#finished) {
        resolve(end);
        return this.#leave();
      }
      // A microtask late, as the standard's own promise for the read makes it: the source's
      // `pull` that gave the chunk is then over before the caller goes on.
      const settle = (how, result) =>
        microtask(() => {
          how(result);
          this.#leave();
        });
      readInto(this.#reader, {
        __proto__: null,
        chunk: (value) => settle(resolve, { value, done: false }),
        close: () => {
          this.#finish();
          settle(resolve, end);
        },
        error: (reason) => {
          this.#finish();
          settle(reject, reason);
        },
      });
    }
    #return(value, resolve, reject) {
      const end = () => {
        resolve({ value, done: true });
        this.#leave();
      };
      if (this.#finished) return end();
      const ending = this.#preventCancel
        ? undefined
        : own(cancelStream(this.#reader.stream, value));
      this.#finish();
      void upon(ending, end, (error) => {
        reject(error);
        this.#leave();
      });
    }
    next() {
      return promised(() => {
        this.#reader;
        return new PromiseType((resolve, reject) =>
          this.#enter(() => this.#next(resolve, reject)),
        );
      });
    }
    return(value) {
      return promised(() => {
        this.#reader;
        return new PromiseType((resolve, reject) =>
          this.#enter(() => this.#return(value, resolve, reject)),
        );
      });
    }
    static {
      tellBy((value) => #reader in value);
    }
  }
  delete StreamIterator.prototype.constructor;
  setPrototype(StreamIterator.prototype, asyncIteratorPrototype);
  const enumerable = { __proto__: null, enumerable: true };
  define(StreamIterator.prototype, "next", enumerable);
  define(StreamIterator.prototype, "return", enumerable);
  const tagged = (type, value) =>
    define(type.prototype, tag, { __proto__: null, value, configurable: true });
  tagged(StreamIterator, "ReadableStream AsyncIterator");

  class ReadableStream {
    #record = newStream();
    constructor(underlyingSource = undefined, strategy = undefined) {
      if (underlyingSource === internal) return;
      if (underlyingSource !== undefined && !isObject(underlyingSource))
        throw new TypeErrorType("The underlying source must be an object");
      const queuing = queuingOf(strategy);
      const source = dictionary(underlyingSource);
      const cancel = callback(source.cancel, "cancel"),
        pull = callback(source.pull, "pull"),
        start = callback(source.start, "start"),
        type = source.type;
      if (type !== undefined)
        throw new TypeErrorType(
          joined('An underlying source of type "', type, '" is not supported'),
        );
      setUp(
        this.#record,
        {
          __proto__: null,
          start:
            start && ((controller) => apply(start, source, [controller.face])),
          pull:
            pull && ((controller) => apply(pull, source, [controller.face])),
          cancel: cancel && ((reason) => apply(cancel, source, [reason])),
        },
        markOf(queuing, 1),
        queuing.size,
      );
    }
    static from(asyncIterable) {
      return streamOf(asyncIterable);
    }
    get locked() {
      return this.#record.reader !== undefined;
    }
    cancel(reason = undefined) {
      return promised(() => {
        if (this.#record.reader !== undefined)
          throw new TypeErrorType("The stream is locked to a reader");
        return cancelStream(this.#record, reason);
      });
    }
    getReader(options = undefined) {
      const { mode } = dictionary(options, "options");
      if (mode !== undefined)
        throw new TypeErrorType(
          joined('A reader of mode "', mode, '" is not supported'),
        );
      return new ReadableStreamDefaultReader(this);
    }
    pipeThrough(transform, options = undefined) {
      return pipes().through(this.#record, transform, options);
    }
    pipeTo(destination, options = undefined) {
      return promised(() => pipes().to(this.#record, destination, options));
    }
    tee() {
      return tee(this.#record);
    }
    values(options = undefined) {
      return new StreamIterator(
        this.#record,
        !!dictionary(options, "options").preventCancel,
      );
    }
    static {
      tellBy((value) => #record in value);
      recordOf = (stream) => stream.#record;
      isStream = (value) => isObject(value) && #record in value;
    }
  }
  define(ReadableStream.prototype, asyncIterator, {
    __proto__: null,
    value: ReadableStream.prototype.values,
    writable: true,
    configurable: true,
  });

  const globals = {
    __proto__: null,
    ReadableStream,
    ReadableStreamDefaultReader,
    ReadableStreamDefaultController,
  };
  for (const name in globals) tagged(globals[name], name);
  // What transforms.js and body-streams.js build on.
  const internals = {
    __proto__: null,
    nothing,
    isObject,
    deferred,
    promised,
    upon,
    own,
    watch,
    handledDeferred,
    Queue,
    dictionary,
    callback,
    queuingOf,
    markOf,
    tagged,
    create,
    recordOf,
    isStream,
    tee,
    desiredSize,
    canEnqueue,
    wantsChunk,
    enqueue,
    closeController,
    errorStream,
    cancelStream,
    acquire,
    release,
    readInto,
    pipeWith: (pipe) => {
      piping = pipe;
    },
  };
  return { __proto__: null, globals, internals };
};
