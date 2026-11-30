#!/usr/bin/env node
// Drives the real tansy CLI through one update: a key, release 1 (the package the runner
// embeds) and release 2 (the one its update source offers), all in one scratch directory.
// Local directory source only; nothing here touches the network.
import { spawnSync } from "node:child_process";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const EXAMPLE = fileURLToPath(new URL(".", import.meta.url));
const ROOT = resolve(EXAMPLE, "../..");
const TANSY = join(EXAMPLE, "node_modules/.bin/tansy");
const CLI_BUILT = join(EXAMPLE, "node_modules/tansy-cli/dist/main.js");
const PREBUILT = join(ROOT, "packages/runner-darwin-arm64/bin/tansy-runner");
const DEFAULT_DIR = join(EXAMPLE, "dist/demo");
/** The file that says this script made the scratch directory, and holds its public key. */
const MARKER = ".tansy-updates-demo.json";
const MADE_BY = "examples/updates/demo.mjs";
const RELEASES = ["src/index.tsx", "src/next.tsx"];

const HELP = `Usage: node examples/updates/demo.mjs <command> [options]

Commands:
  setup              make a key, then build and publish release 1 (src/index.tsx)
                     and release 2 (src/next.tsx) into <dir>/source
  publish <entry>    build <entry>, relative to examples/updates, as the next
                     release and publish it into the same source
  run                set up when <dir> is missing, then start the runner on
                     release 1 with the update settings

Options:
  --dir <path>       the scratch directory (default: examples/updates/dist/demo)
  --fresh            setup: replace a scratch directory this script made
  --runner <path>    run: this runner instead of cargo run --release -p tansy-runner
  --help             print this

The runner's --update-source also takes an https:// URL; this demo uses a directory.`;

const MORE = "Run node examples/updates/demo.mjs --help for usage.";

/** An expected failure: printed as one line, without a stack. */
class DemoError extends Error {
  constructor(message, status = 1) {
    super(message);
    this.status = status;
  }
}

/** `path` as the user would type it from here: relative below the working directory. */
function shown(path) {
  const below = relative(process.cwd(), path);
  return below === "" ? "." : below.startsWith("..") ? path : below;
}

/** One shell word for `text`, quoted only when it needs to be. */
const quote = (text) =>
  /^[\w./:=+@%-]+$/.test(text) ? text : `'${text.replaceAll("'", `'\\''`)}'`;

/** Refuses before anything is made when the CLI cannot run. */
function checkCli() {
  if (!existsSync(TANSY))
    throw new DemoError("the tansy CLI is not installed; run pnpm install");
  if (!existsSync(CLI_BUILT))
    throw new DemoError(
      "the tansy CLI is not built; run pnpm build at the repo root first",
    );
}

/** Runs the tansy CLI in the example and returns what it printed, so it finds the example's package.json. */
function tansy(args) {
  const result = spawnSync(TANSY, args, { cwd: EXAMPLE, encoding: "utf8" });
  if (result.error)
    throw new DemoError(`cannot run tansy: ${result.error.message}`);
  if (result.status !== 0)
    throw new DemoError(
      `tansy ${args[0]} failed: ${result.stderr.trim() || `exit status ${result.status}`}`,
    );
  // Its lines name paths from the example; the demo says what happened in its own words.
  return result.stdout;
}

/** The demo's files, all inside `dir`. */
function layout(dir) {
  return {
    dir,
    marker: join(dir, MARKER),
    key: join(dir, "update.pem"),
    builds: join(dir, "build"),
    source: join(dir, "source"),
    store: join(dir, "store"),
  };
}

/** The JSON in the file at `path`; a file that is not JSON is an expected failure. */
function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    throw new DemoError(`cannot read ${shown(path)}: ${error.message}`);
  }
}

/** Whether `path` is a regular file, never following a symlink. */
const isFile = (path) =>
  lstatSync(path, { throwIfNoEntry: false })?.isFile() === true;

/** Makes `paths.dir`, refusing to touch one that exists unless `fresh` allows it. */
function claim(paths, fresh) {
  const found = lstatSync(paths.dir, { throwIfNoEntry: false });
  if (found !== undefined) {
    if (!fresh)
      throw new DemoError(
        `${shown(paths.dir)} already exists; run setup --fresh to start over, or publish <entry> to add a release`,
        2,
      );
    if (!found.isDirectory())
      throw new DemoError(
        `${shown(paths.dir)} is not a directory, so --fresh leaves it alone; choose another --dir`,
        2,
      );
    if (isFile(paths.marker)) rmSync(paths.dir, { recursive: true });
    else if (readdirSync(paths.dir).length > 0)
      throw new DemoError(
        `${shown(paths.dir)} is not empty and this demo did not make it, so --fresh leaves it alone; choose another --dir`,
        2,
      );
  }
  mkdirSync(paths.dir, { recursive: true });
  writeFileSync(paths.marker, `${JSON.stringify({ madeBy: MADE_BY })}\n`);
}

/** The public key the marker holds; setup wrote it once keygen printed it. */
function publicKey(paths) {
  if (!isFile(paths.marker))
    throw new DemoError(
      `${shown(paths.dir)} was not set up by this demo; run setup first`,
    );
  const { publicKey: key } = readJson(paths.marker);
  if (typeof key !== "string")
    throw new DemoError(
      `setup did not finish in ${shown(paths.dir)}; run setup --fresh`,
    );
  return key;
}

/** Builds `entry` as package `sequence` and publishes it into the source. */
function release(paths, entry, sequence) {
  const out = join(paths.builds, String(sequence));
  tansy(["build", entry, "--sequence", String(sequence), "--out", out]);
  tansy(["publish", out, "--key", paths.key, "--to", paths.source]);
  console.log(
    `Built ${shown(entry)} as package ${sequence} and published it to ${shown(join(paths.source, String(sequence)))}.`,
  );
}

/** The runner's arguments: release 1 embedded, with the update settings. */
function runnerArguments(paths, key) {
  return [
    join(paths.source, "1"),
    "--update-app",
    readApp(),
    "--update-key",
    key,
    "--update-store",
    paths.store,
    "--update-source",
    paths.source,
    "--title",
    "Updates",
  ];
}

function readApp() {
  return readJson(join(EXAMPLE, "package.json")).tansy.app;
}

function setup(paths, fresh) {
  claim(paths, fresh);
  const printed = tansy(["keygen", "--out", paths.key]);
  const key = /^Public key \(the runner's update key\): (\S+)$/m.exec(
    printed,
  )?.[1];
  if (key === undefined)
    throw new DemoError("tansy keygen printed no public key");
  writeFileSync(
    paths.marker,
    `${JSON.stringify({ madeBy: MADE_BY, publicKey: key })}\n`,
  );
  console.log(
    `Made the signing key ${shown(paths.key)}; it stays in that file, readable by you only.`,
  );
  RELEASES.forEach((entry, index) => {
    release(paths, join(EXAMPLE, entry), index + 1);
  });
  const args = runnerArguments(paths, key).map(quote).join(" ");
  console.log(`
