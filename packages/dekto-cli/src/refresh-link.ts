import { resolve } from "node:path";
import type { Metafile } from "esbuild";
import {
  type CompiledModule,
  type ModuleFile,
  RefreshCompileError,
} from "./refresh-compile.js";
import type { Graph, GraphModule, Reload } from "./refresh-runtime/contract.js";
import type { PlainSourceMap } from "./source-map-compose.js";

// The scripts Fast Refresh sends to the engine (docs/decisions/HOT-1.md), written from the
// metafile of the app's bundle and its files compiled one by one. Nothing here reads a file:
//
//   moduleFiles(app, metafile)  →  RefreshCompiler.compile  →  refreshBuild(…)
//     →  fullScript(build, runtime), and patchScript(build, full) for an engine that runs `full`
//
// What a file is called, and what each import of it means, is as esbuild resolved it.

/** A build that succeeded, and what its files compiled to. */
export interface BuiltApp {
  /** The number of the build. Two builds of one run never have the same. */
  readonly build: number;
  /** The absolute directory of the app's package.json, where esbuild ran. */
  readonly app: string;
  readonly metafile: Metafile;
  /** The app's bundle, as esbuild wrote it in this build. */
  readonly bundle: Uint8Array;
  /** What the compiler made of {@link moduleFiles}. */
  readonly modules: ReadonlyMap<string, CompiledModule>;
  /**
   * What the app is made of beside its modules, such as package.json, tsconfig.json and
   * assets: something for each that differs if it does, by the name people read.
   */
  readonly surroundings: Readonly<Record<string, string>>;
}

/** What a later build is compared with, of the build the engine was loaded with. */
export interface LoadedBuild {
  /** Its `base` is the number of the build. */
  readonly graph: Graph;
  readonly surroundings: Readonly<Record<string, string>>;
}

/** A build of which scripts can be written. */
export interface RefreshBuild extends LoadedBuild {
  readonly modules: ReadonlyMap<string, LinkedModule>;
  /** Whether the app's bundle is strict as a whole. */
  readonly strict: boolean;
}

interface LinkedModule extends CompiledModule {
  readonly format: ModuleFile["format"];
}

/** A source map of version 3 that holds one map per module. */
export interface IndexSourceMap {
  readonly version: 3;
  readonly sections: readonly {
    /** Where the map begins in the script. Both count from 0. */
    readonly offset: { readonly line: number; readonly column: number };
    readonly map: PlainSourceMap;
  }[];
}

/** A script for the engine. Its value is the registry's `Outcome` as JSON. */
export interface RefreshScript {
  readonly script: string;
  /** Holds the modules' own maps, with the text of each source, and copies none. */
  readonly map: IndexSourceMap;
  /** The modules whose code is in the script, by key, with the hash of that code. */
  readonly defined: ReadonlyMap<string, string>;
}

/** A file of a build, as esbuild's metafile describes it. */
type Input = Metafile["inputs"][string];

/** What esbuild adds to the name of a file that is imported with a type and without one. */
const ATTRIBUTES = / with \{ [^{}]* \}$/;

const DIRECTIVE = '"use strict";';

/**
 * The files of a build as {@link RefreshCompiler} takes them, each once.
 *
 * Throws a {@link RefreshCompileError} if one is more than its file: the text of a `data:` URL,
 * or a file imported as another type than its name says. Such an app runs as a bundle only.
 */
export function moduleFiles(app: string, { inputs }: Metafile): ModuleFile[] {
  const files = new Map<string, ModuleFile>();
  for (const [path, input] of Object.entries(inputs)) {
    const key = keyOf(path, input.with);
    files.set(key, { path: resolve(app, key), format: formatOf(input) });
  }
  return [...files.values()];
}

/**
 * Makes the registry's graph of a build.
 *
 * Throws a {@link RefreshCompileError} if {@link moduleFiles} does, or if a file both imports
 * and requires a module and the bundle gives it two different things: the compiled code has one
 * `require` for both. Such an app runs as a bundle only.
 */
