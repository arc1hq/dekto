import { MAX_ACCESSIBILITY_TEXT_BYTES, MAX_TEXT_BYTES } from "./protocol.js";

// ES2024 methods: the pinned QuickJS-NG and Node have them; the package's ES2022 lib
// does not declare them.
declare global {
  interface String {
    isWellFormed(): boolean;
    toWellFormed(): string;
  }
}

/**
 * `text` as a string native can decode: each lone surrogate (an emoji cut in half by a
 * UTF-16 slice) becomes U+FFFD. Returns `text` itself when it has none.
 */
export function wellFormed(text: string): string {
  // The check is O(1) for the engine's one-byte strings; toWellFormed always copies.
  return text.isWellFormed() ? text : text.toWellFormed();
}

/**
 * The length in UTF-16 units of the longest prefix of well-formed `text` whose UTF-8
 * encoding fits in `limit` bytes. It never splits a surrogate pair.
 */
function fittingLength(text: string, limit: number): number {
  // A UTF-16 unit encodes to at most 3 bytes, so short text needs no scan.
  if (text.length * 3 <= limit) return text.length;
  let bytes = 0;
  for (let index = 0; index < text.length; index++) {
    const unit = text.charCodeAt(index);
    bytes += unitBytes(unit);
    if (bytes > limit) return (unit & 0xfc00) === 0xdc00 ? index - 1 : index;
  }
  return text.length;
}

/** The UTF-8 bytes of one UTF-16 unit of well-formed text: a surrogate pair is 2 + 2. */
function unitBytes(unit: number): number {
  return unit < 0x80 ? 1 : unit < 0x800 || (unit & 0xf800) === 0xd800 ? 2 : 3;
}

/** The UTF-8 length of well-formed `text`. */
export function utf8Length(text: string): number {
  let bytes = 0;
  for (let index = 0; index < text.length; index++)
    bytes += unitBytes(text.charCodeAt(index));
  return bytes;
}

/**
 * Declared (spoken) text as native takes it: well-formed, then cut on a code point to
 * MAX_ACCESSIBILITY_TEXT_BYTES. It is app data, such as a name in a label, so it is
 * repaired, never refused; the visible text is never cut. Untyped code may pass a
 * number or bigint, which is spoken as `String()` writes it, as React renders a number
 * child. A boolean, a symbol or an object without a numeric `length` throws a
 * TypeError naming `name`, the app's prop; a function, an array or another object with
 * a numeric `length` takes the fast path and throws the engine's own TypeError there,
 * which names no prop.
 */
export function spokenText(text: string, name: string): string {
  // Every label of every update passes here, and in QuickJS the calls below cost about
  // 1% of a 10k-node commit; short well-formed text, the common case, skips them. A
  // number, bigint, boolean or plain object has no numeric `length`, so it fails the
  // test and reaches the check below without costing a string anything.
  return text.length * 3 <= MAX_ACCESSIBILITY_TEXT_BYTES && text.isWellFormed()
    ? text
    : cutText(
        typeof text === "string" ? wellFormed(text) : coercedText(text, name),
        MAX_ACCESSIBILITY_TEXT_BYTES,
      );
}

/** `String(value)` for a number or bigint (always well-formed); a TypeError otherwise. */
function coercedText(value: unknown, name: string): string {
  if (typeof value === "number" || typeof value === "bigint")
    return String(value);
  throw new TypeError(`${name} must be a string`);
}

/**
 * Well-formed `text` cut on a code point to at most `limit` UTF-8 bytes; `text` itself
 * when it fits.
 */
export function cutText(text: string, limit: number): string {
  const end = fittingLength(text, limit);
  return end === text.length ? text : text.slice(0, end);
}

// Native turns every line break typed or pasted into an input into one LF (multiline)
// or one space (single-line), CRLF included (tansy-core editing.rs `normalize`), and
// rejects a request or declaration that still holds one.
const BREAK = /[\r\n\u2028\u2029]/;
const BREAKS = /\r\n?|[\n\u2028\u2029]/g;

/**
 * `text` as an input holds it: well-formed, and each line break (CRLF, CR, LF, U+2028,
 * U+2029) one LF in a multiline input and one space in a single-line one, exactly as
 * native normalizes typing and paste. The result is never longer than `text`.
 */
export function fieldText(text: string, multiline: boolean): string {
  const formed = wellFormed(text);
  return BREAK.test(formed)
    ? formed.replace(BREAKS, multiline ? "\n" : " ")
    : formed;
}

/**
 * `text` well-formed, or a TypeError naming `what` when its UTF-8 encoding exceeds
 * MAX_TEXT_BYTES, the most native takes in one string.
 */
export function boundedText(text: string, what: string): string {
  const formed = wellFormed(text);
  if (fittingLength(formed, MAX_TEXT_BYTES) < formed.length)
    throw new TypeError(`${what} exceeds ${MAX_TEXT_BYTES} UTF-8 bytes`);
  return formed;
}

/**
 * Throws at render, where a boundary above can recover, when `text` normalized as
 * native stores it is over MAX_TEXT_BYTES; native would reject the whole batch.
 */
export function boundedInput(
  name: string,
  text: string | undefined,
  multiline: boolean,
): void {
  // Normalizing never lengthens text, and a UTF-16 unit is at most 3 UTF-8 bytes. A
  // non-string (an untyped null value) is the host config's to repair or refuse.
  if (typeof text === "string" && text.length * 3 > MAX_TEXT_BYTES)
    boundedText(fieldText(text, multiline), `TextInput ${name}`);
}
