// The stack format of the runner's engine, QuickJS-NG, as `fixtures/stacks` captured it:
//
//     at name (file:line:column)     at file:line:column     at name (native)
//
// Lines are 1-based; columns are 1-based and count UTF-8 bytes. Nothing is escaped, so a name
// or a file may hold spaces, parentheses and colons. React's component stacks use the same
// format, with `(<anonymous>)` where React knows no position.

/** A place in a script as the engine names it. */
export interface EnginePosition {
  readonly file: string;
  readonly line: number;
  /** 1-based, in UTF-8 bytes. */
  readonly column: number;
}

/** One line of a stack. */
export interface EngineFrame {
  /** The function or component, or `null` if it is anonymous. */
  readonly name: string | null;
  readonly position: EnginePosition | null;
  /** What stands in the place of a position: `native`, or `missing`. */
  readonly note: string | null;
}

/** The scripts an engine was given, as a set or as the keys of a map. */
export interface ScriptNames {
  has(name: string): boolean;
  keys(): Iterable<string>;
}

const ANONYMOUS = "<anonymous>";
const NOTES = new Set(["native", "missing"]);

/**
 * Parses one line of a stack; `null` if it is none. Frames in one of `scripts` are recognised by
 * its exact path, whatever characters it and the function's name hold.
 */
export function parseFrame(
  line: string,
  scripts: ScriptNames,
): EngineFrame | null {
  const text = line.trimStart();
  if (!text.startsWith("at ")) return null;
  const rest = text.slice("at ".length);
  const bare = parsePosition(rest);
  if (bare !== null && (scripts.has(bare.file) || !bare.file.includes(" ")))
    return { name: null, position: bare, note: null };
  if (!rest.endsWith(")")) return null;
  const open = placeStart(rest, scripts);
  if (open === -1) return null;
  const name = rest.slice(0, open);
  const inside = rest.slice(open + " (".length, -1);
  const position = parsePosition(inside);
  if (position === null && inside !== ANONYMOUS && !NOTES.has(inside))
    return null;
  return {
    name: name === ANONYMOUS ? null : name,
    position,
    note: NOTES.has(inside) ? inside : null,
  };
}

/** Where the ` (` before the place is. */
function placeStart(rest: string, scripts: ScriptNames): number {
  let inScript = -1;
  // The last one is the place: a function's name may hold another.
  for (const script of scripts.keys())
    inScript = Math.max(inScript, rest.lastIndexOf(` (${script}:`));
  if (inScript !== -1) return inScript;
  // Another script is named by an absolute path, which may hold ` (` itself, or by a word.
  const absolute = rest.indexOf(" (/");
  return absolute === -1 ? rest.lastIndexOf(" (") : absolute;
}

function parsePosition(text: string): EnginePosition | null {
  const match = /^(.+):(\d{1,9}):(\d{1,9})$/s.exec(text);
  return match?.[1] === undefined
    ? null
    : { file: match[1], line: Number(match[2]), column: Number(match[3]) };
}
