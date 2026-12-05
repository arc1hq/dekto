import { readdirSync, readFileSync } from "node:fs";
import { readRepoFile } from "./rust-constants.test-helper.js";

/**
 * Reads wire enum spellings from both sides so `wire-enums.test.ts` can pin the
 * TypeScript lists to dekto-core's `wire_enum!` tables (WIRE-ENUMS). Dev-only: nothing
 * in the package entry reaches this file.
 *
 * Both readers are strict: a line or capture they do not recognise throws, naming
 * where it is, so a new syntax form fails loudly instead of being skipped.
 */

/** One `wire_enum!` invocation: the enum, where it is declared and its table. */
export interface RustWireEnum {
  readonly name: string;
  readonly file: string;
  readonly spellings: readonly string[];
}

const CORE = "crates/dekto-core/src/";

/** Every `wire_enum!` invocation under dekto-core's `src`, by enum name. */
export function readRustWireEnums(): ReadonlyMap<string, RustWireEnum> {
  const files = readdirSync(new URL(`../../../${CORE}`, import.meta.url), {
    recursive: true,
    encoding: "utf8",
  })
    .filter((file) => file.endsWith(".rs"))
    .sort();
  const enums = new Map<string, RustWireEnum>();
  for (const relative of files) {
    const file = `${CORE}${relative}`;
    for (const found of rustWireEnums(readRepoFile(file), file)) {
      const earlier = enums.get(found.name);
      if (earlier !== undefined)
        throw new Error(
          `wire_enum! ${found.name} is declared in ${earlier.file} and ${file}`,
        );
      enums.set(found.name, found);
    }
  }
  return enums;
}

/**
 * The `wire_enum!` invocations in one Rust source. Inside an invocation every line
 * must be blank, a doc comment, an attribute, the `enum` line, a
 * `Variant = "spelling",` line or a closing brace.
 */
export function rustWireEnums(source: string, file: string): RustWireEnum[] {
  const lines = source.split("\n");
  const found: RustWireEnum[] = [];
  for (let index = 0; index < lines.length; index++) {
    if (lines[index] !== "wire_enum! {") continue;
    let name: string | undefined;
    const spellings: string[] = [];
    let end = index + 1;
    for (; end < lines.length && lines[end] !== "}"; end++) {
      const line = (lines[end] ?? "").trim();
      const enumLine = /^pub(?:\([a-z]+\))? enum (\w+) \{$/.exec(line);
      const variant = /^\w+ = "([^"\\]*)",$/.exec(line);
      if (enumLine?.[1] !== undefined) name = enumLine[1];
      else if (variant?.[1] !== undefined) spellings.push(variant[1]);
      else if (!/^(|\/\/\/.*|#\[.*\]|\})$/.test(line))
        throw new Error(
          `${file}:${end + 1}: unrecognised wire_enum! line: ${line}`,
        );
    }
    if (name === undefined || spellings.length === 0 || end === lines.length)
      throw new Error(`${file}:${index + 1}: incomplete wire_enum! invocation`);
    found.push({ name, file, spellings });
    index = end;
  }
  return found;
}

/** Where a TypeScript list of spellings is written. */
export interface Site {
  /** A production file of this package, such as `protocol.schema.ts`. */
  readonly file: string;
  /** Captures the list: the inside of `z.enum([…])`, a `z.literal(…)` or a union. */
  readonly site: RegExp;
  /** How many times the site occurs; every occurrence must carry the same list. */
  readonly count?: number;
}

/** A site's spellings, and where its matches lie so coverage can be counted. */
export interface SiteSpellings {
  readonly spellings: readonly string[];
  readonly ranges: readonly { readonly start: number; readonly end: number }[];
}

/**
 * The spellings `site` captures in its file. It must match exactly `count` times
 * (default once), each capture must consist only of string literals separated by
 * commas, bars and whitespace, and every match must carry the same list.
 */
export function readSiteSpellings({
  file,
  site,
  count = 1,
}: Site): SiteSpellings {
  const source = readFileSync(new URL(file, import.meta.url), "utf8");
  const origin = `src/${file}`;
  const hits = [
    ...source.matchAll(new RegExp(site, `${site.flags.replace("g", "")}g`)),
  ];
  if (hits.length !== count)
    throw new Error(
      `expected ${count} match${count === 1 ? "" : "es"} of ${site} in ${origin}, found ${hits.length}`,
    );
  const lists = hits.map((hit) => {
    const capture = hit[1];
    if (capture === undefined) throw new Error(`${site} captures no list`);
    return stringList(capture, `${site} in ${origin}`);
  });
  const [first] = lists;
  if (first === undefined) throw new Error(`${site} matched nothing`);
  for (const list of lists)
    if (list.join("\0") !== first.join("\0"))
      throw new Error(
        `${site} in ${origin}: occurrences differ: ${JSON.stringify(lists)}`,
      );
  return {
    spellings: first,
    ranges: hits.map((hit) => ({
      start: hit.index,
      end: hit.index + hit[0].length,
    })),
  };
}

/** The string literals of `text`, which may hold nothing else but separators. */
export function stringList(text: string, origin: string): string[] {
  const spellings: string[] = [];
  const token = /\s*"([^"\\]*)"\s*(?:[,|]|$)|\s+$/y;
  for (let at = 0; at < text.length; ) {
    token.lastIndex = at;
    const match = token.exec(text);
    if (match === null)
      throw new Error(
        `${origin}: not a list of string literals at ${JSON.stringify(text.slice(at, at + 20))}`,
      );
    if (match[1] !== undefined) spellings.push(match[1]);
    at = token.lastIndex;
  }
  if (spellings.length === 0) throw new Error(`${origin}: empty list`);
  return spellings;
}