export function refreshBuild(built: BuiltApp): RefreshBuild {
  const { app, build, bundle, metafile, surroundings } = built;
  const modules = new Map<string, LinkedModule>();
  const graph = new Map<string, GraphModule>();
  for (const [path, input] of Object.entries(metafile.inputs)) {
    const key = keyOf(path, input.with);
    const module = built.modules.get(resolve(app, key));
    if (module === undefined)
      throw new Error(`${key} is part of the build and was not compiled`);
    const { hash, request } = module;
    const { imports, nodeImports } = importsOf(key, module, {
      records: input.imports,
      inputs: metafile.inputs,
    });
    modules.set(key, { ...module, format: formatOf(input) });
    graph.set(key, {
      hash,
      imports,
      ...(nodeImports.length === 0 ? {} : { nodeImports }),
      ...(module.app ? { app: true } : {}),
      ...(request === null ? {} : { request }),
    });
  }
  return {
    graph: {
      entry: entryOf(metafile),
      base: build,
      modules: Object.fromEntries(graph),
    },
    surroundings,
    modules,
    strict:
      Buffer.from(bundle.subarray(0, DIRECTIVE.length)).toString() ===
      DIRECTIVE,
  };
}

/** The script that loads the app in a new engine. `runtime` installs the registry. */
export function fullScript(
  build: RefreshBuild,
  runtime: string,
): RefreshScript {
  return write(build, build.graph, [...build.modules.keys()], `${runtime}\n`);
}

/**
 * The script that brings an engine that was loaded with `full` to `build`, whatever later
 * scripts it has run since: it has the code of every module that is not as it was in `full`. It
 * may have none, when an edit was taken back or an import means another module now, and still
 * has to run. Or why the app has to be loaded whole.
 */
export function patchScript(
  build: RefreshBuild,
  full: LoadedBuild,
): RefreshScript | Reload {
  const loaded = new Map(Object.entries(full.graph.modules));
  const changed = [...build.modules].flatMap(([key, { hash }]) =>
    loaded.get(key)?.hash === hash ? [] : [key],
  );
  // A module the engine was loaded without runs for the first time, also one of a package.
  const edited = changed.filter((key) => loaded.has(key));
  return (
    reloadFor(build, full, edited) ??
    write(build, { ...build.graph, base: full.graph.base }, changed)
  );
}

function reloadFor(
  { surroundings, graph, modules }: RefreshBuild,
  full: LoadedBuild,
  edited: readonly string[],
): Reload | null {
  for (const module of Object.keys({ ...full.surroundings, ...surroundings }))
    if (surroundings[module] !== full.surroundings[module])
      return { reload: "changed", module };
  if (graph.entry !== full.graph.entry)
    return { reload: "is where the app starts now", module: graph.entry };
  for (const key of edited) {
    const module = modules.get(key);
    // In the registry's words. It would say the same, but only of a module that ran.
    if (!module?.app) return { reload: "is not part of the app", module: key };
    if (module.request === "reload")
      return { reload: "asks for a reload", module: key };
  }
  return null;
}

function write(
  { modules, strict }: RefreshBuild,
  graph: Graph,
  keys: readonly string[],
  before = "",
): RefreshScript {
  const sections: IndexSourceMap["sections"][number][] = [];
  const defined = new Map<string, string>();
  // Without it the app would fail, or not, where its bundle does not: an ES module's own code
  // does not say that it is strict.
  let script = `${strict ? `${DIRECTIVE}\n` : ""}${before}__dektoHot.begin(${literal(graph)});\n`;
  let line = linesIn(script);
  for (const key of keys) {
    const module = modules.get(key);
    if (module === undefined) throw new Error(`the build has no module ${key}`);
    // An ES module may have variables called `module` or `exports`, which only its own block
    // can have beside the parameters: a block takes what the top level of an ES module does. A
    // CommonJS file must not have one, since its "use strict" counts only where it is.
    const [open, close] = module.format === "esm" ? ["{{", "}}"] : ["{", "}"];
    const head = `__dektoHot.define(${literal(key)}, function (exports, module, require) ${open}\n`;
    const text = `${head}${bodyOf(module)}\n${close});\n`;
    sections.push({ offset: { line: line + 1, column: 0 }, map: module.map });
    defined.set(key, module.hash);
    script += text;
    line += linesIn(text);
  }
  script += "__dektoHot.run();\n";
  return { script, map: { version: 3, sections }, defined };
}

