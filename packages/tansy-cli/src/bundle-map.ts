import { SourceMap } from "node:module";
import { dirname, resolve } from "node:path";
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
}

/**
 * A bundle with its source map. Nothing is parsed until the first error, so a run without
 * errors costs only the memory.
 */
export class BundleMap {
  /** The bundle's path, which is also its name in stacks. */
  readonly path: string;
  readonly #script: Uint8Array;
  readonly #map: string;
  #parsed: Parsed | null = null;

  constructor(path: string, script: Uint8Array, map: string) {
    this.path = path;
    this.#script = script;
    this.#map = map;
  }

  /** Where a position in the bundle comes from; `null` if the map does not say. */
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

  #parse(): Parsed {
    if (this.#parsed === null) {
      const payload = JSON.parse(this.#map);
      this.#parsed = {
        lines: Buffer.from(this.#script).toString("utf8").split("\n"),
        map: new SourceMap(payload),
        sources: new Map(
          payload.sources.map((source: string, index: number) => [
            this.#resolve(source),
            payload.sourcesContent?.[index] ?? null,
          ]),
        ),
      };
    }
    return this.#parsed;
  }

  /** esbuild names sources by URLs relative to the bundle. */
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
