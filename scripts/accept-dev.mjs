import { execFileSync, spawn, spawnSync } from "node:child_process";
import { hash } from "node:crypto";
import {
  chmodSync,
  cpSync,
  existsSync,
  globSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { build } from "esbuild";
import { bundleOptions } from "../packages/dekto-cli/src/bundler.ts";
import { RELEASE_FOLDER, SUMS } from "./pack-release.mjs";

// The acceptance of the prebuilt runner, run by hand: `node scripts/accept-dev.mjs`. Installs
// the tarballs of dekto, dekto-cli and the runner that `pnpm pack:release` made,
// outside the repository, after checking them against its SHA256SUMS. There the app
// type-checks strictly against the packed dekto's declarations, bundles to the size it has
// from the repository's sources, and `dekto dev` runs without cargo: a save refreshes the
// app, so the tarballs bring oxc-transform and React's refresh runtime. Then `dekto build`
// and `dekto package`, signed ad hoc, run there too. A second app is made there by the packed
// create-dekto, as `npm create dekto` makes one, and is installed, type-checked with its own
// tsconfig, run with a refresh, broken and fixed, and packaged the same way. No window opens:
// the sessions run in `dekto-runner-headless`, and of the packed runner only `--version
// --json`, its manifest and its signature are used.
//
// Needs `pnpm pack:release` and a debug build of dekto-runner-headless (`cargo test
// --workspace --all-features` makes one); builds nothing itself.

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const RUNNER_PACKAGE = "dekto-runner-darwin-arm64";
const HEADLESS = resolve(
  ROOT,
  process.env.CARGO_TARGET_DIR ?? "target",
  "debug/dekto-runner-headless",
);
/** The message of the failure that the app is given. */
const REFUSED = "refused on purpose";
const THROW = `throw new Error("${REFUSED}");`;
/** How long one step may take before the acceptance fails; nothing is measured. */
const PATIENCE_MILLISECONDS = 60_000;

class AcceptanceError extends Error {}

function check(condition, text) {
  if (!condition) throw new AcceptanceError(text);
  console.log(`ok    ${text}`);
}

const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

/**
 * Replaces a file in one step, so that a watcher finds the old one or the new one. Never
 * writes into it: it may be a link into pnpm's store.
 */
function replace(path, contents, mode = 0o644) {
  const whole = `${path}.new`;
  writeFileSync(whole, contents);
  chmodSync(whole, mode);
  renameSync(whole, path);
}

/**
 * The tarballs `pnpm pack:release` made, each checked against its SHA256SUMS line and
 * copied to `directory`, so that nothing changes them while they are installed.
 */
function releaseTarballs(directory) {
  const lines = readFileSync(join(RELEASE_FOLDER, SUMS), "utf8")
    .trimEnd()
    .split("\n");
  const tarballs = {};
  for (const line of lines) {
    const [sha256, file] = line.split("  ");
    const copy = join(directory, file);
    cpSync(join(RELEASE_FOLDER, file), copy);
    check(
      hash("sha256", readFileSync(copy)) === sha256,
      `${file} is the one pack:release made: sha256 ${sha256}`,
    );
    tarballs[file.replace(/-\d+\.\d+\.\d+\.tgz$/, "")] = copy;
  }
  return tarballs;
}

/** The release's tarballs, copied to `folder/tarballs` and checked. */
function tarballsIn(folder) {
  const tarballs = join(folder, "tarballs");
  mkdirSync(tarballs);
  const released = releaseTarballs(tarballs);
  const tarball = {
    dekto: released["dekto-core"],
    cli: released["dekto-cli"],
    runner: released[RUNNER_PACKAGE],
    create: released["create-dekto"],
  };
  for (const [name, path] of Object.entries(tarball))
    check(path !== undefined && existsSync(path), `packed ${name}: ${path}`);
  return tarball;
}

/**
 * This repository's pnpm: another one, such as the newest that Corepack picks for a folder
 * that names none, does not read the overrides these apps' package.json files hold.
 */
const { packageManager } = readJson(join(ROOT, "package.json"));

/**
 * `pnpm install` in `app`. The release's own packages are files; a machine that never
 * resolved the others, such as the one that packs a release, fetches them.
 */
function install(app) {
  execFileSync("pnpm", ["install", "--prefer-offline"], {
    cwd: app,
    stdio: "pipe",
  });
}

/** An app outside the repository: counter's source, with everything from tarballs. */
function installApp(folder, tarball) {
  const app = join(folder, "app");
  const counter = join(ROOT, "examples/counter");
  cpSync(join(counter, "src"), join(app, "src"), { recursive: true });
  const { dependencies, devDependencies, dekto } = readJson(
    join(counter, "package.json"),
  );
  writeFileSync(
    join(app, "package.json"),
    JSON.stringify(
      {
        name: "accept-dev",
        version: "1.0.0",
        private: true,
        type: "module",
        packageManager,
        dekto,
        dependencies: {
          ...dependencies,
          "@dekto/core": `file:${tarball.dekto}`,
        },
        devDependencies: {
          ...devDependencies,
          "dekto-cli": `file:${tarball.cli}`,
          typescript: readJson(join(ROOT, "package.json")).devDependencies
            .typescript,
        },
        // The runner is on no registry, so its version has to lead to the tarball.
        pnpm: { overrides: { [RUNNER_PACKAGE]: `file:${tarball.runner}` } },
      },
      null,
      2,
    ),
  );
  install(app);
  return app;
}

/** React and its types are one copy each in the app pnpm installed. */
function checkOneReact(app) {
  const installed = readdirSync(join(app, "node_modules/.pnpm"));
  for (const name of ["react", "@types+react"]) {
    const copies = installed.filter((entry) => entry.startsWith(`${name}@`));
    check(copies.length === 1, `one copy of ${name}: ${copies.join(", ")}`);
  }
}

/**
 * The app type-checks strictly against the packed declarations, reading every one of them
 * (`skipLibCheck: false`) with no Node types, and React and its types are one copy each.
 */
function checkTypes(app) {
  checkOneReact(app);
  const declarations = globSync(
    join(app, "node_modules/@dekto/core/dist/*.d.ts"),
  );
  check(
    declarations.length > 0 &&
      declarations.every(
        (path) =>
          !/reference types="node"|\bNodeJS\./.test(readFileSync(path, "utf8")),
      ),
    `the packed dekto's ${declarations.length} declarations need no Node types`,
  );
  writeFileSync(
    join(app, "tsconfig.json"),
    JSON.stringify({
      compilerOptions: {
        target: "ES2022",
        module: "ESNext",
        moduleResolution: "Bundler",
        jsx: "react-jsx",
        strict: true,
        noUncheckedIndexedAccess: true,
        exactOptionalPropertyTypes: true,
        skipLibCheck: false,
        types: [],
        noEmit: true,
      },
      include: ["src"],
    }),
  );
  const { status, stdout } = spawnSync(
    join(app, "node_modules/.bin/tsc"),
    ["-p", "."],
    { cwd: app, encoding: "utf8" },
  );
  check(
    status === 0,
    `tsc --strict, skipLibCheck false, accepts the app${stdout}`,
  );
}

/** A production bundle with the packed dekto is as large as one with the repository's. */
async function checkBundleSize(app) {
  const bytes = async (entry) => {
    const { outputFiles } = await build({
      ...bundleOptions({
        entry,
        outfile: join(app, "size.js"),
        production: true,
        write: false,
      }),
      logLevel: "silent",
    });
    return outputFiles.find(({ path }) => path.endsWith(".js"))?.contents
      .length;
  };
  const packed = await bytes(join(app, "src/index.tsx"));
  const sources = await bytes(join(ROOT, "examples/counter/src/index.tsx"));
  check(
    packed === sources,
    `counter's production bundle: ${packed} bytes with the packed dekto, ${sources} with src`,
  );
}

/** An environment with Node and the system's tools, and nothing that builds Rust. */
function bareEnvironment(folder) {
  const bin = join(folder, "bin");
  mkdirSync(bin);
  symlinkSync(process.execPath, join(bin, "node"));
  const PATH = `${bin}:/usr/bin:/bin`;
  const env = { HOME: process.env.HOME, TERM: "xterm", PATH };
  for (const tool of ["cargo", "rustc"])
    check(
      spawnSync("/bin/sh", ["-c", `command -v ${tool}`], { env }).status !== 0,
      `${tool} is not on PATH=${PATH}`,
    );
  return env;
}

/**
 * A runner that is the headless one, with every line it writes copied to a file. The CLI
 * prints nothing for `applied`, so the file is where it is seen.
 */
function recordingRunner(folder) {
  const path = join(folder, "recording-runner");
  const lines = join(folder, "runner-lines");
  replace(
    path,
    `#!/bin/bash\nset -o pipefail\n"${HEADLESS}" "$@" | tee -a "${lines}"\n`,
    0o755,
  );
  return {
    path,
    forget: () => rmSync(lines, { force: true }),
    /** The lines written so far. */
    written: () =>
      existsSync(lines)
        ? readFileSync(lines, "utf8")
            .split("\n")
            .filter((line) => line !== "")
            .map((line) => JSON.parse(line))
        : [],
  };
}

/** `dekto dev` in a pseudo-terminal, so that it listens to keys. */
class Terminal {
  output = "";
  #child;
  ended;

  constructor(app, env, args) {
    this.#child = spawn(
      "/bin/sh",
      // `script` refuses the socket Node makes of a piped stdin, but takes `cat`'s pipe.
      [
        "-c",
        'cat | /usr/bin/script -q /dev/null "$@"',
        "sh",
        "node_modules/.bin/dekto",
        "dev",
        ...args,
      ],
      { cwd: app, env, stdio: ["pipe", "pipe", "inherit"], detached: true },
    );
    this.#child.stdout.setEncoding("utf8").on("data", (text) => {
      this.output += text;
    });
    this.#child.stdin.on("error", () => {});
    this.ended = new Promise((settle) =>
      this.#child.on("close", (code) => settle(code)),
    );
  }

  press(key) {
    this.#child.stdin.write(key);
  }

  /** Waits until `find` returns something. */
  async until(what, find) {
    const deadline = Date.now() + PATIENCE_MILLISECONDS;
    for (;;) {
      const found = find();
      if (found !== undefined) return found;
      if (this.#child.exitCode !== null || Date.now() > deadline)
        throw new AcceptanceError(
          `no ${what}; dekto dev printed:\n${this.output}`,
        );
      await sleep(20);
    }
  }

  /** The exit code of a command that has been told to end or ends by itself. */
  async exitCode() {
    // `cat` waits for its input to end, and the shell waits for `cat`.
    this.#child.stdin.end();
    const code = await Promise.race([
      this.ended,
      sleep(PATIENCE_MILLISECONDS, "late", { ref: false }),
    ]);
    if (code === "late")
      throw new AcceptanceError(`no end; dekto dev printed:\n${this.output}`);
    return code;
  }

  /** Ends the terminal and, through it, the command, whatever state they are in. */
  async dispose() {
    if (this.#child.exitCode === null && this.#child.pid !== undefined)
      try {
        process.kill(-this.#child.pid, "SIGTERM");
      } catch (error) {
        if (error.code !== "ESRCH") throw error;
      }
    this.#child.stdin.destroy();
    await this.ended;
  }

  /** What was printed, indented. */
  shown() {
    return this.output
      .replaceAll("\r", "")
      .trimEnd()
      .replaceAll(/^/gm, "      | ");
  }
}

/** Runs `use` on a `dekto dev` that has ended when this returns. */
async function inTerminal(app, env, args, use) {
  console.log(`run   dekto dev ${args.join(" ")}`);
  const terminal = new Terminal(app, env, args);
  try {
    await use(terminal);
  } finally {
    await terminal.dispose();
    console.log(terminal.shown());
  }
}

/** The packed runner as it was installed: its manifest, its signature and its versions. */
function checkInstalledRunner(directory) {
  const binary = join(directory, "bin/dekto-runner");
  const manifest = readJson(join(directory, "bin/runner.json"));
  console.log(`      ${JSON.stringify(manifest)}`);
  const bytes = readFileSync(binary);
  check(
    bytes.length === manifest.bytes &&
      hash("sha256", bytes) === manifest.sha256,
    "the installed runner has the manifest's size and sha256",
  );
  const { status, stderr } = spawnSync("/usr/bin/codesign", ["-v", binary], {
    encoding: "utf8",
  });
  check(status === 0, `codesign -v accepts the installed runner${stderr}`);
  const versions = JSON.parse(
    execFileSync(binary, ["--version", "--json"], { encoding: "utf8" }),
  );
  console.log(`      ${JSON.stringify(versions)}`);
  check(
    versions.runner === manifest.version &&
      versions.protocol === manifest.protocol &&
      versions.host_interface === manifest.hostInterface,
    "the installed runner's --version --json is what the manifest says",
  );
  return manifest;
}

/**
 * Load, edit `word` as a refresh, break, see the error screen, fix as a load, quit. `word`
 * is a text of the app's src/index.tsx, which calls `render(` once.
 */
async function checkSession(app, env, runner, args, word = "Increment") {
  runner.forget();
  const applied = (session) => () =>
    runner
      .written()
      .find((line) => line.type === "applied" && line.session === session);
  const entry = join(app, "src/index.tsx");
  const source = readFileSync(entry, "utf8");
  const bundles = () =>
    globSync(join(app, "node_modules/.cache/dekto/dev/*/*.js")).map((path) => ({
      name: basename(path),
      text: readFileSync(path, "utf8"),
    }));
  await inTerminal(app, env, args, async (terminal) => {
    const printed = () => stripVTControlCharacters(terminal.output);
    await terminal.until("applied", applied(1));
    check(true, "session 1 applied its first batch");
    replace(entry, source.replace(word, "Accepted"));
    await terminal.until(
      "refreshed",
      () => printed().includes("Refreshed src/index.tsx.") || undefined,
    );
    check(
      bundles().some(
        ({ name, text }) =>
          /^patch\.\d+\.js$/.test(name) &&
          text.includes("Accepted") &&
          text.includes("__dektoHot.reg") &&
          text.includes("__dektoHot.sig"),
      ),
      "session 1 was refreshed with a patch that oxc-transform made",
    );
    replace(entry, source.replace("render(", `${THROW}\nrender(`));
    await terminal.until("error screen", applied(2));
    check(
      bundles().some(
        ({ name, text }) => name === "error.1.js" && text.includes(REFUSED),
      ),
      "session 2, the error screen with the failure of session 1, applied its first batch",
    );
    const line = source.slice(0, source.indexOf("render(")).split("\n").length;
    check(
      printed().includes(`Uncaught exception: Error: ${REFUSED}`) &&
        printed().includes(`  src/index.tsx:${line}:`),
      `the terminal names the failure and src/index.tsx:${line}`,
    );
    replace(entry, source.replace(word, "Fixed"));
    await terminal.until("fixed app", applied(3));
    await terminal.until(
      "reloaded",
      () =>
        printed().includes("Reloaded src/index.tsx: it was not running.") ||
        undefined,
    );
    check(
      bundles().some(({ text }) => text.includes("Fixed")),
      "session 3 applied its first batch after the fix, which was a load",
    );
    terminal.press("q");
    check((await terminal.exitCode()) === 0, "q ends dekto dev with 0");
  });
  replace(entry, source);
  const lines = runner.written();
  check(lines[0]?.type === "hello", `first line: ${JSON.stringify(lines[0])}`);
  const last = lines.at(-1);
  check(
    last?.type === "bye" && last.code === 0,
    `last line: ${JSON.stringify(last)}`,
  );
  const sessions = (...types) =>
    lines
      .filter(({ type }) => types.includes(type))
      .map(({ session }) => session)
      .join(", ");
  check(
    sessions("started") === "1, 2, 3" &&
      sessions("applied") === "1, 2, 3" &&
      sessions("exception", "stopped", "load_failed") === "1" &&
      sessions("refreshed", "refresh_failed")
        .split(", ")
        .every((n) => n === "1"),
    "app refreshed then broken, error screen, fixed app: only the first failed",
  );
  check(
    globSync(join(app, "node_modules/.cache/dekto/dev/*")).length === 0,
    "no bundle is left",
  );
}

/** Runs the installed `dekto` to its end, printing what it printed. */
function dekto(app, env, args) {
  console.log(`run   dekto ${args.join(" ")}`);
  const { status, stdout, stderr } = spawnSync(
    join(app, "node_modules/.bin/dekto"),
    args,
    { cwd: app, env, encoding: "utf8" },
  );
  const text = `${stdout}${stderr}`.trimEnd();
  if (text !== "") console.log(text.replaceAll(/^/gm, "      | "));
  return status;
}

/**
 * `dekto build` and `dekto package` in the installed app: production bundles, without Fast
 * Refresh, and an app signed ad hoc whose runner is the installed one. `word` is a text of
 * the app and `name` the packaged app's name.
 */
function checkBuildAndPackage(
  app,
  env,
  manifest,
  directory,
  { word, name } = { word: "Increment", name: "Counter" },
) {
  check(
    dekto(app, env, ["build", "--sequence", "1"]) === 0,
    "dekto build ends with 0",
  );
  const update = join(app, "dist/update");
  const { app: id } = readJson(join(app, "package.json")).dekto;
  const bundle = readFileSync(join(update, "bundle.js"), "utf8");
  check(
    readJson(join(update, "manifest.json")).app === id &&
      bundle.includes(word) &&
      !bundle.includes("__dektoHot"),
    "the update holds the app's production bundle, without Fast Refresh",
  );
  check(
    dekto(app, env, ["package", "--sign", "-"]) === 0,
    "dekto package ends with 0",
  );
  const packaged = join(app, `dist/${name}.app`);
  const { status, stderr } = spawnSync(
    "/usr/bin/codesign",
    ["--verify", "--strict", "--deep", packaged],
    { encoding: "utf8" },
  );
  check(
    status === 0,
    `codesign --verify --strict accepts ${name}.app${stderr}`,
  );
  const versions = JSON.parse(
    execFileSync(
      join(packaged, `Contents/MacOS/${name}`),
      ["--version", "--json"],
      {
        encoding: "utf8",
      },
    ),
  );
  const launch = readJson(
    join(packaged, "Contents/Resources/dekto/launch.json"),
  );
  const packagedBundle = globSync(
    join(packaged, "Contents/Resources/dekto/package/*.js"),
  ).map((path) => readFileSync(path, "utf8"));
  check(
    versions.runner === manifest.version &&
      launch.app === id &&
      packagedBundle.length === 1 &&
      packagedBundle.every(
        (text) => text.includes(word) && !text.includes("__dektoHot"),
      ),
    `${name}.app has the installed runner, the app's id and its production bundle`,
  );
  const notices = "THIRD-PARTY-NOTICES.txt";
  const installedNotices = readFileSync(join(directory, notices));
  check(
    installedNotices.length > 0 &&
      readFileSync(join(packaged, "Contents/Resources", notices)).equals(
        installedNotices,
      ),
    `${name}.app holds ${notices}, the installed runner package's (${installedNotices.length} bytes)`,
  );
  rmSync(join(app, "dist"), { recursive: true });
}

/** A dekto of another protocol stops the command before any load. */
async function checkMismatch(app, env, runner) {
  runner.forget();
  const path = join(app, "node_modules/@dekto/core/package.json");
  const original = readFileSync(path, "utf8");
  const manifest = JSON.parse(original);
  manifest.dektoRunner.protocol += 1;
  replace(path, JSON.stringify(manifest));
  await inTerminal(app, env, ["--runner", runner.path], async (terminal) => {
    check((await terminal.exitCode()) === 1, "another dekto ends with 1");
    check(
      terminal.output.includes(
        `needs protocol ${manifest.dektoRunner.protocol} with host interface`,
      ),
      "and is named",
    );
  });
  check(
    !runner.written().some(({ type }) => type === "started"),
    "before any load",
  );
  replace(path, original);
}

/**
 * Without `--runner` the CLI takes the platform's package. A harmless stand-in for the
 * binary shows that: first refused, for it is not what the manifest describes, then run.
 */
async function checkResolution(app, env, runner, directory, manifest) {
  const bin = join(directory, "bin");
  const standIn = readFileSync(runner.path);
  replace(join(bin, "dekto-runner"), standIn, 0o755);
  await inTerminal(app, env, [], async (terminal) => {
    check((await terminal.exitCode()) === 1, "another binary ends with 1");
    check(
      terminal.output.includes(`reinstall ${RUNNER_PACKAGE}`),
      "and is named",
    );
  });
  replace(
    join(bin, "runner.json"),
    JSON.stringify({ ...manifest, sha256: hash("sha256", standIn) }),
  );
  await checkSession(app, env, runner, []);
}

async function accept(folder) {
  const tarball = tarballsIn(folder);
  const app = installApp(folder, tarball);
  check(true, `installed in ${app}`);
  checkTypes(app);
  await checkBundleSize(app);
  const env = bareEnvironment(folder);
  const directory = realpathSync(
    join(
      realpathSync(join(app, "node_modules/dekto-cli")),
      "..",
      RUNNER_PACKAGE,
    ),
  );
  const manifest = checkInstalledRunner(directory);
  const runner = recordingRunner(folder);
  await checkSession(app, env, runner, ["--runner", runner.path]);
  checkBuildAndPackage(app, env, manifest, directory);
  await checkMismatch(app, env, runner);
  await checkResolution(app, env, runner, directory, manifest);
  await acceptMadeApp(folder, tarball, env, runner, manifest);
}

/**
 * An app made by the packed create-dekto, installed in a folder of its own as `npm create`
 * installs it, run there as pnpm would run it. Its package.json must name the release's
 * exact versions; only then does this script add what makes pnpm take the tarballs.
 */
function makeApp(folder, tarball) {
  const creator = join(folder, "creator");
  mkdirSync(creator);
  writeFileSync(join(creator, "package.json"), '{ "private": true }\n');
  execFileSync(
    "npm",
    ["install", "--offline", "--no-audit", "--no-fund", tarball.create],
    { cwd: creator, stdio: "pipe" },
  );
  const { version } = readJson(
    join(creator, "node_modules/create-dekto/package.json"),
  );
  console.log("run   create-dekto my-app");
  const made = spawnSync(
    join(creator, "node_modules/.bin/create-dekto"),
    ["my-app"],
    {
      cwd: folder,
      encoding: "utf8",
      env: {
        ...process.env,
        npm_config_user_agent: "pnpm/10.33.0 npm/? node/v24.11.1 darwin arm64",
      },
    },
  );
  console.log(
    `${made.stdout}${made.stderr}`.trimEnd().replaceAll(/^/gm, "      | "),
  );
  check(
    made.status === 0 && made.stderr === "",
    "the packed create-dekto ends with 0 and warns of nothing",
  );
  check(
    made.stdout.includes("\n  cd my-app\n  pnpm install\n  pnpm dev\n"),
    "and names pnpm's next steps",
  );
  const app = join(folder, "my-app");
  const manifest = readJson(join(app, "package.json"));
  const root = readJson(join(ROOT, "package.json"));
  const dekto = readJson(join(ROOT, "packages/dekto/package.json"));
  check(
    JSON.stringify([manifest.dependencies, manifest.devDependencies]) ===
      JSON.stringify([
        { "@dekto/core": version, react: dekto.dependencies.react },
        {
          "@types/react": dekto.devDependencies["@types/react"],
          "dekto-cli": version,
          typescript: root.devDependencies.typescript,
        },
      ]),
    `my-app depends on exactly @dekto/core and dekto-cli ${version}, react, its types and TypeScript`,
  );
  // The release is on no registry yet, so pnpm is told where each package of it is.
  manifest.packageManager = packageManager;
  manifest.pnpm = {
    overrides: {
      "@dekto/core": `file:${tarball.dekto}`,
      "dekto-cli": `file:${tarball.cli}`,
      [RUNNER_PACKAGE]: `file:${tarball.runner}`,
    },
  };
  writeFileSync(join(app, "package.json"), JSON.stringify(manifest, null, 2));
  install(app);
  check(true, `installed in ${app}`);
  return { app, title: manifest.dekto.title };
}

/** The app create-dekto makes installs, type-checks, runs, refreshes and packages. */
async function acceptMadeApp(folder, tarball, env, runner, manifest) {
  const { app, title } = makeApp(folder, tarball);
  checkOneReact(app);
  const typecheck = spawnSync("pnpm", ["run", "typecheck"], {
    cwd: app,
    encoding: "utf8",
  });
  check(
    typecheck.status === 0 &&
      existsSync(join(app, "node_modules/@dekto/core/dist/index.d.ts")),
    `pnpm run typecheck, with my-app's own tsconfig, accepts it against the packed declarations${typecheck.stdout}${typecheck.stderr}`,
  );
  const word = "Welcome to Dekto";
  await checkSession(app, env, runner, ["--runner", runner.path], word);
  const directory = realpathSync(
    join(
      realpathSync(join(app, "node_modules/dekto-cli")),
      "..",
      RUNNER_PACKAGE,
    ),
  );
  checkBuildAndPackage(app, env, manifest, directory, { word, name: title });
}

function prepare() {
  for (const [path, command] of [
    [join(RELEASE_FOLDER, SUMS), "pnpm pack:release"],
    [HEADLESS, "cargo build -p dekto-runner --features test-support"],
  ])
    if (!existsSync(path))
      throw new AcceptanceError(`${path} is missing; run ${command}`);
}

const folder = realpathSync(mkdtempSync("/tmp/dekto-accept-dev-"));
try {
  prepare();
  await accept(folder);
  console.log("accepted");
} catch (error) {
  if (!(error instanceof AcceptanceError)) throw error;
  console.error(`FAIL  ${error.message}`);
  process.exitCode = 1;
} finally {
  rmSync(folder, { recursive: true, force: true });
}
