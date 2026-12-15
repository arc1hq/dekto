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
import { basename, join, relative } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

// What `dekto dev` costs, measured by hand and asserted nowhere:
//
//   node scripts/measure-dev.mjs saves --runner <runner> [--count 60]
//   node scripts/measure-dev.mjs reloads --runner <runner> [--count 200]
//
// Both drive the built CLI (`pnpm build`) on copies of examples in a temporary directory, so
// no source of the repository changes. Use the release profile of the window-less runner,
// `cargo build --release -p dekto-runner --features test-support`; it lays out and paints no
// frame, so `applied` is the batch in the tree and not light on a screen. A real runner works
// too and opens its window.
//
// Nothing of the CLI is changed for this. Between it and the runner sits this script again,
// which passes every byte on and tells when it saw each line; the bundle file says when it
// was created and written; `Built … in N ms` says how long esbuild took, to 1 ms.

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const SELF = fileURLToPath(import.meta.url);

/** How long a step may take before the run fails; nothing is measured by it. */
const PATIENCE_MILLISECONDS = 30_000;

/** The wait after a save has arrived, so that the next meets the watcher anywhere in its tick. */
const IDLE_MILLISECONDS = { min: 150, max: 450 };

/** How long a runner may take to end what a reload replaced before it is looked at. */
const SETTLE_MILLISECONDS = 3000;

/** The reloads after which the processes are looked at. */
const SAMPLED_RELOADS = [20, 100, 200];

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

/** A copy of an example outside the repository, with the repository's packages. */
function copyExample(name, folder) {
  const example = join(ROOT, "examples", name);
  const app = join(folder, "examples", name);
  cpSync(join(ROOT, "tsconfig.base.json"), join(folder, "tsconfig.base.json"));
  cpSync(example, app, {
    recursive: true,
    filter: (path) => !/\/(?:node_modules|dist)$/.test(path),
  });
  mkdirSync(join(app, "node_modules"));
  for (const dependency of ["dekto", "react"])
    symlinkSync(
      realpathSync(join(example, "node_modules", dependency)),
      join(app, "node_modules", dependency),
    );
  return app;
}

/** `dekto dev` on a copy of an example, and what it and its runner did. */
class Run {
  output = "";
  runnerPid = 0;
  /** By build: the bundle file's and the load line's times, then those of the answers. */
  #loads = new Map();
  #changed = Promise.withResolvers();
  #folder = realpathSync(mkdtempSync(join(tmpdir(), "dekto-measure-")));
  #server = createServer();
  #ended;
  app;
  child;

  static async start(example, { cli, runner }) {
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
      [cli, "dev", "--no-fast-refresh", "--runner", proxy],
      {
        cwd: run.app,
        env: { ...process.env, NODE_PATH: "", NO_COLOR: "1" },
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
    for (const stream of [run.child.stdout, run.child.stderr])
      stream.setEncoding("utf8").on("data", (text) => {
        run.output += text;
        run.#notify();
      });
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

  #line(at, { type, session, bundle }) {
    if (type === "load") {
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

function printSaves(title, saves) {
  console.log(`\n${title}: ${saves.length} saves, milliseconds`);
  console.log("                             median     p95     max");
  for (const [name, text] of PARTS) {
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

const ENTRY = () => ["src/index.tsx"];

/** Every module of the app itself; more than esbuild's watcher looks at on each tick. */
const EVERY_MODULE = (app) =>
  globSync("src/**/*.{ts,tsx}", { cwd: app })
    .filter((path) => !/\.test(?:-helper)?\./.test(path))
    .sort();

async function saves(options) {
  const results = [];
  for (const [title, example, files] of [
    ["counter, the same file", "counter", ENTRY],
    ["gallery, the same file", "gallery", ENTRY],
    ["gallery, every module in turn", "gallery", EVERY_MODULE],
  ]) {
    const measured = await measureSaves(example, files, options.count, options);
    printSaves(title, measured);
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
      example: { type: "string", default: "gallery" },
      out: { type: "string" },
    },
  });
  const measure = { saves, reloads }[mode];
  if (measure === undefined || values.runner === undefined)
    throw new Error("usage: measure-dev.mjs saves|reloads --runner <runner>");
  const load = () =>
    loadavg()
      .map((value) => value.toFixed(2))
      .join(" ");
  console.log(`${cpus()[0]?.model}, Node ${process.version}, load ${load()}`);
  const results = await measure({
    cli: values.cli,
    runner: realpathSync(values.runner),
    example: values.example,
    count: Number(values.count ?? (mode === "saves" ? 60 : 200)),
  });
  console.log(`\nload ${load()}`);
  if (values.out !== undefined)
    writeFileSync(values.out, `${JSON.stringify(results, null, 1)}\n`);
}

await main(process.argv.slice(2));
