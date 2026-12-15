(builtins, { isHost, cloneBlob }) => {
  // `structuredClone`, as the HTML standard's StructuredSerializeInternal and
  // StructuredDeserialize define it. Both run in one pass: nothing of the result can be
  // reached before the call returns, so an app cannot tell.
  //
  // Like streams.js, this file loads after the bundle has run, so it uses only syntax, the
  // built-ins, `isHost`, which tells the objects the files of load.js made, and `cloneBlob`,
  // which makes a new Blob or File over the same bytes, as these never change, and gives
  // undefined for anything else. A list has no prototype either, so that a setter on
  // Array.prototype never sees what is added to it.
  //
  // Where this leaves the standard:
  // - Steps 22 and 23 (other internal slots, exotic objects): nothing a file of JS can call
  //   tells a Proxy, so one is read through its traps as the array or object it stands for.
  //   A Promise and an iterator are told by their prototype, because every method of theirs
  //   that would prove it changes them. An `arguments` object is cloned as a plain object.
  // - Step 13.1: there is one agent, so a SharedArrayBuffer is always refused.
  // - Step 14: nothing tells whether a view of a resizable buffer follows its length. One
  //   that ends where the buffer does is taken to.
  // - Step 17: `cause` and `stack` are kept, which the standard leaves open.
  // - StructuredSerializeWithTransfer step 5: every buffer is checked before the first one
  //   is detached, so a call that throws has moved nothing.
  const {
    define,
    setPrototype,
    prototypeOf,
    descriptor,
    hasOwn,
    ownNames,
    isPrototype,
    apply,
    concatString,
    isArray,
    isError,
    isView,
    isRawJson,
    ErrorType,
    TypeErrorType,
    DOMExceptionType,
    exceptionName,
    exceptionMessage,
    stackOf,
    getLimit,
    setLimit,
    getPrepare,
    setPrepare,
    ObjectType,
    valueOfBoolean,
    valueOfNumber,
    valueOfString,
    valueOfBigInt,
    valueOfSymbol,
    DateType,
    valueOfDate,
    RegExpType,
    patternOf,
    regExpFlags,
    MapType,
    sizeOfMap,
    getEntry,
    setEntry,
    eachEntry,
    SetType,
    sizeOfSet,
    addValue,
    eachValue,
    ArrayBufferType,
    lengthOfBuffer,
    maxLengthOfBuffer,
    isResizable,
    isDetached,
    isImmutable,
    transferBuffer,
    lengthOfShared,
    Uint8ArrayType,
    arrayTypes,
    arrayTypeOf,
    bufferOf,
    offsetOf,
    bytesOf,
    countOf,
    arrayKeys,
    setBytes,
    DataViewType,
    bufferOfView,
    offsetOfView,
    bytesOfView,
    slotTests,
    hostTests,
    PromiseType,
    iteratorPrototype,
    asyncIteratorPrototype,
    errorTypes,
  } = builtins;

  const isObject = (value) =>
    (typeof value === "object" && value !== null) ||
    typeof value === "function";
  const newList = () => setPrototype([], null);
  const refused = (message) => new DOMExceptionType(message, "DataCloneError");

  // Runs `step(value)`, which must call nothing of the bundle's, without stack traces. An
  // error the engine makes calls the bundle's `Error.prepareStackTrace`, and its trace is
  // most of its cost.
  const quietly = (step, value) => {
    const limit = apply(getLimit, ErrorType, []),
      prepare = apply(getPrepare, ErrorType, []);
    const limited = typeof limit === "number";
    if (limited) apply(setLimit, ErrorType, [0]);
    if (prepare !== undefined) apply(setPrepare, ErrorType, [undefined]);
    try {
      return step(value);
    } finally {
      if (limited) apply(setLimit, ErrorType, [limit]);
      if (prepare !== undefined) apply(setPrepare, ErrorType, [prepare]);
    }
  };

  // What a method or getter returns for an object of its own type, and `other` for any
  // other object: the one test that no prototype, tag or own property of the object can
  // mislead. Any error but that TypeError, such as one for a full heap or stack, says
  // nothing about the object and is thrown on.
  const other = { __proto__: null };
  // What the tests are called with, so that a method gets past its own arguments: a getter
  // takes none, the methods of the weak types take an object and those of the web types a
  // name and a listener that may be null.
  const nothing = [],
    anObject = [other],
    aName = ["a", null];
  const typeErrorPrototype = TypeErrorType.prototype;
  const ownOf = (method, value, given) => {
    try {
      return apply(method, value, given);
    } catch (error) {
      if (
        typeof error === "object" &&
        error !== null &&
        prototypeOf(error) === typeErrorPrototype
      )
        return other;
      throw error;
    }
  };

  const PLAIN = 0,
    BOXED = 1,
    DATE = 2,
    REGEXP = 3,
    BUFFER = 4,
    SHARED = 5,
    MAP = 6,
    SET = 7,
    EXCEPTION = 8,
    SLOTS = 9,
    HOST = 10;
  // The type of an object that is no array, Error or view, and in `content` the primitive a
  // boxed one holds or a date's time. Runs nothing of the bundle's.
  let content;
  const typeOf = (value) => {
    if (ownOf(sizeOfMap, value, nothing) !== other) return MAP;
    if (ownOf(sizeOfSet, value, nothing) !== other) return SET;
    content = ownOf(valueOfDate, value, nothing);
    if (content !== other) return DATE;
    // Undefined for RegExp.prototype, which is no RegExp.
    if (typeof ownOf(regExpFlags.g, value, nothing) === "boolean")
      return REGEXP;
    content = ownOf(valueOfBoolean, value, nothing);
    if (content !== other) return BOXED;
    content = ownOf(valueOfNumber, value, nothing);
    if (content !== other) return BOXED;
    content = ownOf(valueOfString, value, nothing);
    if (content !== other) return BOXED;
    content = ownOf(valueOfBigInt, value, nothing);
    if (content !== other) return BOXED;
    if (ownOf(lengthOfBuffer, value, nothing) !== other) return BUFFER;
    if (ownOf(lengthOfShared, value, nothing) !== other) return SHARED;
    if (ownOf(exceptionName, value, nothing) !== other) return EXCEPTION;
    if (ownOf(valueOfSymbol, value, nothing) !== other || isRawJson(value))
      return SLOTS;
    for (let index = 0; index < slotTests.length; index++)
      if (ownOf(slotTests[index], value, anObject) !== other) return SLOTS;
    for (let index = 0; index < hostTests.length; index++)
      if (ownOf(hostTests[index], value, aName) !== other) return HOST;
    return isHost(value) ? HOST : PLAIN;
  };

  // Stands in the result for a buffer that will be moved, or a view of one, until it is.
  class Pending {
    #make;
    #value;
    constructor(make) {
      this.#make = make;
    }
    static is(value) {
      return typeof value === "object" && value !== null && #make in value;
    }
    static settle(pending) {
      pending.#value = pending.#make();
    }
    static result(value) {
      return Pending.is(value) ? value.#value : value;
    }
  }

  // An object whose members are still to be cloned waits as a frame on a stack of records,
  // so that only the heap bounds how deep a value is. `at` of the `count` members are done;
  // what the others mean is the kind's. The members of the object on top come first, which
  // is the standard's order.
  const MEMBERS = 0,
    ENTRIES = 1,
    VALUES = 2,
    CAUSE = 3;
  const wait = (work, kind, source, target, count) => {
    work.top = {
      __proto__: null,
      below: work.top,
      kind,
      source,
      target,
      count,
      at: 0,
      // MEMBERS: the first `dense` of them are the indexes from 0, and `names` are the rest.
      dense: 0,
      names: undefined,
      length: undefined,
      // ENTRIES, with a key and a value in turn, and VALUES: replaced one by one by clones.
      list: undefined,
    };
    return work.top;
  };

  // One descriptor for every plain property, as making one is much of the cost of a define.
  const slot = {
    __proto__: null,
    value: undefined,
    writable: true,
    enumerable: true,
    configurable: true,
  };
  const put = (work, target, key, value, enumerable) => {
    const late = work.moved !== undefined && Pending.is(value);
    if (late)
      work.late[work.late.length] = { __proto__: null, target, key, value };
    slot.value = late ? undefined : value;
    slot.enumerable = enumerable;
    define(target, key, slot);
    slot.value = undefined;
  };

  // Only the members are listed that are there, so a huge sparse array costs what it holds,
  // and the indexes of a dense one are counted and not kept.
  const arrayFrom = (work, value) => {
    const length = value.length;
    const names = newList();
    let dense = 0;
    for (const name in value) {
      // What the array inherits comes too.
      if (!hasOwn(value, name)) continue;
      if (names.length === 0 && name === apply(concatString, "", [dense]))
        dense++;
      else names[names.length] = name;
    }
    const target = [];
    const frame = wait(work, MEMBERS, value, target, dense + names.length);
    frame.dense = dense;
    frame.names = names;
    frame.length = length;
    return target;
  };
  const objectFrom = (work, value) => {
    const names = ownNames(value);
    const target = {};
    wait(work, MEMBERS, value, target, names.length).names = names;
    return target;
  };

  // The value of an own data property, or undefined: an accessor is not called.
  const ownValue = (value, key) => {
    const property = descriptor(value, key);
    return property !== undefined && hasOwn(property, "value")
      ? property.value
      : undefined;
  };
  const keepStack = (target, stack) => {
    if (typeof stack === "string") put(noWork, target, "stack", stack, false);
  };
  const noWork = { __proto__: null, moved: undefined };
  const errorFrom = (work, value) => {
    const name = value.name;
    const Type = (typeof name === "string" && errorTypes[name]) || ErrorType;
    const message = ownValue(value, "message");
    // Converts as the standard does: a Symbol throws a TypeError.
    const text =
      message === undefined ? undefined : apply(concatString, "", [message]);
    const cause = descriptor(value, "cause");
    const stack = ownValue(value, "stack") ?? apply(stackOf, value, []);
    const target = quietly(() => new Type());
    if (text !== undefined) put(noWork, target, "message", text, false);
    keepStack(target, stack);
    if (cause !== undefined && hasOwn(cause, "value"))
      wait(work, CAUSE, cause.value, target, 1);
    return target;
  };
  const exceptionFrom = (value) => {
    const message = apply(exceptionMessage, value, []),
      name = apply(exceptionName, value, []);
    const target = quietly(() => new DOMExceptionType(message, name));
    keepStack(target, ownValue(value, "stack"));
    return target;
  };

  const regExpFrom = (value) => {
    let flags = "";
    for (const flag in regExpFlags)
      if (apply(regExpFlags[flag], value, [])) flags += flag;
    return new RegExpType(apply(patternOf, value, []), flags);
  };

  const bufferFrom = (value) => {
    if (apply(isDetached, value, []))
      throw refused("A detached ArrayBuffer cannot be cloned");
    const length = apply(lengthOfBuffer, value, []);
    const target = apply(isResizable, value, [])
      ? new ArrayBufferType(length, {
          __proto__: null,
          maxByteLength: apply(maxLengthOfBuffer, value, []),
        })
      : new ArrayBufferType(length);
    apply(setBytes, new Uint8ArrayType(target), [new Uint8ArrayType(value)]);
    return target;
  };
  const outOfBounds = () =>
    refused(
      "A view that is outside its ArrayBuffer, or of a detached one, cannot be cloned",
    );
  const viewFrom = (work, value) => {
    const name = apply(arrayTypeOf, value, []);
    let Type, size, offset, bytes, count, buffer;
    if (name === undefined) {
      Type = DataViewType;
      size = 1;
      bytes = quietly((view) => ownOf(bytesOfView, view, nothing), value);
      if (bytes === other) throw outOfBounds();
      count = bytes;
      offset = apply(offsetOfView, value, []);
      buffer = apply(bufferOfView, value, []);
    } else {
      Type = arrayTypes[name];
      size = Type.BYTES_PER_ELEMENT;
      bytes = apply(bytesOf, value, []);
      // One that is out of bounds or detached says 0, and only this tells it from an empty
      // one.
      if (
        bytes === 0 &&
        quietly((view) => ownOf(arrayKeys, view, nothing), value) === other
      )
        throw outOfBounds();
      count = apply(countOf, value, []);
      offset = apply(offsetOf, value, []);
      buffer = apply(bufferOf, value, []);
    }
    // A buffer has no members, so this does not go deeper.
    const target = clone(work, buffer);
    const follows =
      apply(isResizable, buffer, []) &&
      apply(lengthOfBuffer, buffer, []) - offset - bytes < size;
    const make = () => {
      const copied = Pending.result(target);
      return follows
        ? new Type(copied, offset)
        : new Type(copied, offset, count);
    };
    const end = offset + (follows ? 0 : bytes);
    if (!Pending.is(target)) {
      // A getter may have made the buffer longer since it was copied.
      if (end > apply(lengthOfBuffer, target, [])) throw outOfBounds();
      return make();
    }
    const view = new Pending(make);
    work.views[work.views.length] = {
      __proto__: null,
      view,
      buffer,
      end,
    };
    return view;
  };

  // The clone of `value`, without its members yet: they wait on `work`'s stack. A clone is
  // remembered before its members are read, so cycles and shared references keep their
  // shape.
  const clone = (work, value) => {
    if (typeof value === "symbol") throw refused("A symbol cannot be cloned");
    if (typeof value === "function")
      throw refused("A function cannot be cloned");
    if (typeof value !== "object" || value === null) return value;
    const known = apply(getEntry, work.memory, [value]);
    if (known !== undefined) return known;
    const target = objectOf(work, value);
    apply(setEntry, work.memory, [value, target]);
    return target;
  };
  const objectOf = (work, value) => {
    if (isArray(value)) return arrayFrom(work, value);
    if (isError(value)) return errorFrom(work, value);
    if (isView(value)) return viewFrom(work, value);
    const blob = cloneBlob(value);
    if (blob !== undefined) return blob;
    switch (quietly(typeOf, value)) {
      case PLAIN:
        break;
      case BOXED: {
        const target = ObjectType(content);
        // It may be a long string, which nothing here should keep.
        content = undefined;
        return target;
      }
      case DATE:
        return new DateType(content);
      case REGEXP:
        return regExpFrom(value);
      case BUFFER:
        return bufferFrom(value);
      case SHARED:
        throw refused("A SharedArrayBuffer cannot be cloned");
      case MAP: {
        const list = newList();
        apply(eachEntry, value, [
          (entryValue, key) => {
            list[list.length] = key;
            list[list.length] = entryValue;
          },
        ]);
        const target = new MapType();
        wait(work, ENTRIES, value, target, list.length).list = list;
        return target;
      }
      case SET: {
        const list = newList();
        apply(eachValue, value, [
          (member) => {
            list[list.length] = member;
          },
        ]);
        const target = new SetType();
        wait(work, VALUES, value, target, list.length).list = list;
        return target;
      }
      case EXCEPTION:
        return exceptionFrom(value);
      case HOST:
        throw refused(
          "A host object, such as a Response or an AbortSignal, cannot be cloned",
        );
      default:
        throw uncloneable();
    }
    if (
      apply(isPrototype, PromiseType.prototype, [value]) ||
      apply(isPrototype, iteratorPrototype, [value]) ||
      apply(isPrototype, asyncIteratorPrototype, [value])
    )
      throw uncloneable();
    return objectFrom(work, value);
  };
  const uncloneable = () =>
    refused(
      "Only plain data can be cloned, not a Promise, an iterator or a weak reference",
    );

  // Clones the next member of `frame`. A getter may have done anything by then, so a name
  // is looked up again before it is read.
  const advance = (work, frame) => {
    const at = frame.at++;
    const { kind, source, target, list } = frame;
    if (kind === ENTRIES || kind === VALUES) list[at] = clone(work, list[at]);
    else if (kind === CAUSE)
      put(work, target, "cause", clone(work, source), false);
    else {
      const key = at < frame.dense ? at : frame.names[at - frame.dense];
      if (hasOwn(source, key))
        put(work, target, key, clone(work, source[key]), true);
    }
  };
  // Fills a Map or Set from the clones of its members, in their order.
  const fill = ({ kind, target, list }) => {
    if (kind === ENTRIES)
      for (let index = 0; index < list.length; index += 2)
        apply(setEntry, target, [
          Pending.result(list[index]),
          Pending.result(list[index + 1]),
        ]);
    else
      for (let index = 0; index < list.length; index++)
        apply(addValue, target, [Pending.result(list[index])]);
  };
  const finish = (work, frame) => {
    if (frame.list !== undefined) {
      // A member may still be pending, and adding it later would change the order.
      if (work.moved === undefined) fill(frame);
      else work.late[work.late.length] = frame;
    } else if (
      frame.length !== undefined &&
      frame.target.length !== frame.length
    )
      frame.target.length = frame.length;
  };

  // Checks `transfer` and remembers each of its buffers as pending.
  const reserve = (work, transfer) => {
    for (let index = 0; index < transfer.length; index++) {
      const buffer = transfer[index];
      if (
        quietly((value) => ownOf(lengthOfBuffer, value, nothing), buffer) ===
        other
      )
        throw refused("Only an ArrayBuffer can be transferred");
      if (apply(isImmutable, buffer, []))
        throw refused("An immutable ArrayBuffer cannot be transferred");
      if (apply(getEntry, work.memory, [buffer]) !== undefined)
        throw refused("An ArrayBuffer is in the transfer list twice");
      const pending = new Pending(() => apply(transferBuffer, buffer, []));
      apply(setEntry, work.memory, [buffer, pending]);
      work.moved[index] = pending;
    }
  };
  // Detaches the buffers and puts what took their place, and the views of it, in the
  // result. Nothing of the bundle's runs any more, so what is checked first stays true.
  const move = (work, transfer) => {
    const { moved, views, late } = work;
    for (let index = 0; index < transfer.length; index++)
      if (apply(isDetached, transfer[index], []))
        throw refused("A detached ArrayBuffer cannot be transferred");
    for (let index = 0; index < views.length; index++)
      if (views[index].end > apply(lengthOfBuffer, views[index].buffer, []))
        throw outOfBounds();
    for (let index = 0; index < moved.length; index++)
      Pending.settle(moved[index]);
    for (let index = 0; index < views.length; index++)
      Pending.settle(views[index].view);
    for (let index = 0; index < late.length; index++) {
      const { list, target, key, value } = late[index];
      if (list !== undefined) fill(late[index]);
      else
        define(target, key, { __proto__: null, value: Pending.result(value) });
    }
  };

  // Web IDL's `sequence<object> transfer = []` of an optional dictionary. The iteration is
  // the app's own to patch, as it is in any API that takes an iterable.
  const transferOf = (options) => {
    if (options === undefined || options === null) return undefined;
    if (!isObject(options))
      throw new TypeErrorType("options must be an object");
    const given = options.transfer;
    if (given === undefined) return undefined;
    if (!isObject(given))
      throw new TypeErrorType("transfer must be an iterable object");
    const list = newList();
    for (const value of given) {
      if (!isObject(value))
        throw new TypeErrorType("transfer must hold only objects");
      list[list.length] = value;
    }
    return list.length === 0 ? undefined : list;
  };

  const { structuredClone } = {
    structuredClone(value, options = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      if (arguments.length === 0)
        throw new TypeErrorType(
          "structuredClone requires 1 argument, but only 0 present",
        );
      const transfer = transferOf(options);
      const work = {
        __proto__: null,
        // Each object met so far and its clone.
        memory: new MapType(),
        top: undefined,
        // With a transfer list only: its buffers, the views of them, and what has to wait
        // until they have moved.
        moved: transfer && newList(),
        views: transfer && newList(),
        late: transfer && newList(),
      };
      if (transfer !== undefined) reserve(work, transfer);
      const result = clone(work, value);
      while (work.top !== undefined) {
        const frame = work.top;
        if (frame.at < frame.count) advance(work, frame);
        else {
          finish(work, frame);
          work.top = frame.below;
        }
      }
      if (transfer !== undefined) move(work, transfer);
      return Pending.result(result);
    },
  };

  const globals = { __proto__: null, structuredClone };
  return { __proto__: null, globals };
};
