(builtins, openStreams, tellBy) => {
  // Blob and File, as the File API defines them, and FormData, as the XMLHttpRequest
  // standard does, as far as an app without a document can use them. What a form looks like
  // as a body is in multipart.js, so a library that only asks `x instanceof FormData` does not
  // load that.
  //
  // Like streams.js, this file loads after the bundle has run, so it uses only syntax and the
  // built-ins it is given, has no template literals, and its lists and records have no
  // prototype. `openStreams` gives the inside of streams.js, which loads only for `stream()`.
  //
  // A Blob keeps all its bytes in one array that never leaves the files of the prelude:
  // whatever the app gets is a copy. So no bundle can change them, and a slice, a File made
  // from a Blob and a clone can look at the same array.
  //
  // Where this leaves the standards:
  // - A SharedArrayBuffer is refused, not turned into "[object SharedArrayBuffer]".
  // - A resizable ArrayBuffer is taken, with the bytes it has now.
  // - `stream()` gives a stream without byte reads, as every ReadableStream here is.
  const {
    define,
    setPrototype,
    prototypeOf,
    apply,
    iterator,
    iteratorPrototype,
    tag,
    PromiseType,
    TypeErrorType,
    RangeErrorType,
    concatString,
    wellFormed,
    lowerCase,
    now,
    min,
    max,
    TextEncoderType,
    encode,
    TextDecoderType,
    decode,
    Uint8ArrayType,
    arrayTypeOf,
    bufferOf,
    offsetOf,
    bytesOf,
    setBytes,
    isView,
    bufferOfView,
    offsetOfView,
    bytesOfView,
    lengthOfBuffer,
    lengthOfShared,
  } = builtins;

  // Lets this file construct a File without arguments; nothing outside this closure holds it.
  const internal = {};

  const isObject = (value) =>
    (typeof value === "object" && value !== null) ||
    typeof value === "function";
  const newList = () => setPrototype([], null);
  const required = (count, needed, name) => {
    if (count >= needed) return;
    throw new TypeErrorType(
      apply(concatString, name, [
        " requires ",
        needed,
        needed === 1 ? " argument" : " arguments",
        ", but only ",
        count,
        " present",
      ]),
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

  // Web IDL's `[Clamp] long long`: the nearest whole number, the even one of two.
  const LARGEST = 9007199254740991;
  const clamped = (value) => {
    const number = +value;
    if (number >= LARGEST) return LARGEST;
    if (number <= -LARGEST) return -LARGEST;
    const rest = number % 1,
      whole = number - rest;
    // Neither is true for NaN, which counts as 0.
    if (rest > 0.5 || (rest === 0.5 && whole % 2 !== 0)) return whole + 1;
    if (rest < -0.5 || (rest === -0.5 && whole % 2 !== 0)) return whole - 1;
    return whole || 0;
  };
  // Web IDL's `long long`, except that a number past its 64 bits does not wrap around.
  const longLong = (value) => {
    const number = +value;
    // Of NaN and an infinity too the difference is NaN, which counts as 0.
    return number - (number % 1) || 0;
  };

  const lengthOf = (bytes) => apply(bytesOf, bytes, []);
  // `count` bytes of `bytes` from `start`, not copied.
  const viewOf = (bytes, start, count) =>
    new Uint8ArrayType(
      apply(bufferOf, bytes, []),
      apply(offsetOf, bytes, []) + start,
      count,
    );
  // One new array of the arrays in `list`, which have `size` bytes together.
  const joinOf = (list, size) => {
    const whole = new Uint8ArrayType(size);
    let at = 0;
    for (let index = 0; index < list.length; index++) {
      const length = lengthOf(list[index]);
      // `set` refuses an array whose buffer is detached, which has no bytes.
      if (length !== 0) apply(setBytes, whole, [list[index], at]);
      at += length;
    }
    return whole;
  };
  // Not `new Uint8Array(bytes)`, which may ask the buffer for its constructor.
  const copyOf = (bytes) => {
    const copy = new Uint8ArrayType(lengthOf(bytes));
    apply(setBytes, copy, [bytes]);
    return copy;
  };
  const none = new Uint8ArrayType(0);
  const encoder = new TextEncoderType();
  // Throws a RangeError for a text of more than the 16 MiB that native converts at once.
  const encoded = (text) => apply(encode, encoder, [text]);

  // Whether `length`, the length getter of one type of buffer, takes `value`. An error that
  // says nothing about it, such as one for a full stack, is thrown on.
  const takes = (length, value) => {
    try {
      apply(length, value, []);
      return true;
    } catch (error) {
      if (prototypeOf(error) === TypeErrorType.prototype) return false;
      throw error;
    }
  };
  const bufferUnder = (view) =>
    apply(
      apply(arrayTypeOf, view, []) === undefined ? bufferOfView : bufferOf,
      view,
      [],
    );
  // The bytes of a buffer or a view as they are now, not copied, and none once the buffer is
  // detached or too short for the view.
  const bytesIn = (source) => {
    let buffer = source,
      offset = 0,
      length;
    if (isView(source)) {
      const typed = apply(arrayTypeOf, source, []) !== undefined;
      buffer = bufferUnder(source);
      if (typed) {
        length = apply(bytesOf, source, []);
        offset = apply(offsetOf, source, []);
      } else if (takes(bytesOfView, source)) {
        length = apply(bytesOfView, source, []);
        offset = apply(offsetOfView, source, []);
      } else length = 0;
    } else length = apply(lengthOfBuffer, source, []);
    return length === 0 ? none : new Uint8ArrayType(buffer, offset, length);
  };

  // Web IDL's `sequence<(BufferSource or Blob or USVString)>`. This is where the bundle's own
  // code runs: an iterator, a `toString`. The buffers are looked at only after the last of it,
  // as the standard has it, so one that a later part changed or detached counts as it is then.
  const partsOf = (given) => {
    const method = isObject(given) ? given[iterator] : undefined;
    if (method === undefined || method === null)
      throw new TypeErrorType("The parts must be an iterable object");
    // The loop would read the method again, which a getter can tell.
    const list = {
      __proto__: null,
      [iterator]: () => apply(method, given, []),
    };
    const parts = newList();
    for (const part of list) parts[parts.length] = partOf(part);
    return parts;
  };
  const partOf = (part) => {
    if (!isObject(part)) return usvString(part);
    if (isBlob(part)) return part;
    const buffer = isView(part) ? bufferUnder(part) : part;
    if (takes(lengthOfBuffer, buffer)) return part;
    if (takes(lengthOfShared, buffer))
      throw new TypeErrorType("A SharedArrayBuffer cannot be part of a Blob");
    return usvString(part);
  };
  // Replaces the line ends of UTF-8 `bytes`, in place, by the one of macOS and Linux.
  const withNativeEnds = (bytes) => {
    const length = lengthOf(bytes);
    let size = 0;
    for (let index = 0; index < length; index++) {
      const byte = bytes[index];
      if (byte !== 13) bytes[size++] = byte;
      else if (index + 1 === length || bytes[index + 1] !== 10)
        bytes[size++] = 10;
    }
    return viewOf(bytes, 0, size);
  };
  // The most bytes the engine puts in one buffer.
  const MAX_BYTES = 2147483647;
  // The bytes of converted `parts`.
  const contentOf = (parts, native) => {
    const list = newList();
    for (let index = 0; index < parts.length; index++) {
      const part = parts[index];
      if (typeof part !== "string")
        list[index] = isBlob(part) ? storageOf(part) : bytesIn(part);
      else list[index] = native ? withNativeEnds(encoded(part)) : encoded(part);
    }
    // A loop of its own: an error that `takes` caught above may have run the bundle's
    // `Error.prepareStackTrace`, and from here on nothing of the bundle's runs.
    let size = 0;
    for (let index = 0; index < list.length; index++)
      size += lengthOf(list[index]);
    if (size > MAX_BYTES)
      throw new RangeErrorType("A Blob holds at most 2147483647 bytes");
    // What is already this file's own is not copied again.
    if (
      parts.length === 1 &&
      (typeof parts[0] === "string" || isBlob(parts[0]))
    )
      return list[0];
    return joinOf(list, size);
  };
  // A type with a character outside of printable ASCII is none. So no type can end a header
  // line.
  const typeFrom = (text) => {
    for (let index = 0; index < text.length; index++)
      if (text[index] < " " || text[index] > "~") return "";
    return apply(lowerCase, text, []);
  };
  // The members of a BlobPropertyBag, read in the order of Web IDL.
  const propertiesOf = (options) => {
    const { endings } = options,
      kind = endings === undefined ? "transparent" : domString(endings);
    if (kind !== "transparent" && kind !== "native")
      throw new TypeErrorType('endings must be "transparent" or "native"');
    const { type } = options;
    return {
      __proto__: null,
      native: kind === "native",
      type: type === undefined ? "" : typeFrom(domString(type)),
    };
  };

  // Where `position` is in `size` bytes; a negative one counts from the end.
  const placeOf = (position, size) =>
    position < 0 ? max(size + position, 0) : min(position, size);
  // How the standard's reads end: a promise, which also takes what `read` throws.
  const reading = (read, convert) =>
    new PromiseType((resolve) => resolve(convert(read())));

  // What one chunk of `stream()` holds at most.
  const CHUNK_BYTES = 65536;
  const streamOf = (bytes) => {
    const { closeController, create, enqueue, nothing } = openStreams();
    const length = lengthOf(bytes);
    let at = 0;
    // With a mark of 0, so that nothing is copied before it is read.
    return create(
      {
        __proto__: null,
        pull: (controller) => {
          const left = length - at,
            count = min(left, CHUNK_BYTES);
          if (count !== 0)
            enqueue(controller, copyOf(viewOf(bytes, at, count)));
          at += count;
          if (at === length) closeController(controller);
        },
        cancel: nothing,
      },
      0,
    );
  };

  let isBlob, storageOf, typeOf, fill;
  class Blob {
    #bytes = none;
    #type = "";
    constructor(blobParts = undefined, options = undefined) {
      const parts = blobParts === undefined ? newList() : partsOf(blobParts);
      const { native, type } = propertiesOf(optionsOf(options));
      fill(this, contentOf(parts, native), type);
    }
    get size() {
      return lengthOf(this.#bytes);
    }
    get type() {
      return this.#type;
    }
    slice(start = undefined, end = undefined, contentType = undefined) {
      const size = lengthOf(this.#bytes);
      const from = start === undefined ? 0 : placeOf(clamped(start), size);
      const to = end === undefined ? size : placeOf(clamped(end), size);
      const type =
        contentType === undefined ? "" : typeFrom(domString(contentType));
      return newBlob(
        viewOf(this.#bytes, from, to > from ? to - from : 0),
        type,
      );
    }
    stream() {
      return streamOf(this.#bytes);
    }
    text() {
      return reading(
        () => this.#bytes,
        (bytes) => apply(decode, new TextDecoderType(), [bytes]),
      );
    }
    arrayBuffer() {
      return reading(
        () => this.#bytes,
        (bytes) => apply(bufferOf, copyOf(bytes), []),
      );
    }
    bytes() {
      return reading(() => this.#bytes, copyOf);
    }
    static {
      isBlob = (value) => #bytes in value;
      storageOf = (blob) => blob.#bytes;
      typeOf = (blob) => blob.#type;
      fill = (blob, bytes, type) => {
        blob.#bytes = bytes;
        blob.#type = type;
      };
    }
  }

  let isFile, nameOf, newFile;
  class File extends Blob {
    #name;
    #lastModified;
    constructor(fileBits, fileName, options = undefined) {
      if (fileBits === internal) {
        super();
        return;
      }
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 2, "File");
      const parts = partsOf(fileBits),
        name = usvString(fileName),
        bag = optionsOf(options),
        { native, type } = propertiesOf(bag),
        { lastModified } = bag;
      const modified =
        lastModified === undefined ? now() : longLong(lastModified);
      // Without arguments, because a bundle can put another class in Blob's place here.
      super();
      fill(this, contentOf(parts, native), type);
      this.#name = name;
      this.#lastModified = modified;
    }
    get name() {
      return this.#name;
    }
    get lastModified() {
      return this.#lastModified;
    }
    static {
      isFile = (value) => #name in value;
      nameOf = (file) => file.#name;
      // A File of a Blob's bytes and type. A `name` of undefined stands for the File's own, or
      // for "blob", which the standard calls one that had no name.
      newFile = (blob, name) => {
        const file = new File(internal),
          named = isFile(blob);
        fill(file, storageOf(blob), typeOf(blob));
        file.#name = name ?? (named ? blob.#name : "blob");
        file.#lastModified = named ? blob.#lastModified : now();
        return file;
      };
    }
  }

  // Takes `bytes`, of which nothing else may keep a reference that can change them.
  const newBlob = (bytes, type) => {
    const blob = new Blob();
    fill(blob, bytes, type);
    return blob;
  };

  // The value of a form's entry: a string, or a File of its own for a Blob. `count` says how
  // many arguments were given, because only a Blob may come with a file name.
  const entryValueOf = (value, count, filename) => {
    if (isObject(value) && isBlob(value)) {
      const name =
        count < 3 || filename === undefined ? undefined : usvString(filename);
      return name === undefined && isFile(value) ? value : newFile(value, name);
    }
    if (count >= 3)
      throw new TypeErrorType("Only a Blob can be given with a file name");
    return usvString(value);
  };

  let isForm, entriesOf;
  class FormData {
    // Records of a name and a value. Every argument is converted before the list is looked at,
    // so a `toString` may call back into the same form.
    #entries = newList();
    constructor(form = undefined, submitter = null) {
      if (form !== undefined || (submitter !== null && submitter !== undefined))
        throw new TypeErrorType(
          "FormData takes no arguments: there are no HTML forms",
        );
    }
    append(name, value, filename = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      const count = arguments.length;
      required(count, 2, "append");
      name = usvString(name);
      value = entryValueOf(value, count, filename);
      const entries = this.#entries;
      entries[entries.length] = { __proto__: null, name, value };
    }
    delete(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "delete");
      name = usvString(name);
      const entries = this.#entries;
      let kept = 0;
      for (let index = 0; index < entries.length; index++)
        if (entries[index].name !== name) entries[kept++] = entries[index];
      entries.length = kept;
    }
    get(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "get");
      name = usvString(name);
      const entries = this.#entries;
      for (let index = 0; index < entries.length; index++)
        if (entries[index].name === name) return entries[index].value;
      return null;
    }
    getAll(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "getAll");
      name = usvString(name);
      const entries = this.#entries,
        values = [];
      for (let index = 0; index < entries.length; index++)
        if (entries[index].name === name)
          // The app's own array, so a setter on Array.prototype must not see this.
          define(values, values.length, {
            __proto__: null,
            value: entries[index].value,
            writable: true,
            enumerable: true,
            configurable: true,
          });
      return values;
    }
    has(name) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "has");
      name = usvString(name);
      const entries = this.#entries;
      for (let index = 0; index < entries.length; index++)
        if (entries[index].name === name) return true;
      return false;
    }
    set(name, value, filename = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      const count = arguments.length;
      required(count, 2, "set");
      name = usvString(name);
      value = entryValueOf(value, count, filename);
      const entries = this.#entries,
        entry = { __proto__: null, name, value };
      let kept = 0,
        found = false;
      for (let index = 0; index < entries.length; index++) {
        if (entries[index].name !== name) entries[kept++] = entries[index];
        else if (!found) {
          found = true;
          entries[kept++] = entry;
        }
      }
      entries.length = kept;
      if (!found) entries[kept] = entry;
    }
    forEach(callback, thisArg = undefined) {
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      required(arguments.length, 1, "forEach");
      const entries = this.#entries;
      if (typeof callback !== "function")
        throw new TypeErrorType("forEach requires a function");
      for (let index = 0; index < entries.length; index++) {
        const { name, value } = entries[index];
        apply(callback, thisArg, [value, name, this]);
      }
    }
    entries() {
      return new FormDataIterator(this.#entries, 2);
    }
    keys() {
      return new FormDataIterator(this.#entries, 0);
    }
    values() {
      return new FormDataIterator(this.#entries, 1);
    }
    static {
      isForm = (value) => #entries in value;
      entriesOf = (form) => form.#entries;
      tellBy(isForm);
    }
  }
  define(FormData.prototype, iterator, {
    __proto__: null,
    value: FormData.prototype.entries,
    writable: true,
    configurable: true,
  });

  // Live, as Web IDL's pair iterators are: each `next` reads the form's current entries.
  class FormDataIterator {
    #entries;
    #kind;
    #index = 0;
    constructor(entries, kind) {
      this.#entries = entries;
      this.#kind = kind;
    }
    next() {
      const entries = this.#entries;
      if (this.#index >= entries.length)
        return { value: undefined, done: true };
      const { name, value } = entries[this.#index++];
      const kind = this.#kind;
      return {
        value: kind === 2 ? [name, value] : kind === 0 ? name : value,
        done: false,
      };
    }
  }
  delete FormDataIterator.prototype.constructor;
  setPrototype(FormDataIterator.prototype, iteratorPrototype);

  const tagged = (type, value) =>
    define(type.prototype, tag, { __proto__: null, value, configurable: true });
  tagged(Blob, "Blob");
  tagged(File, "File");
  tagged(FormData, "FormData");
  tagged(FormDataIterator, "FormData Iterator");

  const globals = { __proto__: null, Blob, File, FormData };
  // What body.js, multipart.js and structuredClone need. None of it runs a bundle's code.
  const internals = {
    __proto__: null,
    isBlob,
    isFile,
    isForm,
    storageOf,
    typeOf,
    nameOf,
    entriesOf,
    newBlob,
    newFile,
    typeFrom,
    viewOf,
    joinOf,
    // A copy that shares the bytes, or undefined for what is neither a Blob nor a File.
    cloneOf: (value) => {
      if (!isBlob(value)) return undefined;
      return isFile(value)
        ? newFile(value, undefined)
        : newBlob(storageOf(value), typeOf(value));
    },
  };
  return { __proto__: null, globals, internals };
};
