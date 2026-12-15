import { mkdirSync, readFileSync, realpathSync, symlinkSync } from "node:fs";
import { join, resolve } from "node:path";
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
import { type CompiledModule, RefreshCompiler } from "./refresh-compile.js";
import type {
  Graph,
  GraphModule,
  Outcome,
} from "./refresh-runtime/contract.js";
import { temporaryDirectory } from "./temporary-directory.test-helper.js";
import { writeFiles } from "./update.test-helper.js";

const ENTRY = "src/index.tsx";

/** Where this repository's `dekto` and its `react` are. */
const PACKAGES = {
  dekto: fileURLToPath(new URL("../../dekto", import.meta.url)),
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

/** What one save did to the running app. */
export interface Saved {
  readonly outcome: Outcome;
  /** The op batches sent until the app was idle again. */
  readonly batches: readonly Batch["ops"][];
}

/** A build of the app: what the registry is told, and the code it can be given. */
interface AppBuild {
  readonly graph: Graph;
  readonly modules: ReadonlyMap<string, CompiledModule>;
}

/** How the realm of an app differs. */
export interface AppOptions {
  /** Holds timers with a delay until `realm.fire`. Else they run like any other task. */
  readonly delayedTimers?: boolean;
}

/**
 * A small app on Dekto's real renderer, React and React's refresh runtime, in one realm that
 * runs on from save to save. Its modules are compiled as `dekto dev` compiles them.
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
  /** The hash each module had in the full script. */
  readonly #base = new Map<string, string>();

  private constructor(
    directory: string,
    { delayedTimers = false }: AppOptions,
  ) {
    this.directory = directory;
    this.#compiler = new RefreshCompiler({
      app: directory,
      dekto: PACKAGES.dekto,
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
    app.evaluate(script);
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
  ): Promise<readonly [string, ...string[]]> {
    const { app, script } = await RefreshApp.#load(files);
    const later: string[] = [];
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
    mkdirSync(join(app.directory, "node_modules"), { recursive: true });
    for (const [name, directory] of Object.entries(PACKAGES))
      symlinkSync(
        realpathSync(directory),
        join(app.directory, "node_modules", name),
      );
    const { graph, modules } = await app.#build();
    for (const [key, { hash }] of modules) app.#base.set(key, hash);
    const script = `${await refreshRuntime()}${linked(graph, modules, [...modules.keys()])}`;
    return { app, script };
  }

  write(files: AppFiles): void {
    writeFiles(this.directory, files);
  }

  /** Writes `files` and gives the running app what changed since it was loaded. */
  async save(files: AppFiles): Promise<Saved> {
    this.write(files);
    const outcome = this.evaluate(await this.script());
    await this.settle();
    return { outcome, batches: this.#takeBatches() };
  }

  /** The script of a save: the modules whose hash the full script did not have. */
  async script(): Promise<string> {
    const { graph, modules } = await this.#build();
    const defined = [...modules].flatMap(([key, { hash }]) =>
      hash === this.#base.get(key) ? [] : [key],
    );
    return linked(graph, modules, defined);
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
    const status: UpdateStatus = {
      running: { kind: "embedded", sequence: 0, trial: false },
      pending: null,
      check: "none",
    };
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

  async #build(): Promise<AppBuild> {
    const { metafile } = await build({
      ...bundleOptions({
        entry: `./${ENTRY}`,
        outfile: join(this.directory, "dist/app.js"),
        production: false,
        write: false,
      }),
      absWorkingDir: this.directory,
      logLevel: "silent",
      metafile: true,
    });
    const inputs = Object.entries(metafile.inputs);
    const compiled = await this.#compiler.compile(
      inputs.map(([key, { format }]) => ({
        path: resolve(this.directory, key),
        format,
      })),
    );
    const modules = new Map<string, CompiledModule>();
    const graph: Record<string, GraphModule> = {};
    for (const [key, { imports }] of inputs) {
      const module = compiled.get(resolve(this.directory, key));
      if (module === undefined) throw new Error(`no module ${key}`);
      modules.set(key, module);
      graph[key] = {
        hash: module.hash,
        imports: Object.fromEntries(
          // No code asks for what has no specifier: `<runtime>`, esbuild's own helpers, which
          // the compiled module has inside it.
          imports.flatMap(({ original, path }) =>
            original === undefined ? [] : [[original, path] as const],
          ),
        ),
        ...(module.app ? { app: true } : {}),
        ...(module.request === null ? {} : { request: module.request }),
      };
    }
    return { graph: { entry: ENTRY, base: 1, modules: graph }, modules };
  }
}

/** The script that gives a registry `graph` and the code of `defined`. */
function linked(
  graph: Graph,
  modules: ReadonlyMap<string, CompiledModule>,
  defined: readonly string[],
): string {
  const definitions = defined.map(
    (key) =>
      `__dektoHot.define(${JSON.stringify(key)}, function (exports, module, require) {\n${modules.get(key)?.code}\n});\n`,
  );
  return `\n__dektoHot.begin(${JSON.stringify(graph)});\n${definitions.join("")}__dektoHot.run();\n`;
}
