import { SourceMap } from "node:module";
import { dirname, resolve } from "node:path";
import type { IndexSourceMap } from "./refresh-link.js";
import type { PlainSourceMap } from "./source-map-compose.js";
import type { EnginePosition } from "./stack-frames.js";

/** A place in a source file. */
export interface OriginalPosition {
  /** Absolute path. */
  readonly file: string;
  /** 1-based. */
  readonly line: number;
  /** 1-based, in UTF-16 units. */
  readonly column: number;
}

interface Parsed {
  readonly lines: readonly string[];
  readonly map: SourceMap;
  readonly sources: ReadonlyMap<string, string | null>;
  /** How many lines come before the code of the first module; `null` for a bundle. */
  readonly linesBefore: number | null;
}

/**
 * A bundle, or a script of Fast Refresh, with its source map. Nothing is parsed until the first
 * error, so a run without errors costs only the memory.
 */
export class BundleMap {
  /** The script's path, which is also its name in stacks. */
  readonly path: string;
  readonly #script: Uint8Array;
  readonly #map: string | IndexSourceMap;
  #parsed: Parsed | null = null;

  /** @param map - as JSON, or an index map, which is kept as it is and not copied */
  constructor(path: string, script: Uint8Array, map: string | IndexSourceMap) {
    this.path = path;
    this.#script = script;
    this.#map = map;
  }

  /** Where a position in the script comes from; `null` if the map does not say. */
  locate({ line, column }: EnginePosition): OriginalPosition | null {
    const { lines, map } = this.#parse();
    const text = lines[line - 1];
    if (text === undefined) return null;
    // The engine reports some frames, such as a class's field initialisers, at the start of a
    // line whose first mapping follows the indentation.
    const indentation = text.length - text.trimStart().length;
    const entry = map.findEntry(
      line - 1,
      Math.max(unitsBefore(text, column - 1), indentation),
    );
    if (
      !("originalSource" in entry) ||
      // A stretch the map marks as generated has no source, whatever the types say.
      entry.originalSource === undefined ||
      // Before the first mapping of a line, `findEntry` answers with an earlier line's.
      entry.generatedLine !== line - 1
    )
      return null;
    return {
      file: this.#resolve(entry.originalSource),
      line: entry.originalLine + 1,
      column: entry.originalColumn + 1,
    };
  }

  /** A source file as it was built; `null` if the map does not hold it. */
  sourceText(file: string): string | null {
    return this.#parse().sources.get(file) ?? null;
  }

  /**
   * Whether a position is in what surrounds the modules of a script of Fast Refresh: the
   * registry with React's refresh runtime, or the script's last line, which runs the modules.
   */
  isRefreshRuntime({ line }: EnginePosition): boolean {
    const { lines, linesBefore } = this.#parse();
    // The text ends with a line break, after which there is one more, empty line.
    return (
      linesBefore !== null && (line <= linesBefore || line === lines.length - 1)
    );
  }

  #parse(): Parsed {
    if (this.#parsed === null) {
      const payload: PlainSourceMap | IndexSourceMap =
        typeof this.#map === "string" ? JSON.parse(this.#map) : this.#map;
      const maps =
        "sections" in payload
          ? payload.sections.map(({ map }) => map)
          : [payload];
      const lines = Buffer.from(this.#script).toString("utf8").split("\n");
      this.#parsed = {
        lines,
        // Node reads index maps too. Its types know only the flat ones.
        map: new SourceMap(
          payload as ConstructorParameters<typeof SourceMap>[0],
        ),
        sources: new Map(maps.flatMap((map) => this.#textsOf(map))),
        linesBefore:
          "sections" in payload
            ? (payload.sections[0]?.offset.line ?? lines.length)
            : null,
      };
    }
    return this.#parsed;
  }

  /** Each source of a map that has a name, and its text. */
  #textsOf({
    sources,
    sourcesContent,
  }: PlainSourceMap): (readonly [file: string, text: string | null])[] {
    return sources.flatMap((source, index) =>
      source === null
        ? []
        : [[this.#resolve(source), sourcesContent?.[index] ?? null] as const],
    );
  }

  /** A source is a URL: esbuild's is relative to the bundle, a module's own absolute. */
  #resolve(source: string): string {
    let path = source;
    try {
      path = decodeURIComponent(source);
    } catch {
      // Not an escaped URL, so it is the path itself.
    }
    return resolve(dirname(this.path), path);
  }
}

/** How many UTF-16 units of `text` its first `bytes` UTF-8 bytes are. */
function unitsBefore(text: string, bytes: number): number {
  let units = 0;
  for (let left = bytes; left > 0 && units < text.length; ) {
    const point = text.codePointAt(units) ?? 0;
    left -= point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
    units += point < 0x10000 ? 1 : 2;
  }
  return units;
}
