import { statSync } from "node:fs";
import { HELP, parseCommand, UsageError } from "./arguments.js";
import { CacheError } from "./bundle-files.js";
import {
  ConfigError,
  type DevSettings,
  findApp,
  readConfig,
  resolveSettings,
} from "./config.js";
import { dev } from "./dev.js";
import { RunnerError, resolveRunner, runCargo } from "./runner.js";
import { findTansy } from "./tansy-package.js";
import { printable } from "./terminal.js";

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
    const command = parseCommand(argv);
    if (command.type === "help") {
      console.log(HELP);
      return 0;
    }
    const cwd = process.cwd();
    const app = findApp(cwd);
    const settings = resolveSettings(app, cwd, readConfig(app), command.flags);
    checkEntry(settings);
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
      error instanceof RunnerError
    ) {
      console.error(`tansy: ${printable(error.message)}`);
      return 1;
    }
    throw error;
  }
}

function checkEntry({ entry }: DevSettings): void {
  if (statSync(entry, { throwIfNoEntry: false })?.isFile() !== true)
    throw new ConfigError(
      `the entry ${entry} is not a file; name one on the command line or in package.json "tansy".entry`,
    );
}
