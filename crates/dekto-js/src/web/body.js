(web, tools) => {
  // The bodies of fetch's requests and responses. web.js calls this before the bundle runs,
  // with the native helpers and what it has itself captured or defined. Like web.js, it
  // captures everything it calls later here, so nothing a bundle patches changes it.
  //
  // What needs a stream object is in body-streams.js, which loads when a bundle first looks
  // at `body`, clones a response that is still arriving or makes one from a stream. An app
  // that only calls `text()` and the like never loads it. blob.js and multipart.js, which know
  // what a Blob and a FormData hold, are never loaded to find out that a body is neither.
  const { formSerialize, maxBodyBytes, utf8Decode, utf8Encode } = web;
  const {
    cancel,
    coded,
    failure,
    isParams,
    limited,
    onAbort,
    pairsOf,
    react,
    reasonOf,
    sizeOf,
    usvString,
  } = tools;
  const apply = Reflect.apply,
    isView = ArrayBuffer.isView,
    max = Math.max,
    parseJson = JSON.parse,
    stringValue = String.prototype.valueOf,
    deref = WeakRef.prototype.deref,
    PromiseType = Promise,
    TypeErrorType = TypeError,
    Uint8ArrayType = Uint8Array,
    WeakRefType = WeakRef;
  const getter = (object, key) =>
    Object.getOwnPropertyDescriptor(object, key).get;
  const typedArray = Object.getPrototypeOf(Uint8Array.prototype);
  const typedTag = getter(typedArray, Symbol.toStringTag),
    typedBuffer = getter(typedArray, "buffer"),
    typedOffset = getter(typedArray, "byteOffset"),
    typedLength = getter(typedArray, "byteLength"),
    typedSet = typedArray.set,
    viewBuffer = getter(DataView.prototype, "buffer"),
    viewOffset = getter(DataView.prototype, "byteOffset"),
    viewLength = getter(DataView.prototype, "byteLength"),
    bufferLength = getter(ArrayBuffer.prototype, "byteLength");

  // A copy of the bytes of an ArrayBuffer or a view of one (none when detached), or null
  // for a SharedArrayBuffer and views of one, which WebIDL's BufferSource excludes.
  const copyOf = (source) => {
    const view = isView(source),
      typed = view && apply(typedTag, source, []) !== undefined;
    const buffer = view
      ? apply(typed ? typedBuffer : viewBuffer, source, [])
      : source;
    let size;
    try {
      size = apply(bufferLength, buffer, []);
    } catch (_) {
      return null;
    }
    let offset = 0,
      length = size;
    if (view && size !== 0) {
      offset = apply(typed ? typedOffset : viewOffset, source, []);
      length = apply(typed ? typedLength : viewLength, source, []);
    }
    const copy = new Uint8ArrayType(length);
    if (length !== 0)
      apply(typedSet, copy, [new Uint8ArrayType(buffer, offset, length)]);
    return copy;
  };
  const isStringObject = (value) => {
    try {
      apply(stringValue, value, []);
      return true;
    } catch (_) {
      return false;
    }
  };
  const encoded = (text) => limited(() => utf8Encode(text));
  const tooLarge = () =>
    coded(
      "Network request failed: the request or response is too large",
      "too_large",
    );

  // Where the bytes of a body come from. Its `state` is
  // - "here": `bytes` has all of them, over a whole ArrayBuffer this closure owns;
  // - "open": native has more. `read` asks for it, and `signal` can end it early;
  // - "failed": it broke off with `error`;
  // - "gone": the bytes were handed out, or nobody wants them.
  //
  // Native cancels a response once its `read` is freed, so whoever wants the bytes keeps
  // the source, and nothing else may: the engine's promise of the body's end and the
  // signal's step know it only weakly, and a source lets go of both when its body ends.
  const sourceOf = (state, bytes) => ({
    __proto__: null,
    state,
    bytes,
    error: undefined,
    read: null,
    token: 0,
    signal: null,
    // Takes the error of the ask that waits for an answer, if one does.
    fail: null,
    // Takes the same error for the stream made over this source, if one was.
    broken: null,
  });
  const end = (source, state) => {
    source.state = state;
    source.bytes = null;
    source.read = null;
    source.signal = null;
    source.fail = null;
    source.broken = null;
  };
  const breakOff = (source, error) => {
    const { broken, fail } = source;
    end(source, "failed");
    source.error = error;
    if (broken !== null) broken(error);
    if (fail !== null) fail(error);
  };
  // Nobody wants the rest.
  const abandon = (source) => {
    const { state, token } = source;
    end(source, "gone");
    if (state === "open") cancel(token);
  };
  // Asks for all the bytes not handed out yet, or for the next ones, and gives them to
  // `done(bytes, last)` or the error to `fail`. One ask at a time: the caller waits for the
  // answer of the one before. While it waits, the engine's promise keeps the source.
  const ask = (source, all, done, fail) => {
    if (source.state === "here") {
      const { bytes } = source;
      end(source, "gone");
      return done(bytes, true);
    }
    if (source.state === "failed") return fail(source.error);
    const broke = (error) => {
      if (source.state === "open") breakOff(source, failure(error));
    };
    source.fail = fail;
    try {
      react(
        source.read(all),
        (part) => {
          if (source.state !== "open") return;
          source.fail = null;
          if (part.end) end(source, "gone");
          done(new Uint8ArrayType(part.bytes), part.end);
        },
        broke,
      );
    } catch (error) {
      broke(error);
    }
  };

  // A body is a record no bundle can reach: where its bytes come from, and the stream object
  // the bundle sees, once there is one. A stream the bundle made, and either half of a
  // `tee`, has no source here. A null body has neither, and is never used.
  const bodyOf = (source, stream) => ({
    __proto__: null,
    source,
    stream,
    used: false,
  });
  const bodyWith = (bytes) => bodyOf(sourceOf("here", bytes), null);
  const isNull = (body) => body.source === null && body.stream === null;

  // What load.js gives: `streams`, `blobs` and `forms` load a file and return its inside, and
  // `anyStream` and `anyBlob` say whether an object of that file can exist.
  let later, functions;
  const streams = () => {
    functions ??= later.streams()({
      __proto__: null,
      abandon,
      ask,
      copyOf,
      isBytes: (value) => apply(typedTag, value, []) === "Uint8Array",
      joinOf: (bytes, size) =>
        size === lengthOf(bytes)
          ? bytes
          : copyOf(new Uint8ArrayType(apply(typedBuffer, bytes, []), 0, size)),
      lengthOf,
      max,
      maxBodyBytes,
      setBytes: (target, bytes, offset) =>
        apply(typedSet, target, [bytes, offset]),
      tooLarge,
      Uint8ArrayType,
    });
    return functions;
  };
  const lengthOf = (bytes) => apply(typedLength, bytes, []);

  const isUsed = (body) =>
    body.used || (body.stream !== null && streams().isDisturbed(body.stream));
  const refuseUnusable = (body) => {
    if (isUsed(body)) throw new TypeErrorType("Body has already been consumed");
    if (body.stream !== null && streams().isLocked(body.stream))
      throw new TypeErrorType("The body is locked to a reader");
  };
  // Making the stream asks native for nothing; only a read of it does.
  const streamOf = (body) => {
    if (body.stream === null && body.source !== null) {
      const stream = streams().streamFrom(body.source);
      if (body.used) streams().lock(stream);
      body.stream = stream;
    }
    return body.stream;
  };

  // The bytes and the type of a Blob or a FormData, or null for another object. A Blob's are
  // copied, because it never changes and what reads a body may keep the array. Neither is
  // put together if it is too large for a request.
  const extractBlob = (value) => {
    const { isBlob, isForm, storageOf, typeOf } = later.blobs();
    if (isForm(value)) {
      const { encodeForm } = later.forms();
      const { bytes, type } = limited(() => encodeForm(value, maxBodyBytes));
      return { __proto__: null, body: bodyWith(bytes), type };
    }
    if (!isBlob(value)) return null;
    const bytes = storageOf(value);
    if (lengthOf(bytes) > maxBodyBytes) throw tooLarge();
    const type = typeOf(value) || null;
    return { __proto__: null, body: bodyWith(copyOf(bytes)), type };
  };
  // The Fetch standard's "extract" for what has its bytes: those and the default
  // Content-Type. An object that is not a string, URLSearchParams, Blob, FormData or buffer is
  // refused, not stringified.
  const extract = (value) => {
    if (typeof value === "function")
      throw new TypeErrorType("The body must not be a function");
    if (typeof value === "object") {
      if (isParams(value))
        return {
          __proto__: null,
          body: bodyWith(encoded(formSerialize(pairsOf(value)))),
          type: "application/x-www-form-urlencoded;charset=UTF-8",
        };
      if (isView(value) || sizeOf(value) >= 0) {
        const bytes = copyOf(value);
        if (bytes === null)
          throw new TypeErrorType("A SharedArrayBuffer cannot be a body");
        return { __proto__: null, body: bodyWith(bytes), type: null };
      }
      const extracted = later.anyBlob() ? extractBlob(value) : null;
      if (extracted !== null) return extracted;
      if (!isStringObject(value))
        throw new TypeErrorType(
          "The body must be a string, an ArrayBuffer, an ArrayBufferView, a Blob, a FormData or URLSearchParams",
        );
      value = apply(stringValue, value, []);
    }
    return {
      __proto__: null,
      body: bodyWith(encoded(usvString(value))),
      type: "text/plain;charset=UTF-8",
    };
  };
  // The same for a response, whose body may also be a stream.
  const extractForResponse = (value) => {
    if (!later.anyStream() || !streams().isStream(value)) return extract(value);
    const body = bodyOf(null, value);
    refuseUnusable(body);
    return { __proto__: null, body, type: null };
  };

  // Takes the body for one read: a second read of a body is refused, and a null body
  // reads as empty every time.
  const consume = (read, convert) =>
    new PromiseType((resolve, reject) => {
      const body = read();
      refuseUnusable(body);
      const done = (bytes) => {
        try {
          resolve(convert(bytes));
        } catch (error) {
          reject(error);
        }
      };
      if (isNull(body)) return done(new Uint8ArrayType(0));
      body.used = true;
      if (body.source === null)
        return streams().collect(body.stream, done, reject);
      // Nothing was read from a stream made over the source, so all of it is still there.
      if (body.stream !== null) streams().lock(body.stream);
      ask(body.source, true, done, reject);
    });
  const text = (bytes) => utf8Decode(bytes, false, true);

  return {
    __proto__: null,
    encoded: (text) => bodyWith(encoded(text)),
    extract,
    extractForResponse,
    isNull,
    isUsed,
    nullBody: () => bodyOf(null, null),
    streamOf,
    // What is left of a body that has its bytes, as fetch and a new Request take it.
    takeBytes: (body) => {
      refuseUnusable(body);
      if (isNull(body)) return null;
      const { bytes } = body.source;
      end(body.source, "gone");
      body.used = true;
      return bytes;
    },
    bodyWith,
    clone: (body) => {
      refuseUnusable(body);
      const { source } = body;
      if (isNull(body)) return bodyOf(null, null);
      if (source?.state === "here") return bodyWith(copyOf(source.bytes));
      if (source?.state === "failed") {
        const failed = sourceOf("failed", null);
        failed.error = source.error;
        return bodyOf(failed, null);
      }
      // Both read what comes from here on through a `tee`, as the standard has it.
      const branches = streams().split(streamOf(body));
      body.source = null;
      body.stream = branches[0];
      return bodyOf(null, branches[1]);
    },
    text: (read) => consume(read, text),
    json: (read) => consume(read, (bytes) => parseJson(text(bytes))),
    bytes: (read) => consume(read, (bytes) => bytes),
    arrayBuffer: (read) =>
      consume(read, (bytes) => apply(typedBuffer, bytes, [])),
    // A Blob of the body, whose type is the last Content-Type of `headers`.
    blob: (read, headers) =>
      consume(read, (bytes) => {
        const { newBlob, typeFrom } = later.blobs();
        const list = headers();
        let type = "";
        for (let index = 0; index < list.length; index++)
          if (list[index][0] === "content-type")
            type = typeFrom(list[index][1]);
        return newBlob(bytes, type);
      }),
    formData: (read) =>
      new PromiseType(() => {
        read();
        throw coded(
          "Reading a body as FormData is not supported",
          "unsupported",
        );
      }),

    // The body that follows `head`, the native head of request `token`. `signal` is the
    // request's own, which only the source keeps, so aborting what it follows reaches a body
    // that is still wanted and keeps none that is not.
    arriving: (head, token, signal) => {
      const source = sourceOf("open", null);
      source.read = head.read;
      source.token = token;
      source.signal = signal;
      // The functions below must not mention `source`, or they would keep it.
      const weak = new WeakRefType(source);
      const unfinished = () => {
        const found = apply(deref, weak, []);
        return found?.state === "open" ? found : null;
      };
      react(
        head.whole,
        (part) => {
          const arrived = unfinished();
          if (arrived === null) return;
          end(arrived, "here");
          arrived.bytes = new Uint8ArrayType(part.bytes);
        },
        (error) => {
          const broke = unfinished();
          if (broke !== null) breakOff(broke, failure(error));
        },
      );
      onAbort(signal, () => {
        const aborted = unfinished();
        if (aborted === null) return;
        const reason = reasonOf(aborted.signal);
        cancel(aborted.token);
        breakOff(aborted, reason);
      });
      return bodyOf(source, null);
    },
    // Ends request `token`, whose response has no body for JS. If native says that bytes
    // follow all the same, it is cancelled. If none do, it is over as soon as native has
    // seen the end, and a cancel would only close a connection the next request could use.
    ignore: (head, token) => {
      if (head.body) return void cancel(token);
      const { read, whole } = head;
      const keep = () => void read;
      react(whole, keep, keep);
    },
    connect: (given) => {
      later = given;
    },
  };
};
