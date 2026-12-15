(web, send, cancel, bodies) => {
  // The web globals. `web` holds the native helpers (web.rs), `send` and `cancel` are
  // fetch's request primitive (session/http_calls.rs), and `bodies` is body.js; they all
  // stay in this closure. It returns how body.js gets at the streams that load later.
  // Everything this file calls later is captured here, before the bundle runs, so a
  // bundle that patches a prototype or replaces a global cannot change how these work.
  const { parseUrl, setUrl, formParse, formSerialize, utf8Encode, utf8Decode } =
    web;
  const define = Object.defineProperty,
    descriptor = Object.getOwnPropertyDescriptor,
    prototypeOf = Object.getPrototypeOf,
    setPrototype = Object.setPrototypeOf,
    ownKeys = Reflect.ownKeys,
    apply = Reflect.apply;
  const iterator = Symbol.iterator,
    tag = Symbol.toStringTag;
  const ErrorType = Error,
    TypeErrorType = TypeError,
    RangeErrorType = RangeError,
    PromiseType = Promise,
    DOMExceptionType = DOMException,
    WeakRefType = WeakRef,
    Uint8ArrayType = Uint8Array;
  const typeErrorPrototype = TypeError.prototype,
    rangeErrorPrototype = RangeError.prototype;
  const later = setTimeout,
    microtask = queueMicrotask,
    now = performance.now;
  const deref = WeakRef.prototype.deref,
    sort = Array.prototype.sort,
    wellFormed = String.prototype.toWellFormed,
    charCode = String.prototype.charCodeAt,
    fromCharCode = String.fromCharCode,
    sliceString = String.prototype.slice,
    concatString = String.prototype.concat,
    isView = ArrayBuffer.isView,
    notANumber = Number.isNaN,
    max = Math.max,
    min = Math.min,
    then = Promise.prototype.then,
    stringifyJson = JSON.stringify,
    lowerCase = String.prototype.toLowerCase,
    upperCase = String.prototype.toUpperCase;
  const getter = (object, key) => descriptor(object, key).get;
  const typedArray = prototypeOf(Uint8Array.prototype);
  const typedTag = getter(typedArray, tag),
    typedBuffer = getter(typedArray, "buffer"),
    typedOffset = getter(typedArray, "byteOffset"),
    typedLength = getter(typedArray, "byteLength"),
    typedSet = typedArray.set,
    viewBuffer = getter(DataView.prototype, "buffer"),
    viewOffset = getter(DataView.prototype, "byteOffset"),
    viewLength = getter(DataView.prototype, "byteLength"),
    bufferLength = getter(ArrayBuffer.prototype, "byteLength"),
    sharedLength = getter(SharedArrayBuffer.prototype, "byteLength");
  const iteratorPrototype = prototypeOf(prototypeOf([][iterator]()));
  // Lets AbortSignal construct itself; nothing outside this closure holds it.
  const internal = {};

  // What a template literal of `parts` makes, which the engine joins by calling
  // `String.prototype.concat`: a bundle can patch that. Throws for a Symbol, as one does.
  const joined = (...parts) => apply(concatString, "", parts);
  // Appends without [[Set]], so a setter a bundle puts on Array.prototype never runs. A
  // descriptor has no prototype, so that no `get` or `set` is found on Object.prototype.
  const append = (list, value) =>
    define(list, list.length, {
      __proto__: null,
      value,
      writable: true,
      enumerable: true,
      configurable: true,
    });
  const required = (count, needed, name) => {
    if (count >= needed) return;
    const wanted = joined(needed, needed === 1 ? " argument" : " arguments");
    throw new TypeErrorType(
      joined(name, " requires ", wanted, ", but only ", count, " present"),
    );
  };
  // WebIDL DOMString and USVString, which throw for a Symbol.
  const domString = (value) => apply(concatString, "", [value]);
  const usvString = (value) => apply(wellFormed, domString(value), []);
  // An absent dictionary reads as no members, never as Object.prototype's.
  const dictionary = (value, name) => {
    if (value === undefined || value === null) return { __proto__: null };
    if (typeof value !== "object" && typeof value !== "function")
      throw new TypeErrorType(joined(name, " must be an object"));
    return value;
  };
  const isError = (error, prototype) =>
    error !== null &&
    typeof error === "object" &&
    prototypeOf(error) === prototype;
  // An exception in a listener does not stop the dispatch: it is reported as a task's
  // uncaught exception is, from a microtask.
  const report = (error) =>
    microtask(() => {
      throw error;
    });
  const finish = (type, name) => {
    define(type.prototype, tag, { value: name, configurable: true });
    define(globalThis, name, {
      value: type,
      writable: true,
      configurable: true,
    });
  };

  const NONE = 0,
    CAPTURING_PHASE = 1,
    AT_TARGET = 2,
    BUBBLING_PHASE = 3;
  let trust, dispatch, listenerCount, addListener, removeListener, fire;

  class Event {
    #type;
    #bubbles;
    #cancelable;
    #composed;
    #timeStamp = now();
    #target = null;
    #currentTarget = null;
    #phase = NONE;
    #canceled = false;
    #stop = false;
    #stopImmediate = false;
    #passive = false;
    #dispatching = false;
    #trusted = false;
    constructor(type, eventInitDict = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "Event");
      this.#type = domString(type);
      const init = dictionary(eventInitDict, "eventInitDict");
      this.#bubbles = !!init.bubbles;
      this.#cancelable = !!init.cancelable;
      this.#composed = !!init.composed;
    }
    get type() {
      return this.#type;
    }
    get target() {
      return this.#target;
    }
    get srcElement() {
      return this.#target;
    }
    get currentTarget() {
      return this.#currentTarget;
    }
    composedPath() {
      return this.#currentTarget === null ? [] : [this.#currentTarget];
    }
    get eventPhase() {
      return this.#phase;
    }
    stopPropagation() {
      this.#stop = true;
    }
    get cancelBubble() {
      return this.#stop;
    }
    set cancelBubble(value) {
      if (value) this.#stop = true;
    }
    stopImmediatePropagation() {
      this.#stop = true;
      this.#stopImmediate = true;
    }
    get bubbles() {
      return this.#bubbles;
    }
    get cancelable() {
      return this.#cancelable;
    }
    get returnValue() {
      return !this.#canceled;
    }
    set returnValue(value) {
      if (!value) this.#cancel();
    }
    preventDefault() {
      this.#cancel();
    }
    #cancel() {
      if (this.#cancelable && !this.#passive) this.#canceled = true;
    }
    get defaultPrevented() {
      return this.#canceled;
    }
    get composed() {
      return this.#composed;
    }
    get isTrusted() {
      return this.#trusted;
    }
    get timeStamp() {
      return this.#timeStamp;
    }
    static {
      trust = (event) => {
        event.#trusted = true;
        return event;
      };
      // There is no tree, so the target is the whole path: its capturing listeners run,
      // then its other ones, as the DOM standard runs them at the target.
      dispatch = (target, event, listeners) => {
        if (!(#type in event))
          throw new TypeErrorType("dispatchEvent requires an Event");
        if (event.#dispatching)
          throw new DOMExceptionType(
            "The event is already being dispatched.",
            "InvalidStateError",
          );
        event.#dispatching = true;
        event.#target = target;
        event.#currentTarget = target;
        event.#phase = AT_TARGET;
        const list = listeners[event.#type];
        if (list !== undefined) {
          const snapshot = [];
          for (let index = 0; index < list.length; index++)
            append(snapshot, list[index]);
          invoke(target, event, snapshot, list, true);
          invoke(target, event, snapshot, list, false);
        }
        event.#phase = NONE;
        event.#currentTarget = null;
        event.#dispatching = false;
        event.#stop = false;
        event.#stopImmediate = false;
        return !event.#canceled;
      };
      const invoke = (target, event, snapshot, list, capture) => {
        for (let index = 0; index < snapshot.length; index++) {
          if (event.#stop) return;
          const listener = snapshot[index];
          if (listener.removed || listener.capture !== capture) continue;
          if (listener.once) remove(target, list, listener);
          event.#passive = listener.passive;
          try {
            const callback = listener.callback;
            if (typeof callback === "function")
              apply(callback, target, [event]);
            else apply(callback.handleEvent, callback, [event]);
          } catch (error) {
            report(error);
          }
          event.#passive = false;
          if (event.#stopImmediate) return;
        }
      };
    }
  }
  define(Event, "NONE", { value: NONE, enumerable: true });
  define(Event, "CAPTURING_PHASE", {
    value: CAPTURING_PHASE,
    enumerable: true,
  });
  define(Event, "AT_TARGET", { value: AT_TARGET, enumerable: true });
  define(Event, "BUBBLING_PHASE", { value: BUBBLING_PHASE, enumerable: true });
  define(Event.prototype, "NONE", { value: NONE, enumerable: true });
  define(Event.prototype, "CAPTURING_PHASE", {
    value: CAPTURING_PHASE,
    enumerable: true,
  });
  define(Event.prototype, "AT_TARGET", { value: AT_TARGET, enumerable: true });
  define(Event.prototype, "BUBBLING_PHASE", {
    value: BUBBLING_PHASE,
    enumerable: true,
  });

  // Removes `listener` from `list` (linear in the listeners of one type and target).
  const remove = (target, list, listener) => {
    listener.removed = true;
    let kept = 0;
    for (let index = 0; index < list.length; index++)
      if (list[index] !== listener) list[kept++] = list[index];
    list.length = kept;
    if (listener.type === "abort") listenerCount(target, -1);
  };
  const callbackOf = (callback) => {
    if (callback === undefined || callback === null) return null;
    if (typeof callback !== "object" && typeof callback !== "function")
      throw new TypeErrorType("The listener must be an object or a function");
    return callback;
  };
  const captureOf = (options) =>
    typeof options === "object" || typeof options === "function"
      ? options !== null && !!options.capture
      : !!options;
  let follow, unfollow, onAbort, abortedOf, reasonOf, dependentOf;

  class EventTarget {
    #listeners = { __proto__: null };
    addEventListener(type, callback, options = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "addEventListener");
      type = domString(type);
      callback = callbackOf(callback);
      const capture = captureOf(options);
      let once = false,
        passive = false,
        signal;
      if (
        options !== null &&
        (typeof options === "object" || typeof options === "function")
      ) {
        once = !!options.once;
        passive = !!options.passive;
        signal = options.signal;
        if (signal !== undefined && abortedOf(signal) === undefined)
          throw new TypeErrorType("signal must be an AbortSignal");
      }
      if ((signal !== undefined && abortedOf(signal)) || callback === null)
        return;
      addListener(this, type, callback, capture, once, passive, signal);
    }
    removeEventListener(type, callback, options = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "removeEventListener");
      type = domString(type);
      callback = callbackOf(callback);
      removeListener(this, type, callback, captureOf(options));
    }
    dispatchEvent(event) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "dispatchEvent");
      return dispatch(this, event, this.#listeners);
    }
    static {
      addListener = (
        target,
        type,
        callback,
        capture,
        once,
        passive,
        signal,
      ) => {
        let list = target.#listeners[type];
        if (list === undefined) list = target.#listeners[type] = [];
        for (let index = 0; index < list.length; index++)
          if (
            list[index].callback === callback &&
            list[index].capture === capture
          )
            return;
        const listener = {
          type,
          callback,
          capture,
          once,
          passive,
          removed: false,
        };
        append(list, listener);
        if (type === "abort") listenerCount(target, 1);
        if (signal !== undefined)
          follow(signal, () => {
            if (!listener.removed) remove(target, list, listener);
          });
      };
      removeListener = (target, type, callback, capture) => {
        const list = target.#listeners[type];
        if (list === undefined || callback === null) return;
        for (let index = 0; index < list.length; index++)
          if (
            list[index].callback === callback &&
            list[index].capture === capture
          )
            return remove(target, list, list[index]);
      };
      fire = (target, event) => dispatch(target, event, target.#listeners);
    }
  }

  let abortSignal, link;
  // Each `any` call's number, so a source listed twice is linked once.
  let linkRound = 0;
  class AbortSignal extends EventTarget {
    #aborted = false;
    #reason;
    #handler = null;
    #handlerListener = null;
    // Steps that run when this aborts, before its listeners (a listener's `signal`).
    #algorithms = [];
    // An `any` signal follows its sources, never another `any` signal.
    #dependent = false;
    #sources = [];
    // What this signal's sources hold it by. While it has abort listeners or algorithms
    // they hold it strongly, so they still fire after the bundle drops it; otherwise only
    // weakly, so a source that lives long does not keep every `any` made from it.
    #links = [];
    #holds = 0;
    #dependents = [];
    #pruneAt = 8;
    #linkRound = 0;
    constructor(...key) {
      if (key[0] !== internal) throw new TypeErrorType("Illegal constructor");
      super();
    }
    static abort(reason = undefined) {
      const signal = new AbortSignal(internal);
      abortSignal(signal, reason);
      return signal;
    }
    static timeout(milliseconds) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "AbortSignal.timeout");
      const delay = +milliseconds;
      if (notANumber(delay) || delay === Infinity || delay === -Infinity)
        throw new TypeErrorType("The timeout must be a finite number");
      const whole = delay - (delay % 1);
      if (whole < 0 || whole > 9007199254740991)
        throw new TypeErrorType("The timeout is out of range");
      const signal = new AbortSignal(internal);
      later(
        () =>
          abortSignal(
            signal,
            new DOMExceptionType("signal timed out", "TimeoutError"),
          ),
        whole,
      );
      return signal;
    }
    static any(signals) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "AbortSignal.any");
      if (typeof signals !== "object" || signals === null)
        throw new TypeErrorType("AbortSignal.any requires an iterable");
      const list = [];
      for (const signal of signals) {
        if (abortedOf(signal) === undefined)
          throw new TypeErrorType("AbortSignal.any accepts only AbortSignals");
        append(list, signal);
      }
      return dependentOf(list);
    }
    get aborted() {
      return this.#aborted;
    }
    get reason() {
      return this.#reason;
    }
    throwIfAborted() {
      if (this.#aborted) throw this.#reason;
    }
    get onabort() {
      return this.#handler;
    }
    set onabort(value) {
      value =
        value !== null &&
        (typeof value === "object" || typeof value === "function")
          ? value
          : null;
      this.#handler = value;
      if (value !== null && this.#handlerListener === null) {
        this.#handlerListener = (event) => {
          const handler = this.#handler;
          if (handler !== null) apply(handler, this, [event]);
        };
        addListener(this, "abort", this.#handlerListener, false, false, false);
      } else if (value === null && this.#handlerListener !== null) {
        removeListener(this, "abort", this.#handlerListener, false);
        this.#handlerListener = null;
      }
    }
    static {
      // A signal's aborted flag, or undefined for anything else.
      abortedOf = (value) =>
        value !== null && typeof value === "object" && #aborted in value
          ? value.#aborted
          : undefined;
      reasonOf = (signal) => signal.#reason;
      // The DOM standard's "create a dependent abort signal" from a list of signals.
      dependentOf = (list) => {
        const result = new AbortSignal(internal);
        for (let index = 0; index < list.length; index++)
          if (list[index].#aborted) {
            result.#aborted = true;
            result.#reason = list[index].#reason;
            return result;
          }
        result.#dependent = true;
        linkRound++;
        for (let index = 0; index < list.length; index++) {
          const signal = list[index];
          if (!signal.#dependent) link(signal, result);
          else
            for (let source = 0; source < signal.#sources.length; source++)
              link(signal.#sources[source], result);
        }
        return result;
      };
      link = (source, dependent) => {
        if (source.#linkRound === linkRound) return;
        source.#linkRound = linkRound;
        append(dependent.#sources, source);
        const entry = {
          weak: new WeakRefType(dependent),
          strong: dependent.#holds > 0 ? dependent : undefined,
        };
        append(dependent.#links, entry);
        const dependents = source.#dependents;
        if (dependents.length >= source.#pruneAt) {
          let kept = 0;
          for (let index = 0; index < dependents.length; index++) {
            const target = apply(deref, dependents[index].weak, []);
            if (target !== undefined && !target.#aborted)
              dependents[kept++] = dependents[index];
          }
          dependents.length = kept;
          source.#pruneAt = max(kept * 2, 8);
        }
        append(dependents, entry);
      };
      const hold = (signal, change) => {
        if (!signal.#dependent || signal.#aborted) return;
        const before = signal.#holds;
        signal.#holds += change;
        if ((before === 0) === (signal.#holds === 0)) return;
        const strong = signal.#holds > 0 ? signal : undefined;
        for (let index = 0; index < signal.#links.length; index++)
          signal.#links[index].strong = strong;
      };
      listenerCount = (target, change) => {
        if (#aborted in target) hold(target, change);
      };
      follow = (signal, algorithm) => {
        append(signal.#algorithms, algorithm);
        hold(signal, 1);
      };
      // Undoes `follow` (fetch's, once its request has settled), so a signal that lives
      // long and is passed to many requests neither keeps their steps nor, if it is an
      // `any`, is kept by its sources for them.
      unfollow = (signal, algorithm) => {
        const algorithms = signal.#algorithms;
        for (let index = 0; index < algorithms.length; index++)
          if (algorithms[index] === algorithm) {
            for (let next = index + 1; next < algorithms.length; next++)
              algorithms[next - 1] = algorithms[next];
            algorithms.length = algorithms.length - 1;
            hold(signal, -1);
            return;
          }
      };
      // `follow` for a signal that only its follower keeps: nothing keeps it for the step,
      // so the two go together, and there is nothing to undo.
      onAbort = (signal, algorithm) => append(signal.#algorithms, algorithm);
      // The DOM standard's "signal abort": every dependent is aborted, with the same
      // reason, before any of their algorithms or listeners run.
      abortSignal = (signal, reason) => {
        if (signal.#aborted) return;
        signal.#aborted = true;
        signal.#reason =
          reason === undefined
            ? new DOMExceptionType(
                "signal is aborted without reason",
                "AbortError",
              )
            : reason;
        const aborting = [];
        const dependents = signal.#dependents;
        signal.#dependents = [];
        for (let index = 0; index < dependents.length; index++) {
          const dependent = apply(deref, dependents[index].weak, []);
          if (dependent !== undefined && !dependent.#aborted) {
            dependent.#aborted = true;
            dependent.#reason = signal.#reason;
            append(aborting, dependent);
          }
        }
        steps(signal);
        for (let index = 0; index < aborting.length; index++)
          steps(aborting[index]);
      };
      const steps = (signal) => {
        const algorithms = signal.#algorithms;
        signal.#algorithms = [];
        const links = signal.#links;
        signal.#links = [];
        signal.#sources = [];
        for (let index = 0; index < links.length; index++)
          links[index].strong = undefined;
        for (let index = 0; index < algorithms.length; index++)
          algorithms[index]();
        fire(signal, trust(new Event("abort")));
      };
    }
  }

  class AbortController {
    #signal = new AbortSignal(internal);
    get signal() {
      return this.#signal;
    }
    abort(reason = undefined) {
      abortSignal(this.#signal, reason);
    }
  }

  // The query a URL's `search` holds, without its "?", as name-value pairs.
  const queryPairs = (search) =>
    search === "" ? [] : formParse(apply(sliceString, search, [1]));
  let linkParams, pairsOf, isParams, setQuery;

  class URL {
    #parts;
    #query;
    constructor(url, base = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "URL");
      url = usvString(url);
      this.#parts = parseUrl(url, base === undefined ? base : usvString(base));
      this.#query = linkParams(this, queryPairs(this.#parts.search));
    }
    static parse(url, base = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "URL.parse");
      try {
        return new URL(url, base);
      } catch (error) {
        if (refused(error)) return null;
        throw error;
      }
    }
    static canParse(url, base = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "URL.canParse");
      url = usvString(url);
      base = base === undefined ? base : usvString(base);
      try {
        parseUrl(url, base);
        return true;
      } catch (error) {
        if (refused(error)) return false;
        throw error;
      }
    }
    // A setter whose result would be longer than fetch's URL limit is ignored, as the
    // standard's setters ignore every value they cannot use.
    #set(component, value) {
      try {
        this.#parts = setUrl(this.#parts.href, component, usvString(value));
      } catch (error) {
        if (isError(error, rangeErrorPrototype)) return false;
        throw error;
      }
      return true;
    }
    get href() {
      return this.#parts.href;
    }
    set href(value) {
      value = usvString(value);
      this.#parts = setUrl(this.#parts.href, "href", value);
      pairsOf(this.#query, queryPairs(this.#parts.search));
    }
    get origin() {
      return this.#parts.origin;
    }
    get protocol() {
      return this.#parts.protocol;
    }
    set protocol(value) {
      this.#set("protocol", value);
    }
    get username() {
      return this.#parts.username;
    }
    set username(value) {
      this.#set("username", value);
    }
    get password() {
      return this.#parts.password;
    }
    set password(value) {
      this.#set("password", value);
    }
    get host() {
      return this.#parts.host;
    }
    set host(value) {
      this.#set("host", value);
    }
    get hostname() {
      return this.#parts.hostname;
    }
    set hostname(value) {
      this.#set("hostname", value);
    }
    get port() {
      return this.#parts.port;
    }
    set port(value) {
      this.#set("port", value);
    }
    get pathname() {
      return this.#parts.pathname;
    }
    set pathname(value) {
      this.#set("pathname", value);
    }
    get search() {
      return this.#parts.search;
    }
    set search(value) {
      if (this.#set("search", value))
        pairsOf(this.#query, queryPairs(this.#parts.search));
    }
    get searchParams() {
      return this.#query;
    }
    get hash() {
      return this.#parts.hash;
    }
    set hash(value) {
      this.#set("hash", value);
    }
    toString() {
      return this.#parts.href;
    }
    toJSON() {
      return this.#parts.href;
    }
    static {
      // The URL standard's URLSearchParams "update": the URL's query becomes the pairs'
      // serialisation, or none when that is empty. Throws a RangeError, changing nothing,
      // when the URL would be longer than fetch's URL limit.
      setQuery = (url, query) => {
        url.#parts = setUrl(url.#parts.href, "search", query);
      };
    }
  }
  const refused = (error) =>
    isError(error, typeErrorPrototype) || isError(error, rangeErrorPrototype);

  class URLSearchParams {
    #list = [];
    #url = null;
    constructor(init = "") {
      if (
        init !== null &&
        (typeof init === "object" || typeof init === "function")
      ) {
        const method = init[iterator];
        if (method !== undefined && method !== null) {
          for (const pair of init) {
            if (
              pair === null ||
              (typeof pair !== "object" && typeof pair !== "function")
            )
              throw new TypeErrorType("Each pair must be an iterable");
            const parts = [];
            for (const part of pair) append(parts, usvString(part));
            if (parts.length !== 2)
              throw new TypeErrorType("Each pair must have exactly two items");
            append(this.#list, [parts[0], parts[1]]);
          }
        } else {
          const keys = ownKeys(init);
          for (let index = 0; index < keys.length; index++) {
            const key = keys[index];
            const property = descriptor(init, key);
            if (property?.enumerable)
              append(this.#list, [usvString(key), usvString(init[key])]);
          }
        }
      } else {
        const text = usvString(init);
        if (text !== "")
          this.#list = formParse(
            apply(charCode, text, [0]) === 63
              ? apply(sliceString, text, [1])
              : text,
          );
      }
    }
    // Runs `change` on the pairs; a linked URL then takes their serialisation. If the URL
    // refuses it, the pairs are put back and the error is thrown, so the two never differ.
    #change(change) {
      if (this.#url === null) return change(this.#list);
      const saved = [];
      for (let index = 0; index < this.#list.length; index++)
        append(saved, this.#list[index]);
      change(this.#list);
      try {
        setQuery(this.#url, formSerialize(this.#list));
      } catch (error) {
        this.#list = saved;
        throw error;
      }
    }
    get size() {
      return this.#list.length;
    }
    append(name, value) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "append");
      const pair = [usvString(name), usvString(value)];
      this.#change((list) => append(list, pair));
    }
    delete(name, value = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "delete");
      name = usvString(name);
      if (value !== undefined) value = usvString(value);
      this.#change((list) => {
        let kept = 0;
        for (let index = 0; index < list.length; index++) {
          const pair = list[index];
          if (pair[0] !== name || (value !== undefined && pair[1] !== value))
            list[kept++] = pair;
        }
        list.length = kept;
      });
    }
    get(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "get");
      name = usvString(name);
      const list = this.#list;
      for (let index = 0; index < list.length; index++)
        if (list[index][0] === name) return list[index][1];
      return null;
    }
    getAll(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "getAll");
      name = usvString(name);
      const list = this.#list,
        values = [];
      for (let index = 0; index < list.length; index++)
        if (list[index][0] === name) append(values, list[index][1]);
      return values;
    }
    has(name, value = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "has");
      name = usvString(name);
      if (value !== undefined) value = usvString(value);
      const list = this.#list;
      for (let index = 0; index < list.length; index++)
        if (
          list[index][0] === name &&
          (value === undefined || list[index][1] === value)
        )
          return true;
      return false;
    }
    set(name, value) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "set");
      const pair = [usvString(name), usvString(value)];
      this.#change((list) => {
        let kept = 0,
          found = false;
        for (let index = 0; index < list.length; index++) {
          if (list[index][0] !== pair[0]) list[kept++] = list[index];
          else if (!found) {
            found = true;
            list[kept++] = pair;
          }
        }
        list.length = kept;
        if (!found) append(list, pair);
      });
    }
    // Stable, by the names' UTF-16 code units.
    sort() {
      this.#change((list) =>
        apply(sort, list, [
          (left, right) =>
            left[0] < right[0] ? -1 : left[0] > right[0] ? 1 : 0,
        ]),
      );
    }
    forEach(callback, thisArg = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "forEach");
      if (typeof callback !== "function")
        throw new TypeErrorType("forEach requires a function");
      for (let index = 0; index < this.#list.length; index++) {
        const pair = this.#list[index];
        apply(callback, thisArg, [pair[1], pair[0], this]);
      }
    }
    entries() {
      return iterate(this, 2);
    }
    keys() {
      return iterate(this, 0);
    }
    values() {
      return iterate(this, 1);
    }
    toString() {
      return formSerialize(this.#list);
    }
    static {
      linkParams = (url, list) => {
        const params = new URLSearchParams();
        params.#list = list;
        params.#url = url;
        return params;
      };
      pairsOf = (params, list) => {
        if (list !== undefined) params.#list = list;
        return params.#list;
      };
      isParams = (value) =>
        value !== null && typeof value === "object" && #list in value;
    }
  }
  define(URLSearchParams.prototype, iterator, {
    value: URLSearchParams.prototype.entries,
    writable: true,
    configurable: true,
  });

  const iterate = (params, kind) => {
    pairsOf(params);
    return new ParamsIterator(params, kind);
  };
  // Live, as WebIDL's pair iterators are: each `next` reads the current pairs.
  class ParamsIterator {
    #params;
    #kind;
    #index = 0;
    constructor(params, kind) {
      this.#params = params;
      this.#kind = kind;
    }
    next() {
      const list = pairsOf(this.#params);
      if (this.#index >= list.length) return { value: undefined, done: true };
      const pair = list[this.#index++];
      return {
        value: this.#kind === 2 ? [pair[0], pair[1]] : pair[this.#kind],
        done: false,
      };
    }
  }
  delete ParamsIterator.prototype.constructor;
  setPrototype(ParamsIterator.prototype, iteratorPrototype);
  define(ParamsIterator.prototype, tag, {
    value: "URLSearchParams Iterator",
    configurable: true,
  });

  // Where the piece of `text` that starts at `start` ends, for `room` bytes. A code unit takes
  // one byte or more, so a longer piece could not fit, and a piece is never so long that the
  // encoder refuses it. It ends between two characters, so it is empty if the next one is a
  // surrogate pair and the room is one byte.
  const pieceEnd = (text, start, room) => {
    const end = start + min(room, 65536);
    if (end >= text.length) return text.length;
    const last = apply(charCode, text, [end - 1]),
      next = apply(charCode, text, [end]);
    const cutsPair = (last & 0xfc00) === 0xd800 && (next & 0xfc00) === 0xdc00;
    return cutsPair ? end - 1 : end;
  };

  class TextEncoder {
    #check() {}
    get encoding() {
      this.#check();
      return "utf-8";
    }
    encode(input = "") {
      this.#check();
      return utf8Encode(usvString(input));
    }
    encodeInto(source, destination) {
      this.#check();
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given
      required(arguments.length, 2, "encodeInto");
      // Not well-formed yet: the encoder sees to that, for the piece it is given.
      const text = domString(source);
      if (apply(typedTag, destination, []) !== "Uint8Array")
        throw new TypeErrorType("The destination must be a Uint8Array");
      const size = apply(typedLength, destination, []);
      let read = 0,
        written = 0;
      while (read < text.length && written < size) {
        const room = size - written;
        const end = pieceEnd(text, read, room);
        const bytes = utf8Encode(apply(sliceString, text, [read, end]));
        const length = apply(typedLength, bytes, []);
        if (length > room) {
          let cut = room;
          while ((bytes[cut] & 0xc0) === 0x80) cut--;
          const whole = new Uint8ArrayType(
            apply(typedBuffer, bytes, []),
            0,
            cut,
          );
          apply(typedSet, destination, [whole, written]);
          read += utf8Decode(whole, false, false).length;
          written += cut;
          break;
        }
        apply(typedSet, destination, [bytes, written]);
        read = end;
        written += length;
        // The room left is less than the character that comes next.
        if (length === 0) break;
      }
      return { read, written };
    }
  }

  // The Encoding standard's labels for UTF-8, the only encoding here.
  const labels = {
    __proto__: null,
    "unicode-1-1-utf-8": true,
    unicode11utf8: true,
    unicode20utf8: true,
    "utf-8": true,
    utf8: true,
    "x-unicode20utf8": true,
  };
  const asciiWhitespace = (code) =>
    code === 9 || code === 10 || code === 12 || code === 13 || code === 32;
  const labelOf = (text) => {
    let start = 0,
      end = text.length;
    while (start < end && asciiWhitespace(apply(charCode, text, [start])))
      start++;
    while (end > start && asciiWhitespace(apply(charCode, text, [end - 1])))
      end--;
    let label = "";
    for (let index = start; index < end; index++) {
      const code = apply(charCode, text, [index]);
      label += code >= 65 && code <= 90 ? fromCharCode(code + 32) : text[index];
    }
    return label;
  };
  // A buffer's byte length (0 when detached), or -1 for anything that is not a buffer.
  const sizeOf = (buffer) => {
    try {
      return apply(bufferLength, buffer, []);
    } catch (_) {}
    try {
      return apply(sharedLength, buffer, []);
    } catch (_) {}
    return -1;
  };
  // The bytes of an AllowSharedBufferSource as a Uint8Array, or null when there are none
  // (a detached buffer has none, as WebIDL copies it).
  const bytesOf = (input) => {
    if (isView(input)) {
      const kind = apply(typedTag, input, []);
      if (kind !== undefined) {
        const length = apply(typedLength, input, []);
        if (length === 0) return null;
        if (kind === "Uint8Array") return input;
        return new Uint8ArrayType(
          apply(typedBuffer, input, []),
          apply(typedOffset, input, []),
          length,
        );
      }
      const buffer = apply(viewBuffer, input, []);
      if (sizeOf(buffer) === 0) return null;
      const length = apply(viewLength, input, []);
      if (length === 0) return null;
      return new Uint8ArrayType(buffer, apply(viewOffset, input, []), length);
    }
    const size = sizeOf(input);
    if (size < 0)
      throw new TypeErrorType(
        "The input must be an ArrayBuffer, a SharedArrayBuffer or an ArrayBufferView",
      );
    return size === 0 ? null : new Uint8ArrayType(input);
  };
  // How many trailing bytes are the start of a UTF-8 sequence that more bytes could still
  // complete. `stream` decoding holds them for the next call; anything else is decided now.
  const incompleteTail = (bytes, length) => {
    for (let back = 1; back <= 3 && back <= length; back++) {
      const lead = bytes[length - back];
      if (lead < 0x80) return 0;
      if (lead < 0xc0) continue;
      if (lead < 0xc2 || lead > 0xf4) return 0;
      const needed = lead >= 0xf0 ? 4 : lead >= 0xe0 ? 3 : 2;
      if (back >= needed) return 0;
      let lower = lead === 0xe0 ? 0xa0 : lead === 0xf0 ? 0x90 : 0x80;
      let upper = lead === 0xed ? 0x9f : lead === 0xf4 ? 0x8f : 0xbf;
      for (let index = length - back + 1; index < length; index++) {
        if (bytes[index] < lower || bytes[index] > upper) return 0;
        lower = 0x80;
        upper = 0xbf;
      }
      return back;
    }
    return 0;
  };

  class TextDecoder {
    #fatal;
    #ignoreBOM;
    #streaming = false;
    #bomSeen = false;
    // The start of a sequence a `stream` call ended with, as an array of bytes.
    #pending = [];
    constructor(label = "utf-8", options = undefined) {
      label = domString(label);
      if (labels[labelOf(label)] !== true)
        throw new RangeErrorType(
          joined("The encoding label is not supported: ", label),
        );
      const init = dictionary(options, "options");
      this.#fatal = !!init.fatal;
      this.#ignoreBOM = !!init.ignoreBOM;
    }
    get encoding() {
      this.#fatal;
      return "utf-8";
    }
    get fatal() {
      return this.#fatal;
    }
    get ignoreBOM() {
      return this.#ignoreBOM;
    }
    decode(input = undefined, options = undefined) {
      const fatal = this.#fatal;
      let bytes = input === undefined ? null : bytesOf(input);
      const stream = !!dictionary(options, "options").stream;
      if (!this.#streaming) {
        this.#pending = [];
        this.#bomSeen = false;
      }
      this.#streaming = stream;
      const pending = this.#pending;
      this.#pending = [];
      if (pending.length !== 0) {
        const extra = bytes === null ? 0 : apply(typedLength, bytes, []);
        const joined = new Uint8ArrayType(pending.length + extra);
        for (let index = 0; index < pending.length; index++)
          joined[index] = pending[index];
        for (let index = 0; index < extra; index++)
          joined[pending.length + index] = bytes[index];
        bytes = joined;
      }
      if (bytes === null) return "";
      const length = apply(typedLength, bytes, []);
      const hold = stream ? incompleteTail(bytes, length) : 0;
      if (hold !== 0) {
        for (let index = length - hold; index < length; index++)
          append(this.#pending, bytes[index]);
        if (length === hold) return "";
        bytes = new Uint8ArrayType(
          apply(typedBuffer, bytes, []),
          apply(typedOffset, bytes, []),
          length - hold,
        );
      }
      let text;
      try {
        text = utf8Decode(bytes, fatal, !this.#ignoreBOM && !this.#bomSeen);
      } catch (error) {
        this.#pending = [];
        this.#streaming = false;
        throw error;
      }
      this.#bomSeen = true;
      return text;
    }
  }

  // Fetch. body.js holds the bodies.
  const withOwn = (error, key, value, enumerable) =>
    define(error, key, {
      __proto__: null,
      value,
      writable: true,
      enumerable,
      configurable: true,
    });
  const coded = (message, code) =>
    withOwn(new TypeErrorType(message), "code", code, true);
  // Node's name for a failure that sending the request again can mend. Libraries made for Node
  // look for these on an error and on its `cause`, and retry. The names are the nearest ones:
  // one of our codes covers several of Node's (docs/host.md).
  const nodeCode = (code) =>
    code === "connect"
      ? "ECONNREFUSED"
      : code === "protocol"
        ? "ECONNRESET"
        : code === "timeout"
          ? "ETIMEDOUT"
          : null;
  // A refusal from `send` or the network, as fetch rejects with it. The native error's
  // `message` and `code` are its own data properties; anything else (an engine error)
  // passes unchanged.
  const failure = (error) => {
    const code =
      error !== null && typeof error === "object"
        ? descriptor(error, "code")
        : undefined;
    if (code === undefined || !("value" in code)) return error;
    const reason = descriptor(error, "message").value;
    const failed = coded(
      joined("Network request failed: ", reason),
      code.value,
    );
    const name = nodeCode(code.value);
    if (name === null) return failed;
    // As `new Error(message, { cause })` has it, but for what a bundle put on the prototypes.
    const cause = withOwn(new ErrorType(reason), "code", name, true);
    return withOwn(failed, "cause", cause, false);
  };
  // A helper's RangeError (a URL or a body over its limit) is a TypeError with the
  // code the native side gives the same refusal.
  const limited = (convert) => {
    try {
      return convert();
    } catch (error) {
      if (isError(error, rangeErrorPrototype))
        throw coded(
          joined("Network request failed: ", error.message),
          "too_large",
        );
      throw error;
    }
  };

  // Reacts to a promise native made. `then` looks its `constructor` up, which a bundle can
  // patch on Promise.prototype, so the promise gets one of its own: undefined, for Promise.
  const react = (promise, fulfilled, rejected) => {
    define(promise, "constructor", { __proto__: null, value: undefined });
    apply(then, promise, [fulfilled, rejected]);
  };
  const body = bodies(web, {
    __proto__: null,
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
  });

  // HTTP tokens: visible ASCII except the delimiters.
  const delimiters = '"(),/:;<=>?@[\\]{}';
  const tokenCode = [];
  for (let code = 0; code < 128; code++)
    append(tokenCode, code > 0x20 && code < 0x7f);
  for (let index = 0; index < delimiters.length; index++)
    tokenCode[apply(charCode, delimiters, [index])] = false;
  const isToken = (text) => {
    if (text.length === 0) return false;
    for (let index = 0; index < text.length; index++) {
      const code = apply(charCode, text, [index]);
      if (code >= 128 || !tokenCode[code]) return false;
    }
    return true;
  };
  // WebIDL ByteString: each code unit is one byte.
  const byteString = (value) => {
    const text = domString(value);
    for (let index = 0; index < text.length; index++)
      if (apply(charCode, text, [index]) > 0xff)
        throw new TypeErrorType(
          joined(
            "Cannot convert to a ByteString: the character at ",
            index,
            " is above U+00FF",
          ),
        );
    return text;
  };
  const headerName = (value) => {
    const name = byteString(value);
    if (!isToken(name))
      throw new TypeErrorType(joined('Invalid header name: "', name, '"'));
    return apply(lowerCase, name, []);
  };
  const httpWhitespace = (code) =>
    code === 9 || code === 10 || code === 13 || code === 32;
  // Trimmed of HTTP whitespace, and holding no NUL, CR or LF.
  const headerValue = (value) => {
    const text = byteString(value);
    let start = 0,
      end = text.length;
    while (start < end && httpWhitespace(apply(charCode, text, [start])))
      start++;
    while (end > start && httpWhitespace(apply(charCode, text, [end - 1])))
      end--;
    const trimmed = apply(sliceString, text, [start, end]);
    for (let index = 0; index < trimmed.length; index++) {
      const code = apply(charCode, trimmed, [index]);
      if (code === 0 || code === 10 || code === 13)
        throw new TypeErrorType("Invalid header value");
    }
    return trimmed;
  };

  let headerList, isHeaders, makeHeaders, sorted;
  class Headers {
    // [name, value] pairs, names lower-case, in the order they were added.
    #list = [];
    #immutable = false;
    // The sorted and combined pairs iteration walks, until the list changes.
    #sorted = null;
    constructor(init = undefined) {
      if (init !== undefined) fill(this, init);
    }
    #change() {
      if (this.#immutable) throw new TypeErrorType("Headers are immutable");
      this.#sorted = null;
    }
    append(name, value) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "append");
      const pair = [headerName(name), headerValue(value)];
      this.#change();
      append(this.#list, pair);
    }
    delete(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "delete");
      name = headerName(name);
      this.#change();
      const list = this.#list;
      let kept = 0;
      for (let index = 0; index < list.length; index++)
        if (list[index][0] !== name) list[kept++] = list[index];
      list.length = kept;
    }
    get(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "get");
      name = headerName(name);
      const list = this.#list;
      let value = null;
      for (let index = 0; index < list.length; index++)
        if (list[index][0] === name)
          value =
            value === null
              ? list[index][1]
              : joined(value, ", ", list[index][1]);
      return value;
    }
    getSetCookie() {
      const list = this.#list,
        values = [];
      for (let index = 0; index < list.length; index++)
        if (list[index][0] === "set-cookie") append(values, list[index][1]);
      return values;
    }
    has(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "has");
      name = headerName(name);
      const list = this.#list;
      for (let index = 0; index < list.length; index++)
        if (list[index][0] === name) return true;
      return false;
    }
    set(name, value) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "set");
      const pair = [headerName(name), headerValue(value)];
      this.#change();
      const list = this.#list;
      let kept = 0,
        found = false;
      for (let index = 0; index < list.length; index++) {
        if (list[index][0] !== pair[0]) list[kept++] = list[index];
        else if (!found) {
          found = true;
          list[kept++] = pair;
        }
      }
      list.length = kept;
      if (!found) append(list, pair);
    }
    forEach(callback, thisArg = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "forEach");
      if (typeof callback !== "function")
        throw new TypeErrorType("forEach requires a function");
      for (let index = 0; index < sorted(this).length; index++) {
        const pair = sorted(this)[index];
        apply(callback, thisArg, [pair[1], pair[0], this]);
      }
    }
    entries() {
      return new HeadersIterator(this, 2);
    }
    keys() {
      return new HeadersIterator(this, 0);
    }
    values() {
      return new HeadersIterator(this, 1);
    }
    static {
      headerList = (headers) => headers.#list;
      makeHeaders = (list, immutable) => {
        const headers = new Headers();
        for (let index = 0; index < list.length; index++)
          append(headers.#list, list[index]);
        headers.#immutable = immutable;
        return headers;
      };
      isHeaders = (value) =>
        value !== null && typeof value === "object" && #list in value;
      // The Fetch standard's "sort and combine": names in code-unit order, each name's
      // values joined by ", ", except that every set-cookie value stays its own pair.
      // Computed once per change, so iterating is linear.
      sorted = (headers) => {
        if (headers.#sorted !== null) return headers.#sorted;
        const list = [];
        for (let index = 0; index < headers.#list.length; index++)
          append(list, headers.#list[index]);
        apply(sort, list, [
          (left, right) =>
            left[0] < right[0] ? -1 : left[0] > right[0] ? 1 : 0,
        ]);
        const result = [];
        for (let index = 0; index < list.length; index++) {
          const pair = list[index],
            last = result.length === 0 ? null : result[result.length - 1];
          if (last !== null && last[0] === pair[0] && pair[0] !== "set-cookie")
            last[1] = joined(last[1], ", ", pair[1]);
          else append(result, [pair[0], pair[1]]);
        }
        headers.#sorted = result;
        return result;
      };
    }
  }
  define(Headers.prototype, iterator, {
    value: Headers.prototype.entries,
    writable: true,
    configurable: true,
  });
  // `init` is a Headers, an iterable of [name, value] pairs or a record.
  const fill = (headers, init) => {
    if (
      init === null ||
      (typeof init !== "object" && typeof init !== "function")
    )
      throw new TypeErrorType("The headers must be an object");
    if (isHeaders(init)) {
      const list = headerList(init);
      for (let index = 0; index < list.length; index++)
        add(headers, list[index][0], list[index][1]);
      return;
    }
    const method = init[iterator];
    if (method !== undefined && method !== null) {
      const pairs = [];
      for (const pair of init) {
        if (
          pair === null ||
          (typeof pair !== "object" && typeof pair !== "function")
        )
          throw new TypeErrorType("Each header must be an iterable");
        const parts = [];
        for (const part of pair) append(parts, byteString(part));
        if (parts.length !== 2)
          throw new TypeErrorType("Each header must have a name and a value");
        append(pairs, parts);
      }
      for (let index = 0; index < pairs.length; index++)
        add(headers, pairs[index][0], pairs[index][1]);
      return;
    }
    const keys = ownKeys(init);
    for (let index = 0; index < keys.length; index++) {
      const key = keys[index];
      const property = descriptor(init, key);
      if (property?.enumerable)
        add(headers, byteString(key), byteString(init[key]));
    }
  };
  // Adds to a Headers no bundle holds yet, so it needs no immutability check.
  const add = (headers, name, value) =>
    append(headerList(headers), [headerName(name), headerValue(value)]);
  class HeadersIterator {
    #headers;
    #kind;
    #index = 0;
    constructor(headers, kind) {
      headerList(headers);
      this.#headers = headers;
      this.#kind = kind;
    }
    next() {
      const list = sorted(this.#headers);
      if (this.#index >= list.length) return { value: undefined, done: true };
      const pair = list[this.#index++];
      return {
        value: this.#kind === 2 ? [pair[0], pair[1]] : pair[this.#kind],
        done: false,
      };
    }
  }
  delete HeadersIterator.prototype.constructor;
  setPrototype(HeadersIterator.prototype, iteratorPrototype);
  define(HeadersIterator.prototype, tag, {
    value: "Headers Iterator",
    configurable: true,
  });

  const withType = (headers, type) => {
    if (type === null) return;
    const list = headerList(headers);
    for (let index = 0; index < list.length; index++)
      if (list[index][0] === "content-type") return;
    append(list, ["content-type", type]);
  };

  const methods = {
    __proto__: null,
    DELETE: true,
    GET: true,
    HEAD: true,
    OPTIONS: true,
    POST: true,
    PUT: true,
  };
  const forbiddenMethods = {
    __proto__: null,
    CONNECT: true,
    TRACE: true,
    TRACK: true,
  };
  const redirects = {
    __proto__: null,
    follow: true,
    error: true,
    manual: true,
  };
  let requestOf;

  class Request {
    #method = "GET";
    #url;
    #headers;
    #body;
    #signal;
    #redirect = "follow";
    constructor(input, init = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "Request");
      // A clone's fields are set by `clone`.
      if (input === internal) return;
      const source =
        input !== null && typeof input === "object" && #url in input
          ? input
          : null;
      if (source === null) {
        const href = usvString(input);
        const parts = limited(() => parseUrl(href));
        if (parts.username !== "" || parts.password !== "")
          throw new TypeErrorType("A request URL must not include credentials");
        this.#url = parts.href;
      } else {
        this.#url = source.#url;
        this.#method = source.#method;
        this.#redirect = source.#redirect;
      }
      const options = dictionary(init, "init");
      // Read once each, in the dictionary's (lexicographic) order.
      const content = options.body,
        headers = options.headers,
        method = options.method,
        redirect = options.redirect,
        signal = options.signal;
      if (method !== undefined) {
        const name = byteString(method);
        if (!isToken(name))
          throw new TypeErrorType(joined('Invalid method: "', name, '"'));
        const upper = apply(upperCase, name, []);
        if (forbiddenMethods[upper])
          throw new TypeErrorType(
            joined('The method "', name, '" is not allowed'),
          );
        this.#method = methods[upper] ? upper : name;
      }
      if (
        signal !== undefined &&
        signal !== null &&
        abortedOf(signal) === undefined
      )
        throw new TypeErrorType("signal must be an AbortSignal");
      if (redirect !== undefined) {
        const mode = domString(redirect);
        if (!redirects[mode])
          throw new TypeErrorType(
            joined('Invalid redirect mode: "', mode, '"'),
          );
        this.#redirect = mode;
      }
      this.#headers = new Headers();
      if (headers !== undefined) fill(this.#headers, headers);
      else if (source !== null) {
        const list = headerList(source.#headers);
        for (let index = 0; index < list.length; index++)
          append(headerList(this.#headers), list[index]);
      }
      // A used body is still a body; it has no bytes left to send.
      const inputBody = source === null ? null : source.#body;
      const inherits = inputBody !== null && !body.isNull(inputBody);
      const given = content !== undefined && content !== null;
      if (
        (given || inherits) &&
        (this.#method === "GET" || this.#method === "HEAD")
      )
        throw new TypeErrorType("A GET or HEAD request cannot have a body");
      if (given) {
        const extracted = body.extract(content);
        withType(this.#headers, extracted.type);
        this.#body = extracted.body;
      }
      // The new request takes a body it inherits, so the source's is used now.
      else
        this.#body = inherits
          ? body.bodyWith(body.takeBytes(inputBody))
          : body.nullBody();
      const follows =
        signal !== undefined ? signal : source === null ? null : source.#signal;
      this.#signal =
        follows === null ? new AbortSignal(internal) : dependentOf([follows]);
    }
    get method() {
      return this.#method;
    }
    get url() {
      return this.#url;
    }
    get headers() {
      return this.#headers;
    }
    #check() {}
    get destination() {
      this.#check();
      return "";
    }
    get referrer() {
      this.#check();
      return "about:client";
    }
    get referrerPolicy() {
      this.#check();
      return "";
    }
    get mode() {
      this.#check();
      return "cors";
    }
    get credentials() {
      this.#check();
      return "same-origin";
    }
    get cache() {
      this.#check();
      return "default";
    }
    get redirect() {
      return this.#redirect;
    }
    get integrity() {
      this.#check();
      return "";
    }
    get keepalive() {
      this.#check();
      return false;
    }
    get isReloadNavigation() {
      this.#check();
      return false;
    }
    get isHistoryNavigation() {
      this.#check();
      return false;
    }
    get signal() {
      return this.#signal;
    }
    get duplex() {
      this.#check();
      return "half";
    }
    get body() {
      this.#check();
      return null;
    }
    get bodyUsed() {
      return body.isUsed(this.#body);
    }
    clone() {
      const cloned = body.clone(this.#body);
      const copy = new Request(internal);
      copy.#method = this.#method;
      copy.#url = this.#url;
      copy.#headers = makeHeaders(headerList(this.#headers), false);
      copy.#body = cloned;
      copy.#signal = dependentOf([this.#signal]);
      copy.#redirect = this.#redirect;
      return copy;
    }
    arrayBuffer() {
      return body.arrayBuffer(() => this.#body);
    }
    blob() {
      return body.blob(
        () => this.#body,
        () => headerList(this.#headers),
      );
    }
    bytes() {
      return body.bytes(() => this.#body);
    }
    formData() {
      return body.formData(() => this.#body);
    }
    json() {
      return body.json(() => this.#body);
    }
    text() {
      return body.text(() => this.#body);
    }
    static {
      requestOf = (request) => ({
        __proto__: null,
        url: request.#url,
        method: request.#method,
        headers: headerList(request.#headers),
        body: request.#body,
        signal: request.#signal,
        redirect: request.#redirect,
      });
    }
  }

  // The status codes whose responses have no body.
  const nullBody = (status) =>
    status === 101 ||
    status === 103 ||
    status === 204 ||
    status === 205 ||
    status === 304;
  // WebIDL unsigned short.
  const unsignedShort = (value) => {
    const number = +value;
    if (notANumber(number) || number === Infinity || number === -Infinity)
      return 0;
    const whole = number - (number % 1);
    return ((whole % 65536) + 65536) % 65536;
  };
  // A reason phrase: tab, space, visible ASCII and bytes from 0x80.
  const reasonPhrase = (value) => {
    const text = byteString(value);
    for (let index = 0; index < text.length; index++) {
      const code = apply(charCode, text, [index]);
      if (code !== 9 && (code < 0x20 || code === 0x7f))
        throw new TypeErrorType("Invalid statusText");
    }
    return text;
  };
  let networkResponse, initialize;

  class Response {
    #type = "default";
    #url = "";
    #redirected = false;
    #status = 200;
    #statusText = "";
    #headers;
    #body;
    constructor(content = null, init = undefined) {
      // The other fields of an error, a network response or a clone are set by them.
      if (content === internal) return;
      initialize(
        this,
        init,
        content === null ? null : body.extractForResponse(content),
      );
    }
    static error() {
      const response = new Response(internal);
      response.#type = "error";
      response.#status = 0;
      response.#headers = makeHeaders([], true);
      response.#body = body.nullBody();
      return response;
    }
    static json(data, init = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "Response.json");
      const text = stringifyJson(data);
      if (text === undefined)
        throw new TypeErrorType("The data cannot be serialised as JSON");
      const response = new Response(internal);
      initialize(response, init, {
        __proto__: null,
        body: body.encoded(text),
        type: "application/json",
      });
      return response;
    }
    get type() {
      return this.#type;
    }
    get url() {
      return this.#url;
    }
    get redirected() {
      return this.#redirected;
    }
    get status() {
      return this.#status;
    }
    get ok() {
      return this.#status >= 200 && this.#status <= 299;
    }
    get statusText() {
      return this.#statusText;
    }
    get headers() {
      return this.#headers;
    }
    get body() {
      return body.streamOf(this.#body);
    }
    get bodyUsed() {
      return body.isUsed(this.#body);
    }
    clone() {
      const cloned = body.clone(this.#body);
      const copy = new Response(internal);
      copy.#type = this.#type;
      copy.#url = this.#url;
      copy.#redirected = this.#redirected;
      copy.#status = this.#status;
      copy.#statusText = this.#statusText;
      copy.#headers = makeHeaders(
        headerList(this.#headers),
        this.#type !== "default",
      );
      copy.#body = cloned;
      return copy;
    }
    arrayBuffer() {
      return body.arrayBuffer(() => this.#body);
    }
    blob() {
      return body.blob(
        () => this.#body,
        () => headerList(this.#headers),
      );
    }
    bytes() {
      return body.bytes(() => this.#body);
    }
    formData() {
      return body.formData(() => this.#body);
    }
    json() {
      return body.json(() => this.#body);
    }
    text() {
      return body.text(() => this.#body);
    }
    static {
      // The Fetch standard's "initialize a response", with the extracted body or null.
      initialize = (response, init, extracted) => {
        const options = dictionary(init, "init");
        const headers = options.headers,
          status = options.status,
          statusText = options.statusText;
        const code = status === undefined ? 200 : unsignedShort(status);
        if (code < 200 || code > 599)
          throw new RangeErrorType(
            "The status must be in the range 200 to 599",
          );
        response.#status = code;
        response.#statusText =
          statusText === undefined ? "" : reasonPhrase(statusText);
        response.#headers = new Headers();
        if (headers !== undefined) fill(response.#headers, headers);
        if (extracted !== null) {
          if (nullBody(code))
            throw new TypeErrorType(
              joined("A response with status ", code, " cannot have a body"),
            );
          withType(response.#headers, extracted.type);
        }
        response.#body = extracted === null ? body.nullBody() : extracted.body;
      };
      // A response from the network: `result` is the native head, own data throughout, and
      // `content` its body.
      networkResponse = (result, content) => {
        const response = new Response(internal);
        response.#type = "basic";
        response.#url = result.url;
        response.#redirected = result.redirected;
        response.#status = result.status;
        const flat = result.headers,
          list = [];
        for (let index = 0; index < flat.length; index += 2)
          append(list, [flat[index], flat[index + 1]]);
        response.#headers = makeHeaders(list, true);
        response.#body = content;
        return response;
      };
    }
  }

  // Requests are rejected as the standard rejects them, settling exactly once: with the
  // signal's reason as soon as it aborts, with the response once its head is there, or with
  // a TypeError that carries the native code.
  const { fetch } = {
    fetch(input, init = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      const count = arguments.length;
      return new PromiseType((resolve, reject) => {
        required(count, 1, "fetch");
        const request = requestOf(new Request(input, init));
        const signal = request.signal;
        if (abortedOf(signal)) return reject(reasonOf(signal));
        // The request is fetch's own, so nothing reads its body again; dropping the bytes
        // lets a large body go while the request is in flight.
        const content = body.takeBytes(request.body);
        const headers = [];
        for (let index = 0; index < request.headers.length; index++) {
          append(headers, request.headers[index][0]);
          append(headers, request.headers[index][1]);
        }
        let sent;
        try {
          sent = send({
            url: request.url,
            method: request.method,
            headers,
            body: content,
            redirect: request.redirect,
          });
        } catch (error) {
          return reject(failure(error));
        }
        const token = sent[0];
        let settled = false;
        const abort = () => {
          settled = true;
          cancel(token);
          reject(reasonOf(signal));
        };
        follow(signal, abort);
        const settle = (finish) => (value) => {
          if (settled) return;
          settled = true;
          unfollow(signal, abort);
          try {
            finish(value);
          } catch (error) {
            reject(error);
          }
        };
        const respond = (head) => {
          const bodiless = request.method === "HEAD" || nullBody(head.status);
          if (bodiless) body.ignore(head, token);
          resolve(
            networkResponse(
              head,
              bodiless ? body.nullBody() : body.arriving(head, token, signal),
            ),
          );
        };
        react(
          sent[1],
          settle(respond),
          settle((error) => reject(failure(error))),
        );
      });
    },
  };

  finish(Event, "Event");
  finish(EventTarget, "EventTarget");
  finish(AbortSignal, "AbortSignal");
  finish(AbortController, "AbortController");
  finish(URL, "URL");
  finish(URLSearchParams, "URLSearchParams");
  finish(TextEncoder, "TextEncoder");
  finish(TextDecoder, "TextDecoder");
  finish(Headers, "Headers");
  finish(Request, "Request");
  finish(Response, "Response");
  define(globalThis, "fetch", {
    value: fetch,
    writable: true,
    configurable: true,
  });
  return body.connect;
};
