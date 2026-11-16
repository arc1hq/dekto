/**
 * Dev-only mirror of tansy-core's v45 locale rules (`parse_pattern` and
 * `Locale::validate`), used by the protocol schema and its tests. The package
 * entry point never imports it: hosts validate locale data natively.
 */

/** Which locale pattern a check admits. */
export type LocalePatternKind = "date" | "long_date";

const encoder = new TextEncoder();

/** Unicode `Cc`: C0, DEL and C1. Bidi marks are format characters and pass. */
function hasControl(text: string): boolean {
  for (const character of text) {
    const scalar = character.codePointAt(0) ?? 0;
    if (scalar <= 0x1f || (scalar >= 0x7f && scalar <= 0x9f)) return true;
  }
  return false;
}

/** 1..=`maximum` UTF-8 bytes, no lone surrogate, no control character. */
export function isLocaleText(text: string, maximum: number): boolean {
  if (hasControl(text)) return false;
  // Iteration yields a lone surrogate as its own code point.
  for (const character of text) {
    const scalar = character.codePointAt(0) ?? 0;
    if (scalar >= 0xd800 && scalar <= 0xdfff) return false;
  }
  const bytes = encoder.encode(text).length;
  return bytes >= 1 && bytes <= maximum;
}

/** Compact JSON byte length, the measure of the 8 KiB rule; key order is irrelevant. */
export function localeWireBytes(locale: unknown): number {
  return encoder.encode(JSON.stringify(locale)).length;
}

const fields = { y: "year", M: "month", d: "day" } as const;

/**
 * The first grammar violation in `pattern`, as the code the shared fixture uses
 * (`"length"`, `"control"`, `"unknown_field"`, `"width"`, `"name_field"`,
 * `"unterminated_quote"`, `"duplicate:<field>"`, `"missing:<field>"`), or
 * undefined when the pattern is valid.
 */
export function localePatternError(
  pattern: string,
  kind: LocalePatternKind,
): string | undefined {
  const bytes = encoder.encode(pattern).length;
  if (bytes < 1 || bytes > 64) return "length";
  if (hasControl(pattern)) return "control";
  const seen = new Set<string>();
  let index = 0;
  while (index < pattern.length) {
    const character = pattern.charAt(index);
    if (character === "'") {
      if (pattern.charAt(index + 1) === "'") {
        index += 2;
        continue;
      }
      // Inside quotes, `''` is one quote and a lone `'` closes the text.
      let search = index + 1;
      for (;;) {
        const quote = pattern.indexOf("'", search);
        if (quote < 0) return "unterminated_quote";
        if (pattern.charAt(quote + 1) !== "'") {
          index = quote + 1;
          break;
        }
        search = quote + 2;
      }
      continue;
    }
    if (!/^[A-Za-z]$/.test(character)) {
      index++;
      continue;
    }
    let width = 1;
    while (pattern.charAt(index + width) === character) width++;
    index += width;
    const named =
      (character === "M" && width === 4) ||
      (character === "E" && (width === 1 || width === 4));
    const numeric =
      character === "y" ||
      ((character === "M" || character === "d") && width <= 2);
    if (!named && !numeric)
      return "MdE".includes(character) ? "width" : "unknown_field";
    if (kind !== "date") continue;
    if (named) return "name_field";
    const field = fields[character as keyof typeof fields];
    if (seen.has(field)) return `duplicate:${field}`;
    seen.add(field);
  }
  if (kind === "date")
    for (const field of Object.values(fields))
      if (!seen.has(field)) return `missing:${field}`;
  return undefined;
}
