import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";

// `create-dekto [folder]`: makes a new app from ../template and a package.json written here.
// It reads and writes nothing else: no install, no network, no git.

const PACKAGE = fileURLToPath(new URL("..", import.meta.url));

/** The files every new app starts with, besides its package.json. */
export const TEMPLATE = join(PACKAGE, "template");

/** Template files shipped under another name, because npm drops or acts on the real one. */
const RENAMED = new Map([["gitignore", ".gitignore"]]);

/**
 * One label of an app id, as dekto-cli's APP_LABEL (packages/dekto-cli/src/app-id.ts) has
 * it; the folder's name is used as one, and create.test.ts holds the two together.
 */
const LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

/** What a folder's name must be to name an app, for messages. */
export const NAME_RULE =
  "lowercase letters, digits and hyphens, starting and ending with a letter or digit, at most 63 characters, such as my-app";

/** The domain of every new app's id, which its author replaces with their own. */
const PLACEHOLDER_DOMAIN = "com.example";

/** The window a new app opens with, in points. */
const WINDOW = {
  width: 440,
  height: 470,
  minWidth: 360,
  minHeight: 380,
  titlebar: "transparent:40",
};

/** The oldest Node the made app's tools run on; bin/create-dekto.cjs states it too. */
const MINIMUM_NODE = 24;

const USAGE = `Usage: create-dekto [folder]

Makes a new Dekto app in the folder, which must be new or empty ("." is the current one).
The folder's name names the app: ${NAME_RULE}.
Without a folder it asks for one, in a terminal.

Options:
  --help     show this and exit
  --version  print create-dekto's version and exit

Dekto needs Node ${MINIMUM_NODE} or newer and a Mac with Apple silicon.
`;

/**
 * @typedef {object} Io What the command reads and writes besides the new app.
 * @property {string} cwd The folder a relative folder is resolved against.
 * @property {Readonly<Record<string, string | undefined>>} env The environment; only
 *   `npm_config_user_agent` is read, to know the package manager that ran the command.
 * @property {string} platform `process.platform`.
 * @property {string} arch `process.arch`.
 * @property {string} template The template folder, {@link TEMPLATE} but in tests.
 * @property {((question: string) => Promise<string | null>) | null} ask Asks the person
 *   at the terminal and gives the answer, or null at the end of input; null when stdin or
 *   stdout is not a terminal.
 * @property {(text: string) => void} print Writes a line to stdout.
 * @property {(text: string) => void} warn Writes a line to stderr.
 */

/**
 * @typedef {{ name: string, title: string, appId: string }} AppNames What the folder's
 *   name gives a new app: its package name, its window title and app name, and its id.
 */

/**
 * @typedef {{ dekto: string, react: string, typesReact: string, typescript: string }} Versions
 *   The exact versions a new app depends on; dekto-cli has dekto's.
 */

/**
 * Why `name` cannot name an app, or null when it can.
 *
 * @param {string} name
 * @returns {string | null}
 */
export function nameProblem(name) {
  if (LABEL.test(name)) return null;
  return `${JSON.stringify(name)} cannot name an app; a folder's name must be ${NAME_RULE}`;
}

/**
 * The names of the app made in a folder named `name`, which {@link nameProblem} accepts.
 *
 * @param {string} name
 * @returns {AppNames}
 */
export function appNames(name) {
  const title = name
    .split("-")
    .filter((word) => word !== "")
    .map((word) => `${word.charAt(0).toUpperCase()}${word.slice(1)}`)
    .join(" ");
  return { name, title, appId: `${PLACEHOLDER_DOMAIN}.${name}` };
}

/**
 * The versions a new app depends on, from create-dekto's own manifest: @dekto/core and dekto-cli
 * are of its release, and the others are what the repository builds and tests dekto with,
 * which its devDependencies name for the template's type-check.
 *
 * @param {{ version?: unknown, devDependencies?: Record<string, unknown> }} manifest
 * @returns {Versions}
 */
export function versionsOf(manifest) {
  const exact = (/** @type {unknown} */ value, /** @type {string} */ what) => {
    if (typeof value !== "string" || !/^\d+\.\d+\.\d+$/.test(value))
      throw new Error(
        `create-dekto's package.json gives ${what} as ${JSON.stringify(value)}, not an exact version`,
      );
    return value;
  };
  const development = manifest.devDependencies ?? {};
  return {
    dekto: exact(manifest.version, "its version"),
    react: exact(development.react, "react"),
    typesReact: exact(development["@types/react"], "@types/react"),
    typescript: exact(development.typescript, "typescript"),
  };
}

/**
 * The package.json of a new app.
 *
 * @param {AppNames} names
 * @param {Versions} versions
 */
