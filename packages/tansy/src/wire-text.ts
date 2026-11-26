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
    // A surrogate pair encodes to 4 bytes, 2 for each half.
    bytes +=
      unit < 0x80 ? 1 : unit < 0x800 || (unit & 0xf800) === 0xd800 ? 2 : 3;
    if (bytes > limit) return (unit & 0xfc00) === 0xdc00 ? index - 1 : index;
  }
  return text.length;
}

/**
 * Declared (spoken) text as native takes it: well-formed, then cut on a code point to
 * MAX_ACCESSIBILITY_TEXT_BYTES. It is app data, such as a name in a label, so it is
 * repaired, never refused; the visible text is never cut.
 */
export function spokenText(text: string): string {
  const formed = wellFormed(text);
  const end = fittingLength(formed, MAX_ACCESSIBILITY_TEXT_BYTES);
  return end === formed.length ? formed : formed.slice(0, end);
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
