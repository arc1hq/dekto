import { mkdirSync, readFileSync, realpathSync, symlinkSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { runInContext } from "node:vm";
import { build } from "esbuild";
import { transformSync } from "oxc-transform";
import type { NotificationsMember, ServiceHost } from "../../dekto/src/host.js";
import type { Batch } from "../../dekto/src/protocol.js";
import { createRealm, type Realm } from "../../dekto/src/realm.test-helper.js";
import type { UpdateStatus } from "../../dekto/src/updates.js";
import { buildRefreshRuntime } from "../build.js";
import { bundleOptions } from "./bundler.js";
import { RefreshCompiler } from "./refresh-compile.js";
import {
  type BuiltApp,
  fullScript,
  moduleFiles,
  patchScript,
  type RefreshBuild,
  type RefreshScript,
  refreshBuild,
} from "./refresh-link.js";
import type { Outcome, Reload } from "./refresh-runtime/contract.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

const ENTRY = "src/index.tsx";

/** The number of every build: the app is loaded whole once. */
const BUILD = 1;

/** What native says of updates while there is none. */
export const NO_UPDATE: UpdateStatus = {
  running: { kind: "embedded", sequence: 0, trial: false },
  pending: null,
  check: "none",
};

/** Where this repository's `@dekto/core` and its `react` are. */
const PACKAGES = {
  "@dekto/core": fileURLToPath(new URL("../../dekto", import.meta.url)),
  react: fileURLToPath(
    new URL("../../dekto/node_modules/react", import.meta.url),
  ),
};

let runtime: Promise<string> | undefined;

/** The script that installs the registry, made as `dist/` has it. */
export function refreshRuntime(): Promise<string> {
  runtime ??= (async () => {
    const directory = temporaryDirectory();
    await buildRefreshRuntime(directory);
    return readFileSync(join(directory, "runtime.js"), "utf8");
  })();
  return runtime;
}

/** The text of files of an app, by path from its directory. */
export type AppFiles = Readonly<Record<string, string>>;

/** How {@link buildApp} differs from build to build. */
export interface BuildSettings {
  readonly build: number;
  /** The entry point, from the app's directory. */
  readonly entry?: string;
  readonly surroundings?: BuiltApp["surroundings"];
}

/** Builds the app in `directory` as `dekto dev` does: its bundle, then each file by itself. */
export async function buildApp(
  directory: string,
  compiler: RefreshCompiler,
  { build: number, entry = ENTRY, surroundings = {} }: BuildSettings,
): Promise<BuiltApp> {
  const { metafile, outputFiles = [] } = await build({
    ...bundleOptions({
      entry: `./${entry}`,
      outfile: join(directory, "dist/app.js"),
      production: false,
      write: false,
    }),
    absWorkingDir: directory,
    logLevel: "silent",
    metafile: true,
  });
  const bundle = outputFiles.find(({ path }) => path.endsWith(".js"));
  if (bundle === undefined) throw new Error("no bundle");
  return {
    build: number,
    app: directory,
    metafile,
    bundle: bundle.contents,
    modules: await compiler.compile(moduleFiles(directory, metafile)),
    surroundings,
  };
}

/** What one save did to the running app. */
export interface Saved {
  readonly outcome: Outcome;
  /** The op batches sent until the app was idle again. */
  readonly batches: readonly Batch["ops"][];
}

/** How the realm of an app differs. */
export interface AppOptions {
  /** Holds timers with a delay until `realm.fire`. Else they run like any other task. */
  readonly delayedTimers?: boolean;
}

/**
 * A small app on Dekto's real renderer, React and React's refresh runtime, in one realm that
 * runs on from save to save. Its modules are compiled and linked as `dekto dev` does it.
 *
 * The app's code has two globals: `log(value)`, whose values {@link takeLog} returns, and
 * `handlers`, an object for what a test wants to call.
 */
export class RefreshApp {
  readonly directory: string;
  readonly realm: Realm;
  /** Set by the app's code. */
  readonly handlers: Record<string, () => void> = {};
  /** Delivers one event to each of Dekto's facades that can have listeners. */
  readonly #announcements: (() => void)[] = [];
  #logged: unknown[] = [];
  #taken = 0;
  readonly #compiler: RefreshCompiler;
  /** The build the app was loaded with. */
  #full: RefreshBuild | null = null;

  private constructor(
    directory: string,
    { delayedTimers = false }: AppOptions,
  ) {
    this.directory = directory;
    this.#compiler = new RefreshCompiler({
      app: directory,
      dekto: PACKAGES["@dekto/core"],
      transform: transformSync,
    });
    this.realm = createRealm("", {
      // With the copied ones `Object.prototype` is not the one the app's functions have, and
      // that is how react-refresh tells a component from an old-style class.
      intrinsics: "own",
      environmentService: true,
      delayedTimers,
      services: () => this.#services(),
      globals: {
        handlers: this.handlers,
        // A copy, since the realm's own arrays and objects equal none of this one.
        log: (value: unknown) => {
          this.#logged.push(JSON.parse(JSON.stringify(value)));
        },
      },
    });
  }

  /**
   * Builds the app and loads it whole, as the first build of `dekto dev` does. What that
   * logged and drew is dropped.
   */
  static async start(
    files: AppFiles,
    options: AppOptions = {},
  ): Promise<RefreshApp> {
    const { app, script } = await RefreshApp.#load(files, options);
    app.evaluate(script.script);
    await app.settle();
    app.takeLog();
    app.#takeBatches();
    return app;
  }

  /**
   * The script that loads the app whole and then that of each save of `edits`, for another
   * engine to run.
   */
  static async scripts(
    files: AppFiles,
    ...edits: readonly AppFiles[]
  ): Promise<readonly [RefreshScript, ...RefreshScript[]]> {
    const { app, script } = await RefreshApp.#load(files);
    const later: RefreshScript[] = [];
    for (const edit of edits) {
      app.write(edit);
      later.push(await app.script());
    }
    return [script, ...later];
  }

  static async #load(files: AppFiles, options: AppOptions = {}) {
    const app = new RefreshApp(realpathSync(temporaryDirectory()), options);
    // Like every example, a `"type": "module"` package.
    app.write({
      "package.json": '{"type":"module"}',
      ...files,
    });
    for (const [name, directory] of Object.entries(PACKAGES)) {
      const link = join(app.directory, "node_modules", name);
      mkdirSync(dirname(link), { recursive: true });
      symlinkSync(realpathSync(directory), link);
    }
    return { app, script: await app.#loadScript() };
  }

  write(files: AppFiles): void {
    writeFiles(this.directory, files);
  }

  /**
   * Writes `files` and gives the running app what changed since it was loaded. If that needs a
   * reload the app runs on as it is, whether the linker says so or the registry.
   */
  async save(files: AppFiles): Promise<Saved> {
    this.write(files);
    const patch = await this.#patch();
    const outcome = "reload" in patch ? patch : this.evaluate(patch.script);
    await this.settle();
    return { outcome, batches: this.#takeBatches() };
  }

  /** The script of a save, which must not need a reload. */
  async script(): Promise<RefreshScript> {
    const patch = await this.#patch();
    if ("reload" in patch)
      throw new Error(`no script: ${patch.module} ${patch.reload}`);
    return patch;
  }

  async #loadScript(): Promise<RefreshScript> {
    this.#full = await this.#build();
    return fullScript(this.#full, await refreshRuntime());
  }

  async #patch(): Promise<RefreshScript | Reload> {
    if (this.#full === null) throw new Error("the app was not loaded");
    return patchScript(await this.#build(), this.#full);
  }

  /** Runs a script in the app's realm, as the engine runs a refresh script. */
  evaluate(script: string): Outcome {
    return JSON.parse(runInContext(script, this.realm.globals));
  }

  /** Calls a handler the app set, and returns the batches that made. */
  async call(name: string): Promise<readonly Batch["ops"][]> {
    const handler = this.handlers[name];
    if (handler === undefined) throw new Error(`the app set no ${name}`);
    handler();
    await this.settle();
    return this.#takeBatches();
  }

  /**
   * Gives each facade that can have listeners one event, as native would: another colour
   * scheme and window width, an update status, a click on a notification and the event
   * `changed` of the native module `files`. Runs the tasks that were waiting, too.
   */
  announce(): void {
    const { color_scheme, window } = this.realm.host.getEnvironment();
    this.realm.publish({
      color_scheme: color_scheme === "dark" ? "light" : "dark",
      window: { ...window, width: window.width + 1 },
    });
    for (const deliver of this.#announcements) deliver();
    this.realm.drain();
  }

  #services(): Partial<ServiceHost> {
    const status = NO_UPDATE;
    return {
      getUpdates: () => status,
      listenUpdates: (listener) => {
        this.#announcements.push(() => listener(status));
      },
      // Only its `listen` is asked for, whose answer nothing reads.
      notifications: (() =>
        Promise.resolve()) as unknown as NotificationsMember,
      listenNotifications: (listener) => {
        this.#announcements.push(() => listener({ id: "1", data: null }));
      },
      modules: [{ name: "files", version: 1, functions: [] }],
      listenModules: (listener) => {
        this.#announcements.push(() =>
          listener({ module: "files", event: "changed", value: null }),
        );
      },
    };
  }

  /**
   * Runs tasks and promise callbacks until none is left; `import()` takes a few. Fails if
   * React or Dekto reported an error or a warning.
   */
  async settle(): Promise<void> {
    for (let round = 0; round < 5; round += 1) {
      this.realm.drain();
      await new Promise(setImmediate);
    }
    const [report] = [...this.realm.errors, ...this.realm.warnings];
    if (report !== undefined) throw new Error(report.map(String).join(" "));
  }

  /** What the app logged since the last call. */
  takeLog(): readonly unknown[] {
    const logged = this.#logged;
    this.#logged = [];
    return logged;
  }

  #takeBatches(): readonly Batch["ops"][] {
    const batches = this.realm.batches.slice(this.#taken);
    this.#taken = this.realm.batches.length;
    return batches.map(({ ops }) => ops);
  }

  async #build(): Promise<RefreshBuild> {
    return refreshBuild(
      await buildApp(this.directory, this.#compiler, { build: BUILD }),
    );
  }
}
