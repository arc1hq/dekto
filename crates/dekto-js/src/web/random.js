(builtins, randomBytes, tellBy) => {
  // `crypto` and its class `Crypto`, with the two members of the Web Cryptography standard
  // that need no algorithm: getRandomValues and randomUUID. There is no `subtle`, so a
  // library that looks for it takes its other path.
  //
  // Like streams.js, this file loads after the bundle has run, so it uses only syntax, the
  // built-ins and `randomBytes`, and has no template literals. `randomBytes(length)` is
  // native (random.rs): a new Uint8Array with that many bytes from the operating system, or
  // undefined when the system gave none.
  const {
    define,
    apply,
    tag,
    TypeErrorType,
    DOMExceptionType,
    Uint8ArrayType,
    arrayTypeOf,
    bufferOf,
    offsetOf,
    bytesOf,
    setBytes,
  } = builtins;
  // Lets this file construct Crypto; nothing outside this closure holds it.
  const internal = {};

  // The most bytes one call fills, from the standard. Native refuses more too.
  const MAX_BYTES = 65536;
  const INTEGER_TYPES = {
    __proto__: null,
    Int8Array: true,
    Uint8Array: true,
    Uint8ClampedArray: true,
    Int16Array: true,
    Uint16Array: true,
    Int32Array: true,
    Uint32Array: true,
    BigInt64Array: true,
    BigUint64Array: true,
  };
  const DIGITS = "0123456789abcdef";

  // A failure is thrown, never covered by a weaker source.
  const fresh = (length) => {
    const bytes = randomBytes(length);
    if (bytes === undefined)
      throw new DOMExceptionType(
        "The operating system gave no random bytes",
        "OperationError",
      );
    return bytes;
  };

  const newUuid = () => {
    const bytes = fresh(16);
    // RFC 9562: version 4 and the variant 10 in binary.
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let text = "";
    for (let index = 0; index < 16; index++) {
      if (index === 4 || index === 6 || index === 8 || index === 10)
        text += "-";
      text += DIGITS[bytes[index] >> 4] + DIGITS[bytes[index] & 0x0f];
    }
    return text;
  };

  class Crypto {
    #genuine;
    constructor(key = undefined) {
      if (key !== internal) throw new TypeErrorType("Illegal constructor");
    }
    static {
      tellBy((value) => #genuine in value);
    }
    static #check(value) {
      if (!(#genuine in value)) throw new TypeErrorType("Illegal invocation");
    }
    getRandomValues(array) {
      Crypto.#check(this);
      // biome-ignore lint/complexity/noArguments: WebIDL counts the arguments given; a rest parameter would change the function's length
      if (arguments.length === 0)
        throw new TypeErrorType(
          "getRandomValues requires 1 argument, but only 0 present",
        );
      // The engine's own name of the array's type: undefined for anything else, and what a
      // subclass or an own property says does not count.
      if (INTEGER_TYPES[apply(arrayTypeOf, array, [])] !== true)
        throw new DOMExceptionType(
          "getRandomValues requires an integer typed array",
          "TypeMismatchError",
        );
      const length = apply(bytesOf, array, []);
      if (length > MAX_BYTES)
        throw new DOMExceptionType(
          "getRandomValues fills at most 65536 bytes",
          "QuotaExceededError",
        );
      // A view of a detached buffer has no bytes either, and cannot be viewed again.
      if (length === 0) return array;
      const view = new Uint8ArrayType(
        apply(bufferOf, array, []),
        apply(offsetOf, array, []),
        length,
      );
      apply(setBytes, view, [fresh(length)]);
      return array;
    }
    randomUUID() {
      Crypto.#check(this);
      return newUuid();
    }
  }
  define(Crypto.prototype, tag, {
    __proto__: null,
    value: "Crypto",
    configurable: true,
  });

  const globals = { __proto__: null, crypto: new Crypto(internal), Crypto };
  // multipart.js makes a form's boundary with it.
  const internals = { __proto__: null, newUuid };
  return { __proto__: null, globals, internals };
};
