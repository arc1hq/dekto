(builtins, needed) => {
  // WebSocket, as the WHATWG WebSockets standard defines it, with the two events it needs
  // that nothing else here has: MessageEvent and CloseEvent.
  //
  // Like streams.js, this file loads after the bundle has run, so it uses only syntax and the
  // built-ins it is given, has no template literals, and its lists and records have no
  // prototype. `needed` holds the native functions (session/socket_calls.rs), `trust` and
  // `headerList` of web.js, and the way to blob.js, which loads only for a message that is a
  // Blob. The session holds an open socket through its `deliver`, so no table here does.
  //
  // Where this leaves the standard:
  // - The second argument can also be `{ protocols, headers }`. The headers are fetch's.
  // - The `error` event has a `code` and a `message`, those of fetch.
  // - A message that is too large to send throws instead of ending the connection.
  // - A SharedArrayBuffer, or a view of one, cannot be sent.
  // - A MessageEvent has no source and no ports, as there is no MessagePort.
  const {
    define,
    setPrototype,
    prototypeOf,
    hasOwn,
    apply,
    iterator,
    tag,
    microtask,
    later,
    freeze,
    min,
    max,
    TypeErrorType,
    DOMExceptionType,
    concatString,
    sliceString,
    findText,
    wellFormed,
    EventType,
    EventTargetType,
    addListener,
    removeListener,
    dispatchEvent,
    URLType,
    parseUrl,
    hrefOf,
    protocolOf,
    originOf,
    HeadersType,
    Uint8ArrayType,
    isView,
    arrayTypeOf,
    bufferOf,
    offsetOf,
    bytesOf,
    bufferOfView,
    offsetOfView,
    bytesOfView,
    lengthOfBuffer,
    lengthOfShared,
  } = builtins;
  const { native, trust, headerList, anyBlob, blobs } = needed;

  const isObject = (value) =>
    (typeof value === "object" && value !== null) ||
    typeof value === "function";
  const newList = () => setPrototype([], null);
  const required = (count, name) => {
    if (count === 0)
      throw new TypeErrorType(
        apply(concatString, name, [" requires 1 argument, but only 0 present"]),
      );
  };
  const optionsOf = (value) => {
    if (value === undefined || value === null) return { __proto__: null };
    if (!isObject(value)) throw new TypeErrorType("options must be an object");
    return value;
  };
  // Web IDL DOMString and USVString, which throw for a Symbol.
  const domString = (value) => apply(concatString, "", [value]);
  const usvString = (value) => apply(wellFormed, domString(value), []);
  // Web IDL's `[Clamp] unsigned short`: the nearest whole number, the even one of two.
  const clampedShort = (value) => {
    const number = min(max(+value, 0), 65535),
      rest = number % 1,
      whole = number - rest;
    if (rest > 0.5 || (rest === 0.5 && whole % 2 === 1)) return whole + 1;
    // NaN counts as 0.
    return whole || 0;
  };
  const syntaxError = (message) => new DOMExceptionType(message, "SyntaxError");
  // The code of a native error, or undefined for an error of the engine.
  const codeOf = (error) =>
    isObject(error) && hasOwn(error, "code") ? error.code : undefined;

  // The items of the iterable `given`, whose iterator method is `method`.
  const itemsOf = (given, method, convert) => {
    // The loop would read the method again, which a getter can tell.
    const list = {
      __proto__: null,
      [iterator]: () => apply(method, given, []),
    };
    const items = newList();
    for (const item of list) items[items.length] = convert(item);
    return items;
  };
  // `sequence<DOMString> or DOMString`.
  const protocolsOf = (given) => {
    const method = isObject(given) ? given[iterator] : undefined;
    if (method !== undefined && method !== null)
      return itemsOf(given, method, domString);
    const one = newList();
    one[0] = domString(given);
    return one;
  };
  // The header pairs of `init`, which fetch's own class checks, as native takes them.
  const headersOf = (init) => {
    const pairs = headerList(new HeadersType(init)),
      flat = newList();
    for (let index = 0; index < pairs.length; index++) {
      flat[flat.length] = pairs[index][0];
      flat[flat.length] = pairs[index][1];
    }
    return flat;
  };
  // The constructor's second argument: what the standard takes there, or an object that is
  // not iterable and can hold both.
  const requestOf = (given) => {
    const request = {
      __proto__: null,
      protocols: newList(),
      headers: newList(),
    };
    if (given === undefined || given === null) return request;
    if (!isObject(given)) {
      request.protocols[0] = domString(given);
      return request;
    }
    const method = given[iterator];
    if (method !== undefined && method !== null) {
      request.protocols = itemsOf(given, method, domString);
      return request;
    }
    const { headers } = given;
    if (headers !== undefined) request.headers = headersOf(headers);
    const { protocols } = given;
    if (protocols !== undefined && protocols !== null)
      request.protocols = protocolsOf(protocols);
    return request;
  };
  // The address `text` names, with the scheme of a socket, and its origin.
  const addressOf = (text) => {
    const url = apply(parseUrl, URLType, [text]);
    if (url === null)
      throw syntaxError("The WebSocket URL is invalid or too long");
    const scheme = apply(protocolOf, url, []),
      secure = scheme === "wss:" || scheme === "https:";
    if (!secure && scheme !== "ws:" && scheme !== "http:")
      throw syntaxError("A WebSocket URL must start with wss: or ws:");
    const href = apply(hrefOf, url, []);
    if (apply(findText, href, ["#"]) !== -1)
      throw syntaxError("A WebSocket URL must not have a fragment");
    const named = (whole) =>
      (secure ? "wss:" : "ws:") + apply(sliceString, whole, [scheme.length]);
    return {
      __proto__: null,
      href: named(href),
      origin: named(apply(originOf, url, [])),
    };
  };

  // Whether `length`, the length getter of one type of buffer or view, takes `value`. An error
  // that says nothing about it, such as one for a full stack, is thrown on.
  const takes = (length, value) => {
    try {
      apply(length, value, []);
      return true;
    } catch (error) {
      if (prototypeOf(error) === TypeErrorType.prototype) return false;
      throw error;
    }
  };
  const noBytes = new Uint8ArrayType(0);
  // What native is to send for `data`: a string, or the bytes of a buffer, a view or a Blob as
  // they are now, not copied, and none once the buffer is detached or too short for the view.
  const messageOf = (data) => {
    if (!isObject(data)) return usvString(data);
    const view = isView(data),
      typed = view && apply(arrayTypeOf, data, []) !== undefined;
    let buffer = data;
    if (view) buffer = apply(typed ? bufferOf : bufferOfView, data, []);
    if (takes(lengthOfBuffer, buffer)) {
      if (view && !typed && !takes(bytesOfView, data)) return noBytes;
      const lengthOf = typed ? bytesOf : view ? bytesOfView : lengthOfBuffer;
      const length = apply(lengthOf, data, []);
      if (length === 0) return noBytes;
      const offset = view
        ? apply(typed ? offsetOf : offsetOfView, data, [])
        : 0;
      return new Uint8ArrayType(buffer, offset, length);
    }
    if (takes(lengthOfShared, buffer))
      throw new TypeErrorType("A SharedArrayBuffer cannot be sent");
    if (anyBlob() && blobs().isBlob(data)) return blobs().storageOf(data);
    return usvString(data);
  };

  class MessageEvent extends EventType {
    #data;
    #origin;
    #lastEventId;
    #ports;
    constructor(type, eventInitDict = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, "MessageEvent");
      const init = optionsOf(eventInitDict);
      super(type, init);
      // Read once each, in the order of Web IDL.
      const { data, lastEventId, origin, ports, source } = init;
      this.#data = data === undefined ? null : data;
      this.#lastEventId =
        lastEventId === undefined ? "" : domString(lastEventId);
      this.#origin = origin === undefined ? "" : usvString(origin);
      if (ports !== undefined) {
        const method = isObject(ports) ? ports[iterator] : undefined;
        if (method === undefined || method === null)
          throw new TypeErrorType("ports must be an iterable object");
        itemsOf(ports, method, () => {
          throw new TypeErrorType("There is no MessagePort to put in ports");
        });
      }
      if (source !== undefined && source !== null)
        throw new TypeErrorType("source must be null");
    }
    get data() {
      return this.#data;
    }
    get origin() {
      return this.#origin;
    }
    get lastEventId() {
      return this.#lastEventId;
    }
    get source() {
      // For the error of every getter when `this` is no MessageEvent.
      this.#data;
      return null;
    }
    get ports() {
      if (this.#ports === undefined) this.#ports = freeze([]);
      return this.#ports;
    }
  }

  class CloseEvent extends EventType {
    #code;
    #reason;
    #wasClean;
    constructor(type, eventInitDict = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, "CloseEvent");
      const init = optionsOf(eventInitDict);
      super(type, init);
      const { code, reason, wasClean } = init;
      // Web IDL's `unsigned short` wraps around.
      this.#code = code & 0xffff;
      this.#reason = reason === undefined ? "" : usvString(reason);
      this.#wasClean = !!wasClean;
    }
    get wasClean() {
      return this.#wasClean;
    }
    get code() {
      return this.#code;
    }
    get reason() {
      return this.#reason;
    }
  }

  const CONNECTING = 0,
    OPEN = 1,
    CLOSING = 2,
    CLOSED = 3;

  class WebSocket extends EventTargetType {
    #url;
    #origin;
    // Native's name for the connection, until it has ended. None when native refused it.
    #token;
    #state = CONNECTING;
    #protocol = "";
    #binaryType = "blob";
    // `bufferedAmount`, and whether the running code has seen it: only its own `send` changes it
    // until that code has returned, as in a browser.
    #amount = 0;
    #counted = false;
    // The handlers by event type, each with the listener that stands for it.
    #handlers = { __proto__: null };

    constructor(url, protocols = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, "WebSocket");
      super();
      const text = usvString(url);
      const request = requestOf(protocols);
      const { href, origin } = addressOf(text);
      this.#url = href;
      this.#origin = origin;
      try {
        this.#token = native.open(
          href,
          request.protocols,
          request.headers,
          (kind, value) => this.#deliver(kind, value),
        );
      } catch (error) {
        const code = codeOf(error);
        if (code === undefined) throw error;
        // The URL and the headers have been checked, so this is about the protocols.
        if (code === "invalid_argument")
          throw syntaxError(
            "A subprotocol is invalid or is there twice, or there are too many",
          );
        const { message } = error;
        // After the app has set its handlers, as if the connection had failed.
        later(() => this.#end(1006, "", code, message), 0);
      }
    }

    get url() {
      return this.#url;
    }
    get readyState() {
      return this.#state;
    }
    get bufferedAmount() {
      this.#count();
      return this.#amount;
    }
    get extensions() {
      // For the error of every getter when `this` is no WebSocket.
      this.#state;
      return "";
    }
    get protocol() {
      return this.#protocol;
    }
    get binaryType() {
      return this.#binaryType;
    }
    set binaryType(value) {
      const type = domString(value);
      if (type === "blob" || type === "arraybuffer") this.#binaryType = type;
    }
    get onopen() {
      return this.#handler("open");
    }
    set onopen(value) {
      this.#handle("open", value);
    }
    get onmessage() {
      return this.#handler("message");
    }
    set onmessage(value) {
      this.#handle("message", value);
    }
    get onerror() {
      return this.#handler("error");
    }
    set onerror(value) {
      this.#handle("error", value);
    }
    get onclose() {
      return this.#handler("close");
    }
    set onclose(value) {
      this.#handle("close", value);
    }

    send(data) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, "send");
      const message = messageOf(data);
      if (this.#state === CONNECTING)
        throw new DOMExceptionType(
          "The WebSocket is not open yet",
          "InvalidStateError",
        );
      this.#count();
      try {
        this.#amount += native.send(this.#token, message);
      } catch (error) {
        const code = codeOf(error);
        if (code === undefined) throw error;
        throw describe(
          new TypeErrorType("The message is too large to send"),
          "code",
          code,
        );
      }
    }

    close(code = undefined, reason = undefined) {
      let status = code === undefined ? null : clampedShort(code);
      const text = reason === undefined ? "" : usvString(reason);
      if (
        status !== null &&
        status !== 1000 &&
        !(status >= 3000 && status <= 4999)
      )
        throw new DOMExceptionType(
          "The close code must be 1000 or from 3000 to 4999",
          "InvalidAccessError",
        );
      // A close frame has no reason without a code.
      if (status === null && text !== "") status = 1000;
      const closing = this.#state === CONNECTING || this.#state === OPEN;
      try {
        // Native checks the reason's length for a socket that is over too.
        native.close(closing ? this.#token : undefined, status, text);
      } catch (error) {
        if (codeOf(error) === undefined) throw error;
        throw syntaxError("The close reason is longer than 123 bytes");
      }
      if (closing) this.#state = CLOSING;
    }

    #count() {
      if (this.#counted || this.#token === undefined) return;
      this.#amount = native.buffered(this.#token);
      this.#counted = true;
      microtask(() => {
        this.#counted = false;
      });
    }

    #handler(type) {
      const entry = this.#handlers[type];
      return entry === undefined ? null : entry.handler;
    }
    // A handler keeps its place among the listeners while it changes, and loses it as null.
    #handle(type, value) {
      const entry = this.#handlers[type];
      if (!isObject(value)) {
        if (entry === undefined) return;
        apply(removeListener, this, [type, entry.listener]);
        this.#handlers[type] = undefined;
        return;
      }
      if (entry !== undefined) {
        entry.handler = value;
        return;
      }
      const added = {
        __proto__: null,
        handler: value,
        listener: (event) => {
          // An object that is no function is kept and never called, as Web IDL has it.
          if (typeof added.handler === "function")
            apply(added.handler, this, [event]);
        },
      };
      this.#handlers[type] = added;
      apply(addListener, this, [type, added.listener]);
    }

    // What native calls, once for each event and in a turn of its own. After `close` it has
    // only the end to tell, so every other event finds the socket as it was.
    #deliver(kind, value) {
      if (kind === "message") {
        const data =
          typeof value === "string" || this.#binaryType === "arraybuffer"
            ? value
            : blobs().newBlob(new Uint8ArrayType(value), "");
        const init = { __proto__: null, data, origin: this.#origin };
        this.#dispatch(new MessageEvent("message", init));
      } else if (kind === "open") {
        this.#state = OPEN;
        this.#protocol = value;
        this.#dispatch(new EventType("open"));
      } else {
        this.#amount = value.buffered;
        this.#end(value.code, value.reason, value.error, value.message);
      }
    }
    // `error` is the code of the failure, or null when the connection closed in order.
    #end(code, reason, error, message) {
      this.#state = CLOSED;
      this.#token = undefined;
      if (error !== null) {
        const event = new EventType("error");
        describe(event, "code", error);
        describe(
          event,
          "message",
          apply(concatString, "WebSocket failed: ", [message]),
        );
        this.#dispatch(event);
      }
      const wasClean = error === null;
      this.#dispatch(
        new CloseEvent("close", { __proto__: null, code, reason, wasClean }),
      );
    }
    #dispatch(event) {
      apply(dispatchEvent, this, [trust(event)]);
    }
  }

  const describe = (object, key, value) =>
    define(object, key, {
      __proto__: null,
      value,
      writable: true,
      enumerable: true,
      configurable: true,
    });
  const states = { __proto__: null, CONNECTING, OPEN, CLOSING, CLOSED };
  for (const name in states) {
    const constant = { __proto__: null, value: states[name], enumerable: true };
    define(WebSocket, name, constant);
    define(WebSocket.prototype, name, constant);
  }
  const globals = { __proto__: null, WebSocket, MessageEvent, CloseEvent };
  for (const name in globals)
    define(globals[name].prototype, tag, {
      __proto__: null,
      value: name,
      configurable: true,
    });
  return { __proto__: null, globals };
};
