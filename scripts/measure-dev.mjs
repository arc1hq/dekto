import { execFileSync, spawn, spawnSync } from "node:child_process";
import {
  chmodSync,
  cpSync,
  globSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { createConnection, createServer } from "node:net";
import { cpus, loadavg, tmpdir } from "node:os";
import { basename, dirname, join, relative } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

// What `dekto dev` costs, measured by hand and asserted nowhere:
//
//   node scripts/measure-dev.mjs saves --runner <runner> [--count 40]
//   node scripts/measure-dev.mjs refreshes --runner <runner> [--count 30]
//   node scripts/measure-dev.mjs reloads --runner <runner> [--count 200]
//   node scripts/measure-dev.mjs refresh-memory --runner <runner> [--count 200] [--example
//     testbench --file src/cards/button.tsx] [--until-reload]
//
// `saves` and `reloads` are of whole loads, as with `--no-fast-refresh`; `refreshes` and
// `refresh-memory` are of Fast Refresh. Each takes about a minute with its default count; the
// figures in docs/dev.md took 120 saves for a p95 that is not the worst of a few. With
// `--until-reload`, `refresh-memory` goes on until the command loads the app again to free
// memory, which takes some minutes.
//
// They drive the built CLI (`pnpm build`) on copies of an example or of the test bench in a
// temporary directory, so no source of the repository changes. Use the release profile of
// the window-less runner, `cargo build --release -p dekto-runner --features test-support`;
// it lays out and paints no frame, so `applied` is the batch in the tree and not light on a
// screen. A real runner works too and opens its window.
//
// Nothing of the CLI is changed for this. Between it and the runner sits this script again,
// which passes every byte on and tells when it saw each line; the bundle file says when it
// was created and written; `Built … in N ms` says how long esbuild took, to 1 ms. A refresh
// has no `applied`, since its session has one already: its edit logs a line at the end of the
// edited module, which splits the patch's run from React's refresh and commit, and its end is
// the last `refreshed`, of the settle script that the command sends after the patch.

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const SELF = fileURLToPath(import.meta.url);

/** How long a step may take before the run fails; nothing is measured by it. */
const PATIENCE_MILLISECONDS = 30_000;

/** The wait after a save has arrived, so that the next meets the watcher anywhere in its tick. */
const IDLE_MILLISECONDS = { min: 150, max: 450 };

/** How long a runner may take to end what a reload replaced before it is looked at. */
const SETTLE_MILLISECONDS = 3000;

/** The reloads or refreshes after which the processes are looked at. */
const SAMPLED_RELOADS = [20, 100, 200];

/** What the command says once a save has reached the app, or why it has not. */
const ANSWER = /^(?:Refreshed .*|Nothing to refresh: .*|Reloaded .*)$/gm;

/** The name of the script that settles each refresh (`BundleFiles.writeSettle`). */
const SETTLE_SCRIPT = "settle.js";

/** The settle script's last answer (`SETTLED` in packages/dekto-cli/src/session.ts). */
const SETTLED = "settled";

/** As `REFRESH_BUDGET_BYTES` in packages/dekto-cli/src/session.ts. */
const REFRESH_BUDGET_BYTES = 64 * 1024 * 1024;

/** Milliseconds since the epoch, finer than `Date.now`, for comparing processes. */
const now = () => performance.timeOrigin + performance.now();

/** Seeded, so that two runs save the same files after the same waits. */
function randomNumbers(seed) {
  let state = seed;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

/** This script in the runner's place: tells the socket when it saw which line. */
function passThrough([socketPath, runner, ...args]) {
  const socket = createConnection(socketPath);
  const child = spawn(runner, args, { stdio: ["pipe", "pipe", "inherit"] });
  const tell = (event) => socket.write(`${JSON.stringify(event)}\n`);
  tell({ event: "spawned", pid: child.pid });
  const pass = (from, to) => {
    let partial = "";
    from.on("data", (chunk) => {
      const at = now();
      to.write(chunk);
      const lines = (partial + chunk.toString("utf8")).split("\n");
      partial = lines.pop();
      for (const line of lines) tell({ event: "line", at, line });
    });
    from.on("end", () => to.end());
    to.on("error", () => {});
  };
  pass(process.stdin, child.stdin);
  pass(child.stdout, process.stdout);
  child.on("close", (code) => socket.end(() => process.exit(code ?? 1)));
}

/** The folder of the app `name`: the test bench, or one of `examples/`. */
const appFolder = (name) =>
  name === "testbench" ? name : join("examples", name);

/** A copy of an example outside the repository, with the repository's packages. */
function copyExample(name, folder) {
  const example = join(ROOT, appFolder(name));
  const app = join(folder, appFolder(name));
  cpSync(join(ROOT, "tsconfig.base.json"), join(folder, "tsconfig.base.json"));
  cpSync(example, app, {
    recursive: true,
    filter: (path) => !/\/(?:node_modules|dist)$/.test(path),
  });
  for (const dependency of ["@dekto/core", "react"]) {
    const link = join(app, "node_modules", dependency);
    mkdirSync(dirname(link), { recursive: true });
    symlinkSync(realpathSync(join(example, "node_modules", dependency)), link);
  }
  return app;
}

/** `dekto dev` on a copy of an example, and what it and its runner did. */
class Run {
  output = "";
  runnerPid = 0;
  /** By build: the bundle file's and the load line's times, then those of the answers. */
  #loads = new Map();
  /** By refresh number: its script, when it was written and sent, and its answer. */
  #refreshes = new Map();
  /** When the runner said each line that the app logged, by its text. */
  #logged = new Map();
  /** The lines the command printed, each with when its chunk came. */
  #printed = [];
  #partial = "";
  #changed = Promise.withResolvers();
  #folder = realpathSync(mkdtempSync(join(tmpdir(), "dekto-measure-")));
  #server = createServer();
  #ended;
  app;
  child;

  static async start(example, { cli, runner, fastRefresh }) {
    const run = new Run();
    run.app = copyExample(example, run.#folder);
    const socket = join(run.#folder, "marks.sock");
    const proxy = join(run.#folder, "runner");
    writeFileSync(
      proxy,
      `#!/bin/sh\nexec "${process.execPath}" "${SELF}" pass-through "${socket}" "${runner}" "$@"\n`,
    );
    chmodSync(proxy, 0o755);
    run.#server.on("connection", (connection) => {
      connection.on("error", () => {});
      createInterface({ input: connection }).on("line", (text) =>
        run.#mark(JSON.parse(text)),
      );
    });
    await new Promise((listening) => run.#server.listen(socket, listening));
    run.child = spawn(
      process.execPath,
      [
        cli,
        "dev",
        ...(fastRefresh ? [] : ["--no-fast-refresh"]),
        "--runner",
        proxy,
      ],
      {
        cwd: run.app,
        env: { ...process.env, NODE_PATH: "", NO_COLOR: "1" },
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
    for (const stream of [run.child.stdout, run.child.stderr])
      stream.setEncoding("utf8").on("data", (text) => run.#print(text));
    run.#ended = new Promise((settle) => run.child.on("close", settle));
    run.#ended.then(() => run.#notify());
    process.once("exit", () => run.child.kill("SIGKILL"));
    return run;
  }

  /** The load of build `build` with the runner's answers, once it was applied. */
  async applied(build) {
    return this.#until(`the end of build ${build}`, () => {
      const found = this.#loads.get(build);
      return found?.applied === undefined ? undefined : found;
    });
  }

  /** Builds that were sent to the runner. */
  get loads() {
    return this.#loads.size;
  }

  /** The newest load that was sent, once it was applied. */
  async newestApplied() {
    return this.#until("the newest load applied", () => {
      const found = [...this.#loads.values()].at(-1);
      return found?.applied === undefined ? undefined : found;
    });
  }

  /** What the command said of save number `save`, counted from 1, and when. */
  async answer(save) {
    return this.#until(`the answer to save ${save}`, () => {
      const answers = this.#printed.filter(({ line }) => line.match(ANSWER));
      return answers[save - 1];
    });
  }

  /**
   * The patch that was sent after `at`, once the settle script after it said `settled` and the
   * app logged `mark`, with when it did each.
   */
  async refreshAfter(at, mark) {
    const { patch, settled, ran } = await this.#until(`${mark} settled`, () => {
      const [patch, ...settles] = [...this.#refreshes.values()].filter(
        ({ sent }) => sent >= at,
      );
      const settled = settles.find(({ result }) => result === SETTLED);
      const ran = this.#logged.get(mark);
      return patch === undefined || settled === undefined || ran === undefined
        ? undefined
        : { patch, settled, ran };
    });
    if (
      patch.isSettle ||
      patch.type !== "refreshed" ||
      patch.patch === null ||
      patch.full === null
    )
      throw new Error(
        `${mark}: not a patch that counts: ${JSON.stringify(patch)}`,
      );
    return { ...patch, ran, settled: settled.answered };
  }

  /** Milliseconds that build number `build` says it took. */
  async builtIn(build) {
    return this.#until(`the time of build ${build}`, () => {
      const times = [...this.output.matchAll(/^Built .* in (\d+) ms\.$/gm)];
      const time = times[build - 1]?.[1];
      return time === undefined ? undefined : Number(time);
    });
  }

  /** Replaces one source file in a single step and returns when. */
  save(path, text) {
    const whole = join(this.#folder, "whole");
    writeFileSync(whole, text);
    const at = now();
    renameSync(whole, join(this.app, path));
    return at;
  }

  async dispose() {
    this.child.kill("SIGTERM");
    const stuck = setTimeout(
      () => this.child.kill("SIGKILL"),
      PATIENCE_MILLISECONDS,
    );
    await this.#ended;
    clearTimeout(stuck);
    this.#server.close();
    rmSync(this.#folder, { recursive: true, force: true });
  }

  #mark({ event, pid, at, line }) {
    if (event === "spawned") this.runnerPid = pid;
    else this.#line(at, parsed(line));
    this.#notify();
  }

  #print(text) {
    const at = now();
    this.output += text;
    const lines = (this.#partial + text).split("\n");
    this.#partial = lines.pop() ?? "";
    for (const line of lines) this.#printed.push({ at, line });
    this.#notify();
  }

  #line(at, { type, session, bundle, refresh, result, reason, text }) {
    if (type === "refresh") {
      // The full script of the same build was written just before the patch.
      const full = join(
        dirname(bundle),
        basename(bundle).replace(/^patch\./, "app."),
      );
      const isSettle = basename(bundle) === SETTLE_SCRIPT;
      this.#refreshes.set(refresh, {
        refresh,
        bundle,
        isSettle,
        sent: at,
        ...(isSettle ? {} : { patch: times(bundle), full: times(full) }),
      });
    } else if (type === "refreshed" || type === "refresh_failed") {
      const found = this.#refreshes.get(refresh);
      if (found !== undefined)
        Object.assign(found, { answered: at, type, result, reason });
    } else if (type === "console") this.#logged.set(text, at);
    else if (type === "load") {
      const build = Number(/^app\.(\d+)\.js$/.exec(basename(bundle))?.[1]);
      const { birthtimeMs, mtimeMs } = statSync(bundle);
      const times = { created: birthtimeMs, written: mtimeMs, sent: at };
      this.#loads.set(build, { session, bundle, ...times });
    } else if (["started", "loaded", "applied"].includes(type))
      for (const load of this.#loads.values())
        if (load.session === session) load[type] = at;
  }

  #notify() {
    this.#changed.resolve();
    this.#changed = Promise.withResolvers();
  }

  async #until(what, find) {
    const late = AbortSignal.timeout(PATIENCE_MILLISECONDS);
    const expired = new Promise((settle) =>
      late.addEventListener("abort", settle),
    );
    for (;;) {
      const changed = this.#changed.promise;
      const found = find();
      if (found !== undefined) return found;
      if (late.aborted || this.child.exitCode !== null)
        throw new Error(`no ${what}; dekto dev printed:\n${this.output}`);
      await Promise.race([changed, expired]);
    }
  }
}

