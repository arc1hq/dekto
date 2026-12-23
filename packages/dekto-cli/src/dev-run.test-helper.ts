import { type ChildProcess, spawn } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { buildCli } from "../build.js";
import {
  MODE_VARIABLE,
  type RunnerEvent,
  type RunnerOrder,
  SOCKET_VARIABLE,
  writeFakeRunner,
} from "./fake-runner.test-helper.js";

const PACKAGE = fileURLToPath(new URL("..", import.meta.url));

/**
 * The app files that install a `@dekto/core` with this repository's package.json and no code.
 * `needs` replaces the runner it says it needs.
 */
export function dektoFiles(needs?: object): Record<string, string> {
  const manifest = readFileSync(join(PACKAGE, "../dekto/package.json"), "utf8");
  return {
    "node_modules/@dekto/core/package.json":
      needs === undefined
        ? manifest
        : JSON.stringify({ ...JSON.parse(manifest), dektoRunner: needs }),
    "node_modules/@dekto/core/src/index.ts": "",
  };
}

/** Links packages into the app by name, from directories relative to it. */
function linkPackages(
  app: string,
  links: Readonly<Record<string, string>>,
): void {
  for (const [name, directory] of Object.entries(links)) {
    const link = join(app, "node_modules", name);
    mkdirSync(dirname(link), { recursive: true });
    symlinkSync(resolve(app, directory), link);
  }
}

/** Links this repository's `@dekto/core` and its `react` into the app. */
export function linkDekto(app: string): void {
  const linked = ["@dekto/core", "react"].map((name) => [
    name,
    realpathSync(join(COUNTER, name)),
  ]);
  linkPackages(app, Object.fromEntries(linked));
}

/** The CLI as an installed package, built from the sources as they are now. */
export interface InstalledCli {
  /** The executable `node_modules/.bin/dekto` would link to. */
  readonly bin: string;
  /** An executable that runs the fake runner. */
  readonly fakeRunner: string;
  remove(): void;
}

/**
 * Builds and installs the CLI into a fresh temporary directory, with the packages it depends on
 * but for those in `without`.
 */
export async function installCli({
  without = [],
}: {
  readonly without?: readonly string[];
} = {}): Promise<InstalledCli> {
  const temporary = realpathSync(mkdtempSync(join(tmpdir(), "dekto-cli-")));
  // esbuild takes a path with a `*` for a pattern.
  const root = join(temporary, "installed *");
  const installed = join(root, "node_modules/dekto-cli");
  mkdirSync(installed, { recursive: true });
  cpSync(join(PACKAGE, "package.json"), join(installed, "package.json"));
  cpSync(join(PACKAGE, "bin"), join(installed, "bin"), { recursive: true });
  await buildCli(join(installed, "dist"));
  for (const dependency of ["esbuild", "oxc-transform"]) {
    if (without.includes(dependency)) continue;
    symlinkSync(
      realpathSync(join(PACKAGE, "node_modules", dependency)),
      join(root, "node_modules", dependency),
    );
  }
  return {
    bin: join(installed, "bin/dekto.mjs"),
    fakeRunner: writeFakeRunner(root),
    remove: () => rmSync(temporary, { recursive: true, force: true }),
  };
}

/** How a CLI process ended. */
export interface Exit {
  readonly code: number | null;
  readonly signal: string | null;
}

/** How to start one run. */
export interface DevRunOptions {
  /** App files by path; `package.json` is added if absent. */
  readonly files: Readonly<Record<string, string>>;
  /** Runs in the app of this run, which must outlive the new one. */
  readonly beside?: DevRun;
  /** Arguments after `dekto dev --runner <fake runner>`. */
  readonly args?: readonly string[];
  /** The fake runner writes and exits only on the test's orders. */
  readonly manual?: boolean;
  /** Runs this instead of the fake runner. */
  readonly runner?: string;
  /** Links this repository's `@dekto/core` and its `react` into the app. */
  readonly dekto?: boolean;
  /** The CLI takes its stdin, still a pipe, for a terminal, so {@link DevRun.type} presses keys. */
  readonly interactive?: boolean;
  /** Packages to link into the app, by name; their directories are relative to the app. */
  readonly links?: Readonly<Record<string, string>>;
}