export function appManifest({ name, title, appId }, versions) {
  return {
    name,
    version: "0.1.0",
    private: true,
    type: "module",
    dekto: { title, app: appId, ...WINDOW },
    scripts: {
      dev: "dekto dev",
      "build:app": "dekto package",
      typecheck: "tsc --noEmit",
    },
    dependencies: { "@dekto/core": versions.dekto, react: versions.react },
    devDependencies: {
      "@types/react": versions.typesReact,
      "dekto-cli": versions.dekto,
      typescript: versions.typescript,
    },
  };
}

/**
 * The package manager that ran the command, from the user agent it sets; npm when none
 * that is known did.
 *
 * @param {string | undefined} userAgent
 * @returns {"npm" | "pnpm" | "yarn" | "bun"}
 */
export function packageManager(userAgent) {
  const name = userAgent?.split("/")[0];
  return name === "pnpm" || name === "yarn" || name === "bun" ? name : "npm";
}

/**
 * What pnpm needs besides package.json: pnpm 11 and newer end an install with an error when
 * a dependency has an install script that nobody allowed or refused. esbuild's only saves it
 * a step, so it is refused, and the app runs no install script at all.
 */
export const PNPM_SETTINGS = {
  path: "pnpm-workspace.yaml",
  bytes: `# esbuild works without its install script.
allowBuilds:
  esbuild: false
`,
};

/**
 * The commands that install and start the app in `folder` (relative to where the person
 * is; empty when it is there), in the words of `manager`.
 *
 * @param {"npm" | "pnpm" | "yarn" | "bun"} manager
 * @param {string} folder
 * @returns {string[]}
 */
export function nextSteps(manager, folder) {
  const steps = {
    npm: ["npm install", "npm run dev"],
    pnpm: ["pnpm install", "pnpm dev"],
    yarn: ["yarn", "yarn dev"],
    bun: ["bun install", "bun run dev"],
  }[manager];
  return folder === "" ? steps : [`cd ${shellWord(folder)}`, ...steps];
}

/**
 * `text` as one word of a POSIX shell.
 *
 * @param {string} text
 */
function shellWord(text) {
  return /^[\w./-]+$/.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;
}

/**
 * @typedef {{ kind: "help" } | { kind: "version" } | { kind: "create", folder: string | null }
 *   | { kind: "refused", reason: string }} Command
 */

/**
 * What the arguments ask for.
 *
 * @param {readonly string[]} args
 * @returns {Command}
 */
export function parseArguments(args) {
  /** @type {string[]} */
  const folders = [];
  let options = true;
  for (const arg of args) {
    if (options && arg === "--") options = false;
    else if (options && (arg === "--help" || arg === "-h"))
      return { kind: "help" };
    else if (options && (arg === "--version" || arg === "-v"))
      return { kind: "version" };
    else if (options && arg.startsWith("-") && arg !== "-")
      return { kind: "refused", reason: `${arg} is not an option` };
    else folders.push(arg);
  }
  if (folders.length > 1)
    return {
      kind: "refused",
      reason: `one folder, not ${folders.length}: ${folders.join(" ")}`,
    };
  return { kind: "create", folder: folders[0] ?? null };
}

/**
 * Every file of `directory`, relative to it, as it is written into a new app.
 *
 * @param {string} directory
 * @returns {{ path: string, bytes: Buffer }[]}
 */
function templateFiles(directory, under = directory) {
  return readdirSync(under, { withFileTypes: true })
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) => {
      const path = join(under, entry.name);
      if (entry.isDirectory()) return templateFiles(directory, path);
      const name = RENAMED.get(entry.name) ?? entry.name;
      return [
        {
          path: join(relative(directory, under), name),
          bytes: readFileSync(path),
        },
      ];
    });
}

/**
 * Writes `files` into `folder`, which is new or empty. If one cannot be written, what was
 * made is removed again, the folder too when it was new, and the error is thrown.
 *
 * @param {string} folder
 * @param {readonly { path: string, bytes: Buffer | string }[]} files
 */
function writeApp(folder, files) {
  const made = existsSync(folder)
    ? undefined
    : mkdirSync(folder, { recursive: true });
  /** @type {string[]} */
  const written = [];
  try {
    for (const { path, bytes } of files) {
      const target = join(folder, path);
      const directory = mkdirSync(dirname(target), { recursive: true });
      if (directory !== undefined) written.push(directory);
      // "wx": never replace a file, should one appear while the app is written.
      writeFileSync(target, bytes, { flag: "wx" });
      written.push(target);
    }
  } catch (error) {
    if (made !== undefined) rmSync(made, { recursive: true, force: true });
    else
      for (const path of written.reverse())
        rmSync(path, { recursive: true, force: true });
    throw error;
  }
}