/** When a file was created and last written, and its size; `null` if it has gone. */
function times(path) {
  try {
    const { birthtimeMs, mtimeMs, size } = statSync(path);
    return { created: birthtimeMs, written: mtimeMs, bytes: size };
  } catch {
    return null;
  }
}

function parsed(line) {
  try {
    return JSON.parse(line);
  } catch {
    return {};
  }
}

/** Where the time of a save went, by the marks that were seen of it. */
const PARTS = [
  ["watch", "save → esbuild starts", (save) => save.esbuildStart - save.saved],
  ["esbuild", "esbuild, plugins included", (save) => save.esbuild],
  ["write", "bundle file", (save) => save.written - save.created],
  ["send", "bundle file → load line", (save) => save.sent - save.written],
  ["started", "load → started", (save) => save.started - save.sent],
  ["loaded", "started → loaded", (save) => save.loaded - save.started],
  ["applied", "loaded → applied", (save) => save.applied - save.loaded],
  ["total", "save → applied", (save) => save.applied - save.saved],
];

function quantile(values, share) {
  const sorted = [...values].sort((left, right) => left - right);
  return sorted[
    Math.min(sorted.length - 1, Math.ceil(share * sorted.length) - 1)
  ];
}

/** The text of `path` with something in it that every later bundle has to hold. */
function edited(original, mark) {
  return `${original}\n(globalThis as { measured?: string }).measured = "${mark}";\n`;
}