Public key: ${key}

Run the app with its update settings, from anywhere in the repository:
  cargo run --release -p tansy-runner -- ${args}`);
  if (existsSync(PREBUILT))
    console.log(`Or with the prebuilt runner:
  ${quote(PREBUILT)} ${args}`);
  console.log(`
The window runs package 1 while the runner installs package 2 from the source;
once it says package 2 is pending, press "Apply update now" to try it. It is kept
10 s after it first draws. Add a release with:
  node examples/updates/demo.mjs publish src/next.tsx     (it looks like package 2)
  node examples/updates/demo.mjs publish src/broken.tsx   (rejected, and the window falls back)`);
}

function publish(paths, entry) {
  publicKey(paths);
  const latest = join(paths.source, "latest.json");
  if (!isFile(latest))
    throw new DemoError(`${shown(latest)} is missing; run setup --fresh`);
  const { sequence } = readJson(latest);
  release(paths, resolve(EXAMPLE, entry), sequence + 1);
}

function run(paths, runner) {
  if (lstatSync(paths.dir, { throwIfNoEntry: false }) === undefined)
    setup(paths, false);
  const args = runnerArguments(paths, publicKey(paths));
  const [program, programArgs] =
    runner === undefined
      ? ["cargo", ["run", "--release", "-p", "tansy-runner", "--", ...args]]
      : [resolve(runner), args];
  const result = spawnSync(program, programArgs, {
    cwd: ROOT,
    stdio: "inherit",
  });
  if (result.error)
    throw new DemoError(`cannot start ${program}: ${result.error.message}`);
  return result.status ?? 1;
}

function main(argv) {
  let parsed;
  try {
    parsed = parseArgs({
      args: argv,
      allowPositionals: true,
      options: {
        dir: { type: "string" },
        fresh: { type: "boolean" },
        runner: { type: "string" },
        help: { type: "boolean" },
      },
    });
  } catch (error) {
    throw new DemoError(`${error.message}\n${MORE}`, 2);
  }
  const { values, positionals } = parsed;
  const [command, ...rest] = positionals;
  if (values.help || command === undefined || command === "help") {
    console.log(HELP);
    return 0;
  }
  const paths = layout(
    values.dir === undefined ? DEFAULT_DIR : resolve(values.dir),
  );
  const usage = (message) => new DemoError(`${message}\n${MORE}`, 2);
  if (command !== "setup" && values.fresh)
    throw usage("--fresh is only for setup");
  if (command !== "run" && values.runner !== undefined)
    throw usage("--runner is only for run");
  if (["setup", "publish", "run"].includes(command)) checkCli();
  switch (command) {
    case "setup":
      if (rest.length > 0) throw usage("setup takes no entry");
      setup(paths, values.fresh === true);
      return 0;
    case "publish":
      if (rest.length !== 1) throw usage("publish takes one entry");
      publish(paths, rest[0]);
      return 0;
    case "run":
      if (rest.length > 0) throw usage("run takes no entry");
      return run(paths, values.runner);
    default:
      throw usage(`${command} is not a command`);
  }
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof DemoError)) throw error;
  console.error(`demo: ${error.message}`);
  process.exitCode = error.status;
}
