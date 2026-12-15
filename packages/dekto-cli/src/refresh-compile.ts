import { hash } from "node:crypto";
import { readFileSync } from "node:fs";
import {
  basename,
  dirname,
  extname,
  join,
  relative,
  resolve,
  sep,
} from "node:path";
import { type BuildOptions, build, type Plugin, transform } from "esbuild";
import type { transformSync } from "oxc-transform";
import { bundleOptions, hostPlugins } from "./bundler.js";
import { errorMessage } from "./fs-errors.js";
import { composeMaps, type PlainSourceMap } from "./source-map-compose.js";

// One file of an app as a module of its own, for Fast Refresh (docs/decisions/HOT-1.md).
// esbuild compiles TypeScript and JSX, with the settings and the tsconfig.json of the app's
// bundle, so a file means what it means in production. oxc only adds React's refresh calls.

/** The registry in the engine that the calls reach; the build defines it first. */
const REGISTRY = "__dektoHot";

/** The files React's refresh calls can be added to. */
const SCRIPT = /\.[cm]?[jt]sx?$/;

/**
 * `@refresh reset` or `@refresh reload` at the start of a comment that starts its line, or of
 * a later line of a block comment. Read from the file's text, because esbuild drops comments
 * and oxc reads neither.
 */
const REQUEST =
  /^\s*(?:\/\/|\/\*+|\*)[^\S\n]*@refresh[^\S\n]+(reset|reload)\b/gm;

/** oxc-transform's `transformSync`. */
export type RefreshTransform = typeof transformSync;

/** The transform, or why this installation has none. */
export type LoadedTransform =
  | { readonly type: "loaded"; readonly transform: RefreshTransform }
  | { readonly type: "unavailable"; readonly reason: string };

/**
 * Loads oxc-transform, which `dekto dev` alone needs: nothing loads it before this is called.
 * Its code is a native package per platform, which an installation can lack. That is an
 * answer and not a failure, since without it every save can still reload the app.
 */
export async function loadRefreshTransform(
  load: () => Promise<{ readonly transformSync: RefreshTransform }> = () =>
    import("oxc-transform"),
): Promise<LoadedTransform> {
  try {
    const { transformSync } = await load();
    return { type: "loaded", transform: transformSync };
  } catch (error) {
    return { type: "unavailable", reason: errorMessage(error) };
  }
}

/** A file of a build, as esbuild's metafile describes it. */
export interface ModuleFile {
  /** Absolute. */
  readonly path: string;
  /**
   * The metafile's `format` of the input. `undefined` for JSON, text and style sheets, and for
   * a script that neither imports nor exports anything, if no package.json gives its type.
   */
  readonly format: "cjs" | "esm" | undefined;
}

/** One file, ready to be a function of the registry. */
export interface CompiledModule {
  /**
   * The body of a function of `exports`, `module` and `require`. It requires the specifiers
   * the file imports, as the file writes them, and `import()` is a `require` in a promise.
   * A default import is the `default` of exports that say `__esModule`, as the code of an ES
   * module does, and else all of them.
   */
  readonly code: string;
  /** From `code` to the file. Sources are absolute paths, escaped as in a URL. */
  readonly map: PlainSourceMap;
  /** Differs if the file's text or its compiled code does. */
  readonly hash: string;
  /** Whether the file is the app's own, and not of a package or of Dekto. */
  readonly app: boolean;
  /**
   * Whether Node would take it for an ES module, by its name or the nearest package.json and
   * not by its text. In a bundle, the default import such a file has of a CommonJS module is
   * all of `module.exports`, as in Node. `code` does not have it so: see {@link code}.
   */
  readonly node: boolean;
  /** What a `// @refresh` comment in a file of the app asks for. `reload` beats `reset`. */
  readonly request: "reset" | "reload" | null;
}

/** A file that esbuild can bundle cannot be made a module of its own. */
export class RefreshCompileError extends Error {
  override readonly name = "RefreshCompileError";
}

/** What a {@link RefreshCompiler} compiles for. */
export interface RefreshCompilerOptions {
  /** The absolute directory of the app's package.json. */
  readonly app: string;
  /** The absolute directory of the `dekto` the app is bundled with, if it uses one. */
  readonly dekto: string | null;
  readonly transform: RefreshTransform;
}

interface SourceFile extends ModuleFile {
  readonly text: string;
}

interface CachedModule {
  readonly file: SourceFile;
  readonly module: CompiledModule;
}

/** What one step made of a file. */
interface StepOutput {
  readonly code: string;
  readonly map: PlainSourceMap;
}