/** Saves `count` times, in turn in each of `files`, and measures each save. */
async function measureSaves(example, files, count, options) {
  const run = await Run.start(example, options);
  const random = randomNumbers(1);
  const saves = [];
  const original = new Map();
  try {
    await run.applied(1);
    await sleep(1000);
    for (let index = 0; index < count; index++) {
      const path = files(run.app)[index % files(run.app).length];
      const text =
        original.get(path) ?? readFileSync(join(run.app, path), "utf8");
      original.set(path, text);
      const build = index + 2;
      const mark = `save ${index}`;
      const saved = run.save(path, edited(text, mark));
      const load = await run.applied(build);
      if (!readFileSync(load.bundle, "utf8").includes(`"${mark}"`))
        throw new Error(`build ${build} does not hold ${mark}`);
      const esbuild = await run.builtIn(build);
      saves.push({
        path,
        saved,
        esbuild,
        esbuildStart: load.created - esbuild,
        ...load,
      });
      const { min, max } = IDLE_MILLISECONDS;
      await sleep(min + random() * (max - min));
    }
    if (run.loads !== count + 1)
      throw new Error(`${run.loads} loads for ${count} saves`);
  } finally {
    await run.dispose();
  }
  return saves.map((save) => ({
    path: save.path,
    ...Object.fromEntries(PARTS.map(([name, , part]) => [name, part(save)])),
  }));
}