/**
 * Why `folder` cannot take a new app, or null when it is new or empty.
 *
 * @param {string} folder
 * @param {string} shown How the person named it.
 * @returns {string | null}
 */
function folderProblem(folder, shown) {
  if (!existsSync(folder)) return null;
  if (!statSync(folder).isDirectory())
    return `${shown} is a file, not a folder`;
  if (readdirSync(folder).length > 0)
    return `${shown} is not empty; create-dekto writes only into a new or empty folder`;
  return null;
}

/**
 * Runs the command with `args` and returns its exit code.
 *
 * @param {readonly string[]} args
 * @param {Io} io
 * @returns {Promise<number>}
 */
export async function create(args, io) {
  const own = JSON.parse(readFileSync(join(PACKAGE, "package.json"), "utf8"));
  const command = parseArguments(args);
  /** @param {string} reason */
  const refuse = (reason) => {
    io.warn(`create-dekto: ${reason}`);
    return 1;
  };
  switch (command.kind) {
    case "help":
      io.print(USAGE.trimEnd());
      return 0;
    case "version":
      io.print(own.version);
      return 0;
    case "refused":
      io.warn(USAGE.trimEnd());
      return refuse(command.reason);
    case "create":
      break;
    default: {
      /** @type {never} */
      const unknown = command;
      return refuse(`unknown command ${JSON.stringify(unknown)}`);
    }
  }
  if (command.folder === null && io.ask === null) {
    io.warn(USAGE.trimEnd());
    return refuse("name the folder of the new app, such as my-app");
  }
  const given =
    command.folder ??
    (await io.ask?.("Folder of the new app, such as my-app: "))?.trim() ??
    "";
  if (given === "") return refuse("no folder was given");
  const folder = resolve(io.cwd, given);
  const problem = nameProblem(basename(folder)) ?? folderProblem(folder, given);
  if (problem !== null) return refuse(problem);
  const names = appNames(basename(folder));
  const manifest = appManifest(names, versionsOf(own));
  const manager = packageManager(io.env.npm_config_user_agent);
  try {
    writeApp(folder, [
      ...templateFiles(io.template),
      {
        path: "package.json",
        bytes: `${JSON.stringify(manifest, null, 2)}\n`,
      },
      ...(manager === "pnpm" ? [PNPM_SETTINGS] : []),
    ]);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    return refuse(`the app could not be written (${reason}); nothing was kept`);
  }
  const shown = relative(io.cwd, folder);
  io.print(`Made ${names.title} in ${shown === "" ? "this folder" : shown}.`);
  io.print("");
  io.print(
    `Its app id, ${names.appId}, is a placeholder: change "dekto".app in package.json to a reverse-DNS name of your own before you ship it.`,
  );
  io.print("");
  io.print("Next:");
  for (const step of nextSteps(manager, shown)) io.print(`  ${step}`);
  io.print("");
  io.print(
    `Dekto needs Node ${MINIMUM_NODE} or newer and a Mac with Apple silicon.`,
  );
  if (io.platform !== "darwin" || io.arch !== "arm64")
    io.warn(
      `create-dekto: warning: this is ${io.platform} on ${io.arch}, so the app is made but will not start here; Dekto runs only on a Mac with Apple silicon.`,
    );
  return 0;
}

/**
 * The command as bin/create-dekto.cjs runs it, in this process.
 *
 * @param {readonly string[]} args
 * @returns {Promise<number>}
 */
export async function main(args) {
  const terminal = process.stdin.isTTY && process.stdout.isTTY;
  return create(args, {
    cwd: process.cwd(),
    env: process.env,
    platform: process.platform,
    arch: process.arch,
    template: TEMPLATE,
    ask: terminal ? terminalAsker(process.stdin, process.stdout) : null,
    print: (text) => process.stdout.write(`${text}\n`),
    warn: (text) => process.stderr.write(`${text}\n`),
  });
}

/**
 * What asks the person at a terminal one question; it gives null when they end it with
 * Ctrl+C or Ctrl+D.
 *
 * @param {NodeJS.ReadableStream} input
 * @param {NodeJS.WritableStream} output
 * @returns {(question: string) => Promise<string | null>}
 */
export function terminalAsker(input, output) {
  return async (question) => {
    const terminal = createInterface({ input, output, terminal: true });
    /** @type {string | null} */
    let answer = null;
    try {
      answer = await terminal.question(question);
    } catch {
      // Ctrl+C and Ctrl+D close the terminal and reject the question with an AbortError.
    } finally {
      terminal.close();
    }
    // Ends the prompt's line, so that what is printed next starts on its own.
    if (answer === null) output.write("\n");
    return answer;
  };
}
