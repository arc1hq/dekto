(builtins, streams) => {
  // What body.js needs of a stream object. It loads after the bundle has run, so it keeps
  // the rules of streams.js, which it builds on.
  const { microtask, PromiseType, TypeErrorType } = builtins;
  const {
    acquire,
    canEnqueue,
    cancelStream,
    closeController,
    create,
    enqueue,
    errorStream,
    isStream,
    nothing,
    own,
    readInto,
    recordOf,
    tee,
    upon,
  } = streams;

  // `bodies` is what body.js gives: its sources' functions and captured built-ins.
  const internals = (bodies) => {
    const {
      abandon,
      ask,
      copyOf,
      isBytes,
      joinOf,
      lengthOf,
      max,
      maxBodyBytes,
      setBytes,
      tooLarge,
      Uint8ArrayType,
    } = bodies;

    // The stream of a source's bytes. Its mark is 0, so it asks only when a read waits, and
    // each chunk is what native had then.
    const streamFrom = (source) => {
      const pull = (controller) =>
        new PromiseType((resolve, reject) => {
          const give = (bytes, last) => {
            const empty = lengthOf(bytes) === 0;
            if (!empty && canEnqueue(controller)) enqueue(controller, bytes);
            if (last) {
              if (canEnqueue(controller)) closeController(controller);
            } else if (empty) return next();
            resolve(undefined);
          };
          const next = () => ask(source, false, give, reject);
          next();
        });
      const stream = create(
        {
          __proto__: null,
          pull: (controller) => own(pull(controller)),
          cancel: () => abandon(source),
        },
        0,
      );
      const record = recordOf(stream);
      if (source.state === "failed") errorStream(record, source.error);
      else source.broken = (error) => errorStream(record, error);
      return stream;
    };

    // Reads `stream` to its end into one array, at most as much as native gives a response.
    const collect = (stream, done, fail) => {
      const record = recordOf(stream),
        reader = acquire(record);
      let bytes = new Uint8ArrayType(0),
        size = 0;
      const add = (chunk) => {
        if (!isBytes(chunk))
          throw new TypeErrorType("A body's chunks must be Uint8Arrays");
        const needed = size + lengthOf(chunk);
        if (needed > maxBodyBytes) throw tooLarge();
        if (needed > lengthOf(bytes)) {
          const larger = new Uint8ArrayType(max(needed, size * 2));
          setBytes(larger, bytes, 0);
          bytes = larger;
        }
        setBytes(bytes, chunk, size);
        size = needed;
      };
      const next = () =>
        readInto(reader, {
          __proto__: null,
          chunk: (value) => {
            try {
              add(value);
            } catch (error) {
              fail(error);
              void upon(own(cancelStream(record, error)), nothing, nothing);
              return;
            }
            // Not from here, or a long queue would end as deep recursion.
            microtask(next);
          },
          close: () => done(joinOf(bytes, size)),
          error: fail,
        });
      next();
    };

    return {
      __proto__: null,
      collect,
      isDisturbed: (stream) => recordOf(stream).disturbed,
      isLocked: (stream) => recordOf(stream).reader !== undefined,
      isStream,
      // For a body that is read without its stream: as if one read had taken all of it.
      lock: (stream) => {
        const record = recordOf(stream);
        record.disturbed = true;
        acquire(record);
      },
      // Two streams of the same chunks. The second gets copies, so that changing a chunk of
      // one response changes nothing in its clone. Nothing is read before one of them is.
      split: (stream) =>
        tee(recordOf(stream), 0, (chunk) =>
          isBytes(chunk) ? (copyOf(chunk) ?? chunk) : chunk,
        ),
      streamFrom,
    };
  };
  return { __proto__: null, internals };
};