function printSaves(title, saves, parts = PARTS) {
  console.log(`\n${title}: ${saves.length} saves, milliseconds`);
  console.log("                             median     p95     max");
  for (const [name, text] of parts) {
    const values = saves.map((save) => save[name]);
    const cells = [
      quantile(values, 0.5),
      quantile(values, 0.95),
      Math.max(...values),
    ];
    console.log(
      `  ${text.padEnd(25)} ${cells.map((cell) => cell.toFixed(1).padStart(7)).join(" ")}`,
    );
  }
}

/** Where the time of a refresh went. `ran` is when the edited module logged its last line. */
const REFRESH_PARTS = [
  ["watch", "save → the build starts", (save) => save.buildStart - save.saved],
  ["build", "esbuild, oxc, linking", (save) => save.built],
  [
    "write",
    "bundle and patch files",
    (save) => save.patch.written - save.full.created,
  ],
  [
    "send",
    "patch file → refresh line",
    (save) => save.sent - save.patch.written,
  ],
  ["run", "refresh → module has run", (save) => save.ran - save.sent],
  ["commit", "→ the patch's refreshed", (save) => save.answered - save.ran],
  ["settle", "→ the last refreshed", (save) => save.settled - save.answered],
  ["total", "save → the last refreshed", (save) => save.settled - save.saved],
  ["answer", "save → Refreshed printed", (save) => save.printed - save.saved],
];