/** Has a Node process take its stdin for a terminal. */
const TERMINAL = `--import=data:text/javascript,${encodeURIComponent(
  'Object.defineProperty(process.stdin, "isTTY", { value: true });',
)}`;

/** An app of this repository, whose dependencies a run can link. */
const COUNTER = fileURLToPath(
  new URL("../../../examples/counter/node_modules", import.meta.url),
);

/**
 * One real `dekto dev` process with the fake runner under it, in a temporary app. Every wait
 * is for an observed event or text, and fails as soon as the CLI ends without it.
 */
export class DevRun {
  /** The app's directory. */
  readonly app: string;
  /** Resolves once the CLI and everything that shares its output has ended. */
  readonly ended: Promise<Exit>;
  /** Everything the CLI wrote to stdout and stderr, in the order it arrived. */
  output = "";
  /** The part of `output` that went to stderr. */
  errorOutput = "";
  #events: RunnerEvent[] = [];
  #changed = Promise.withResolvers<void>();
  #exit: Exit | null = null;
  #runner: Socket | null = null;
  #runnerGone = false;
  readonly #root: string;
  readonly #cli: ChildProcess;
  readonly #server: Server;

  private constructor(
    root: string,
    app: string,
    cli: ChildProcess,
    server: Server,
  ) {
    this.#root = root;
    this.app = app;
    this.#cli = cli;
    this.#server = server;
    for (const stream of [cli.stdout, cli.stderr])
      stream?.setEncoding("utf8").on("data", (text: string) => {
        this.output += text;
        if (stream === cli.stderr) this.errorOutput += text;
        this.#notify();
      });
    this.ended = new Promise((resolve) =>
      cli.on("close", (code, signal) => {
        this.#exit = { code, signal };
        this.#notify();
        resolve(this.#exit);
      }),
    );
    server.on("connection", (socket) => this.#connected(socket));
  }

  /** Starts the CLI in a fresh app. */
  static async start(
    cli: InstalledCli,
    options: DevRunOptions,
  ): Promise<DevRun> {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "dekto-run-")));
    // Characters that mean something to a shell, a regular expression, a URL or a pattern.
    const app = options.beside?.app ?? join(root, "my *app (1)+[%20]");
    const files = { "package.json": "{}", ...options.files };
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(dirname(join(app, path)), { recursive: true });
      writeFileSync(join(app, path), text);
    }
    if (options.dekto === true) linkDekto(app);
    linkPackages(app, options.links ?? {});
    const socketPath = join(root, "runner.sock");
    const server = createServer();
    await new Promise<void>((resolve) => server.listen(socketPath, resolve));
    const runner = options.runner ?? cli.fakeRunner;
    const child = spawn(
      process.execPath,
      [cli.bin, "dev", "--runner", runner, ...(options.args ?? [])],
      {
        cwd: app,
        env: {
          ...process.env,
          // The test runner's own packages are not the app's.
          NODE_PATH: "",
          [SOCKET_VARIABLE]: socketPath,
          [MODE_VARIABLE]: options.manual === true ? "manual" : "",
          ...(options.interactive === true ? { NODE_OPTIONS: TERMINAL } : {}),
        },
        stdio: ["pipe", "pipe", "pipe"],
        // Its own process group, so a test can signal the group as a terminal does.
        detached: true,
      },
    );
    return new DevRun(root, app, child, server);
  }

  /** The CLI's process number. */
  get pid(): number {
    const { pid } = this.#cli;
    if (pid === undefined) throw new Error("the CLI did not start");
    return pid;
  }

  /** Writes one app file in a single step, so that a watcher never sees half of it. */
  write(path: string, text: string): void {
    const whole = join(this.#root, "whole");
    writeFileSync(whole, text);
    renameSync(whole, join(this.app, path));
  }

  /** The next runner event of this kind not yet taken; earlier events are dropped. */
  async event<Kind extends RunnerEvent["event"]>(
    kind: Kind,
  ): Promise<Extract<RunnerEvent, { readonly event: Kind }>> {
    return this.#wait(`the runner's ${kind} event`, () => {
      const index = this.#events.findIndex(({ event }) => event === kind);
      const found = this.#events[index];
      if (found === undefined) return undefined;
      this.#events = this.#events.slice(index + 1);
      return isKind(found, kind) ? found : undefined;
    });
  }

  /** Waits until a load's bundle contains `text` and returns that load. */
  async loadWith(text: string) {
    for (;;) {
      const load = await this.event("load");
      if (load.source.includes(text)) return load;
    }
  }

  /** Waits until the CLI has printed `text` at least `times` times. */
  async printed(text: string, times = 1): Promise<void> {
    await this.#wait(`printing ${JSON.stringify(text)} ${times} times`, () =>
      this.output.split(text).length > times ? true : undefined,
    );
  }

  /** Gives the fake runner an order. */
  order(order: RunnerOrder): void {
    if (this.#runner === null) throw new Error("the fake runner is not there");
    // The fake runner reads orders with `node:readline`, which also splits at U+2028.
    const text = JSON.stringify(order).replaceAll("\u2028", "\\u2028");
    this.#runner.write(`${text}\n`);
  }

  /** Signals the CLI, or with `group` its whole process group. */
  signal(signal: NodeJS.Signals, group = false): void {
    process.kill(group ? -this.pid : this.pid, signal);
  }

  /** Writes to the CLI's stdin, which is a pipe: see {@link DevRunOptions.interactive}. */
  type(text: string): void {
    this.#cli.stdin?.write(text);
  }

  /** Ends the CLI and the fake runner, whatever state they are in. */
  async dispose(): Promise<void> {
    this.#cli.kill("SIGTERM");
    // The fake runner ends with its socket, so it cannot outlive a failed test either.
    this.#runner?.destroy();
    this.#server.close();
    // Reached only if the CLI is stuck: ended by itself, it has disposed of esbuild already.
    const stuck = setTimeout(() => this.#cli.kill("SIGKILL"), 10_000);
    // The runner and esbuild inherit the CLI's stderr, so this also waits for them.
    await this.ended;
    clearTimeout(stuck);
    rmSync(this.#root, { recursive: true, force: true });
  }

  #connected(socket: Socket): void {
    this.#runner = socket;
    socket.on("error", () => {});
    socket.on("close", () => {
      this.#runnerGone = true;
      this.#received({ event: "gone" });
    });
    createInterface({ input: socket }).on("line", (line) =>
      this.#received(JSON.parse(line)),
    );
  }

  #received(event: RunnerEvent): void {
    this.#events.push(event);
    this.#notify();
  }

  #notify(): void {
    this.#changed.resolve();
    this.#changed = Promise.withResolvers();
  }

  async #wait<Value>(
    what: string,
    find: () => Value | undefined,
  ): Promise<Value> {
    for (;;) {
      const changed = this.#changed.promise;
      const found = find();
      if (found !== undefined) return found;
      // The runner's last events may arrive after the CLI's end, up to the socket's.
      if (this.#exit !== null && (this.#runner === null || this.#runnerGone))
        throw new Error(
          `the CLI ended (${JSON.stringify(this.#exit)}) before ${what}; it printed:\n${this.output}`,
        );
      await changed;
    }
  }
}

function isKind<Kind extends RunnerEvent["event"]>(
  event: RunnerEvent,
  kind: Kind,
): event is Extract<RunnerEvent, { readonly event: Kind }> {
  return event.event === kind;
}
