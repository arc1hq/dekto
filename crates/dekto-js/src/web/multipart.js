(builtins, needed) => {
  // A FormData as a body: the HTML standard's "multipart/form-data encoding algorithm". It
  // loads when a bundle first sends a form, and keeps the rules of blob.js, which it builds on.
  const {
    apply,
    concatString,
    findText,
    min,
    sliceString,
    RangeErrorType,
    setPrototype,
    TextEncoderType,
    encode,
    bytesOf,
  } = builtins;
  const { blobs, newUuid } = needed;
  const { entriesOf, joinOf, nameOf, storageOf, typeOf } = blobs;
  const encoder = new TextEncoderType();
  const encoded = (text) => apply(encode, encoder, [text]);
  // Not a template, which calls the `concat` that the bundle may have replaced.
  const joined = (first, more) => apply(concatString, first, more);

  // `text` with every line end, a single CR or LF too, as CR and LF. Each search goes on
  // where the one before it ended, so the work is linear.
  const withLineEnds = (text) => {
    const next = (end, from) => {
      const found = apply(findText, text, [end, from]);
      return found < 0 ? text.length : found;
    };
    let cr = next("\r", 0),
      lf = next("\n", 0),
      from = 0,
      result = "";
    while (cr !== lf) {
      const at = min(cr, lf);
      result += joined(apply(sliceString, text, [from, at]), ["\r\n"]);
      from = lf === cr + 1 ? lf + 1 : at + 1;
      if (cr < from) cr = next("\r", from);
      if (lf < from) lf = next("\n", from);
    }
    return from === 0 ? text : result + apply(sliceString, text, [from]);
  };
  // A name for between quotes. Without these three no name can end its header line or its
  // quotes, so it cannot forge a header or a part.
  const ESCAPES = { __proto__: null, "\n": "%0A", "\r": "%0D", '"': "%22" };
  const escaped = (name) => {
    let result = "";
    for (let index = 0; index < name.length; index++)
      result += ESCAPES[name[index]] ?? name[index];
    return result;
  };

  // The bytes of `form` in a new array, and the type that names their boundary. Throws a
  // RangeError for more than `limit` bytes before they are joined.
  const encodeForm = (form, limit) => {
    // Random, so that no file or value can hold it.
    const boundary = joined("----dekto-", [newUuid()]);
    const entries = entriesOf(form),
      pieces = setPrototype([], null);
    let size = 0,
      // What goes before the next value, with the line end that belongs to the one before.
      text = "";
    const check = (more) => {
      if (size + more > limit)
        throw new RangeErrorType("the form is over the limit of a body");
    };
    const add = (bytes) => {
      const length = apply(bytesOf, bytes, []);
      check(length);
      size += length;
      pieces[pieces.length] = bytes;
    };
    for (let index = 0; index < entries.length; index++) {
      const { name, value } = entries[index],
        isText = typeof value === "string";
      // Before any of it is escaped or encoded, because a character is at least one byte.
      check(text.length + name.length + (isText ? value.length : 0));
      text = joined(text, [
        "--",
        boundary,
        '\r\nContent-Disposition: form-data; name="',
        escaped(withLineEnds(name)),
      ]);
      if (isText) text = joined(text, ['"\r\n\r\n']);
      else
        text = joined(text, [
          '"; filename="',
          escaped(nameOf(value)),
          '"\r\nContent-Type: ',
          typeOf(value) || "application/octet-stream",
          "\r\n\r\n",
        ]);
      add(encoded(text));
      // A long text is encoded by itself, so that no more copies of it are made.
      add(isText ? encoded(withLineEnds(value)) : storageOf(value));
      text = "\r\n";
    }
    add(encoded(joined(text, ["--", boundary, "--\r\n"])));
    return {
      __proto__: null,
      bytes: joinOf(pieces, size),
      type: joined("multipart/form-data; boundary=", [boundary]),
    };
  };

  return { __proto__: null, internals: { __proto__: null, encodeForm } };
};