/** The text of `path` with a last line that the app logs, so that each patch differs. */
function logging(original, mark) {
  return `${original}\nconsole.log("${mark}");\n`;
}

/** Saves `count` times, in turn in each of `files`, and measures each refresh. */
async function measureRefreshes(example, files, count, options) {
  const run = await Run.start(example, { ...options, fastRefresh: true });
  const random = randomNumbers(1);
  const saves = [];
  const original = new Map();
  try {
    await run.applied(1);
    await sleep(1000);
    // Every module at least once, as the ones that many others use come last.
    const total = Math.max(count, files(run.app).length);
    for (let index = 0; index < total; index++) {
      const all = files(run.app);
      const path = all[index % all.length];
      const text =
        original.get(path) ?? readFileSync(join(run.app, path), "utf8");
      original.set(path, text);
      const mark = `measured save ${index}`;
      const saved = run.save(path, logging(text, mark));
      const { at: printed, line } = await run.answer(index + 1);
      if (!line.startsWith("Refreshed "))
        throw new Error(`save ${index}, of ${path}: ${line}`);
      const refresh = await run.refreshAfter(saved, mark);
      const built = await run.builtIn(index + 2);
      saves.push({
        path,
        saved,
        built,
        buildStart: refresh.full.created - built,
        printed,
        ...refresh,
      });
      const { min, max } = IDLE_MILLISECONDS;
      await sleep(min + random() * (max - min));
    }
    if (run.loads !== 1)
      throw new Error(`${run.loads} loads for ${total} refreshes`);
  } finally {
    await run.dispose();
  }
  return saves.map((save) => ({
    path: save.path,
    bytes: save.patch.bytes,
    ...Object.fromEntries(
      REFRESH_PARTS.map(([name, , part]) => [name, part(save)]),
    ),
  }));
}

const ENTRY = () => ["src/index.tsx"];

const CARD = () => ["src/cards/button.tsx"];

/** Every module of the app itself; more than esbuild's watcher looks at on each tick. */
const EVERY_MODULE = (app) =>
  globSync("src/**/*.{ts,tsx}", { cwd: app })
    .filter((path) => !/\.test(?:-helper)?\./.test(path))
    .sort();

async function saves(options) {
  const results = [];
  for (const [title, example, files] of [
    ["counter, the same file", "counter", ENTRY],
    ["test bench, the same file", "testbench", ENTRY],
    ["test bench, every module in turn", "testbench", EVERY_MODULE],
  ]) {
    const measured = await measureSaves(example, files, options.count, options);
    printSaves(title, measured);
    results.push({ title, saves: measured });
  }
  return results;
}

async function refreshes(options) {
  const results = [];
  for (const [title, example, files] of [
    ["counter, src/index.tsx", "counter", ENTRY],
    ["test bench, src/index.tsx", "testbench", ENTRY],
    ["test bench, src/cards/button.tsx", "testbench", CARD],
    ["test bench, every module in turn", "testbench", EVERY_MODULE],
  ]) {
    const measured = await measureRefreshes(
      example,
      files,
      options.count,
      options,
    );
    printSaves(title, measured, REFRESH_PARTS);
    const bytes = measured.map((save) => save.bytes);
    console.log(
      `  patch bytes: median ${quantile(bytes, 0.5)}, max ${Math.max(...bytes)}`,
    );
    results.push({ title, saves: measured });
  }
  return results;
}

