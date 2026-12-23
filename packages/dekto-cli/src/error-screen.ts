import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { type BuildContext, context, type Plugin } from "esbuild";
import { bundleOptions } from "./bundler.js";
import type { DevSettings } from "./config.js";
import type { ScreenData } from "./error-screen/data.js";
import { errorMessage } from "./fs-errors.js";

/** The screen's sources, beside this module in the repository and in `dist`. */
const SOURCES = fileURLToPath(new URL("./error-screen/", import.meta.url));

/** The module that holds the data of the failure to show. */
const DATA_MODULE = "dekto:error";

/**
 * The entry point, which the plugin finds. By its path esbuild would take it for a pattern if
 * the CLI is in a directory with a `*` in its name.
 */
const SCREEN = "dekto:screen";

const NO_DATA: ScreenData = { problems: [], omitted: 0 };

/**
 * Builds the bundle that shows failures in the window: the CLI's own screen on the `@dekto/core` and
 * the `react` of the app, so that it speaks the protocol the runner was chosen for. It holds
 * no other code of the app. One esbuild context serves every build of a run.
 */
export class ErrorScreen {
  readonly #app: Pick<DevSettings, "app" | "entry">;
  #context: Promise<BuildContext> | null = null;
  #data = NO_DATA;
  /** Settles when no build is running: two builds at once would share their data. */
  #idle: Promise<unknown> = Promise.resolve();
  #disposed = false;

  constructor(app: Pick<DevSettings, "app" | "entry">) {
    this.#app = app;
  }

  /** Builds once ahead of any failure, so that the first one is shown sooner. */
  async prepare(): Promise<void> {
    // What is wrong is said when a screen is needed.
    await this.build(NO_DATA).catch(() => {});
  }

  /** The bundle that shows `data`; rejects with what esbuild says if there is none. */
  build(data: ScreenData): Promise<Uint8Array> {
    const built = this.#idle.then(() => this.#build(data));
    this.#idle = built.catch(() => {});
    return built;
  }

  /** Ends the build that runs, if one does. Later builds are refused. */
  async dispose(): Promise<void> {
    this.#disposed = true;
    await this.#idle;
    await (await this.#context?.catch(() => null))?.dispose();
  }

  async #build(data: ScreenData): Promise<Uint8Array> {
    if (this.#disposed) throw new Error("the command is ending");
    this.#data = data;
    this.#context ??= this.#start();
    const { outputFiles } = await (await this.#context).rebuild();
    const script = outputFiles?.[0]?.contents;
    if (script === undefined) throw new Error("esbuild wrote no bundle");
    return script;
  }

  #start(): Promise<BuildContext> {
    const options = bundleOptions({
      entry: SCREEN,
      outfile: join(SOURCES, "error.js"),
      // Only a development build reports a failure of the screen itself.
      production: false,
      write: false,
    });
    return context({
      ...options,
      absWorkingDir: this.#app.app,
      logLevel: "silent",
      sourcemap: false,
      plugins: [...options.plugins, this.#plugin()],
    });
  }

  #plugin(): Plugin {
    return {
      name: "dekto-error-screen",
      setup: (builder) => {
        builder.onResolve({ filter: /^dekto:screen$/ }, () => ({
          path: join(SOURCES, "index.tsx"),
        }));
        builder.onResolve({ filter: /^dekto:error$/ }, () => ({
          path: DATA_MODULE,
          namespace: DATA_MODULE,
        }));
        builder.onLoad({ filter: /.*/, namespace: DATA_MODULE }, () => ({
          contents: JSON.stringify(this.#data),
          loader: "json",
        }));
        // The CLI may be installed anywhere; what it draws with is what the app's entry
        // finds.
        const resolveDir = dirname(this.#app.entry);
        builder.onResolve(
          { filter: /^(?:@dekto\/core|react)(?:\/|$)/ },
          ({ path, importer, kind }) =>
            importer.startsWith(SOURCES)
              ? builder.resolve(path, { resolveDir, kind })
              : undefined,
        );
      },
    };
  }
}

/** What to say about a build of the screen that failed, as one line. */
export function screenFailure(error: unknown): string {
  const message =
    typeof error === "object" && error !== null && "errors" in error
      ? firstMessage(error.errors)
      : undefined;
  return message ?? errorMessage(error);
}

function firstMessage(errors: unknown): string | undefined {
  const first: unknown = Array.isArray(errors) ? errors[0] : undefined;
  return typeof first === "object" &&
    first !== null &&
    "text" in first &&
    typeof first.text === "string"
    ? first.text
    : undefined;
}