/** The settings of the app's development bundle, for files that are not bundled. */
const FILE_OPTIONS = (() => {
  const {
    entryPoints: _entry,
    outfile: _outfile,
    ...options
  } = bundleOptions({
    entry: "",
    outfile: "",
    production: false,
    write: false,
  });
  return {
    ...options,
    bundle: false,
    logLevel: "silent",
  } satisfies BuildOptions;
})();

/** The host loads no second script: `import()` runs a module the build already has. */
const COMMON_JS = {
  format: "cjs",
  supported: { ...FILE_OPTIONS.supported, "dynamic-import": false },
} as const;

/** Of a style sheet, which gives no script. The app's bundle has nothing of it either. */
const NO_SCRIPT: StepOutput = {
  code: "",
  map: { version: 3, sources: [], names: [], mappings: "" },
};

/**
 * Compiles the files of a build one by one, and keeps the result of each for as long as its
 * text stays the same.
 */
export class RefreshCompiler {
  readonly #options: RefreshCompilerOptions;
  readonly #hostPlugins = hostPlugins(`${REGISTRY}.hook`);
  #cache: ReadonlyMap<string, CachedModule> = new Map();

  constructor(options: RefreshCompilerOptions) {
    this.#options = options;
  }

  /**
   * Every file of one build, by path. Only those compile whose text or format differs from the
   * last call's, and files the build no longer has are forgotten. One call at a time.
   *
   * Rejects if a file cannot be read, with esbuild's `BuildFailure` if one does not compile
   * and with a {@link RefreshCompileError} if oxc cannot read one or its path from the app's
   * directory has a `*`. A build that just succeeded with the same files leaves only that and
   * an edit made since. The cache is then as it was.
   */
  async compile(
    files: readonly ModuleFile[],
  ): Promise<ReadonlyMap<string, CompiledModule>> {
    const cache = new Map<string, CachedModule>();
    const changed: SourceFile[] = [];
    for (const { path, format } of files) {
      const file = { path, format, text: readFileSync(path, "utf8") };
      const known = this.#cache.get(path);
      if (known?.file.text === file.text && known.file.format === format)
        cache.set(path, known);
      else changed.push(file);
    }
    for (const compiled of await this.#compileAll(changed))
      cache.set(compiled.file.path, compiled);
    this.#cache = cache;
    return new Map([...cache].map(([path, { module }]) => [path, module]));
  }

  /**
   * Compiles every file again on the next call. Needed when a tsconfig.json or a package.json
   * changed: esbuild reads both, and no file's own text tells.
   */
  forget(): void {
    this.#cache = new Map();
  }

  async #compileAll(files: readonly SourceFile[]): Promise<CachedModule[]> {
    const isModule = ({ format }: SourceFile) => format === "esm";
    // A CommonJS file has to stay one: written as an ES module it would have no exports but a
    // default one.
    const [modules, others] = await Promise.all([
      this.#compileFiles(files.filter(isModule), { format: "esm" }),
      this.#compileFiles(
        files.filter((file) => !isModule(file)),
        COMMON_JS,
      ),
    ]);
    return Promise.all(
      files.map(async (file) => {
        const first =
          modules.get(file.path) ?? others.get(file.path) ?? NO_SCRIPT;
        return { file, module: await this.#finish(file, first) };
      }),
    );
  }