/** esbuild leaves a `#!` line where it is, which is no comment inside a function. */
function bodyOf({ code }: CompiledModule): string {
  return code.startsWith("#!") ? `//${code.slice(2)}` : code;
}

/**
 * JSON as it can be in a script. The two line separators are legal in there, but some readers of
 * a script count lines by them, and then every position after one would be wrong.
 */
function literal(value: unknown): string {
  return JSON.stringify(value)
    .replaceAll("\u2028", "\\u2028")
    .replaceAll("\u2029", "\\u2029");
}

function linesIn(text: string): number {
  let lines = 0;
  for (let at = text.indexOf("\n"); at !== -1; at = text.indexOf("\n", at + 1))
    lines += 1;
  return lines;
}

/**
 * What a module's specifiers mean. One without an `original` has no place in the graph, since
 * no code asks the registry for it: esbuild's `<runtime>`, whose helpers the compiled module has
 * inside it, and what esbuild leaves to the host, which has nothing either.
 */
function importsOf(
  key: string,
  { node }: CompiledModule,
  {
    records,
    inputs,
  }: {
    readonly records: Input["imports"];
    readonly inputs: Metafile["inputs"];
  },
): Required<Pick<GraphModule, "imports" | "nodeImports">> {
  const imported = new Map<string, string>();
  const required = new Map<string, string>();
  const nodeImports = new Set<string>();
  for (const record of records) {
    const { original: specifier, kind, path } = record;
    if (specifier === undefined) continue;
    const target = keyOf(path, record.with);
    if (kind === "require-call") required.set(specifier, target);
    else {
      imported.set(specifier, target);
      if (node && inputs[path]?.format === "cjs") nodeImports.add(specifier);
    }
  }
  for (const [specifier, target] of required) {
    const other = imported.get(specifier);
    // A package can have a file for each, and Node's default import is no `require`.
    if (other !== undefined && (other !== target || nodeImports.has(specifier)))
      throw new RefreshCompileError(
        `${key} both imports and requires "${specifier}", and a bundle gives it something else each time; use one of the two`,
      );
  }
  return {
    imports: Object.fromEntries([...imported, ...required]),
    nodeImports: [...nodeImports],
  };
}

/** JSON counts as an ES module if it is imported with its type, and else as neither kind. */
function formatOf(input: Input): ModuleFile["format"] {
  return input.with === undefined ? input.format : undefined;
}

/** The key of a module: the path from the app's directory, as esbuild writes it. */
function keyOf(
  path: string,
  attributes: Readonly<Record<string, string>> | undefined,
): string {
  if (/^<.*>$/s.test(path))
    throw new RefreshCompileError(
      `${path} cannot be compiled by itself, because it is no file`,
    );
  if (attributes === undefined) return path;
  const key = path.replace(ATTRIBUTES, "");
  if (attributes.type !== "json" || !key.endsWith(".json"))
    throw new RefreshCompileError(
      `${key} cannot be compiled by itself, because it is imported with the attributes ${JSON.stringify(attributes)}`,
    );
  return key;
}

function entryOf({ outputs }: Metafile): string {
  for (const { entryPoint } of Object.values(outputs))
    if (entryPoint !== undefined) return entryPoint;
  throw new Error("the build has no entry point");
}
