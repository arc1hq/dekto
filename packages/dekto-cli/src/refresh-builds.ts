import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Metafile } from "esbuild";
import type { BundleFiles } from "./bundle-files.js";
import { errorMessage } from "./fs-errors.js";
import {
  loadRefreshTransform,
  RefreshCompiler,
  type RefreshTransform,
} from "./refresh-compile.js";
import {
  fullScript,
  type LoadedBuild,
  moduleFiles,
  patchScript,
  type RefreshBuild,
  refreshBuild,
} from "./refresh-link.js";
import { assetsOf, configurationOf } from "./refresh-surroundings.js";
import { type BuildRefresh, SETTLE_SCRIPT } from "./session.js";

/** The script that installs the registry, which `buildRefreshRuntime` puts beside the CLI. */
const RUNTIME = new URL("./refresh-runtime/runtime.js", import.meta.url);

/** What {@link RefreshBuilds} is made of. */
export interface RefreshBuildsOptions {
  /** The absolute directory of the app's package.json, where esbuild runs. */
  readonly app: string;
  /** The absolute directory of the `@dekto/core` the app is bundled with, if it uses one. */
  readonly dekto: string | null;
  readonly transform: RefreshTransform;
  /** The text of the script that installs the registry. */
  readonly runtime: string;
}

/** What Fast Refresh needs to know of a bundle that was just built. */
export interface BuiltBundle {
  readonly build: number;
  readonly metafile: Metafile;
  readonly script: Uint8Array;
}

/** The written scripts of a build, as `build_succeeded` names them. */
export interface WrittenBuild {
  /** The path of the full script. */
  readonly bundle: string;
  readonly refresh: BuildRefresh;
}

/** Makes of every build of one run what Fast Refresh gives to the engine. */
export class RefreshBuilds {
  readonly #app: string;
  readonly #runtime: string;
  readonly #compiler: RefreshCompiler;
  /** What the newest compiled files were compiled with, as one text. */
  #configuration = "";
  /** The builds whose full script the app can still be loaded with, by number. */
  readonly #loadable = new Map<number, LoadedBuild>();
  #settle: string | null = null;

  constructor({ app, dekto, transform, runtime }: RefreshBuildsOptions) {
    this.#app = app;
    this.#runtime = runtime;
    this.#compiler = new RefreshCompiler({ app, dekto, transform });
  }

  /**
   * Compiles and links the files of a bundle. Rejects with a `RefreshCompileError` if the app
   * can run as a bundle only, and with another error if a file is not as the bundle has it:
   * it was edited or removed since.
   */
  async link({ build, metafile, script }: BuiltBundle): Promise<RefreshBuild> {
    const app = this.#app;
    const files = moduleFiles(app, metafile);
    // Before the files compile: a change during that is another digest in the next build.
    const configuration = configurationOf(
      app,
      files.map(({ path }) => path),
    );
    const surroundings = { ...configuration, ...assetsOf(app) };
    const text = JSON.stringify(Object.entries(configuration).sort());
    if (text !== this.#configuration) this.#compiler.forget();
    this.#configuration = text;
    const modules = await this.#compiler.compile(files);
    return refreshBuild({
      build,
      app,
      metafile,
      bundle: script,
      modules,
      surroundings,
    });
  }

  /**
   * Writes the full script of `build` and, if the app was loaded with that of build `base`,
   * the patch from there. `base` is `null` if it was loaded with no such script.
   */
  write(
    build: RefreshBuild,
    files: BundleFiles,
    base: number | null,
  ): WrittenBuild {
    const { graph, surroundings } = build;
    const full = fullScript(build, this.#runtime);
    const bundle = files.write(graph.base, Buffer.from(full.script), full.map);
    this.#loadable.set(graph.base, { graph, surroundings });
    if (base === null) return { bundle, refresh: { reload: null } };
    const loaded = this.#loadable.get(base);
    // The app is only ever loaded with the newest build.
    for (const older of this.#loadable.keys())
      if (older < base) this.#loadable.delete(older);
    if (loaded === undefined) return { bundle, refresh: { reload: null } };
    const patch = patchScript(build, loaded);
    if ("reload" in patch)
      return {
        bundle,
        refresh: { reload: `${patch.module} ${patch.reload}` },
      };
    this.#settle ??= files.writeSettle(SETTLE_SCRIPT);
    return {
      bundle,
      refresh: {
        bundle: files.writePatch(build, loaded, patch),
        base,
        bytes: Buffer.byteLength(patch.script),
        settle: this.#settle,
      },
    };
  }
}

/** Fast Refresh for a run, or why this installation has none, as a sentence without its end. */
export type LoadedRefresh = RefreshBuilds | { readonly unavailable: string };

/** Loads what Fast Refresh needs beside esbuild, which no command but `dekto dev` may do. */
export async function loadRefreshBuilds(
  app: string,
  dekto: string | null,
): Promise<LoadedRefresh> {
  const loaded = await loadRefreshTransform();
  if (loaded.type === "unavailable")
    return {
      unavailable: `oxc-transform cannot be loaded (${sentence(loaded.reason)}); install dekto-cli with its optional dependencies`,
    };
  let runtime: string;
  try {
    runtime = readFileSync(RUNTIME, "utf8");
  } catch (error) {
    return {
      unavailable: `${fileURLToPath(RUNTIME)} cannot be read (${sentence(errorMessage(error))}); install dekto-cli again`,
    };
  }
  const { transform } = loaded;
  return new RefreshBuilds({ app: resolve(app), dekto, transform, runtime });
}

/** The first line of a message, without what ends a sentence. */
export function sentence(message: string): string {
  const line = message
    .split("\n")
    .map((text) => text.trim())
    .find((text) => text !== "");
  return (line ?? message).replace(/[.:;]+$/, "");
}
