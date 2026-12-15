(builtins, streams, tellBy) => {
  // WritableStream, TransformStream, the text encoding streams, the two queuing strategies,
  // and ReadableStream's pipeTo and pipeThrough, as the Streams and Encoding standards
  // define them.
  //
  // Like streams.js, which it builds on and whose rules it keeps, this file loads after the
  // bundle has run, so it uses only syntax, the built-ins and the `streams` it is given. It
  // has no template literals, because the engine joins one with String.prototype.concat.
  const {
    apply,
    iterator,
    PromiseType,
    TypeErrorType,
    RangeErrorType,
    concatString,
    sliceString,
    AbortControllerType,
    abort,
    signalOf,
    abortedOf,
    reasonOf,
    anySignal,
    addListener,
    removeListener,
    TextEncoderType,
    encode,
    TextDecoderType,
    decode,
  } = builtins;
  const {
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
    pipeWith,
  } = streams;
  // Lets the classes construct each other; nothing outside this closure holds it.
  const internal = {};

  // A writable stream, its controller and its writer are records, as in streams.js.
  // `stream.state` is "writable", "erroring", "errored" or "closed": an error waits in
  // "erroring" until the sink's running call has settled.

  // The queue's entry for a close that was asked for.
  const CLOSE = { __proto__: null, value: undefined, size: 0 };

  const newWritable = () => ({
    __proto__: null,
    state: "writable",
    error: undefined,
    writer: undefined,
    controller: undefined,
    backpressure: false,
    // The deferreds of the writes that wait, and of the one and the close the sink runs.
    writes: new Queue(),
    writing: undefined,
    closeAsked: undefined,
    closing: undefined,
    // The abort that waits for the stream to be errored: `done` and its `reason`. A `late`
    // one came after an error, so the sink does not hear of it.
    aborting: undefined,
  });
  const isClosing = (stream) =>
    stream.closeAsked !== undefined || stream.closing !== undefined;
  const isFull = (controller) =>
    controller.highWaterMark - controller.total <= 0;

  // A writer's `ready` and `closed` are deferreds that each can be settled, and then be
  // replaced by one that is rejected.
  const pending = () => {
    const result = handledDeferred();
    result.settled = false;
    return result;
  };
  const pass = (writer, name) => {
    writer[name].settled = true;
    writer[name].resolve(undefined);
  };
  const fail = (writer, name, reason) => {
    if (writer[name].settled) writer[name] = pending();
    writer[name].settled = true;
    writer[name].reject(reason);
  };
  const setBackpressure = (stream, full) => {
    const writer = stream.writer;
    if (writer !== undefined && full !== stream.backpressure) {
      if (full) writer.ready = pending();
      else pass(writer, "ready");
    }
    stream.backpressure = full;
  };

  // Lets the sink go once it can no longer be called.
  const clearSink = (controller) => {
    controller.write = undefined;
    controller.close = undefined;
    controller.abort = undefined;
    controller.size = undefined;
  };
  const rejectClosed = (stream) => {
    if (stream.closeAsked !== undefined) {
      stream.closeAsked.reject(stream.error);
      stream.closeAsked = undefined;
    }
    if (stream.writer !== undefined)
      fail(stream.writer, "closed", stream.error);
  };
  const finishErroring = (stream) => {
    const controller = stream.controller,
      reason = stream.error,
      aborting = stream.aborting;
    stream.state = "errored";
    controller.queue = new Queue();
    controller.total = 0;
    while (stream.writes.length > 0) stream.writes.take().reject(reason);
    stream.aborting = undefined;
    if (aborting === undefined) return rejectClosed(stream);
    if (aborting.late) {
      aborting.done.reject(reason);
      return rejectClosed(stream);
    }
    const abortSink = controller.abort;
    const aborted = promised(() => abortSink?.(aborting.reason));
    clearSink(controller);
    void upon(
      aborted,
      () => {
        aborting.done.resolve(undefined);
        rejectClosed(stream);
      },
      (error) => {
        aborting.done.reject(error);
        rejectClosed(stream);
      },
    );
  };
  const startErroring = (stream, reason) => {
    stream.state = "erroring";
    stream.error = reason;
    if (stream.writer !== undefined) fail(stream.writer, "ready", reason);
    if (
      stream.writing === undefined &&
      stream.closing === undefined &&
      stream.controller.started
    )
      finishErroring(stream);
  };
  // A call of the sink's has failed.
  const sinkFailed = (stream, error) => {
    if (stream.state === "writable") startErroring(stream, error);
    else finishErroring(stream);
  };
  const errorWritable = (stream, error) => {
    if (stream.state !== "writable") return;
    clearSink(stream.controller);
    startErroring(stream, error);
  };

  const closeSink = (stream) => {
    const controller = stream.controller;
    stream.closing = stream.closeAsked;
    stream.closeAsked = undefined;
    const closed = promised(() => controller.close?.());
    clearSink(controller);
    void upon(
      closed,
      () => {
        stream.closing.resolve(undefined);
        stream.closing = undefined;
        // It closed after all, so an error or an abort that waited for it is dropped.
        stream.error = undefined;
        stream.aborting?.done.resolve(undefined);
        stream.aborting = undefined;
        stream.state = "closed";
        if (stream.writer !== undefined) pass(stream.writer, "closed");
      },
      (error) => {
        stream.closing.reject(error);
        stream.closing = undefined;
        stream.aborting?.done.reject(error);
        stream.aborting = undefined;
        sinkFailed(stream, error);
      },
    );
  };
  const writeToSink = (stream, { value, size }) => {
    const controller = stream.controller;
    stream.writing = stream.writes.take();
    void upon(
      promised(() => controller.write?.(value)),
      () => {
        stream.writing.resolve(undefined);
        stream.writing = undefined;
        // The chunk counts until now. Sizes are floating point, so taking them off again
        // can end just below 0.
        controller.total -= size;
        if (controller.total < 0) controller.total = 0;
        if (!isClosing(stream) && stream.state === "writable")
          setBackpressure(stream, isFull(controller));
        advance(stream);
      },
      (error) => {
        if (stream.state === "writable") clearSink(controller);
        stream.writing.reject(error);
        stream.writing = undefined;
        sinkFailed(stream, error);
      },
    );
  };
  // Gives the sink what is next, one call at a time.
  const advance = (stream) => {
    const controller = stream.controller;
    if (!controller.started || stream.writing !== undefined) return;
    if (stream.state === "erroring") return finishErroring(stream);
    if (controller.queue.length === 0) return;
    const entry = controller.queue.take();
    if (entry === CLOSE) closeSink(stream);
    else writeToSink(stream, entry);
  };

  const ended = () =>
    new TypeErrorType("The stream is closed, closing or errored");
  const closeWritable = (stream) => {
    if (
      isClosing(stream) ||
      stream.state === "closed" ||
      stream.state === "errored"
    )
      throw ended();
    const asked = deferred();
    stream.closeAsked = asked;
    if (
      stream.writer !== undefined &&
      stream.backpressure &&
      stream.state === "writable"
    )
      pass(stream.writer, "ready");
    stream.controller.queue.push(CLOSE);
    advance(stream);
    return asked.promise;
  };
  const abortWritable = (stream, reason) => {
    const isOver = () =>
      stream.state === "closed" || stream.state === "errored";
    // Runs the app's listeners, which may end the stream.
    if (!isOver()) apply(abort, stream.controller.aborter, [reason]);
    if (isOver()) return new PromiseType((resolve) => resolve(undefined));
    if (stream.aborting !== undefined) return stream.aborting.done.promise;
    const late = stream.state === "erroring",
      done = deferred();
    stream.aborting = {
      __proto__: null,
      done,
      reason: late ? undefined : reason,
      late,
    };
    if (!late) startErroring(stream, reason);
    return done.promise;
  };

  const releasedWriter = () =>
    new TypeErrorType("The writer has been released");
  const lockedToWriter = () =>
    new TypeErrorType("The stream is locked to a writer");
  const acquireWriter = (stream) => {
    if (stream.writer !== undefined) throw lockedToWriter();
    const writer = {
      __proto__: null,
      stream,
      ready: pending(),
      closed: pending(),
    };
    stream.writer = writer;
    const state = stream.state;
    if (state === "erroring" || state === "errored")
      fail(writer, "ready", stream.error);
    else if (state === "closed" || isClosing(stream) || !stream.backpressure)
      pass(writer, "ready");
    if (state === "closed") pass(writer, "closed");
    if (state === "errored") fail(writer, "closed", stream.error);
    return writer;
  };
  const releaseWriter = (writer) => {
    const error = releasedWriter();
    fail(writer, "ready", error);
    fail(writer, "closed", error);
    writer.stream.writer = undefined;
    writer.stream = undefined;
  };
  const write = (writer, chunk) => {
    const stream = writer.stream;
    if (stream === undefined) throw releasedWriter();
    const controller = stream.controller;
    let size = 1;
    try {
      if (controller.size !== undefined) size = +controller.size(chunk);
    } catch (error) {
      errorWritable(stream, error);
    }
    // `size` is the app's, so it may have done anything to the stream.
    if (stream !== writer.stream) throw releasedWriter();
    if (stream.state === "errored") throw stream.error;
    if (isClosing(stream) || stream.state === "closed") throw ended();
    if (stream.state === "erroring") throw stream.error;
    const written = deferred();
    stream.writes.push(written);
    if (size >= 0 && size < Infinity) {
      controller.queue.push({ __proto__: null, value: chunk, size });
      controller.total += size;
      setBackpressure(stream, isFull(controller));
      advance(stream);
    } else
      errorWritable(
        stream,
        new RangeErrorType(
          "The size of a chunk must be a finite number of at least 0",
        ),
      );
    return written.promise;
  };

  // Gives `stream` its sink: `start(controller)`, whose exception is the caller's,
  // `write(chunk)`, `close()` and `abort(reason)`. Each may be undefined and may return a
  // promise. `size` may be undefined, for 1.
  const setUpWritable = (stream, sink, highWaterMark, size) => {
    const controller = {
      __proto__: null,
      stream,
      queue: new Queue(),
      total: 0,
      started: false,
      write: sink.write,
      close: sink.close,
      abort: sink.abort,
      highWaterMark,
      size,
      aborter: new AbortControllerType(),
      face: undefined,
    };
    stream.controller = controller;
    controller.face = new WritableStreamDefaultController(internal, controller);
    setBackpressure(stream, isFull(controller));
    void upon(
      sink.start?.(controller),
      () => {
        controller.started = true;
        advance(stream);
      },
      (error) => {
        controller.started = true;
        sinkFailed(stream, error);
      },
    );
  };

  // A transform stream is a record too. `source` is its readable side's controller and
  // `sink` its writable side. With `backpressure`, a write waits for `change`, which is
  // resolved and replaced whenever `backpressure` changes.

  const setTransformBackpressure = (stream, full) => {
    stream.change?.resolve(undefined);
    stream.change = deferred();
    own(stream.change.promise);
    stream.backpressure = full;
  };
  // Lets the transformer go once it can no longer be called.
  const clearTransformer = (stream) => {
    stream.transform = undefined;
    stream.flush = undefined;
    stream.cancel = undefined;
  };
  // Errors the writable side and lets a write that waits for the reader see it.
  const errorSink = (stream, error) => {
    clearTransformer(stream);
    errorWritable(stream.sink, error);
    if (stream.backpressure) setTransformBackpressure(stream, false);
  };
  const errorTransform = (stream, error) => {
    errorStream(stream.source.stream, error);
    errorSink(stream, error);
  };
  const enqueueTransformed = (stream, chunk) => {
    const source = stream.source;
    if (!canEnqueue(source)) throw ended();
    try {
      enqueue(source, chunk);
    } catch (error) {
      errorSink(stream, error);
      throw source.stream.error;
    }
    if (!wantsChunk(source) && !stream.backpressure)
      setTransformBackpressure(stream, true);
  };
  const closeSource = (stream) => {
    if (canEnqueue(stream.source)) closeController(stream.source);
  };
  const transformChunk = async (stream, chunk) => {
    if (stream.backpressure) {
      await stream.change.promise;
      if (stream.sink.state === "erroring") throw stream.sink.error;
    }
    // The reader has cancelled, so the transformer takes nothing more: the write fails once
    // its `cancel` is over and has errored this side.
    if (stream.finished !== undefined) {
      await stream.finished.promise;
      throw stream.sink.error;
    }
    try {
      await stream.transform(chunk);
    } catch (error) {
      errorTransform(stream, error);
      throw error;
    }
  };
  // Runs the transformer's last call, `last`, once: whichever of a close, an abort and a
  // cancel comes first. `side` is the stream at the other end, which then ends by `done`,
  // or by `failed` if the call fails, unless it has been errored meanwhile.
  const finish = (stream, last, side, done, failed) => {
    if (stream.finished !== undefined) return stream.finished.promise;
    const finished = deferred();
    stream.finished = finished;
    own(finished.promise);
    const result = promised(last);
    clearTransformer(stream);
    void upon(
      result,
      () => {
        if (side.state === "errored") return finished.reject(side.error);
        done();
        finished.resolve(undefined);
      },
      (error) => {
        failed(error);
        finished.reject(error);
      },
    );
    return finished.promise;
  };
  // Settles as `value` does, but a promise two microtasks later. The standards do not wait
  // for a promise from outside but for a new one resolved with it, which takes that long. It
  // shows when a stream is cancelled before its start is over: whether the start or the
  // cancel is first decides if an error made meanwhile reaches the cancel.
  const delayed = async (value) => {
    try {
      await value;
    } finally {
      await undefined;
    }
  };
  const converted = (value) => (isObject(value) ? own(delayed(value)) : value);
  const newTransform = () => ({
    __proto__: null,
    readable: undefined,
    writable: undefined,
    source: undefined,
    sink: undefined,
    backpressure: false,
    change: undefined,
    finished: undefined,
    transform: undefined,
    flush: undefined,
    cancel: undefined,
  });
  // Gives `stream` its two sides and its transformer: `transform(chunk)`, `flush()` and
  // `cancel(reason)`; the last two may be undefined, and each may return a promise. Neither
  // side moves before the returned deferred is resolved.
  const setUpTransform = (stream, transformer, writing, reading) => {
    const started = deferred();
    const startPromise = converted(own(started.promise));
    const start = () => startPromise;
    stream.transform = transformer.transform;
    stream.flush = transformer.flush;
    stream.cancel = transformer.cancel;
    stream.writable = new WritableStream(internal);
    stream.sink = writableOf(stream.writable);
    setUpWritable(
      stream.sink,
      {
        __proto__: null,
        start,
        write: (chunk) => own(transformChunk(stream, chunk)),
        close: () => {
          const side = stream.source.stream;
          return finish(
            stream,
            () => stream.flush?.(),
            side,
            () => closeSource(stream),
            (error) => errorStream(side, error),
          );
        },
        abort: (reason) => {
          const side = stream.source.stream;
          return finish(
            stream,
            () => stream.cancel?.(reason),
            side,
            () => errorStream(side, reason),
            (error) => errorStream(side, error),
          );
        },
      },
      writing.highWaterMark,
      writing.size,
    );
    stream.readable = create(
      {
        __proto__: null,
        start,
        pull: () => {
          setTransformBackpressure(stream, false);
          return stream.change.promise;
        },
        cancel: (reason) =>
          finish(
            stream,
            () => stream.cancel?.(reason),
            stream.sink,
            () => errorSink(stream, reason),
            (error) => errorSink(stream, error),
          ),
      },
      reading.highWaterMark,
      reading.size,
    );
    stream.source = recordOf(stream.readable).controller;
    setTransformBackpressure(stream, true);
    return started;
  };
  // A transform stream over this file's own steps, with the default queues.
  const transformOf = (transform, flush) => {
    const stream = newTransform();
    setUpTransform(
      stream,
      {
        __proto__: null,
        transform: (chunk) => transform(stream, chunk),
        flush: () => flush(stream),
        cancel: undefined,
      },
      { __proto__: null, highWaterMark: 1, size: undefined },
      { __proto__: null, highWaterMark: 0, size: undefined },
    ).resolve(undefined);
    return stream;
  };

  // Runs `listener` once `signal` aborts, until the returned function is called. It listens
  // to a signal of its own that follows the app's: on the app's, another listener could
  // stop the event before it gets here, and an event the app dispatches would count.
  const follow = (signal, listener) => {
    let given = false;
    const next = () => {
      const result = { __proto__: null, value: signal, done: given };
      given = true;
      return result;
    };
    const follower = anySignal({
      __proto__: null,
      [iterator]: () => ({ __proto__: null, next }),
    });
    apply(addListener, follower, ["abort", listener]);
    return () => apply(removeListener, follower, ["abort", listener]);
  };
  // Resolves once both have, each a promise or undefined, and rejects as soon as one does.
  const both = (first, second) => {
    const done = deferred();
    let left = 2;
    const one = () => {
      left--;
      if (left === 0) done.resolve(undefined);
    };
    const wait = (promise) =>
      promise === undefined ? one() : watch(promise, one, done.reject);
    wait(first);
    wait(second);
    return done.promise;
  };
  // Reads `source` into `sink` until one of them ends or `signal` aborts, and then ends the
  // other one unless `options` prevents it.
  const pipe = (source, sink, options) => {
    const { preventAbort, preventCancel, preventClose, signal } = options;
    // Before either is locked, so that a pipe that is refused locks neither.
    if (sink.writer !== undefined) throw lockedToWriter();
    const reader = acquire(source),
      writer = acquireWriter(sink),
      done = deferred();
    source.disturbed = true;
    const readerClosed = reader.closed.promise,
      writerClosed = writer.closed.promise;
    let ending = false,
      unfollow = nothing,
      lastWrite;
    const conclude = (failed, error) => {
      releaseWriter(writer);
      release(reader);
      unfollow();
      if (failed) done.reject(error);
      else done.resolve(undefined);
    };
    // Every chunk that was read is written before the pipe ends.
    const written = async () => {
      let seen;
      while (seen !== lastWrite) {
        seen = lastWrite;
        await seen;
      }
    };
    // Ends the pipe, after `action` if there is one. Its failure replaces `error`.
    const end = (failed, error, action) => {
      if (ending) return;
      ending = true;
      const act = () => {
        if (action === undefined) return conclude(failed, error);
        watch(
          promised(action),
          () => conclude(failed, error),
          (reason) => conclude(true, reason),
        );
      };
      if (sink.state === "writable" && !isClosing(sink))
        void upon(own(written()), act, nothing);
      else act();
    };
    const sourceErrored = (error) =>
      end(
        true,
        error,
        preventAbort ? undefined : () => abortWritable(sink, error),
      );
    const sinkEnded = (error) =>
      end(
        true,
        error,
        preventCancel ? undefined : () => cancelStream(source, error),
      );
    const sourceClosed = () =>
      end(
        false,
        undefined,
        preventClose
          ? undefined
          : () => {
              if (sink.state === "errored") throw sink.error;
              if (!isClosing(sink) && sink.state !== "closed")
                return closeWritable(sink);
              return new PromiseType((resolve) => resolve(undefined));
            },
      );
    // Writes a chunk a microtask after it was read, because the read may be answered inside
    // the source's own `enqueue`, and then goes on to the next. Never rejects: a failed write
    // shows in the sink.
    const writeLater = async (chunk) => {
      await undefined;
      const result = promised(() => write(writer, chunk));
      step();
      try {
        await own(result);
      } catch (_) {}
    };
    // Reads the next chunk once the sink has room for it.
    const step = () => {
      if (ending) return;
      watch(
        writer.ready.promise,
        () => {
          if (ending) return;
          readInto(reader, {
            __proto__: null,
            chunk: (value) => {
              lastWrite = own(writeLater(value));
            },
            close: nothing,
            error: nothing,
          });
        },
        nothing,
      );
    };

    if (signal !== undefined) {
      const aborted = () => {
        const reason = apply(reasonOf, signal, []);
        end(true, reason, () =>
          both(
            preventAbort || sink.state !== "writable"
              ? undefined
              : abortWritable(sink, reason),
            preventCancel || source.state !== "readable"
              ? undefined
              : cancelStream(source, reason),
          ),
        );
      };
      if (apply(abortedOf, signal, [])) {
        aborted();
        return done.promise;
      }
      unfollow = follow(signal, aborted);
    }
    // What has ended already, in the standard's order, then what ends later.
    if (source.state === "errored") sourceErrored(source.error);
    else if (sink.state === "errored") sinkEnded(sink.error);
    else if (source.state === "closed") sourceClosed();
    else if (isClosing(sink) || sink.state === "closed")
      sinkEnded(new TypeErrorType("The destination is closed or closing"));
    watch(readerClosed, sourceClosed, sourceErrored);
    watch(writerClosed, nothing, sinkEnded);
    step();
    return done.promise;
  };
  // StreamPipeOptions, read in Web IDL's order.
  const pipeOptions = (value) => {
    const options = dictionary(value, "options");
    const preventAbort = !!options.preventAbort,
      preventCancel = !!options.preventCancel,
      preventClose = !!options.preventClose,
      signal = options.signal;
    // Throws a TypeError for anything but an AbortSignal.
    if (signal !== undefined) apply(abortedOf, signal, []);
    return {
      __proto__: null,
      preventAbort,
      preventCancel,
      preventClose,
      signal,
    };
  };
  const pipeTo = (source, destination, options) => {
    const sink = writableOf(destination);
    return pipe(source, sink, pipeOptions(options));
  };
  const pipeThrough = (source, transform, options) => {
    const pair = dictionary(transform, "transform");
    const readable = pair.readable;
    recordOf(readable);
    const sink = writableOf(pair.writable);
    const piped = pipe(source, sink, pipeOptions(options));
    // Its failure shows at both ends, so nobody has to look at it here.
    watch(piped, nothing, nothing);
    return readable;
  };

  class WritableStreamDefaultController {
    #controller;
    constructor(key = undefined, controller = undefined) {
      if (key !== internal) throw new TypeErrorType("Illegal constructor");
      this.#controller = controller;
    }
    get signal() {
      return apply(signalOf, this.#controller.aborter, []);
    }
    error(reason = undefined) {
      errorWritable(this.#controller.stream, reason);
    }
    static {
      tellBy((value) => #controller in value);
    }
  }

  class WritableStreamDefaultWriter {
    #writer;
    constructor(stream) {
      this.#writer = acquireWriter(writableOf(stream));
    }
    #stream() {
      const stream = this.#writer.stream;
      if (stream === undefined) throw releasedWriter();
      return stream;
    }
    get closed() {
      return promised(() => this.#writer.closed.promise);
    }
    get desiredSize() {
      const { state, controller } = this.#stream();
      if (state === "errored" || state === "erroring") return null;
      if (state === "closed") return 0;
      return controller.highWaterMark - controller.total;
    }
    get ready() {
      return promised(() => this.#writer.ready.promise);
    }
    abort(reason = undefined) {
      return promised(() => abortWritable(this.#stream(), reason));
    }
    close() {
      return promised(() => closeWritable(this.#stream()));
    }
    releaseLock() {
      if (this.#writer.stream !== undefined) releaseWriter(this.#writer);
    }
    write(chunk = undefined) {
      return promised(() => write(this.#writer, chunk));
    }
    static {
      tellBy((value) => #writer in value);
    }
  }

  let writableOf;
  class WritableStream {
    #record = newWritable();
    constructor(underlyingSink = undefined, strategy = undefined) {
      if (underlyingSink === internal) return;
      if (underlyingSink !== undefined && !isObject(underlyingSink))
        throw new TypeErrorType("The underlying sink must be an object");
      const queuing = queuingOf(strategy);
      const sink = dictionary(underlyingSink);
      const abort = callback(sink.abort, "abort"),
        close = callback(sink.close, "close"),
        start = callback(sink.start, "start"),
        type = sink.type,
        write = callback(sink.write, "write");
      if (type !== undefined)
        throw new RangeErrorType("An underlying sink must not have a type");
      const record = this.#record;
      setUpWritable(
        record,
        {
          __proto__: null,
          start:
            start && ((controller) => apply(start, sink, [controller.face])),
          write:
            write &&
            ((chunk) => apply(write, sink, [chunk, record.controller.face])),
          close: close && (() => apply(close, sink, [])),
          abort: abort && ((reason) => apply(abort, sink, [reason])),
        },
        markOf(queuing, 1),
        queuing.size,
      );
    }
    #unlocked() {
      if (this.#record.writer !== undefined) throw lockedToWriter();
      return this.#record;
    }
    get locked() {
      return this.#record.writer !== undefined;
    }
    abort(reason = undefined) {
      return promised(() => abortWritable(this.#unlocked(), reason));
    }
    close() {
      return promised(() => closeWritable(this.#unlocked()));
    }
    getWriter() {
      return new WritableStreamDefaultWriter(this);
    }
    static {
      tellBy((value) => #record in value);
      writableOf = (stream) => stream.#record;
    }
  }

  class TransformStreamDefaultController {
    #stream;
    constructor(key = undefined, stream = undefined) {
      if (key !== internal) throw new TypeErrorType("Illegal constructor");
      this.#stream = stream;
    }
    get desiredSize() {
      return desiredSize(this.#stream.source);
    }
    enqueue(chunk = undefined) {
      enqueueTransformed(this.#stream, chunk);
    }
    error(reason = undefined) {
      errorTransform(this.#stream, reason);
    }
    terminate() {
      closeSource(this.#stream);
      errorSink(
        this.#stream,
        new TypeErrorType("The transform stream has been terminated"),
      );
    }
    static {
      tellBy((value) => #stream in value);
    }
  }

  class TransformStream {
    #record = newTransform();
    constructor(
      transformer = undefined,
      writableStrategy = undefined,
      readableStrategy = undefined,
    ) {
      if (transformer !== undefined && !isObject(transformer))
        throw new TypeErrorType("The transformer must be an object");
      const writing = queuingOf(writableStrategy),
        reading = queuingOf(readableStrategy);
      const given = dictionary(transformer);
      const cancel = callback(given.cancel, "cancel"),
        flush = callback(given.flush, "flush"),
        readableType = given.readableType,
        start = callback(given.start, "start"),
        transform = callback(given.transform, "transform"),
        writableType = given.writableType;
      if (readableType !== undefined || writableType !== undefined)
        throw new RangeErrorType(
          "A transformer must not have a readableType or a writableType",
        );
      reading.highWaterMark = markOf(reading, 0);
      writing.highWaterMark = markOf(writing, 1);
      const stream = this.#record;
      const face = new TransformStreamDefaultController(internal, stream);
      const started = setUpTransform(
        stream,
        {
          __proto__: null,
          transform:
            transform === undefined
              ? (chunk) => enqueueTransformed(stream, chunk)
              : (chunk) => apply(transform, given, [chunk, face]),
          flush: flush && (() => converted(apply(flush, given, [face]))),
          cancel:
            cancel && ((reason) => converted(apply(cancel, given, [reason]))),
        },
        writing,
        reading,
      );
      const result = start && apply(start, given, [face]);
      // Not resolved with it when it may be a promise: that goes through its `then`.
      if (isObject(result)) void upon(result, started.resolve, started.reject);
      else started.resolve(undefined);
    }
    get readable() {
      return this.#record.readable;
    }
    get writable() {
      return this.#record.writable;
    }
    static {
      tellBy((value) => #record in value);
    }
  }

  class TextEncoderStream {
    #stream;
    constructor() {
      const encoder = new TextEncoderType();
      // A chunk's last code unit when it is the first half of a surrogate pair, whose
      // second half may start the next chunk.
      let half = "";
      const put = (stream, text) => {
        if (text !== "")
          enqueueTransformed(stream, apply(encode, encoder, [text]));
      };
      this.#stream = transformOf(
        (stream, chunk) => {
          const text = apply(concatString, half, [chunk]);
          const last = text[text.length - 1];
          const cut = last >= "\ud800" && last <= "\udbff";
          half = cut ? last : "";
          put(stream, cut ? apply(sliceString, text, [0, -1]) : text);
        },
        // Half a pair alone is encoded as U+FFFD.
        (stream) => put(stream, half),
      );
    }
    get encoding() {
      this.#stream;
      return "utf-8";
    }
    get readable() {
      return this.#stream.readable;
    }
    get writable() {
      return this.#stream.writable;
    }
    static {
      tellBy((value) => #stream in value);
    }
  }

  class TextDecoderStream {
    #stream;
    #fatal;
    #ignoreBOM;
    constructor(label = "utf-8", options = undefined) {
      const name = apply(concatString, "", [label]);
      const init = dictionary(options, "options");
      const fatal = !!init.fatal,
        ignoreBOM = !!init.ignoreBOM;
      const decoder = new TextDecoderType(name, {
        __proto__: null,
        fatal,
        ignoreBOM,
      });
      this.#fatal = fatal;
      this.#ignoreBOM = ignoreBOM;
      const put = (stream, text) => {
        if (text !== "") enqueueTransformed(stream, text);
      };
      const streaming = { __proto__: null, stream: true };
      this.#stream = transformOf(
        (stream, chunk) => {
          // `decode` takes undefined for no bytes.
          if (chunk === undefined)
            throw new TypeErrorType(
              "A chunk must be a buffer or a view of one",
            );
          put(stream, apply(decode, decoder, [chunk, streaming]));
        },
        (stream) => put(stream, apply(decode, decoder, [])),
      );
    }
    get encoding() {
      this.#stream;
      return "utf-8";
    }
    get fatal() {
      return this.#fatal;
    }
    get ignoreBOM() {
      return this.#ignoreBOM;
    }
    get readable() {
      return this.#stream.readable;
    }
    get writable() {
      return this.#stream.writable;
    }
    static {
      tellBy((value) => #stream in value);
    }
  }

  // QueuingStrategyInit, whose one member is required and not checked further.
  const requiredMark = (init) => {
    const mark = dictionary(init, "init").highWaterMark;
    if (mark === undefined)
      throw new TypeErrorType("highWaterMark is required");
    return +mark;
  };
  // Every strategy of a kind gives the same function, named `size`.
  const { size: countSize } = { size: () => 1 };
  const { size: byteSize } = { size: (chunk) => chunk.byteLength };
  class CountQueuingStrategy {
    #highWaterMark;
    constructor(init) {
      this.#highWaterMark = requiredMark(init);
    }
    get highWaterMark() {
      return this.#highWaterMark;
    }
    get size() {
      this.#highWaterMark;
      return countSize;
    }
    static {
      tellBy((value) => #highWaterMark in value);
    }
  }
  class ByteLengthQueuingStrategy {
    #highWaterMark;
    constructor(init) {
      this.#highWaterMark = requiredMark(init);
    }
    get highWaterMark() {
      return this.#highWaterMark;
    }
    get size() {
      this.#highWaterMark;
      return byteSize;
    }
    static {
      tellBy((value) => #highWaterMark in value);
    }
  }

  const globals = {
    __proto__: null,
    WritableStream,
    WritableStreamDefaultWriter,
    WritableStreamDefaultController,
    TransformStream,
    TransformStreamDefaultController,
    TextEncoderStream,
    TextDecoderStream,
    CountQueuingStrategy,
    ByteLengthQueuingStrategy,
  };
  for (const name in globals) tagged(globals[name], name);
  const file = { __proto__: null, globals };
  // Last, so that a load that fails before its end leaves ReadableStream as it was.
  pipeWith({ __proto__: null, to: pipeTo, through: pipeThrough });
  return file;
};
