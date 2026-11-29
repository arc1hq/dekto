import { statSync } from "node:fs";
import { relative, resolve } from "node:path";
import {
  type BuildFlags,
  type Command,
  parseCommand,
  UsageError,
} from "./arguments.js";
import { CacheError } from "./bundle-files.js";
import {
  ConfigError,
  type DevSettings,
  findApp,
  readConfig,
  resolveSettings,
} from "./config.js";
import { dev } from "./dev.js";
import { formatError } from "./error-text.js";
import { RunnerError, resolveRunner, runCargo } from "./runner.js";
import { findTansy } from "./tansy-package.js";
import { printable, styleFor, usesColor } from "./terminal.js";
import { buildUpdate, DEFAULT_OUT } from "./update-build.js";
import { generateKey, readSigningKey } from "./update-keys.js";
import { UpdateError } from "./update-manifest.js";
import { publish } from "./update-source.js";

/**
 * Runs one command line and resolves to the process exit code: 2 for a command line that
 * cannot be understood, 1 for anything else that failed.
 *
 * @param argv - the arguments after the executable name
 * @param packageRoot - the directory of the `tansy-cli` package
 */
export async function main(
  argv: readonly string[],
  packageRoot: string,
): Promise<number> {
  try {
    return await run(parseCommand(argv), packageRoot);
  } catch (error) {
    if (error instanceof UsageError) {
      console.error(
        `tansy: ${printable(error.message)}\nRun tansy --help for usage.`,
      );
      return 2;
    }
    if (
      error instanceof CacheError ||
      error instanceof ConfigError ||
      error instanceof RunnerError ||
      error instanceof UpdateError
    ) {
      console.error(`tansy: ${printable(error.message)}`);
      return 1;
    }
    throw error;
  }
}

async function run(command: Command, packageRoot: string): Promise<number> {
  const cwd = process.cwd();
  switch (command.type) {
    case "help":
      console.log(command.text);
      return 0;
    case "dev": {
      const settings = appSettings(cwd, command.flags);
      const tansy = await findTansy(settings);
      const runner = await resolveRunner({
        flag: command.flags.runner,
        environment: process.env.TANSY_RUNNER,
        cwd,
        platform: `${process.platform}-${process.arch}`,
        packageRoot,
        runCargo,
        report: (text) => console.log(text),
      });
      return await dev(settings, runner, tansy);
    }
    case "build":
      return await build(cwd, command.flags);
    case "keygen": {
      const out = resolve(cwd, command.out);
      const publicKey = generateKey(out);
      console.log(
        `Wrote the private key to ${shown(cwd, out)}; keep it secret, it signs your updates.`,
      );
      console.log(`Public key (the runner's update key): ${publicKey}`);
      return 0;
    }
    case "publish": {
      const key = readSigningKey(resolve(cwd, command.key));
      const published = publish(
        resolve(cwd, command.package),
        key,
        resolve(cwd, command.to),
      );
      console.log(
        `Published update ${published.sequence} to ${shown(cwd, published.directory)}, signed by ${published.publicKey}.`,
      );
      return 0;
    }
  }
}

async function build(cwd: string, flags: BuildFlags): Promise<number> {
  const settings = appSettings(
    cwd,
    flags.entry === undefined ? {} : { entry: flags.entry },
  );
  const tansy = await findTansy(settings);
  const out =
    flags.out === undefined
      ? resolve(settings.app, DEFAULT_OUT)
      : resolve(cwd, flags.out);
  const result = await buildUpdate(settings, tansy, {
    sequence: flags.sequence,
    out,
  });
  const style = styleFor(
    usesColor(process.stderr, process.stdout, process.env),
  );
  const problems = result.type === "built" ? result.warnings : result.errors;
  for (const problem of problems) console.error(formatError(problem, style));
  if (result.type === "failed") return 1;
  const { manifest } = result;
  console.log(
    `Built update ${manifest.sequence} of ${manifest.app} in ${shown(cwd, result.out)}: a bundle of ${manifest.bundle.bytes} bytes and ${manifest.files.length} asset${manifest.files.length === 1 ? "" : "s"}. Source map: ${shown(cwd, result.map)}.`,
  );
  return 0;
}

/** `path` as the user would type it from `cwd`, safe to print. */
function shown(cwd: string, path: string): string {
  return printable(relative(cwd, path) || ".");
}

function appSettings(
  cwd: string,
  flags: Parameters<typeof resolveSettings>[3],
): DevSettings {
  const app = findApp(cwd);
  const settings = resolveSettings(app, cwd, readConfig(app), flags);
  checkEntry(settings);
  return settings;
}

function checkEntry({ entry }: DevSettings): void {
  if (statSync(entry, { throwIfNoEntry: false })?.isFile() !== true)
    throw new ConfigError(
      `the entry ${entry} is not a file; name one on the command line or in package.json "tansy".entry`,
    );
}