/** What one process holds now. */
function look(pid) {
  const run = (program, args) =>
    execFileSync(program, args, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
  const footprint = /phys_footprint: (\d+) B/.exec(
    run("footprint", ["-f", "bytes", "-p", `${pid}`]),
  );
  return {
    rssKiB: Number(run("ps", ["-o", "rss=", "-p", `${pid}`])),
    footprintKiB: Math.round(Number(footprint?.[1] ?? Number.NaN) / 1024),
    threads:
      run("ps", ["-M", "-p", `${pid}`])
        .trim()
        .split("\n").length - 1,
    files: run("lsof", ["-n", "-P", "-p", `${pid}`, "-Ff"])
      .split("\n")
      .filter((line) => /^f\d/.test(line)).length,
  };
}

/** The files in the app's run directory and their bytes. */
function lookAtRunDirectory(app) {
  const cache = join(app, "node_modules/.cache/dekto/dev");
  const files = readdirSync(cache, { recursive: true })
    .map((name) => join(cache, name))
    .filter((path) => statSync(path).isFile());
  return {
    files: files.length,
    bytes: files.reduce((total, path) => total + statSync(path).size, 0),
    names: files.map((path) => relative(cache, path)),
  };
}

/**
 * What `leaks` says about a process: what it holds of the heap, and what nothing points at.
 * It needs no privileges for one's own. A hash table in use counts as a leak if only the
 * middle of it is pointed at, so the count that matters is whether reloads add to it.
 */
function lookForLeaks(pid) {
  const { stdout } = spawnSync("leaks", [`${pid}`], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const [, mallocedKiB] =
    /^Process \d+: \d+ nodes malloced for (\d+) KB$/m.exec(stdout) ?? [];
  const [, summary = null] =
    /^Process \d+: (\d+ leaks? for .*)$/m.exec(stdout) ?? [];
  // After the summary, if there is a leak, its stack and what it is.
  return {
    summary,
    mallocedKiB: Number(mallocedKiB),
    text: summary === null ? stdout : stdout.slice(stdout.indexOf(summary)),
  };
}

/** Reloads one example `count` times in one process. */
async function reloads({ count, example, ...options }) {
  const run = await Run.start(example, options);
  const samples = [];
  try {
    await run.applied(1);
    const entry = join(run.app, "src/index.tsx");
    const text = readFileSync(entry, "utf8");
    for (let reload = 1; reload <= count; reload++) {
      run.save("src/index.tsx", edited(text, `reload ${reload}`));
      const { bundle } = await run.applied(reload + 1);
      if (!SAMPLED_RELOADS.includes(reload) && reload !== count) continue;
      await sleep(SETTLE_MILLISECONDS);
      const sample = {
        reload,
        bundle: basename(bundle),
        runner: look(run.runnerPid),
        cli: look(run.child.pid),
        runDirectory: lookAtRunDirectory(run.app),
        leaks: lookForLeaks(run.runnerPid),
      };
      samples.push(sample);
      const { leaks, ...shown } = sample;
      console.log(
        JSON.stringify({
          ...shown,
          mallocedKiB: leaks.mallocedKiB,
          leaks: leaks.summary,
        }),
      );
    }
    if (/\[runner\]|crashed/.test(run.output)) console.log(run.output);
  } finally {
    await run.dispose();
  }
  return samples;
}

/**
 * Refreshes one file of an example `count` times in one session, or with `untilReload` until
 * the command loads the app again because the session has had too much text of patches.
 */
async function refreshMemory({
  count,
  example,
  file,
  untilReload,
  ...options
}) {
  const run = await Run.start(example, { ...options, fastRefresh: true });
  const path =
    file ??
    (example === "testbench" ? "src/cards/button.tsx" : "src/index.tsx");
  const samples = [];
  let patched = 0;
  const sample = async (refresh, more = {}) => {
    await sleep(SETTLE_MILLISECONDS);
    const sampled = {
      refresh,
      patchedBytes: patched,
      ...more,
      runner: look(run.runnerPid),
      cli: look(run.child.pid),
      runDirectory: lookAtRunDirectory(run.app),
      leaks: lookForLeaks(run.runnerPid),
    };
    samples.push(sampled);
    const { leaks, runDirectory, ...shown } = sampled;
    console.log(
      JSON.stringify({
        ...shown,
        runDirectory: { files: runDirectory.files, bytes: runDirectory.bytes },
        mallocedKiB: leaks.mallocedKiB,
        leaks: leaks.summary,
      }),
    );
  };
  try {
    await run.applied(1);
    await sample(0);
    const text = readFileSync(join(run.app, path), "utf8");
    for (let refresh = 1; untilReload || refresh <= count; refresh++) {
      const mark = `measured refresh ${refresh}`;
      const saved = run.save(path, logging(text, mark));
      const { line } = await run.answer(refresh);
      if (line.startsWith("Reloaded ") && untilReload) {
        const { session } = await run.newestApplied();
        await sample(refresh, { reloaded: line, session });
        break;
      }
      if (!line.startsWith("Refreshed "))
        throw new Error(`refresh ${refresh}: ${line}`);
      patched += (await run.refreshAfter(saved, mark)).patch.bytes;
      if (SAMPLED_RELOADS.includes(refresh) || refresh === count)
        await sample(refresh);
    }
    const refreshed = samples.findLast(
      ({ reloaded }) => reloaded === undefined,
    );
    if (refreshed !== undefined && refreshed.refresh > 0) {
      const each = refreshed.patchedBytes / refreshed.refresh;
      console.log(
        `${path}: ${Math.round(each)} bytes of patch for each refresh, so the command loads the app again after ${Math.floor(REFRESH_BUDGET_BYTES / each)} refreshes`,
      );
    }
    if (/\[runner\]|crashed/.test(run.output)) console.log(run.output);
  } finally {
    await run.dispose();
  }
  return samples;
}

async function main(argv) {
  const [mode, ...rest] = argv;
  if (mode === "pass-through") return passThrough(rest);
  const { values } = parseArgs({
    args: rest,
    options: {
      runner: { type: "string" },
      cli: {
        type: "string",
        default: join(ROOT, "packages/dekto-cli/bin/dekto.mjs"),
      },
      count: { type: "string" },
      example: { type: "string", default: "testbench" },
      file: { type: "string" },
      "until-reload": { type: "boolean", default: false },
      out: { type: "string" },
    },
  });
  const modes = {
    saves: { measure: saves, count: 40 },
    refreshes: { measure: refreshes, count: 30 },
    reloads: { measure: reloads, count: 200 },
    "refresh-memory": { measure: refreshMemory, count: 200 },
  };
  const chosen = Object.hasOwn(modes, mode) ? modes[mode] : undefined;
  if (chosen === undefined || values.runner === undefined)
    throw new Error(
      `usage: measure-dev.mjs ${Object.keys(modes).join("|")} --runner <runner>`,
    );
  const load = () =>
    loadavg()
      .map((value) => value.toFixed(2))
      .join(" ");
  console.log(`${cpus()[0]?.model}, Node ${process.version}, load ${load()}`);
  const results = await chosen.measure({
    cli: values.cli,
    runner: realpathSync(values.runner),
    example: values.example,
    file: values.file,
    untilReload: values["until-reload"],
    count: Number(values.count ?? chosen.count),
  });
  console.log(`\nload ${load()}`);
  if (values.out !== undefined)
    writeFileSync(values.out, `${JSON.stringify(results, null, 1)}\n`);
}

await main(process.argv.slice(2));