  /** esbuild's part that needs to know where the files are, as one build. */
  async #compileFiles(
    files: readonly SourceFile[],
    output: typeof COMMON_JS | { readonly format: "esm" },
  ): Promise<ReadonlyMap<string, StepOutput>> {
    const outputs = new Map<string, StepOutput>();
    if (files.length === 0) return outputs;
    // Nothing is written; the map's sources are relative to it.
    const outdir = join(this.#options.app, ".dekto-refresh");
    const texts = new Map(files.map(({ path, text }) => [path, text]));
    const { outputFiles = [] } = await build({
      ...FILE_OPTIONS,
      ...output,
      entryPoints: files.map(({ path }, index) => ({
        in: this.#entryPoint(path),
        out: String(index),
      })),
      outdir,
      absWorkingDir: this.#options.app,
      plugins: [...this.#hostPlugins, textsPlugin(texts)],
    });
    const written = new Map(outputFiles.map(({ path, text }) => [path, text]));
    files.forEach(({ path }, index) => {
      const code = written.get(join(outdir, `${index}.js`));
      const map = written.get(join(outdir, `${index}.js.map`));
      if (code !== undefined && map !== undefined)
        outputs.set(path, { code, map: withAbsoluteSources(map, outdir) });
      else if (!written.has(join(outdir, `${index}.css`)))
        throw new Error(`esbuild compiled ${path} to nothing`);
    });
    return outputs;
  }

  /**
   * esbuild takes an entry point with a `*` for a pattern and has no way to escape one. Named
   * from the app's directory, a file is free of those in the directories above.
   */
  #entryPoint(path: string): string {
    const entry = `./${relative(this.#options.app, path)}`;
    if (entry.includes("*"))
      throw new RefreshCompileError(
        `esbuild cannot compile ${path} by itself, because its path has a *`,
      );
    return entry;
  }

  /** Adds the refresh calls to a script of the app, and makes a CommonJS body of a module. */
  async #finish(file: SourceFile, first: StepOutput): Promise<CompiledModule> {
    const app = this.#isOfApp(file.path);
    const script = app && SCRIPT.test(file.path);
    let output = first;
    if (script) output = this.#addRefreshCalls(file, output);
    if (script || file.format === "esm")
      output = await toCommonJs(file.path, output);
    return {
      ...output,
      hash: hash("sha256", `${file.text}\0${output.code}`).slice(0, 16),
      app,
      node: isNodeModule(file.path),
      request: script ? requestIn(file.text) : null,
    };
  }

  #addRefreshCalls(file: SourceFile, { code, map }: StepOutput): StepOutput {
    const result = this.#options.transform(basename(file.path), code, {
      lang: "js",
      sourceType: file.format === "cjs" ? "commonjs" : "module",
      sourcemap: true,
      jsx: { refresh: true },
    });
    const failure = result.errors.find(({ severity }) => {
      const name: string = severity;
      return name === "Error";
    });
    if (failure !== undefined || result.map === undefined)
      throw new RefreshCompileError(
        `oxc-transform cannot read ${file.path} as esbuild compiled it: ${failure?.message ?? "it wrote no source map"}`,
      );
    return { code: result.code, map: composeMaps(result.map, map) };
  }

  /**
   * A package the app links from a workspace is outside every node_modules, since esbuild
   * names files by their real paths. It is the developer's own code and refreshes too.
   */
  #isOfApp(path: string): boolean {
    const { dekto } = this.#options;
    return (
      !path.split(sep).includes("node_modules") &&
      (dekto === null || !path.startsWith(`${dekto}${sep}`))
    );
  }
}

/** Has esbuild compile the texts the cache keeps, and not what the files hold by then. */
function textsPlugin(texts: ReadonlyMap<string, string>): Plugin {
  return {
    name: "dekto-refresh-texts",
    setup(builder) {
      builder.onLoad({ filter: /.*/, namespace: "file" }, ({ path }) => {
        const contents = texts.get(path);
        return contents === undefined
          ? undefined
          : { contents, loader: "default" };
      });
    },
  };
}

/**
 * The second step of an ES module. It is apart from the first, and the file's own name is kept
 * from it, because of default imports. From a file of a `"type": "module"` package esbuild
 * gives a `require` Node's meaning of one, all of `module.exports`. In a bundle that only
 * concerns CommonJS files; here every module is required, so each `import App from "./app"`
 * would get the module instead of its default export.
 */
async function toCommonJs(
  path: string,
  { code, map }: StepOutput,
): Promise<StepOutput> {
  const { platform, target } = FILE_OPTIONS;
  const result = await transform(code, {
    platform,
    target,
    ...COMMON_JS,
    loader: "js",
    sourcemap: "external",
    // Only its name is used, for the variable that holds the exports.
    sourcefile: `${basename(path, extname(path))}.js`,
    define: {
      $RefreshReg$: `${REGISTRY}.reg`,
      $RefreshSig$: `${REGISTRY}.sig`,
    },
  });
  return { code: result.code, map: composeMaps(JSON.parse(result.map), map) };
}

/** esbuild names sources by URLs relative to the output. */
function withAbsoluteSources(text: string, outdir: string): PlainSourceMap {
  const map: PlainSourceMap = JSON.parse(text);
  return {
    ...map,
    sources: map.sources.map((source) =>
      source === null
        ? null
        : encodeURI(resolve(outdir, decodeURIComponent(source))),
    ),
  };
}

/** The rule of esbuild's resolver, whose metafile does not say what came of it. */
function isNodeModule(path: string): boolean {
  if (/\.m[jt]s$/.test(path)) return true;
  if (!/\.[jt]sx?$/.test(path)) return false;
  for (let directory = dirname(path); ; directory = dirname(directory)) {
    const type = packageType(directory);
    if (type !== null) return type === "module";
    if (directory === dirname(directory)) return false;
  }
}

/** The `"type"` in `directory`'s package.json; `null` without a package.json. */
function packageType(directory: string): string | null {
  try {
    const { type }: { type?: unknown } = JSON.parse(
      readFileSync(join(directory, "package.json"), "utf8"),
    );
    return String(type);
  } catch {
    return null;
  }
}

function requestIn(text: string): "reset" | "reload" | null {
  const found = new Set([...text.matchAll(REQUEST)].map(([, word]) => word));
  if (found.has("reload")) return "reload";
  return found.has("reset") ? "reset" : null;
}
